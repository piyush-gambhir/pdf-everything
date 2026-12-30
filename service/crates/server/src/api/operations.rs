//! The operations of the public API: where they are, what they take, and what they answer.

use std::time::Duration;

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use isolation::data::Data;
use pdf_tools::operations::Operation as Job;
use pdf_tools::worker::{Done, Job as Request};
use serde_json::{Map, Value, json};

use super::answer::Answer;
use super::form::{FileField, Input};
use super::problem::Problem;
use super::schema::{self, Kind};
use crate::app::App;
use crate::render_protocol::made_by;
use crate::renders::{Document, HTML, MARKDOWN};
use crate::web::{Part, Refusal};

pub enum What {
    /// One PDF becomes one PDF, whose name ends in this.
    Pdf(&'static str),
    Merge,
    Split,
    Images,
    Text,
    /// The name of the paper ends the name.
    PageSize,
    ReadForm,
    Html,
    Markdown,
}

pub struct Operation {
    pub path: &'static str,
    /// Its name in the internal protocol.
    name: &'static str,
    what: What,
    /// `None` when it has no options: whatever is given is ignored.
    options: Option<Kind>,
}

const fn operation(
    path: &'static str,
    name: &'static str,
    what: What,
    options: Option<Kind>,
) -> Operation {
    Operation {
        path,
        name,
        what,
        options,
    }
}

pub static OPERATIONS: [Operation; 19] = [
    operation(
        "/v1/organize/merge",
        "merge",
        What::Merge,
        Some(schema::MERGE),
    ),
    operation(
        "/v1/organize/split",
        "split",
        What::Split,
        Some(schema::SPLIT),
    ),
    operation(
        "/v1/organize/rotate",
        "rotate",
        What::Pdf("rotated"),
        Some(schema::ROTATE),
    ),
    operation(
        "/v1/organize/remove-pages",
        "remove-pages",
        What::Pdf("pages-removed"),
        Some(schema::PAGES),
    ),
    operation(
        "/v1/organize/extract-pages",
        "extract-pages",
        What::Pdf("extracted"),
        Some(schema::PAGES),
    ),
    operation(
        "/v1/organize/reorder",
        "reorder",
        What::Pdf("reordered"),
        Some(schema::REORDER),
    ),
    operation(
        "/v1/organize/crop",
        "crop",
        What::Pdf("cropped"),
        Some(schema::CROP),
    ),
    operation(
        "/v1/edit/watermark",
        "watermark",
        What::Pdf("watermarked"),
        Some(schema::WATERMARK),
    ),
    operation(
        "/v1/edit/page-numbers",
        "page-numbers",
        What::Pdf("numbered"),
        Some(schema::PAGE_NUMBERS),
    ),
    operation(
        "/v1/edit/metadata",
        "metadata",
        What::Pdf("metadata"),
        Some(schema::METADATA),
    ),
    operation(
        "/v1/convert-to/images-to-pdf",
        "images-to-pdf",
        What::Images,
        Some(schema::IMAGES),
    ),
    operation(
        "/v1/convert-from/extract-text",
        "extract-text",
        What::Text,
        Some(schema::EXTRACT_TEXT),
    ),
    operation(
        "/v1/misc/resize-pages",
        "resize-pages",
        What::Pdf("resized"),
        Some(schema::RESIZE),
    ),
    operation(
        "/v1/misc/page-size-convert",
        "page-size-convert",
        What::PageSize,
        Some(schema::CONVERT),
    ),
    operation(
        "/v1/forms/fill",
        "forms-fill",
        What::Pdf("filled"),
        Some(schema::FILL),
    ),
    operation(
        "/v1/forms/flatten",
        "forms-flatten",
        What::Pdf("flattened"),
        None,
    ),
    operation("/v1/forms/extract", "forms-extract", What::ReadForm, None),
    operation("/v1/render/html", "html", What::Html, Some(schema::HTML)),
    operation(
        "/v1/render/markdown",
        "markdown",
        What::Markdown,
        Some(schema::MARKDOWN),
    ),
];

/// `encodeURIComponent` of JavaScript.
pub fn encode(text: &str) -> String {
    crate::aws::encode(text, b"!*'()")
}

fn without_ending(name: &str) -> &str {
    let at = name.len().saturating_sub(4);
    match name.get(at..) {
        Some(ending) if ending.eq_ignore_ascii_case(".pdf") => &name[..at],
        _ => name,
    }
}

/// The options field, which is JSON or a text with JSON.
fn read_options(raw: Option<&Value>, kind: &Kind) -> Result<Value, Problem> {
    let parsed;
    let value = match raw {
        Some(Value::String(text)) if text.trim().is_empty() => &json!({}),
        Some(Value::String(text)) => {
            parsed = crate::json::parse(text)
                .map_err(|_| Problem::bad("options field must be valid JSON"))?;
            &parsed
        }
        None | Some(Value::Null) => &json!({}),
        Some(value) => value,
    };
    schema::check(kind, Some(value)).map_err(Problem::invalid)
}

/// The files of a request: those it brought, or those stored before that it names.
async fn load(app: &App, input: &Input, most: usize) -> Result<Vec<(Data, String)>, Problem> {
    if !input.files.is_empty() {
        return Ok(input
            .files
            .iter()
            .map(|file| (file.data.clone(), file.name.clone()))
            .collect());
    }
    let ids = input.body.as_ref().and_then(|body| body.get("fileIds"));
    let ids = match ids {
        Some(Value::Array(ids)) if !ids.is_empty() => ids,
        _ => {
            return Err(Problem::bad(
                "Provide files via multipart/form-data OR JSON body with { fileIds: [...] }",
            ));
        }
    };
    let texts: Option<Vec<&str>> = ids
        .iter()
        .map(|id| id.as_str().filter(|id| !id.trim().is_empty()))
        .collect();
    let Some(ids) = texts.filter(|ids| ids.len() <= most) else {
        return Err(Problem::bad(format!(
            "Expected at most {most} non-empty string file IDs"
        )));
    };
    let mut files = Vec::with_capacity(ids.len());
    for id in ids {
        let (meta, data) = super::files::content(app, id).await?;
        files.push((data, meta.original_name));
    }
    Ok(files)
}

/// The answer when the public API does not wait any longer. Its time was that of the call to a
/// worker, and still has its own setting and code.
fn worker_late(code: &'static str, what: &str, time: Duration) -> Refusal {
    eprintln!("pdf-everything: 504 {code}");
    Refusal::new(
        StatusCode::GATEWAY_TIMEOUT,
        code,
        format!(
            "The PDF {what} did not answer within {} ms.",
            time.as_millis()
        ),
    )
}

impl Operation {
    /// The field with the files, and how many there may be.
    pub fn files(&self) -> Option<FileField> {
        let field = |name, most| Some(FileField { name, most });
        match self.what {
            What::Html | What::Markdown => None,
            What::Merge => field("files", 50),
            What::Images => field("files", 100),
            _ => field("file", 1),
        }
    }

