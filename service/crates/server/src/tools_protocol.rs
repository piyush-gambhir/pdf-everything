//! The internal protocol of pdf-core-worker: `POST /v1/execute/:operation` with JSON, in which
//! files are Base64. The worker process reads the body, the one that listens only passes it on.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode};
use axum::response::Response;
use isolation::data::Data;
use pdf_tools::operations::NAMES;
use pdf_tools::worker::{Done, Job};
use serde_json::json;

use crate::app::App;
use crate::web::{self, Part, Refusal, answer};

fn result(done: Done, files: Vec<Data>) -> Response {
    let mut parts: Vec<Part> = Vec::new();
    let plain = |parts: &mut Vec<Part>, text: String| parts.push(Part::Plain(text.into()));
    let mut files = files.into_iter();
    match done {
        Done::Pdf | Done::Filled { .. } => {
            plain(&mut parts, r#"{"kind":"pdf","data":""#.to_owned());
            parts.extend(files.next().map(Part::Base64));
            let end = match done {
                Done::Filled { filled, missing } => {
                    format!(
                        "\",\"meta\":{}}}",
                        json!({ "filled": filled, "missing": missing })
                    )
                }
                _ => "\"}".to_owned(),
            };
            plain(&mut parts, end);
        }
        Done::Pdfs => {
            plain(&mut parts, r#"{"kind":"pdfs","data":["#.to_owned());
            for (index, file) in files.enumerate() {
                plain(&mut parts, if index > 0 { ",\"" } else { "\"" }.to_owned());
                parts.push(Part::Base64(file));
                plain(&mut parts, "\"".to_owned());
            }
            plain(&mut parts, "]}".to_owned());
        }
        Done::Text { pages } => {
            plain(&mut parts, r#"{"kind":"text","text":""#.to_owned());
            parts.extend(files.next().map(Part::Escaped));
            plain(
                &mut parts,
                format!("\",\"meta\":{{\"pageCount\":{pages}}}}}"),
            );
        }
        Done::Fields => {
            plain(&mut parts, r#"{"kind":"json","value":"#.to_owned());
            parts.extend(files.next().map(Part::Plain));
            plain(&mut parts, "}".to_owned());
        }
    }
    web::respond(StatusCode::OK, "application/json; charset=utf-8", parts)
}

async fn execute(app: &App, name: &str, body: Body) -> Result<Response, Refusal> {
    let largest = app.tools.config.max_request_bytes;
    let body = web::read(body, largest, &app.spool)
        .await
        .map_err(|unread| unread.refusal(largest))?;
    // Taken only now, so that who sends slowly keeps nobody waiting.
    let place = app.tools.enter()?;
    let job = Job::Request(name.to_owned());
    let (done, files) = app.tools.run(place, name, &job, &[body]).await?;
    Ok(result(done, files))
}

fn unknown(name: &str) -> Response {
    Refusal::new(
        StatusCode::NOT_FOUND,
        "unknown_operation",
        format!("Unknown operation \"{name}\"."),
    )
    .answer()
}

async fn route(State(app): State<Arc<App>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path();
    if parts.method == Method::GET {
        match path {
            "/" | "/health" => {
                let health =
                    json!({ "status": "ok", "service": "pdf-core-worker", "operations": NAMES });
                return app.with_state(answer(StatusCode::OK, &health));
            }
            "/ready" => {
                return app.readiness(app.tools.ready().await);
            }
            "/v1/operations" => {
                return answer(StatusCode::OK, &json!({ "operations": NAMES }));
            }
            _ => {}
        }
    }
    let name = path
        .strip_prefix("/v1/execute/")
        .filter(|name| parts.method == Method::POST && !name.is_empty() && !name.contains('/'));
    let Some(name) = name else {
        web::discard(body);
        return web::not_found();
    };
    if !web::authorized(&parts.headers, app.tools.config.token.as_deref()) {
        web::discard(body);
        return Refusal::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Invalid worker bearer token.",
        )
        .answer();
    }
    if !NAMES.contains(&name) {
        web::discard(body);
        return unknown(name);
    }
    execute(&app, name, body)
        .await
        .unwrap_or_else(|refusal| refusal.answer())
}

pub fn router(app: Arc<App>) -> Router {
    Router::new().fallback(route).with_state(app)
}
