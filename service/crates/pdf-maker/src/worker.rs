//! The process that renders one document, without network and files and with little memory.

use std::io;
use std::path::Path;

use isolation::sandbox::Threads;
use isolation::worker::Message;
use serde::{Deserialize, Serialize};

use crate::options::{MarkdownOptions, PageOptions};
use crate::render::{Failure, Note, RenderLimits, Renderer};

/// What a worker can be asked to do. The document follows as a file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Job {
    Html(PageOptions),
    Markdown(MarkdownOptions),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Request {
    pub job: Job,
    pub limits: RenderLimits,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Done {
    pub pages: usize,
    pub warnings: Vec<Note>,
}

/// The head of a reply; the PDF follows when there is one.
pub type Reply = Result<Done, Failure>;

/// The settings a worker starts with, in its environment.
pub const FONTS: &str = "FONTS_DIR";
pub const DATE: &str = "SOURCE_DATE_EPOCH";
/// A folder of template files (`fidelity/prove.py`).
pub const TEMPLATES: &str = "TEMPLATES_DIR";
/// `true` draws documents whose features are accepted one by one, although no template file proves
/// them together. Some of these PDFs will differ from Chromium's.
pub const UNPROVEN: &str = "ACCEPT_UNPROVEN_TEMPLATES";

/// The engine uses as many threads as there are processors, up to this many.
pub const THREADS: u32 = 4;
/// Address space for the stacks of the threads, 64 MiB each, and what the allocator keeps.
const RESERVED: u64 = 512 << 20;

/// The renderer that the environment asks for. It reads the fonts and the templates here, before
/// the process is locked up.
pub fn renderer(fonts: &Path) -> io::Result<Renderer> {
    let setting = |name: &str| std::env::var(name).ok();
    let mut renderer = Renderer::new(fonts, setting(DATE).and_then(|date| date.parse().ok()))?;
    if let Some(folder) = setting(TEMPLATES).filter(|folder| !folder.is_empty()) {
        renderer = renderer.templates(Path::new(&folder))?;
    }
    if setting(UNPROVEN).is_some_and(|value| value == "true") {
        renderer = renderer.accepting_unproven_templates();
    }
    Ok(renderer)
}

pub fn run(
    renderer: &mut Renderer,
    request: &Request,
    source: &str,
) -> Result<(Done, Vec<u8>), Failure> {
    let rendered = match &request.job {
        Job::Html(options) => renderer.render(source, options, request.limits)?,
        Job::Markdown(options) => renderer.render_markdown(source, options, request.limits)?,
    };
    let done = Done {
        pages: rendered.pages,
        warnings: rendered.warnings,
    };
    Ok((done, rendered.pdf))
}

/// The life of the process.
pub fn serve() -> io::Result<()> {
    isolation::worker::serve(
        Threads::Several { reserved: RESERVED },
        |_| renderer(Path::new(&std::env::var_os(FONTS).unwrap_or_default())),
        |mut renderer, message| {
            let request: Request = serde_json::from_slice(&message.head)?;
            let source = message.files.first().map(Vec::as_slice).unwrap_or_default();
            let source = std::str::from_utf8(source).map_err(io::Error::other)?;
            let (reply, files): (Reply, _) = match run(&mut renderer, &request, source) {
                Ok((done, pdf)) => (Ok(done), vec![pdf]),
                Err(failure) => (Err(failure), Vec::new()),
            };
            Ok(Message {
                head: serde_json::to_vec(&reply)?,
                files,
            })
        },
    )
}
