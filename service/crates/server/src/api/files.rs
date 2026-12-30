//! Stored files: `/v1/files`.

use std::ops::Range;

use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use isolation::data::Data;
use serde_json::json;

use super::answer::{Answer, is_fresh};
use super::form::{FileField, Input};
use super::operations::encode;
use super::problem::Problem;
use crate::app::App;
use crate::storage::{Meta, Storage};
use crate::web;

pub const FIELD: FileField = FileField {
    name: "file",
    most: 1,
};

fn storage(app: &App) -> Result<&Storage, Problem> {
    app.storage
        .as_ref()
        .ok_or_else(|| Problem::not_found("This service stores no files"))
}

/// Stores a result.
pub async fn keep(app: &App, data: Data, name: String) -> Result<Meta, Problem> {
    let mime = "application/pdf".to_owned();
    Ok(storage(app)?.put(data, name, mime).await?)
}

/// A stored file that has not expired.
pub async fn content(app: &App, id: &str) -> Result<(Meta, Data), Problem> {
    storage(app)?
        .get(id.to_owned())
        .await?
        .ok_or_else(|| Problem::not_found(format!("File {id} not found or expired")))
}

pub async fn upload(app: &App, input: Input) -> Result<Answer, Problem> {
    let file = input
        .files
        .into_iter()
        .next()
        .ok_or_else(|| Problem::bad("file is required (multipart field \"file\")"))?;
    let meta = storage(app)?.put(file.data, file.name, file.mime).await?;
    Ok(Answer::json(StatusCode::CREATED, &json!(meta)))
}

pub async fn describe(app: &App, id: &str) -> Result<Answer, Problem> {
    let meta = storage(app)?.meta(id.to_owned()).await?;
    let meta = meta.ok_or_else(|| Problem::not_found(format!("File {id} not found")))?;
    Ok(Answer::json(StatusCode::OK, &json!(meta)))
}

pub async fn remove(app: &App, id: &str) -> Result<Response, Problem> {
    if !storage(app)?.delete(id.to_owned()).await? {
        return Err(Problem::not_found(format!("File {id} not found")));
    }
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}

/// What a download answers, or that the range is outside the file.
pub enum Download {
    Content(Response),
    OutsideOf(u64),
}

/// The one range to send, or `None` for the whole file. Several ranges, other units and malformed
/// headers are ignored, as RFC 9110 allows, and so is a range for an outdated copy.
fn requested(asked: &HeaderMap, size: u64, tag: &str) -> Option<Result<Range<u64>, ()>> {
    let text = |name| asked.get(name).and_then(|value| value.to_str().ok());
    let (first, last) = text(header::RANGE)?
        .strip_prefix("bytes=")?
        .split_once('-')?;
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(first) || !digits(last) || (first.is_empty() && last.is_empty()) {
        return None;
    }
    if text(header::IF_RANGE).is_some_and(|known| known != tag) {
        return None;
    }
    let number = |text: &str| text.parse::<u64>().unwrap_or(u64::MAX);
    if !first.is_empty() && !last.is_empty() && number(first) > number(last) {
        return None;
    }
    let start = if first.is_empty() {
        size.saturating_sub(number(last))
    } else {
        number(first)
    };
    let end = if first.is_empty() || last.is_empty() {
        size
    } else {
        number(last).saturating_add(1).min(size)
    };
    Some(if start < end { Ok(start..end) } else { Err(()) })
}

pub async fn download(
    app: &App,
    id: &str,
    method: &Method,
    asked: &HeaderMap,
) -> Result<Download, Problem> {
    let (meta, data) = content(app, id).await?;
    let tag = format!("\"{}\"", meta.sha256);
    let value = |text: &str| HeaderValue::from_str(text).ok();
    let disposition = format!("attachment; filename=\"{}\"", encode(&meta.original_name));
    let mut headers = HeaderMap::new();
    headers.extend(value(&tag).map(|tag| (header::ETAG, tag)));
    headers.extend(value(&disposition).map(|name| (header::CONTENT_DISPOSITION, name)));

    // It is what somebody sent: no page to show, and nothing for a cache on the way.
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "private, no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }

    let mut response = Response::new(axum::body::Body::empty());
    if is_fresh(asked, &tag) {
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        response.headers_mut().extend(headers);
        return Ok(Download::Content(response));
    }
    let range = if method == Method::GET {
        requested(asked, meta.size, &tag)
    } else {
        None
    };
    let (status, range) = match range {
        None => (StatusCode::OK, 0..meta.size),
        Some(Ok(range)) => (StatusCode::PARTIAL_CONTENT, range),
        Some(Err(())) => return Ok(Download::OutsideOf(meta.size)),
    };
    *response.status_mut() = status;
    let mime =
        value(&meta.mime).unwrap_or_else(|| HeaderValue::from_static("application/octet-stream"));
    headers.insert(header::CONTENT_TYPE, mime);
    headers.insert(header::CONTENT_LENGTH, (range.end - range.start).into());
    headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if status == StatusCode::PARTIAL_CONTENT {
        let text = format!("bytes {}-{}/{}", range.start, range.end - 1, meta.size);
        headers.extend(value(&text).map(|range| (header::CONTENT_RANGE, range)));
    }
    response.headers_mut().extend(headers);
    *response.body_mut() = web::range(data.range(range));
    Ok(Download::Content(response))
}
