//! The public API under `/api`: the routes, options, limits, headers and errors of the NestJS
//! gateway that it took the place of. `tests/contract` compares the two answer by answer.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header, request};
use axum::response::Response;
use serde_json::json;

use crate::app::{App, SANDBOX};
use crate::web::{self, Part};
use answer::Answer;
use files::Download;
use operations::OPERATIONS;
use problem::Problem;

pub mod answer;
pub mod docs;
mod files;
mod form;
pub mod operations;
mod problem;
mod schema;

/// `?output=ref`, once.
fn wants_reference(uri: &Uri) -> bool {
    let mut outputs = uri
        .query()
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.strip_prefix("output="));
    outputs.next() == Some("ref") && outputs.next().is_none()
}

/// Whom the answer may be shown to in a browser.
fn share(app: &App, asked: &HeaderMap, headers: &mut HeaderMap) {
    let origins = &app.config.api.origins;
    headers.append(header::VARY, HeaderValue::from_static("Origin"));
    let Some(origin) = asked.get(header::ORIGIN) else {
        return;
    };
    let named = origins
        .iter()
        .any(|allowed| allowed.as_bytes() == origin.as_bytes());
    if origins.is_empty() || named {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone());
    }
}

/// The answer to a browser that asks what it may send.
fn preflight(app: &App, asked: &HeaderMap) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    let headers = response.headers_mut();
    share(app, asked, headers);
    headers.insert(
        header::VARY,
        HeaderValue::from_static("Origin, Access-Control-Request-Headers"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET,HEAD,PUT,PATCH,POST,DELETE"),
    );
    if let Some(wanted) = asked.get(header::ACCESS_CONTROL_REQUEST_HEADERS) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, wanted.clone());
    }
    headers.insert(header::CONTENT_LENGTH, 0.into());
    response
}

/// `/api/V1/Files/ID/` as `/v1/files/ID`: names in either case, and with a slash at the end.
struct Route {
    /// In small letters; ids are only right in `parts`.
    path: String,
    parts: Vec<String>,
}

impl Route {
    fn of(path: &str) -> Option<Self> {
        let below = path
            .get(..4)
            .filter(|start| start.eq_ignore_ascii_case("/api"))
            .map(|_| &path[4..])
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))?;
        let short = below.strip_suffix('/').unwrap_or(below);
        Some(Self {
            path: short.to_ascii_lowercase(),
            parts: short.split('/').skip(1).map(str::to_owned).collect(),
        })
    }

    /// The id in `/v1/files/:id`, and whether its content is meant.
    fn file(&self) -> Option<(String, bool)> {
        let is = |at: usize, name: &str| {
            self.parts
                .get(at)
                .is_some_and(|part| part.eq_ignore_ascii_case(name))
        };
        let content = self.parts.len() == 4 && is(3, "content");
        let fits = is(0, "v1") && is(1, "files") && (self.parts.len() == 3 || content);
        let id = self.parts.get(2).filter(|id| fits && !id.is_empty())?;
        Some((decode(id), content))
    }
}

fn decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let code = bytes
            .get(at + 1..at + 3)
            .filter(|_| bytes[at] == b'%')
            .and_then(|code| std::str::from_utf8(code).ok())
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The page that Express sends where there is nothing at all.
fn nowhere(method: &Method, path: &str) -> Response {
    let path = path
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;");
    let page = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Error</title>\n</head>\n<body>\n<pre>Cannot {method} {path}</pre>\n</body>\n</html>\n"
    );
    let mut response = web::respond(
        StatusCode::NOT_FOUND,
        "text/html; charset=utf-8",
        vec![Part::Plain(page.into())],
    );
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

enum Reply {
    Answer(Answer),
    /// One that needs no tag.
    Ready(Response),
    /// There is no such route.
    Nowhere,
}

