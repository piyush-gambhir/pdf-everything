//! What the public API and the internal protocols share: reading bodies, and answers.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use base64_simd::STANDARD;
use bytes::Bytes;
use http_body::{Frame, SizeHint};
use http_body_util::BodyExt;
use isolation::data::{Chunks, Data, Spool, is_full};
use isolation::pool::{Growth, Place};
use pdf_maker::render::Note;
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

/// How long a client may take to send a request.
pub const UPLOAD_TIME: Duration = Duration::from_secs(300);
/// How much of an answer is in memory at once, for each that is being sent. A multiple of three, for
/// Base64.
const ANSWER: usize = 48 * 1024;
/// What is read of a request that was refused, so that its client gets to the answer. Soon after
/// that the connection ends.
const MOST_DISCARDED: u64 = 32 << 20;
const DISCARD_TIME: Duration = Duration::from_secs(5);

/// Why there is no result, with the codes of the workers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub status: StatusCode,
    pub code: Cow<'static, str>,
    pub message: String,
    /// Why a document needs a browser.
    pub reasons: Vec<Note>,
}

impl Refusal {
    pub fn new(
        status: StatusCode,
        code: impl Into<Cow<'static, str>>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            reasons: Vec::new(),
        }
    }

    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", message)
    }

    pub fn busy(what: &str, places: usize) -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "worker_busy",
            format!("{places} {what} are already running; retry shortly."),
        )
    }

    /// A job needs more memory than it could have. `setting` limits it by hand.
    pub fn memory(growth: Growth, place: &Place, setting: &str) -> Self {
        if growth == Growth::Crowded {
            return Self::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "worker_busy",
                "This file needs more memory than is free while other work runs; retry shortly.",
            );
        }
        let most = place.most() >> 20;
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "needs_more_memory",
            format!(
                "This file needs more memory than the {most} MB that this server can give to one. \
                 Sending it again will not help. The limit follows the memory of the container, or \
                 {setting} where that is set."
            ),
        )
    }

    pub fn no_room() -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "storage_full",
            "The service has no room for this file now; retry shortly.",
        )
    }

    /// As the internal protocols say it.
    pub fn answer(&self) -> Response {
        let mut body = json!({ "error": self.code, "message": self.message });
        if !self.reasons.is_empty() {
            body["reasons"] = json!(self.reasons);
        }
        let mut response = answer(self.status, &body);
        if self.code == "worker_busy" || self.code == "storage_full" {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
        }
        response
    }
}