    /// Does the work. `stored` asks for a reference to a stored file instead of the file.
    pub async fn run(
        &'static self,
        app: &App,
        input: Input,
        stored: bool,
    ) -> Result<Answer, Problem> {
        match self.what {
            What::Html | What::Markdown => return self.render(app, input, stored).await,
            _ => {}
        }
        let most = self.files().map_or(0, |field| field.most);
        let files = load(app, &input, most).await?;
        let raw = match input.body {
            Some(Value::Object(mut body)) => body.remove("options"),
            _ => None,
        };
        let read = move || -> Result<(Value, Job), Problem> {
            let options = match &self.options {
                Some(kind) => read_options(raw.as_ref(), kind)?,
                None => json!({}),
            };
            let job = Job::parse(self.name, &options)
                .unwrap_or_else(|| Err(pdf_tools::error::Error::bad("There is no such operation.")))
                .map_err(|error| Refusal::bad(error.to_string()))?;
            Ok((options, job))
        };
        let (options, job) = app.think(move || Ok(read())).await??;
        let (files, names): (Vec<Data>, Vec<String>) = files.into_iter().unzip();

        let place = app.tools.enter()?;
        let time = app.tools.config.public_time;
        let job = Request::Operation(job);
        let work = app.tools.run(place, self.name, &job, &files);
        let (done, mut results) = tokio::time::timeout(time, work)
            .await
            .map_err(|_| worker_late("worker_timeout", "core worker", time))??;
        drop(files);

        let base = without_ending(names.first().map_or("document.pdf", String::as_str));
        let mut headers = HeaderMap::new();
        if let Done::Filled { filled, missing } = &done {
            for (name, fields) in [("x-filled-fields", filled), ("x-missing-fields", missing)] {
                let fields: Vec<String> = fields.iter().map(|field| encode(field)).collect();
                if let Ok(value) = HeaderValue::from_str(&fields.join(",")) {
                    headers.insert(name, value);
                }
            }
        }
        let name = match self.what {
            What::Split => {
                let mut stored = Vec::with_capacity(results.len());
                for (index, part) in results.into_iter().enumerate() {
                    let name = format!("{base}-part-{}.pdf", index + 1);
                    stored.push(super::files::keep(app, part, name).await?);
                }
                return Ok(Answer::json(StatusCode::OK, &json!({ "files": stored })));
            }
            What::Text => {
                let pages = match done {
                    Done::Text { pages } => pages,
                    _ => 0,
                };
                headers.insert("x-page-count", pages.into());
                let text = results.pop().map(Part::Plain).into_iter().collect();
                return Ok(Answer::new("text/plain; charset=utf-8", text)
                    .with(headers)
                    .named(&format!("{base}-extracted.txt")));
            }
            What::ReadForm => {
                let mut parts = vec![Part::Plain("{\"fields\":".into())];
                parts.extend(results.pop().map(Part::Plain));
                parts.push(Part::Plain("}".into()));
                return Ok(Answer::new("application/json; charset=utf-8", parts));
            }
            What::Merge => options["outputFilename"]
                .as_str()
                .unwrap_or("merged.pdf")
                .to_owned(),
            What::Images => "images.pdf".to_owned(),
            What::PageSize => {
                format!(
                    "{base}-{}.pdf",
                    options["targetSize"].as_str().unwrap_or_default()
                )
            }
            What::Pdf(ending) => format!("{base}-{ending}.pdf"),
            What::Html | What::Markdown => return Err(Refusal::bad("No files here.").into()),
        };
        let pdf = results.pop().unwrap_or_else(|| "".into());
        Ok(pdf_answer(app, pdf, name, stored).await?.with(headers))
    }

