//! The HTTP API of pdf-worker, served alike by a listening socket and by AWS Lambda.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use bytes::Bytes;
use http_body_util::BodyExt;
use serde_json::{Map, Value, json};
use subtle::ConstantTimeEq;

use crate::browser;
use crate::config::Config;
use crate::markdown::Template;
use crate::operations::{self, OPERATIONS, Operation};
use crate::pool::{Pool, Start};
use crate::render::{Failure, Note, RenderLimits};
use crate::worker;

pub struct App {
    pub config: Config,
    pub pool: Pool,
    active: AtomicUsize,
    /// The largest PDF that fits into an answer, where the transport limits it.
    largest_answer: Option<usize>,
}

/// A place among the renders that may run at once, free again when it is dropped.
struct Place(Arc<App>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The log line of a render. One that is dropped unfinished was cancelled by its client.
struct Log {
    enabled: bool,
    route: &'static str,
    input_bytes: usize,
    began: Instant,
    /// When the worker was there.
    ready: Option<(Start, Duration)>,
    outcome: &'static str,
    fields: Map<String, Value>,
}

impl Drop for Log {
    fn drop(&mut self) {
        if !self.enabled {
            return;
        }
        let total = self.began.elapsed();
        let ms = |time: Duration| (time.as_secs_f64() * 1000.0).round();
        let mut times = json!({ "total": ms(total) });
        let start = self.ready.map(|(start, waited)| {
            times["worker"] = json!(ms(waited));
            times["render"] = json!(ms(total.saturating_sub(waited)));
            match start {
                Start::Warm => "warm",
                Start::Launch => "launch",
            }
        });
        let mut line = json!({
            "level": "info",
            "msg": "render",
            "route": self.route,
            "outcome": self.outcome,
            "worker": start,
            "ms": times,
        });
        if let Some(line) = line.as_object_mut() {
            line.append(&mut self.fields);
            line.insert("inputBytes".to_owned(), json!(self.input_bytes));
        }
        println!("{line}");
    }
}

fn respond(status: StatusCode, content_type: &'static str, body: impl Into<Body>) -> Response {
    let mut response = Response::new(body.into());
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response
}

fn answer(status: StatusCode, body: &Value) -> Response {
    respond(status, "application/json; charset=utf-8", body.to_string())
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    answer(status, &json!({ "error": code, "message": message }))
}

fn bad(message: &str) -> Response {
    error(StatusCode::BAD_REQUEST, "bad_request", message)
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
async fn read(mut body: Body, largest: usize) -> Result<Option<Bytes>, axum::Error> {
    let mut data = Vec::new();
    let mut size = 0;
    while let Some(frame) = body.frame().await {
        if let Ok(part) = frame?.into_data() {
            size += part.len();
            if size <= largest {
                data.extend_from_slice(&part);
            } else {
                data = Vec::new();
            }
        }
    }
    Ok((size <= largest).then(|| data.into()))
}

/// JSON as JavaScript reads it: half of a surrogate pair, which `JSON.stringify` writes for a
/// text cut in the middle of an emoji, is shown as the replacement character.
fn parse(text: &str) -> Option<Value> {
    if let Ok(value) = serde_json::from_str(text) {
        return Some(value);
    }
    let mut mended = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;
    let unit = |text: &str| {
        text.strip_prefix("\\u")
            .and_then(|digits| u16::from_str_radix(digits.get(..4)?, 16).ok())
    };
    while let Some(at) = rest.find('\\') {
        mended.push_str(&rest[..at]);
        rest = &rest[at..];
        let length = match unit(rest) {
            Some(0xD800..=0xDBFF)
                if unit(&rest[6..]).is_some_and(|low| (0xDC00..=0xDFFF).contains(&low)) =>
            {
                12
            }
            Some(0xD800..=0xDFFF) => {
                mended.push_str("\\uFFFD");
                changed = true;
                rest = &rest[6..];
                continue;
            }
            Some(_) => 6,
            None => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
        };
        mended.push_str(&rest[..length]);
        rest = &rest[length..];
    }
    mended.push_str(rest);
    changed
        .then(|| serde_json::from_str(&mended).ok())
        .flatten()
}

/// Notes as a header: `script_not_run=1, resource_not_loaded=2`.
fn listed(notes: &[Note]) -> String {
    notes
        .iter()
        .map(|note| format!("{}={}", note.code, note.detail))
        .collect::<Vec<_>>()
        .join(", ")
}

fn pdf(body: Bytes, pages: &str, renderer: &'static str, warnings: &[Note]) -> Response {
    let length = body.len();
    let mut response = respond(StatusCode::OK, "application/pdf", body);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_LENGTH, length.into());
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(pages) = HeaderValue::from_str(pages) {
        headers.insert("x-pdf-page-count", pages);
    }
    headers.insert("x-pdf-renderer", HeaderValue::from_static(renderer));
    if !warnings.is_empty()
        && let Ok(warnings) = HeaderValue::from_str(&listed(warnings))
    {
        headers.insert("x-pdf-warnings", warnings);
    }
    response
}

impl App {
    pub fn new(config: Config) -> Self {
        Self {
            pool: Pool::new(&config),
            config,
            active: AtomicUsize::new(0),
            largest_answer: None,
        }
    }

    /// For a transport whose answers are limited, as those of a buffered Lambda invocation.
    #[must_use]
    pub fn with_largest_answer(mut self, bytes: usize) -> Self {
        self.largest_answer = Some(bytes);
        self
    }

    fn enter(self: &Arc<Self>) -> Option<Place> {
        self.active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < self.config.max_active_renders).then_some(active + 1)
            })
            .ok()
            .map(|_| Place(Arc::clone(self)))
    }

    async fn ready(&self) -> Response {
        match self.pool.prepare().await {
            Ok(()) => answer(StatusCode::OK, &json!({ "status": "ready" })),
            Err(error) => answer(
                StatusCode::SERVICE_UNAVAILABLE,
                &json!({ "status": "not_ready", "message": error.to_string() }),
            ),
        }
    }

    async fn render(self: &Arc<Self>, operation: &'static Operation, body: Body) -> Response {
        let limits = self.config.limits;
        let largest = self.config.max_request_bytes;
        let raw = match read(body, largest).await {
            Ok(Some(raw)) => raw,
            Ok(None) => {
                return error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "payload_too_large",
                    &format!("Request body exceeds {largest} bytes."),
                );
            }
            Err(_) => return bad("Body must be valid JSON."),
        };
        let body = match parse(&String::from_utf8_lossy(&raw)) {
            Some(Value::Object(body)) => body,
            Some(_) => return bad("Body must be a JSON object."),
            None => return bad("Body must be valid JSON."),
        };
        let work = match (operation.read)(body) {
            Ok(work) => work,
            Err(message) => return bad(&message),
        };

        let began = Instant::now();
        let mut log = Log {
            enabled: self.config.log_renders,
            route: operation.route,
            input_bytes: raw.len(),
            began,
            ready: None,
            outcome: "cancelled",
            fields: Map::new(),
        };
        let request = worker::Request {
            job: work.job,
            limits: RenderLimits {
                max_pages: limits.max_pages,
                max_output_bytes: limits.max_output_bytes,
                time: limits.deadline,
                memory: limits.memory,
            },
        };
        let job = self.pool.run(&request, &work.source, |start| {
            log.ready = Some((start, began.elapsed()));
        });
        let result = tokio::time::timeout(limits.deadline, job)
            .await
            .unwrap_or(Err(Failure::OutOfTime));

        let failure = match result {
            Ok((done, data)) if self.largest_answer.is_some_and(|most| data.len() > most) => {
                log.fields.insert("pages".to_owned(), json!(done.pages));
                Failure::TooLarge { bytes: data.len() }
            }
            Ok((done, data)) => {
                log.outcome = "ok";
                log.fields.insert("pages".to_owned(), json!(done.pages));
                log.fields.insert("bytes".to_owned(), json!(data.len()));
                if !done.warnings.is_empty() {
                    log.fields
                        .insert("warnings".to_owned(), json!(listed(&done.warnings)));
                }
                return pdf(
                    data.into(),
                    &done.pages.to_string(),
                    "fagus",
                    &done.warnings,
                );
            }
            Err(failure) => failure,
        };
        self.refuse(failure, operation, raw, &mut log).await
    }

    async fn refuse(
        &self,
        failure: Failure,
        operation: &'static Operation,
        raw: Bytes,
        log: &mut Log,
    ) -> Response {
        let limits = self.config.limits;
        let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
        let (status, code, message) = match failure {
            Failure::TooManyPages => (
                unprocessable,
                "page_limit_exceeded",
                format!("The document has more than {} pages.", limits.max_pages),
            ),
            Failure::TooLarge { bytes } => {
                let limit = self.largest_answer.map_or(limits.max_output_bytes, |most| {
                    most.min(limits.max_output_bytes)
                });
                (
                    unprocessable,
                    "output_too_large",
                    format!("The PDF is {bytes} bytes; the limit is {limit}."),
                )
            }
            Failure::OutOfTime => (
                StatusCode::GATEWAY_TIMEOUT,
                "render_timeout",
                format!(
                    "The render did not finish within {} ms.",
                    limits.deadline.as_millis()
                ),
            ),
            Failure::OutOfMemory => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "render_failed",
                "The document needs more memory than one render may use.".to_owned(),
            ),
            Failure::NeedsBrowser(reasons) => {
                return self.use_browser(reasons, operation, raw, log).await;
            }
            Failure::Other(message) => {
                (StatusCode::INTERNAL_SERVER_ERROR, "render_failed", message)
            }
        };
        log.outcome = if code == "render_failed" {
            "failed"
        } else {
            code
        };
        error(status, code, &message)
    }

    /// Passes a document on that only a browser shows as it is, or says why it needs one.
    async fn use_browser(
        &self,
        reasons: Vec<Note>,
        operation: &'static Operation,
        raw: Bytes,
        log: &mut Log,
    ) -> Response {
        log.fields
            .insert("reasons".to_owned(), json!(listed(&reasons)));
        let mut message = "This document needs a browser to look as it should.".to_owned();
        if let Some(base) = &self.config.browser_url {
            let left = self
                .config
                .limits
                .deadline
                .saturating_sub(log.began.elapsed());
            let sent = browser::pass_on(
                base,
                self.config.browser_token.as_deref(),
                operation.path,
                raw,
                left,
                self.config.limits.max_output_bytes + (1 << 20),
            )
            .await;
            match sent {
                Ok(answered)
                    if answered.status == 200
                        && answered.content_type.starts_with("application/pdf") =>
                {
                    if self
                        .largest_answer
                        .is_some_and(|most| answered.body.len() > most)
                    {
                        log.outcome = "output_too_large";
                        return error(
                            StatusCode::UNPROCESSABLE_ENTITY,
                            "output_too_large",
                            "The PDF is too large for an answer.",
                        );
                    }
                    log.outcome = "passed_on";
                    log.fields
                        .insert("bytes".to_owned(), json!(answered.body.len()));
                    return pdf(
                        answered.body,
                        &answered.pages.unwrap_or_default(),
                        "chromium",
                        &[],
                    );
                }
                // Its refusals (too many pages, too large) are answers too.
                Ok(answered) if answered.status == 422 || answered.status == 504 => {
                    log.outcome = "passed_on";
                    let mut response = respond(
                        StatusCode::from_u16(answered.status).unwrap_or(StatusCode::BAD_GATEWAY),
                        "application/json; charset=utf-8",
                        answered.body,
                    );
                    response
                        .headers_mut()
                        .insert("x-pdf-renderer", HeaderValue::from_static("chromium"));
                    return response;
                }
                Ok(answered) => {
                    eprintln!("pdf-maker: the browser worker answered {}", answered.status);
                    message.push_str(" The browser worker could not render it.");
                }
                Err(error) => {
                    eprintln!("pdf-maker: the browser worker did not answer: {error}");
                    message.push_str(" The browser worker did not answer.");
                }
            }
            log.outcome = "failed";
            return answer(
                StatusCode::SERVICE_UNAVAILABLE,
                &json!({ "error": "browser_unavailable", "message": message, "reasons": reasons }),
            );
        }
        log.outcome = "needs_browser";
        answer(
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({ "error": "needs_browser", "message": message, "reasons": reasons }),
        )
    }
}

