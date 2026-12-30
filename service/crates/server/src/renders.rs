//! HTML and Markdown to PDF, for the public API, the internal protocol and AWS Lambda alike.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use bytes::Bytes;
use isolation::data::{Data, Spool};
use isolation::pool::{Budget, Fault, Growth, Place, Places, Pool, Program, Reply, Start};
use isolation::sandbox::Policy;
use pdf_maker::options;
use pdf_maker::render::{Failure, Note, RenderLimits, template};
use pdf_maker::worker::{self, Job, Request};
use serde_json::{Map, Value, json};

use crate::browser::{self, Way};
use crate::config::Render;
use crate::web::Refusal;

/// The argument that makes this program a worker that renders.
pub const WORKER: &str = "worker-render";

/// One kind of document, and its route in the internal protocol.
pub struct Kind {
    /// The name in `/health`.
    pub name: &'static str,
    pub path: &'static str,
    /// The field of a request that holds the document, and its name in the log.
    pub field: &'static str,
    read: fn(Option<&Value>) -> Result<Job, String>,
}

pub static HTML: Kind = Kind {
    name: "html-to-pdf",
    path: "/v1/render/html",
    field: "html",
    read: |options| options::parse_html(options).map(Job::Html),
};
pub static MARKDOWN: Kind = Kind {
    name: "markdown-to-pdf",
    path: "/v1/render/markdown",
    field: "markdown",
    read: |options| options::parse_markdown(options).map(Job::Markdown),
};
pub static KINDS: [&Kind; 2] = [&HTML, &MARKDOWN];

/// A document and how it is to look.
pub struct Document {
    kind: &'static Kind,
    job: Job,
    source: Bytes,
    options: Option<Value>,
}

impl Document {
    /// Reads a request of the internal protocol; an error is the message of a `bad_request`.
    pub fn read(kind: &'static Kind, mut body: Map<String, Value>) -> Result<Self, String> {
        if KINDS.iter().all(|kind| body.contains_key(kind.field)) {
            return Err("Use exactly one input field: \"html\" or \"markdown\".".to_owned());
        }
        let source = match body.remove(kind.field) {
            Some(Value::String(text)) if !text.is_empty() => text.into(),
            _ => {
                return Err(format!(
                    "Field \"{}\" is required and must be a non-empty string.",
                    kind.field
                ));
            }
        };
        let options = body.remove("options");
        Ok(Self {
            kind,
            job: (kind.read)(options.as_ref())?,
            source,
            options,
        })
    }

    pub fn size(&self) -> u64 {
        self.source.len() as u64
    }

    /// The request again, for another worker.
    fn body(&self) -> Bytes {
        let source = String::from_utf8_lossy(&self.source);
        let mut body = json!({ self.kind.field: source });
        if let Some(options) = &self.options {
            body["options"] = options.clone();
        }
        body.to_string().into()
    }
}

pub struct Rendered {
    pub pdf: Data,
    pub pages: usize,
    /// `fagus`, or `chromium` for a document that was passed on.
    pub renderer: &'static str,
    /// The codes of the reasons why it was.
    pub reason: Option<String>,
    /// What is missing in the PDF.
    pub warnings: Vec<Note>,
}

pub struct Renders {
    pub config: Render,
    pub pool: Arc<Pool>,
    places: Places,
    /// The documents that a browser has at once.
    browser: Places,
    spool: Arc<Spool>,
}

/// Notes for the log, not too many. They hold names of HTML and CSS, never words of the document
/// (`pdf_maker::render::names`).
fn logged(notes: &[Note]) -> String {
    const MOST: usize = 20;
    let mut parts: Vec<String> = notes
        .iter()
        .take(MOST)
        .map(|note| match note.detail.as_str() {
            "" => note.code.to_string(),
            detail => format!("{}={detail}", note.code),
        })
        .collect();
    parts.dedup();
    if notes.len() > MOST {
        parts.push(format!("and {} more", notes.len() - MOST));
    }
    parts.join(", ")
}

/// The codes of notes, each once.
fn codes(notes: &[Note]) -> String {
    let codes: BTreeSet<&str> = notes.iter().map(|note| &*note.code).collect();
    codes.into_iter().collect::<Vec<_>>().join(", ")
}

