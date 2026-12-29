//! The internal protocol of pdf-core-worker: `POST /v1/execute/:operation` with JSON, in which
//! files are Base64. All of it is here; the operations know nothing of it.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use base64_simd::STANDARD;
use bytes::{Bytes, BytesMut};
use http_body::{Frame, SizeHint};
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

use crate::config::Config;
use crate::error::Error;
use crate::operations::{NAMES, Operation, Output};
use crate::pool::Pool;
use crate::worker::Kind;

/// How long a client may take to send a request.
const UPLOAD_TIME: Duration = Duration::from_secs(300);

/// How much of a file is encoded at once: a multiple of three, so that the parts join.
const PART: usize = 96 * 1024;

pub struct App {
    config: Config,
    pub pool: Arc<Pool>,
    active: AtomicUsize,
}

/// A place among the operations that may run at once, free again when it is dropped.
struct Place(Arc<App>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

fn respond(status: StatusCode, body: Body) -> Response {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    response
}

fn answer(status: StatusCode, body: &Value) -> Response {
    respond(status, body.to_string().into())
}

fn refuse(status: StatusCode, code: &str, message: &str) -> Response {
    answer(status, &json!({ "error": code, "message": message }))
}

fn failure(error: &Error) -> Response {
    let status = StatusCode::from_u16(error.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    refuse(status, error.code(), &error.to_string())
}

fn authorized(headers: &HeaderMap, token: Option<&str>) -> bool {
    let Some(token) = token else { return true };
    let given = headers
        .get(header::AUTHORIZATION)
        .map(HeaderValue::as_bytes)
        .unwrap_or_default();
    bool::from(
        given
            .trim_ascii()
            .ct_eq(format!("Bearer {token}").as_bytes()),
    )
}

/// The body, or `None` when it is larger than allowed. The rest is read and dropped then, so that
/// the client gets to read the answer.
async fn read(mut body: Body, largest: usize) -> Result<Option<BytesMut>, axum::Error> {
    let expected = http_body::Body::size_hint(&body).lower() as usize;
    let mut data = BytesMut::with_capacity(expected.min(largest));
    let mut size = 0;
    while let Some(frame) = body.frame().await {
        if let Ok(part) = frame?.into_data() {
            size += part.len();
            if size <= largest {
                data.extend_from_slice(&part);
            } else {
                data = BytesMut::new();
            }
        }
    }
    Ok((size <= largest).then_some(data))
}

/// Reads what a client still sends after it got its answer, which it would miss otherwise.
fn drain(body: Body, largest: usize) {
    tokio::spawn(tokio::time::timeout(UPLOAD_TIME, read(body, largest)));
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(borrow)]
    files: Vec<std::borrow::Cow<'a, str>>,
    #[serde(default)]
    options: Value,
}

/// Decodes files in the place where their text is, which can be more than 100 MB.
fn unpack(mut body: BytesMut) -> Result<(Vec<Bytes>, Value), Error> {
    enum Place {
        At(usize, usize),
        Apart(String),
    }
    let start = body.as_ptr() as usize;
    let Envelope { files, options } = serde_json::from_slice(&body).map_err(|error| {
        Error::bad(if error.is_syntax() || error.is_eof() {
            format!("Body must be valid JSON: {error}")
        } else {
            "Body must be a JSON object, and files an array of base64 strings.".to_owned()
        })
    })?;
    let places: Vec<Place> = files
        .into_iter()
        .map(|file| match file {
            std::borrow::Cow::Borrowed(text) => {
                Place::At(text.as_ptr() as usize - start, text.len())
            }
            std::borrow::Cow::Owned(text) => Place::Apart(text),
        })
        .collect();
    let mut decoded = Vec::with_capacity(places.len());
    for place in places {
        decoded.push(match place {
            Place::At(from, length) => {
                let text = &mut body[from..from + length];
                // In place it would spoil the text on an error, so it is checked first.
                if STANDARD.check(text).is_ok() {
                    let length = STANDARD.decode_inplace(text).map_or(0, |bytes| bytes.len());
                    Ok((from, length))
                } else {
                    Err(decode_loosely(&body[from..from + length]))
                }
            }
            Place::Apart(text) => Err(decode_loosely(text.as_bytes())),
        });
    }
    let body = body.freeze();
    let files = decoded
        .into_iter()
        .map(|file| match file {
            Ok((from, length)) => body.slice(from..from + length),
            Err(bytes) => bytes,
        })
        .collect();
    let options = match options {
        Value::Null => json!({}),
        options => options,
    };
    Ok((files, options))
}

/// Base64 as Node reads it: of either alphabet, without what does not belong to it.
fn decode_loosely(text: &[u8]) -> Bytes {
    let mut clean: Vec<u8> = text
        .iter()
        .take_while(|byte| **byte != b'=')
        .filter_map(|byte| match byte {
            b'-' => Some(b'+'),
            b'_' => Some(b'/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' => Some(*byte),
            _ => None,
        })
        .collect();
    if clean.len() % 4 == 1 {
        clean.pop();
    }
    base64_simd::forgiving_decode_to_vec(&clean)
        .unwrap_or_default()
        .into()
}

/// An answer whose files are encoded while they are sent.
struct Parts(VecDeque<Part>);

enum Part {
    Plain(Bytes),
    Encoded(Bytes),
}

impl Parts {
    fn plain(&mut self, text: impl Into<Bytes>) {
        self.0.push_back(Part::Plain(text.into()));
    }

    fn file(&mut self, file: Vec<u8>) {
        self.plain(&b"\""[..]);
        self.0.push_back(Part::Encoded(file.into()));
        self.plain(&b"\""[..]);
    }
}

impl http_body::Body for Parts {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let data = match self.0.pop_front() {
            None => return Poll::Ready(None),
            Some(Part::Plain(text)) => text,
            Some(Part::Encoded(mut file)) => {
                let part = file.split_to(file.len().min(PART));
                if !file.is_empty() {
                    self.0.push_front(Part::Encoded(file));
                }
                STANDARD.encode_type::<Vec<u8>>(&part).into()
            }
        };
        Poll::Ready(Some(Ok(Frame::data(data))))
    }

    fn size_hint(&self) -> SizeHint {
        let length = self.0.iter().map(|part| match part {
            Part::Plain(text) => text.len(),
            Part::Encoded(file) => STANDARD.encoded_length(file.len()),
        });
        SizeHint::with_exact(length.sum::<usize>() as u64)
    }
}

fn result(output: Output) -> Response {
    let mut parts = Parts(VecDeque::new());
    match output {
        Output::Pdf(pdf) => {
            parts.plain(&br#"{"kind":"pdf","data":"#[..]);
            parts.file(pdf);
            parts.plain(&b"}"[..]);
        }
        Output::Filled {
            pdf,
            filled,
            missing,
        } => {
            let meta = json!({ "filled": filled, "missing": missing });
            parts.plain(&br#"{"kind":"pdf","data":"#[..]);
            parts.file(pdf);
            parts.plain(format!(",\"meta\":{meta}}}"));
        }
        Output::Pdfs(pdfs) => {
            parts.plain(&br#"{"kind":"pdfs","data":["#[..]);
            for (index, pdf) in pdfs.into_iter().enumerate() {
                if index > 0 {
                    parts.plain(&b","[..]);
                }
                parts.file(pdf);
            }
            parts.plain(&b"]}"[..]);
        }
        Output::Text { text, pages } => parts.plain(
            json!({ "kind": "text", "text": text, "meta": { "pageCount": pages } }).to_string(),
        ),
        Output::Fields(fields) => {
            parts.plain(json!({ "kind": "json", "value": fields }).to_string());
        }
    }
    respond(StatusCode::OK, Body::new(parts))
}

impl App {
    pub fn new(config: Config) -> std::io::Result<Self> {
        let pool = Pool::new(
            std::env::current_exe()?,
            config.paths.clone(),
            config.limits,
        );
        Ok(Self {
            config,
            pool: Arc::new(pool),
            active: AtomicUsize::new(0),
        })
    }

    fn enter(self: &Arc<Self>) -> Option<Place> {
        self.active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < self.config.max_active_operations).then_some(active + 1)
            })
            .ok()
            .map(|_| Place(Arc::clone(self)))
    }

    async fn execute(&self, name: &str, body: Body) -> Response {
        let largest = self.config.max_request_bytes;
        let body = match tokio::time::timeout(UPLOAD_TIME, read(body, largest)).await {
            Ok(Ok(Some(body))) => body,
            Ok(Ok(None)) => {
                return refuse(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload_too_large",
                    &format!("Request body exceeds {largest} bytes."),
                );
            }
            Ok(Err(_)) => return failure(&Error::bad("The body did not arrive as a whole.")),
            Err(_) => {
                return refuse(
                    StatusCode::REQUEST_TIMEOUT,
                    "request_timeout",
                    "The request took too long to arrive.",
                );
            }
        };
        let (files, options) = match unpack(body) {
            Ok(request) => request,
            Err(error) => return failure(&error),
        };
        let operation = match Operation::parse(name, &options) {
            Some(Ok(operation)) => operation,
            Some(Err(error)) => return failure(&error),
            None => return unknown(name),
        };
        match self.pool.run(operation, files).await {
            Ok(output) => result(output),
            Err(error) => {
                if error.status() >= 500 {
                    eprintln!("pdf-tools: {name}: {error}");
                }
                failure(&error)
            }
        }
    }
}

fn unknown(name: &str) -> Response {
    refuse(
        StatusCode::NOT_FOUND,
        "unknown_operation",
        &format!("Unknown operation \"{name}\"."),
    )
}

async fn route(State(app): State<Arc<App>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path();
    if parts.method == Method::GET {
        match path {
            "/" | "/health" => {
                return answer(
                    StatusCode::OK,
                    &json!({ "status": "ok", "service": "pdf-core-worker", "operations": NAMES }),
                );
            }
            "/ready" => {
                return match app.pool.prepare(Kind::Edit).await {
                    Ok(()) => answer(StatusCode::OK, &json!({ "status": "ready" })),
                    Err(error) => answer(
                        StatusCode::SERVICE_UNAVAILABLE,
                        &json!({ "status": "not_ready", "message": error.to_string() }),
                    ),
                };
            }
            "/v1/operations" => {
                return answer(StatusCode::OK, &json!({ "operations": NAMES }));
            }
            _ => {}
        }
    }
    let largest = app.config.max_request_bytes;
    let name = path
        .strip_prefix("/v1/execute/")
        .filter(|name| parts.method == Method::POST && !name.is_empty() && !name.contains('/'));
    let Some(name) = name else {
        drain(body, largest);
        return answer(StatusCode::NOT_FOUND, &json!({ "error": "not_found" }));
    };
    if !authorized(&parts.headers, app.config.api_token.as_deref()) {
        drain(body, largest);
        return refuse(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Invalid worker bearer token.",
        );
    }
    if !NAMES.contains(&name) {
        drain(body, largest);
        return unknown(name);
    }
    let Some(place) = app.enter() else {
        drain(body, largest);
        let mut response = refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "worker_busy",
            &format!(
                "{} operations are already running; retry shortly.",
                app.config.max_active_operations
            ),
        );
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
        return response;
    };
    let response = app.execute(name, body).await;
    drop(place);
    response
}