    async fn render(
        &'static self,
        app: &App,
        input: Input,
        stored: bool,
    ) -> Result<Answer, Problem> {
        let (kind, name) = match self.what {
            What::Markdown => (&MARKDOWN, "markdown.pdf"),
            _ => (&HTML, "html.pdf"),
        };
        let schema = self.options.as_ref().unwrap_or(&schema::HTML);
        let read = move || -> Result<Document, Problem> {
            let raw = match &input.body {
                Some(Value::Object(body)) => match body.get("options") {
                    None | Some(Value::Null) => input.body.as_ref(),
                    options => options,
                },
                body => body.as_ref(),
            };
            let Some(raw) = raw else {
                let issues = schema::check(schema, None).err().unwrap_or_default();
                return Err(Problem::invalid(issues));
            };
            let mut options = match read_options(Some(raw), schema)? {
                Value::Object(options) => options,
                _ => Map::new(),
            };
            let source = options.remove(kind.field).unwrap_or_default();
            let mut body = Map::from_iter([(kind.field.to_owned(), source)]);
            body.insert("options".to_owned(), options.into());
            Ok(Document::read(kind, body).map_err(Refusal::bad)?)
        };
        let document = app.think(move || Ok(read())).await??;
        let largest = app.renders.config.max_request_bytes;
        if document.size() > largest {
            return Err(crate::web::Unread::TooLarge.refusal(largest).into());
        }

        let place = app.renders.enter()?;
        let time = app.renders.config.public_time;
        let rendered = tokio::time::timeout(time, app.renders.render(place, document))
            .await
            .map_err(|_| worker_late("render_worker_timeout", "render worker", time))??;
        let mut headers = HeaderMap::new();
        made_by(&mut headers, &rendered);
        let answer = pdf_answer(app, rendered.pdf, name.to_owned(), stored).await?;
        Ok(answer.with(headers))
    }
}

async fn pdf_answer(app: &App, pdf: Data, name: String, stored: bool) -> Result<Answer, Problem> {
    if stored {
        let meta = super::files::keep(app, pdf, name).await?;
        return Ok(Answer::json(StatusCode::OK, &json!(meta)));
    }
    Ok(Answer::new("application/pdf", vec![Part::Plain(pdf)]).named(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_results_after_their_source() {
        assert_eq!(without_ending("a.b.PDF"), "a.b");
        assert_eq!(without_ending("ü"), "ü");
        assert_eq!(without_ending(""), "");
        assert_eq!(encode("a b/ü'(1)*!.pdf"), "a%20b%2F%C3%BC'(1)*!.pdf");
    }
}
