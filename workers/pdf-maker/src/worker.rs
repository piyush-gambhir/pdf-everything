//! The process that handles documents: it reads jobs from its standard input and writes results to
//! its standard output. It has no network, no files and little memory (`sandbox`), and the pool
//! ends it when a job takes too long.

use std::io::{self, Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::options::{MarkdownOptions, PageOptions};
use crate::render::{Failure, Note, RenderLimits, Renderer};
use crate::sandbox;

/// What a worker can be asked to do. Another PDF operation gets a variant of its own.
#[derive(Debug, Serialize, Deserialize)]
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

#[derive(Debug, Serialize, Deserialize)]
pub struct Reply {
    pub result: Result<Done, Failure>,
    /// The memory the worker holds afterwards, in bytes, where the system says so.
    pub memory: u64,
}

/// The settings a worker starts with, in its environment.
pub const FONTS: &str = "FONTS_DIR";
pub const MEMORY: &str = "PDF_WORKER_MEMORY";
pub const DATE: &str = "SOURCE_DATE_EPOCH";
/// A folder of template files (`fidelity/prove.py`).
pub const TEMPLATES: &str = "TEMPLATES_DIR";
/// `true` draws documents whose features are accepted one by one, although no template file proves
/// them together. Some of these PDFs will differ from Chromium's.
pub const UNPROVEN: &str = "ACCEPT_UNPROVEN_TEMPLATES";

pub fn write_frame(to: &mut impl Write, data: &[u8]) -> io::Result<()> {
    let length = u32::try_from(data.len()).map_err(|_| io::Error::other("a frame is too long"))?;
    to.write_all(&length.to_be_bytes())?;
    to.write_all(data)
}

fn read_frame(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let mut data = vec![0; u32::from_be_bytes(length) as usize];
    from.read_exact(&mut data)?;
    Ok(data)
}

fn memory() -> u64 {
    // The second number is the resident size in pages. The file is open to a sandboxed worker
    // only where the system has no Landlock, so it is read when it can be.
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split(' ').nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4096)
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

/// The renderer that the environment asks for.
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

/// The loop of a worker process, until its input ends.
pub fn serve() -> io::Result<()> {
    let setting = |name: &str| std::env::var(name).ok();
    let fonts = setting(FONTS).unwrap_or_else(|| "/fonts".to_owned());
    let limit = setting(MEMORY).and_then(|value| value.parse().ok());
    sandbox::limit(limit);
    let mut renderer = renderer(Path::new(&fonts))?;
    sandbox::enter();

    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    // An empty frame says that the worker is ready.
    write_frame(&mut output, &[])?;
    output.flush()?;
    loop {
        let request = match read_frame(&mut input) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            request => request?,
        };
        let request: Request = serde_json::from_slice(&request)?;
        let source = String::from_utf8(read_frame(&mut input)?).map_err(io::Error::other)?;
        let (result, pdf) = match run(&mut renderer, &request, &source) {
            Ok((done, pdf)) => (Ok(done), pdf),
            Err(failure) => (Err(failure), Vec::new()),
        };
        drop(source);
        let reply = Reply {
            result,
            memory: memory(),
        };
        write_frame(&mut output, &serde_json::to_vec(&reply)?)?;
        write_frame(&mut output, &pdf)?;
        output.flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_back() {
        let mut data = Vec::new();
        write_frame(&mut data, b"abc").unwrap();
        write_frame(&mut data, b"").unwrap();
        let mut input = data.as_slice();
        assert_eq!(read_frame(&mut input).unwrap(), b"abc");
        assert_eq!(read_frame(&mut input).unwrap(), b"");
        assert!(read_frame(&mut input).is_err());
    }
}