/// The log line of a render. One that is dropped unfinished was cancelled by its client.
struct Log {
    enabled: bool,
    route: &'static str,
    input_bytes: u64,
    began: Instant,
    /// When the worker was there.
    ready: Option<(Start, Duration)>,
    outcome: String,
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

impl Renders {
    pub fn new(
        config: Render,
        policy: Policy,
        budget: &Arc<Budget>,
        spool: &Arc<Spool>,
    ) -> std::io::Result<Self> {
        let mut environment = vec![(worker::FONTS, config.fonts.clone().into())];
        if let Some(date) = std::env::var_os(worker::DATE) {
            environment.push((worker::DATE, date));
        }
        if let Some(templates) = &config.templates {
            environment.push((worker::TEMPLATES, templates.clone().into()));
        }
        if config.unproven {
            environment.push((worker::UNPROVEN, "true".into()));
        }
        let program = Program {
            path: std::env::current_exe()?,
            argument: WORKER,
            environment,
            policy,
            time: config.time,
            threads: worker::THREADS,
            // The worker keeps to the limit itself and then says how large the PDF would be.
            output: config.max_output_bytes + (1 << 20),
        };
        let places = Places::new(config.max_active, config.memory, budget);
        Ok(Self {
            pool: Pool::new(program, places.clone(), Arc::clone(spool)),
            places,
            spool: Arc::clone(spool),
            // Places of their own: the documents that are drawn here never wait for a browser.
            browser: Places::light(config.max_browser),
            config,
        })
    }

    /// How many template files there are, and which of them count for nothing, since they were made
    /// for another engine, other fonts or another version of the checks.
    pub fn templates(&self) -> (usize, Vec<String>) {
        let Some(folder) = &self.config.templates else {
            return (0, Vec::new());
        };
        let files = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path());
        let (mut count, mut old) = (0, Vec::new());
        for file in files.filter(|file| file.extension().is_some_and(|end| end == "json")) {
            count += 1;
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let made: Value = serde_json::from_str(&text).unwrap_or_default();
            if made["engine"] != template::engine() {
                old.push(file.display().to_string());
            }
        }
        (count, old)
    }

    /// A place for one render, or the answer that all are taken.
    pub fn enter(&self) -> Result<Place, Refusal> {
        self.places
            .enter()
            .ok_or_else(|| Refusal::busy("renders", self.places.total()))
    }

    pub fn late(time: Duration) -> Refusal {
        Refusal::new(
            StatusCode::GATEWAY_TIMEOUT,
            "render_timeout",
            format!("The render did not finish within {} ms.", time.as_millis()),
        )
    }