pub fn router(app: Arc<App>) -> Router {
    Router::new().fallback(route).with_state(app)
}

/// Serves until the process is told to end; operations that run are finished first.
pub async fn serve(app: Arc<App>) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", app.config.port)).await?;
    let hint = if app.config.api_token.is_some() {
        "Bearer token required."
    } else {
        "No WORKER_API_TOKEN; use only on a private network."
    };
    println!(
        "pdf-tools listening on :{}. {hint}",
        listener.local_addr()?.port()
    );
    let pool = Arc::clone(&app.pool);
    tokio::spawn(async move {
        if let Err(error) = pool.prepare(Kind::Edit).await {
            eprintln!("pdf-tools: the first worker did not start: {error}");
        }
    });
    axum::serve(listener, router(app))
        .with_graceful_shutdown(async {
            #[cfg(unix)]
            {
                use tokio::signal::unix::{SignalKind, signal};
                if let Ok(mut end) = signal(SignalKind::terminate()) {
                    tokio::select! {
                        _ = end.recv() => {}
                        _ = tokio::signal::ctrl_c() => {}
                    }
                }
            }
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(body: &str) -> Result<Vec<Bytes>, Error> {
        unpack(BytesMut::from(body)).map(|(files, _)| files)
    }

    #[test]
    fn decodes_files_like_node() {
        let expected = [&b"abcd"[..], b"\xFB\xFF", b"ab"];
        assert_eq!(
            files(r#"{"files":["YWJjZA==","+/8=","YWI="]}"#).unwrap(),
            expected
        );
        assert_eq!(
            files(r#"{"files":["YWJj\nZA","-_8","YW I"]}"#).unwrap(),
            expected
        );
        assert_eq!(files(r#"{"files":["","!"]}"#).unwrap(), [&b""[..], b""]);
    }

    #[test]
    fn refuses_other_bodies() {
        for body in [
            "",
            "x",
            "[]",
            "{}",
            r#"{"files":"a"}"#,
            r#"{"files":[1]}"#,
            "null",
        ] {
            assert_eq!(files(body).unwrap_err().status(), 400, "{body}");
        }
        let (_, options) = unpack(BytesMut::from(r#"{"files":[],"options":null}"#)).unwrap();
        assert_eq!(options, json!({}));
    }

    #[tokio::test]
    async fn encodes_files_in_parts() {
        let file: Vec<u8> = (0..PART * 2 + 5).map(|byte| byte as u8).collect();
        let response = result(Output::Pdf(file.clone()));
        let length = http_body::Body::size_hint(response.body()).exact().unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(body.len() as u64, length);
        let body: Value = serde_json::from_slice(&body).unwrap();
        let data = STANDARD
            .decode_to_vec(body["data"].as_str().unwrap())
            .unwrap();
        assert_eq!(data, file);
    }

    #[test]
    fn compares_the_whole_token() {
        let headers = |value: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(header::AUTHORIZATION, value.parse().unwrap());
            headers
        };
        assert!(authorized(&HeaderMap::new(), None));
        assert!(authorized(&headers("Bearer secret"), Some("secret")));
        for wrong in ["Bearer secre", "Bearer secrets", "secret", ""] {
            assert!(!authorized(&headers(wrong), Some("secret")), "{wrong}");
        }
        assert!(!authorized(&HeaderMap::new(), Some("secret")));
    }
}