async fn route(State(app): State<Arc<App>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path();
    if parts.method == Method::GET {
        match path {
            "/" | "/health" => {
                let names: Vec<&str> = OPERATIONS.iter().map(|operation| operation.name).collect();
                return answer(
                    StatusCode::OK,
                    &json!({ "status": "ok", "service": "pdf-worker", "operations": names }),
                );
            }
            "/ready" => return app.ready().await,
            "/v1/templates" => {
                return answer(StatusCode::OK, &json!({ "templates": Template::NAMES }));
            }
            _ => {}
        }
    }
    let operation = operations::find(path).filter(|_| parts.method == Method::POST);
    let Some(operation) = operation else {
        return answer(StatusCode::NOT_FOUND, &json!({ "error": "not_found" }));
    };
    if !authorized(&parts.headers, app.config.api_token.as_deref()) {
        return error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Invalid or missing Authorization bearer token.",
        );
    }
    let Some(place) = app.enter() else {
        let mut response = error(
            StatusCode::SERVICE_UNAVAILABLE,
            "worker_busy",
            &format!(
                "{} renders are already running; retry shortly.",
                app.config.max_active_renders
            ),
        );
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
        return response;
    };
    let response = app.render(operation, body).await;
    drop(place);
    response
}

pub fn router(app: Arc<App>) -> Router {
    Router::new().fallback(route).with_state(app)
}

/// Serves until the process is told to end; renders that run are finished first.
pub async fn serve(app: Arc<App>) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", app.config.port)).await?;
    let hint = if app.config.api_token.is_some() {
        "Bearer token required on render routes."
    } else {
        "No API_TOKEN: open render endpoint (use only on private networks)."
    };
    println!(
        "pdf-maker listening on :{}. {hint}",
        listener.local_addr()?.port()
    );
    let warm = Arc::clone(&app);
    tokio::spawn(async move {
        if let Err(error) = warm.pool.prepare().await {
            eprintln!("pdf-maker: {error}");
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

    #[test]
    fn reads_json_as_javascript_does() {
        assert_eq!(
            parse(r#"{"html":"a\ud83d b\\ud83d \ud83d\ude00 \n"}"#).unwrap(),
            json!({ "html": "a\u{FFFD} b\\ud83d 😀 \n" })
        );
        assert_eq!(
            parse(r#"{"html":"\ude00"}"#).unwrap(),
            json!({ "html": "\u{FFFD}" })
        );
        for broken in ["not-json", "{\"html\":\"\\", "", "{\"a\":\"\\ud8"] {
            assert!(parse(broken).is_none(), "{broken}");
        }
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
