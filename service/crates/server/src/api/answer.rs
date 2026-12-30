//! Answers of the public API, with the headers that they always had.

use std::io;

use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use base64_simd::STANDARD_NO_PAD;
use serde_json::Value;
use sha1::{Digest, Sha1};

use super::operations::encode;
use super::problem::Problem;
use crate::web::{self, Part};

pub struct Answer {
    status: StatusCode,
    content_type: &'static str,
    headers: HeaderMap,
    parts: Vec<Part>,
}

/// The tag that Express gives an answer: its length and its SHA-1.
fn tag(parts: Vec<Part>) -> io::Result<(Vec<Part>, String)> {
    let mut hash = Sha1::new();
    let mut size = 0;
    for part in &parts {
        if let Part::Plain(data) = part {
            size += data.size();
            data.each(|part| {
                hash.update(part);
                Ok(())
            })?;
        }
    }
    let mut sum = STANDARD_NO_PAD.encode_to_string(hash.finalize());
    sum.truncate(27);
    Ok((parts, format!("W/\"{size:x}-{sum}\"")))
}

impl Answer {
    pub fn new(content_type: &'static str, parts: Vec<Part>) -> Self {
        Self {
            status: StatusCode::OK,
            content_type,
            headers: HeaderMap::new(),
            parts,
        }
    }

    pub fn json(status: StatusCode, body: &Value) -> Self {
        let body = Part::Plain(body.to_string().into());
        Self {
            status,
            ..Self::new("application/json; charset=utf-8", vec![body])
        }
    }

    pub fn problem(problem: &Problem, instance: &str) -> Self {
        let body = Part::Plain(problem.body(instance).to_string().into());
        Self {
            status: problem.status,
            ..Self::new("application/problem+json; charset=utf-8", vec![body])
        }
    }

    pub fn with(mut self, headers: HeaderMap) -> Self {
        self.headers.extend(headers);
        self
    }

    pub fn header(mut self, name: HeaderName, value: HeaderValue) -> Self {
        self.headers.insert(name, value);
        self
    }

    /// The name under which a client saves it.
    pub fn named(self, name: &str) -> Self {
        let value = format!("attachment; filename=\"{}\"", encode(name));
        match HeaderValue::from_str(&value) {
            Ok(value) => self.header(header::CONTENT_DISPOSITION, value),
            Err(_) => self,
        }
    }

    /// Adds the tag, and leaves the body out when the client has it already.
    pub async fn finish(self, method: &Method, asked: &HeaderMap) -> Response {
        let tagged = tokio::task::spawn_blocking(move || tag(self.parts)).await;
        let (parts, tag) = match tagged.map_err(io::Error::from).flatten() {
            Ok(tagged) => tagged,
            Err(error) => {
                eprintln!("pdf-everything: could not read a result: {error}");
                let empty = Vec::new();
                return web::respond(StatusCode::INTERNAL_SERVER_ERROR, self.content_type, empty);
            }
        };
        let reads = method == Method::GET || method == Method::HEAD;
        let known = reads && self.status.is_success() && is_fresh(asked, &tag);
        let mut response = if known {
            let mut response = Response::new(axum::body::Body::empty());
            *response.status_mut() = StatusCode::NOT_MODIFIED;
            response
        } else {
            web::respond(self.status, self.content_type, parts)
        };
        let headers = response.headers_mut();
        headers.extend(self.headers);
        if let Ok(tag) = HeaderValue::from_str(&tag) {
            headers.insert(header::ETAG, tag);
        }
        response
    }
}

/// Whether the client has the content with this tag, as it says in `If-None-Match`.
pub fn is_fresh(asked: &HeaderMap, tag: &str) -> bool {
    let text = |name| asked.get(name).and_then(|value| value.to_str().ok());
    let no_cache = text(header::CACHE_CONTROL)
        .is_some_and(|control| control.split(',').any(|part| part.trim() == "no-cache"));
    let plain = |tag: &str| tag.strip_prefix("W/").unwrap_or(tag).to_owned();
    !no_cache
        && text(header::IF_NONE_MATCH).is_some_and(|tags| {
            tags.trim() == "*"
                || tags
                    .split(',')
                    .any(|given| plain(given.trim()) == plain(tag))
        })
}
