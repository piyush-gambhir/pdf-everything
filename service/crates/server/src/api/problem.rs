//! Errors of the public API: problem documents, with the titles and texts they always had.

use std::io;

use axum::http::StatusCode;
use isolation::data::is_full;
use serde_json::{Value, json};

use crate::web::{Refusal, Unread};

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub status: StatusCode,
    pub title: String,
    pub detail: String,
    /// What is wrong with the options, or why a document needs a browser.
    pub errors: Vec<Value>,
}

impl Problem {
    fn new(status: StatusCode, title: &str, detail: impl Into<String>) -> Self {
        Self {
            status,
            title: title.to_owned(),
            detail: detail.into(),
            errors: Vec::new(),
        }
    }

    pub fn bad(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "BadRequestException", detail)
    }

    pub fn not_found(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "NotFoundException", detail)
    }

    pub fn too_large(detail: impl Into<String>) -> Self {
        let title = "PayloadTooLargeException";
        Self::new(StatusCode::PAYLOAD_TOO_LARGE, title, detail)
    }

    pub fn http(status: StatusCode, detail: impl Into<String>) -> Self {
        Self::new(status, "HttpException", detail)
    }

    /// Options that break the rules; `issues` say which.
    pub fn invalid(issues: Vec<Value>) -> Self {
        Self {
            errors: issues,
            ..Self::new(
                StatusCode::BAD_REQUEST,
                "Validation failed",
                "One or more fields failed validation",
            )
        }
    }

    pub fn body(&self, instance: &str) -> Value {
        let mut body = json!({
            "type": "about:blank",
            "title": self.title,
            "status": self.status.as_u16(),
            "detail": self.detail,
            "instance": instance,
        });
        if !self.errors.is_empty() {
            body["errors"] = json!(self.errors);
        }
        body
    }
}

impl From<Refusal> for Problem {
    fn from(refusal: Refusal) -> Self {
        Self {
            errors: refusal.reasons.iter().map(|note| json!(note)).collect(),
            ..Self::new(refusal.status, &refusal.code, refusal.message)
        }
    }
}

impl From<io::Error> for Problem {
    /// The error itself is only for the log: it can name files.
    fn from(error: io::Error) -> Self {
        eprintln!("pdf-everything: storage: {error}");
        if is_full(&error) {
            return Refusal::no_room().into();
        }
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Internal Server Error",
            "The file could not be stored or read.",
        )
    }
}

impl From<Unread> for Problem {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::TooLarge => {
                Self::http(StatusCode::PAYLOAD_TOO_LARGE, "request entity too large")
            }
            Unread::Broken => Self::bad("request aborted"),
            Unread::Late => Self::http(
                StatusCode::REQUEST_TIMEOUT,
                "The request took too long to arrive.",
            ),
            Unread::Storage(error) => error.into(),
        }
    }
}