async fn reply(
    app: &App,
    parts: &request::Parts,
    route: &Route,
    body: Body,
) -> Result<Reply, Problem> {
    let (method, asked) = (&parts.method, &parts.headers);
    let reads = method == Method::GET || method == Method::HEAD;
    if method == Method::POST {
        if route.path == "/v1/files" {
            let input = form::read(app, asked, body, Some(files::FIELD)).await?;
            return files::upload(app, input).await.map(Reply::Answer);
        }
        let operation = OPERATIONS
            .iter()
            .find(|operation| operation.path == route.path);
        if let Some(operation) = operation {
            let input = form::read(app, asked, body, operation.files()).await?;
            return operation
                .run(app, input, wants_reference(&parts.uri))
                .await
                .map(Reply::Answer);
        }
        web::discard(body);
    } else {
        web::discard(body);
        if let Some((id, content)) = route.file() {
            if reads && content {
                return match files::download(app, &id, method, asked).await? {
                    Download::Content(response) => Ok(Reply::Ready(response)),
                    Download::OutsideOf(size) => {
                        let problem = Problem::http(
                            StatusCode::RANGE_NOT_SATISFIABLE,
                            "The requested range is outside the file",
                        );
                        let answer = Answer::problem(&problem, &parts.uri.to_string());
                        let range = HeaderValue::from_str(&format!("bytes */{size}"));
                        Ok(Reply::Answer(match range {
                            Ok(range) => answer.header(header::CONTENT_RANGE, range),
                            Err(_) => answer,
                        }))
                    }
                };
            }
            if reads {
                return files::describe(app, &id).await.map(Reply::Answer);
            }
            if method == Method::DELETE && !content {
                return files::remove(app, &id).await.map(Reply::Ready);
            }
        }
        if reads {
            if route.path == "/health" {
                let health = json!({ "status": "ok", "service": "pdf-everything-api" });
                let answer = Answer::json(StatusCode::OK, &health);
                let state = HeaderValue::from_static(app.state());
                return Ok(Reply::Answer(answer.header(SANDBOX, state)));
            }
            if route.path == "/ready" {
                return match app.ready().await {
                    Ok(()) => Ok(Reply::Answer(Answer::json(
                        StatusCode::OK,
                        &json!({ "status": "ready", "sandbox": app.sandbox() }),
                    ))),
                    Err(error) => Err(web::Refusal::new(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "not_ready",
                        error.to_string(),
                    )
                    .into()),
                };
            }
            // The page looks for its files beside itself, so its slash counts.
            let slash = route.path == "/docs" && parts.uri.path().ends_with('/');
            let page = if slash { "/docs/" } else { &route.path };
            if let Some((kind, data)) = app.docs.get(page) {
                let answer = Answer::new(kind, vec![Part::Plain(data)]);
                let cached = page.starts_with("/docs/swagger-ui.")
                    || page.starts_with("/docs/swagger-ui-bundle")
                    || page.starts_with("/docs/swagger-ui-standalone")
                    || page.starts_with("/docs/favicon");
                return Ok(Reply::Answer(if cached {
                    answer.header(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static("public, max-age=0"),
                    )
                } else {
                    answer
                }));
            }
        }
    }
    Ok(Reply::Nowhere)
}

async fn handle(State(app): State<Arc<App>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let whole = parts.uri.path_and_query().map_or("/", |path| path.as_str());
    let mut response = if parts.method == Method::OPTIONS {
        web::discard(body);
        preflight(&app, &parts.headers)
    } else if let Some(route) = Route::of(parts.uri.path()) {
        let reply = reply(&app, &parts, &route, body).await;
        let answer = match reply {
            Ok(Reply::Ready(response)) => Err(response),
            Ok(Reply::Answer(answer)) => Ok(answer),
            Ok(Reply::Nowhere) => {
                let problem = Problem::not_found(format!("Cannot {} {whole}", parts.method));
                // Here the path always came without its first part.
                let below = Some(&whole[4..]).filter(|below| !below.is_empty());
                Ok(Answer::problem(&problem, below.unwrap_or("/")))
            }
            Err(problem) => Ok(Answer::problem(&problem, whole)),
        };
        match answer {
            Ok(answer) => answer.finish(&parts.method, &parts.headers).await,
            Err(response) => response,
        }
    } else {
        web::discard(body);
        nowhere(&parts.method, parts.uri.path())
    };
    if parts.method == Method::HEAD {
        *response.body_mut() = Body::empty();
    }
    let credentials = !app.config.api.origins.is_empty();
    let headers = response.headers_mut();
    // Clients and monitors may know the service by it.
    headers.insert("x-powered-by", HeaderValue::from_static("Express"));
    if parts.method != Method::OPTIONS {
        share(&app, &parts.headers, headers);
    }
    if credentials {
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
            HeaderValue::from_static("true"),
        );
    }
    response
}

pub fn router(app: Arc<App>) -> Router {
    Router::new().fallback(handle).with_state(app)
}