pub fn respond(status: StatusCode, content_type: &'static str, body: Vec<Part>) -> Response {
    let body = Parts::new(body);
    let length = body.length;
    let mut response = Response::new(Body::new(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    if let Some(length) = length {
        headers.insert(header::CONTENT_LENGTH, length.into());
    }
    response
}

pub fn answer(status: StatusCode, body: &Value) -> Response {
    let body = Part::Plain(body.to_string().into());
    respond(status, "application/json; charset=utf-8", vec![body])
}

pub fn not_found() -> Response {
    answer(StatusCode::NOT_FOUND, &json!({ "error": "not_found" }))
}

/// Notes in a header or a log line: `script_not_run=1, resource_not_loaded=2`.
pub fn listed(notes: &[Note]) -> String {
    notes
        .iter()
        .map(|note| format!("{}={}", note.code, note.detail))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn authorized(headers: &HeaderMap, token: Option<&str>) -> bool {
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

/// Why a body could not be read.
#[derive(Debug)]
pub enum Unread {
    TooLarge,
    /// It did not arrive as a whole.
    Broken,
    /// It took too long.
    Late,
    /// There is no room for it.
    Storage(io::Error),
}

impl Unread {
    pub fn refusal(self, largest: u64) -> Refusal {
        match self {
            Self::TooLarge => Refusal::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "payload_too_large",
                format!("Request body exceeds {largest} bytes."),
            ),
            Self::Broken => Refusal::bad("The body did not arrive as a whole."),
            Self::Late => Refusal::new(
                StatusCode::REQUEST_TIMEOUT,
                "request_timeout",
                "The request took too long to arrive.",
            ),
            Self::Storage(error) => storage_failed(&error),
        }
    }
}

pub fn storage_failed(error: &io::Error) -> Refusal {
    eprintln!("pdf-everything: could not keep data: {error}");
    if is_full(error) {
        Refusal::no_room()
    } else {
        Refusal::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "operation_failed",
            "The service could not keep the data.",
        )
    }
}

/// The size a request says it has.
pub fn declared(headers: &HeaderMap) -> Option<u64> {
    headers
        .get(header::CONTENT_LENGTH)?
        .to_str()
        .ok()?
        .parse()
        .ok()
}

/// Reads a body. One that is larger than allowed is read to its end and dropped part by part, so
/// that the client gets to read the answer.
pub async fn read(mut body: Body, largest: u64, spool: &Arc<Spool>) -> Result<Data, Unread> {
    let expected = http_body::Body::size_hint(&body).lower();
    if expected > largest {
        discard(body);
        return Err(Unread::TooLarge);
    }
    let whole = async {
        let mut writer = spool.writer();
        while let Some(frame) = body.frame().await {
            let Ok(part) = frame.map_err(|_| Unread::Broken)?.into_data() else {
                continue;
            };
            if writer.size() + part.len() as u64 > largest {
                return Err(Unread::TooLarge);
            }
            writer.push(&part).await.map_err(Unread::Storage)?;
        }
        writer.finish().await.map_err(Unread::Storage)
    };
    let read = tokio::time::timeout(UPLOAD_TIME, whole)
        .await
        .unwrap_or(Err(Unread::Late));
    if matches!(read, Err(Unread::TooLarge | Unread::Storage(_))) {
        discard(body);
    }
    read
}

/// Reads what a client still sends after it got its answer, which it would miss otherwise. Nothing
/// of it is kept.
pub fn discard(mut body: Body) {
    if http_body::Body::is_end_stream(&body) {
        return;
    }
    tokio::spawn(tokio::time::timeout(DISCARD_TIME, async move {
        let mut size = 0;
        while let Some(Ok(frame)) = body.frame().await {
            size += frame.data_ref().map_or(0, |part| part.len() as u64);
            if size > MOST_DISCARDED {
                break;
            }
        }
    }));
}

/// A part of an answer, made while it is sent.
pub enum Part {
    Plain(Data),
    /// Any bytes, as Base64.
    Base64(Data),
    /// A text, as it stands between the quotes of a JSON string.
    Escaped(Data),
}

enum As {
    Plain,
    Base64,
    Escaped,
}

/// The body of an answer: never more of it in memory than the part that is on its way.
struct Parts {
    waiting: VecDeque<(As, Chunks)>,
    /// Unknown when a text has to be escaped.
    length: Option<u64>,
}

impl Parts {
    fn new(parts: Vec<Part>) -> Self {
        let mut length = Some(0_u64);
        let waiting = parts
            .into_iter()
            .map(|part| {
                let (kind, data, size) = match part {
                    Part::Plain(data) => (As::Plain, data.clone(), Some(data.size())),
                    Part::Base64(data) => {
                        let size = data.size().div_ceil(3) * 4;
                        (As::Base64, data, Some(size))
                    }
                    Part::Escaped(data) => (As::Escaped, data, None),
                };
                length = length.zip(size).map(|(all, size)| all + size);
                (kind, data.chunks().in_parts_of(ANSWER))
            })
            .collect();
        Self { waiting, length }
    }
}

impl http_body::Body for Parts {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        while let Some((kind, chunks)) = self.waiting.front_mut() {
            let part = match ready!(chunks.poll_next(context)) {
                None => {
                    self.waiting.pop_front();
                    continue;
                }
                Some(Err(error)) => {
                    eprintln!("pdf-everything: an answer broke off: {error}");
                    return Poll::Ready(Some(Err(error)));
                }
                Some(Ok(part)) => part,
            };
            let part = match kind {
                As::Plain => part,
                As::Base64 => STANDARD.encode_type::<Vec<u8>>(&part).into(),
                As::Escaped => escape(&part).into(),
            };
            return Poll::Ready(Some(Ok(Frame::data(part))));
        }
        Poll::Ready(None)
    }

    fn is_end_stream(&self) -> bool {
        self.waiting.iter().all(|(_, chunks)| chunks.left() == 0)
    }

    fn size_hint(&self) -> SizeHint {
        match self.length {
            // Only asked before the first part.
            Some(length) => SizeHint::with_exact(length),
            None => SizeHint::default(),
        }
    }
}

/// A part of a data range as a body.
pub fn range(chunks: Chunks) -> Body {
    let length = Some(chunks.left());
    Body::new(Parts {
        waiting: [(As::Plain, chunks.in_parts_of(ANSWER))].into(),
        length,
    })
}

/// Any part of a UTF-8 text can be escaped on its own: only ASCII characters change.
fn escape(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + text.len() / 16);
    for byte in text {
        match byte {
            b'"' => out.extend_from_slice(b"\\\""),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'\n' => out.extend_from_slice(b"\\n"),
            b'\r' => out.extend_from_slice(b"\\r"),
            b'\t' => out.extend_from_slice(b"\\t"),
            0..0x20 => out.extend_from_slice(format!("\\u{byte:04x}").as_bytes()),
            _ => out.push(*byte),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use isolation::data::CHUNK;

    use super::*;

    async fn body(parts: Vec<Part>) -> Vec<u8> {
        let body = Body::new(Parts::new(parts));
        body.collect().await.unwrap().to_bytes().to_vec()
    }

    #[tokio::test]
    async fn makes_answers_from_parts() {
        let file: Vec<u8> = (0..CHUNK * 2 + 5).map(|byte| byte as u8).collect();
        let text = "a \"b\"\n\\ \u{1} ü 😀".repeat(50_000);
        let parts = || {
            vec![
                Part::Plain("{\"file\":\"".into()),
                Part::Base64(file.clone().into()),
                Part::Plain("\"".into()),
            ]
        };
        let length = Parts::new(parts()).length.unwrap();
        let mut all = body(parts()).await;
        assert_eq!(all.len() as u64, length);
        all.push(b'}');
        let value: Value = serde_json::from_slice(&all).unwrap();
        let sent = STANDARD
            .decode_to_vec(value["file"].as_str().unwrap())
            .unwrap();
        assert!(sent == file);

        let escaped = body(vec![
            Part::Plain("\"".into()),
            Part::Escaped(text.clone().into()),
            Part::Plain("\"".into()),
        ]);
        assert!(serde_json::from_slice::<String>(&escaped.await).unwrap() == text);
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