    fn too_many_pages(&self) -> Refusal {
        Refusal::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "page_limit_exceeded",
            format!(
                "The document has more than {} pages.",
                self.config.max_pages
            ),
        )
    }

    /// Renders a document. Dropping the future ends the work.
    pub async fn render(&self, place: Place, document: Document) -> Result<Rendered, Refusal> {
        let config = &self.config;
        let began = Instant::now();
        let mut log = Log {
            enabled: config.log,
            route: document.kind.field,
            input_bytes: document.size(),
            began,
            ready: None,
            outcome: "cancelled".to_owned(),
            fields: Map::new(),
        };
        let result = self.attempt(place, &document, &mut log).await;
        match &result {
            Ok(rendered) => {
                log.outcome = if rendered.renderer == "fagus" {
                    "ok"
                } else {
                    "passed_on"
                }
                .to_owned();
                log.fields
                    .insert("renderer".to_owned(), json!(rendered.renderer));
                log.fields.insert("pages".to_owned(), json!(rendered.pages));
                log.fields
                    .insert("bytes".to_owned(), json!(rendered.pdf.size()));
                if !rendered.warnings.is_empty() {
                    log.fields
                        .insert("warnings".to_owned(), json!(logged(&rendered.warnings)));
                }
            }
            Err(refusal) => {
                log.outcome = match &*refusal.code {
                    "render_failed" | "browser_unavailable" => "failed".to_owned(),
                    code => code.to_owned(),
                };
                if refusal.status.is_server_error() {
                    // Its message can hold text of the document.
                    let status = refusal.status.as_u16();
                    eprintln!(
                        "pdf-everything: {}: {status} {}",
                        document.kind.name, refusal.code
                    );
                }
            }
        }
        result
    }

    async fn attempt(
        &self,
        place: Place,
        document: &Document,
        log: &mut Log,
    ) -> Result<Rendered, Refusal> {
        let config = &self.config;
        let failed = |message: &str| {
            Refusal::new(StatusCode::INTERNAL_SERVER_ERROR, "render_failed", message)
        };
        let unprocessable =
            |code, message| Refusal::new(StatusCode::UNPROCESSABLE_ENTITY, code, message);
        let largest = config
            .largest_answer
            .map_or(config.max_output_bytes, |most| {
                most.min(config.max_output_bytes)
            });
        let too_large = |bytes: u64| {
            unprocessable(
                "output_too_large",
                format!("The PDF is {bytes} bytes; the limit is {largest}."),
            )
        };

        let source = [document.source.clone().into()];
        let began = log.began;
        // Again with more memory when there is some, in what is left of the time.
        let (reply, mut files) = loop {
            let left = config.time.saturating_sub(began.elapsed());
            let request = Request {
                job: document.job.clone(),
                limits: RenderLimits {
                    max_pages: config.max_pages,
                    max_output_bytes: config.max_output_bytes as usize,
                    time: left,
                    memory: place.memory(),
                },
            };
            let head = serde_json::to_vec(&request).map_err(|error| failed(&error.to_string()))?;
            let started = |start| log.ready = Some((start, began.elapsed()));
            let answer = self
                .pool
                .run(place.clone(), &head, &source, left, started)
                .await;
            let reply = match answer {
                Ok(Reply { head, files }) => {
                    let reply: worker::Reply = serde_json::from_slice(&head)
                        .map_err(|error| failed(&error.to_string()))?;
                    (reply, files)
                }
                Err(Fault::OutOfMemory) => (Err(Failure::OutOfMemory), Vec::new()),
                Err(Fault::Start(message)) => {
                    eprintln!("pdf-everything: {WORKER} did not start: {message}");
                    if config.end_without_workers {
                        std::process::exit(1);
                    }
                    return Err(failed("The rendering process did not start."));
                }
                Err(Fault::TimedOut) => return Err(Self::late(config.time)),
                Err(Fault::TooLarge) => return Err(too_large(largest + 1)),
                Err(Fault::NoRoom) => return Err(Refusal::no_room()),
                Err(Fault::Ended) => {
                    return Err(failed(
                        "The rendering process ended while it worked on this document.",
                    ));
                }
            };
            if !matches!(reply.0, Err(Failure::OutOfMemory)) {
                break reply;
            }
            match place.grow() {
                Growth::More => {}
                growth => {
                    return Err(Refusal::memory(growth, &place, "MAX_RENDER_MEMORY_BYTES"));
                }
            }
        };
        drop(place);
        match reply {
            Ok(done) => {
                let pdf = files.pop().unwrap_or_else(|| Bytes::new().into());
                if pdf.size() > largest {
                    return Err(too_large(pdf.size()));
                }
                Ok(Rendered {
                    pdf,
                    pages: done.pages,
                    renderer: "fagus",
                    reason: None,
                    warnings: done.warnings,
                })
            }
            Err(Failure::TooManyPages) => Err(self.too_many_pages()),
            Err(Failure::TooLarge { bytes }) => Err(too_large(bytes as u64)),
            Err(Failure::OutOfTime) => Err(Self::late(config.time)),
            Err(Failure::NeedsBrowser(reasons)) => {
                self.use_browser(reasons, document, largest, log).await
            }
            Err(Failure::OutOfMemory) => Err(failed("The document needs more memory.")),
            Err(Failure::Other(message)) => Err(failed(&message)),
        }
    }

    /// Passes a document on that only a browser shows as it is, or says why it needs one.
    async fn use_browser(
        &self,
        reasons: Vec<Note>,
        document: &Document,
        largest: u64,
        log: &mut Log,
    ) -> Result<Rendered, Refusal> {
        let config = &self.config;
        log.fields
            .insert("reasons".to_owned(), json!(logged(&reasons)));
        let Some(browser) = &config.browser else {
            return Err(Refusal {
                reasons,
                ..Refusal::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "needs_browser",
                    "This document uses something that only a browser shows as it should, and this \
                     service has none. Sending it again will not help; change what the reasons name.",
                )
            });
        };
        let place = self
            .browser
            .enter()
            .ok_or_else(|| Refusal::busy("documents that need a browser", self.browser.total()))?;
        let answer = browser::pass_on(
            browser,
            config.browser_token.as_deref(),
            document.kind.path,
            document.body(),
            Way {
                place,
                spool: Arc::clone(&self.spool),
                time: config.browser_time.saturating_sub(log.began.elapsed()),
                largest,
            },
            Self::late(config.browser_time),
        )
        .await
        .map_err(|refusal| Refusal {
            reasons: reasons.clone(),
            ..refusal
        })?;
        if answer.pages > config.max_pages {
            return Err(self.too_many_pages());
        }
        Ok(Rendered {
            pdf: answer.pdf,
            pages: answer.pages,
            renderer: "chromium",
            reason: Some(codes(&reasons)),
            warnings: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_cannot_fill_the_log() {
        let notes = [Note::new("needs", "a"), Note::new("needs", "")];
        assert_eq!(logged(&notes), "needs=a, needs");
        let many = vec![Note::new("script_not_run", "1"); 25];
        assert_eq!(logged(&many), "script_not_run=1, and 5 more");
    }
}
