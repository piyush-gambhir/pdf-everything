//! The internal protocol of pdf-worker: `POST /v1/render/html` and `/v1/render/markdown` with
//! JSON. A listening socket and AWS Lambda serve it alike.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use pdf_maker::markdown::Template;
use serde_json::{Value, json};

use crate::app::App;
use crate::json;
use crate::renders::{Document, KINDS, Kind, Rendered};
use crate::web::{self, Part, Refusal, answer, listed};

/// Says which engine made a PDF, and why it was not the one here.
pub fn made_by(headers: &mut HeaderMap, rendered: &Rendered) {
    headers.insert(
        "x-pdf-renderer",
        HeaderValue::from_static(rendered.renderer),
    );
    if let Some(reason) = &rendered.reason
        && let Ok(reason) = HeaderValue::from_str(reason)
    {
        headers.insert("x-pdf-renderer-reason", reason);
    }
}

fn pdf(rendered: Rendered) -> Response {
    let mut response = web::respond(
        StatusCode::OK,
        "application/pdf",
        vec![Part::Plain(rendered.pdf.clone())],
    );
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert("x-pdf-page-count", rendered.pages.into());
    made_by(headers, &rendered);
    if !rendered.warnings.is_empty()
        && let Ok(warnings) = HeaderValue::from_str(&listed(&rendered.warnings))
    {
        headers.insert("x-pdf-warnings", warnings);
    }
    response
}

async fn render(app: &App, kind: &'static Kind, body: Body) -> Result<Rendered, Refusal> {
    let largest = app.renders.config.max_request_bytes;
    let body = web::read(body, largest, &app.spool)
        .await
        .map_err(|unread| match unread {
            web::Unread::Broken => Refusal::bad("Body must be valid JSON."),
            unread => unread.refusal(largest),
        })?;
    let document = app
        .think(move || {
            let raw = body.read().map_err(|error| web::storage_failed(&error))?;
            match json::parse_request(
                &String::from_utf8_lossy(&raw),
                &["html", "markdown", "options"],
            ) {
                Ok(Value::Object(body)) => Document::read(kind, body).map_err(Refusal::bad),
                Ok(_) => Err(Refusal::bad("Body must be a JSON object.")),
                Err(_) => Err(Refusal::bad("Body must be valid JSON.")),
            }
        })
        .await?;
    // Taken only now, so that who sends slowly keeps nobody waiting.
    let place = app.renders.enter()?;
    app.renders.render(place, document).await
}

async fn route(State(app): State<Arc<App>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path();
    if parts.method == Method::GET {
        match path {
            "/" | "/health" => {
                let health = json!({ "status": "ok", "service": "pdf-worker", "operations": KINDS.map(|kind| kind.name) });
                return app.with_state(answer(StatusCode::OK, &health));
            }
            "/ready" => return app.readiness(app.renders.pool.ready().await),
            "/v1/templates" => {
                return answer(StatusCode::OK, &json!({ "templates": Template::NAMES }));
            }
            _ => {}
        }
    }
    let kind = KINDS
        .into_iter()
        .find(|kind| kind.path == path && parts.method == Method::POST);
    let Some(kind) = kind else {
        web::discard(body);
        return web::not_found();
    };
    if !web::authorized(&parts.headers, app.renders.config.token.as_deref()) {
        web::discard(body);
        return Refusal::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Invalid or missing Authorization bearer token.",
        )
        .answer();
    }
    match render(&app, kind, body).await {
        Ok(rendered) => pdf(rendered),
        Err(refusal) => refusal.answer(),
    }
}

pub fn router(app: Arc<App>) -> Router {
    Router::new().fallback(route).with_state(app)
}
