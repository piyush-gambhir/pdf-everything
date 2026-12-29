//! What the service can do: each operation has its route and turns a request into a job for a
//! worker process. Listing one here is all that the HTTP and Lambda sides need.

use serde_json::{Map, Value};

use crate::options;
use crate::worker::Job;

/// A job and the text it is about.
pub struct Work {
    pub job: Job,
    pub source: String,
}

pub struct Operation {
    /// The name in `/health`.
    pub name: &'static str,
    pub path: &'static str,
    /// The name in the log.
    pub route: &'static str,
    /// Reads the JSON body; an error is the message of a `bad_request`.
    pub read: fn(Map<String, Value>) -> Result<Work, String>,
}

pub const OPERATIONS: [Operation; 2] = [
    Operation {
        name: "html-to-pdf",
        path: "/v1/render/html",
        route: "html",
        read: html,
    },
    Operation {
        name: "markdown-to-pdf",
        path: "/v1/render/markdown",
        route: "markdown",
        read: markdown,
    },
];

pub fn find(path: &str) -> Option<&'static Operation> {
    OPERATIONS.iter().find(|operation| operation.path == path)
}

/// The text of the one input field that belongs to a route.
fn source(body: &mut Map<String, Value>, field: &str, other: &str) -> Result<String, String> {
    if body.contains_key(field) && body.contains_key(other) {
        return Err("Use exactly one input field: \"html\" or \"markdown\".".to_owned());
    }
    match body.remove(field) {
        Some(Value::String(text)) if !text.is_empty() => Ok(text),
        _ => Err(format!(
            "Field \"{field}\" is required and must be a non-empty string."
        )),
    }
}

fn html(mut body: Map<String, Value>) -> Result<Work, String> {
    let source = source(&mut body, "html", "markdown")?;
    let options = options::parse_html(body.get("options"))?;
    Ok(Work {
        job: Job::Html(options),
        source,
    })
}

fn markdown(mut body: Map<String, Value>) -> Result<Work, String> {
    let source = source(&mut body, "markdown", "html")?;
    let options = options::parse_markdown(body.get("options"))?;
    Ok(Work {
        job: Job::Markdown(options),
        source,
    })
}
