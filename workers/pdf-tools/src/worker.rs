//! The process that handles files: it reads one job from its standard input, writes the result to
//! its standard output, and ends. It has no network, no files and little memory (`sandbox`). The
//! pool ends it when a job takes too long.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::forms::FieldInfo;
use crate::operations::{Operation, Output, Paths, Tools, run};
use crate::sandbox;

/// The settings a worker starts with, in its environment.
pub const FONTS: &str = "FONTS_DIR";
pub const PDFIUM: &str = "PDFIUM_LIBRARY";
pub const MEMORY: &str = "PDF_WORKER_MEMORY";
/// Optional: the most bytes of a result, which the pool also checks when it reads one.
pub const OUTPUT: &str = "PDF_WORKER_OUTPUT";

/// Each kind of worker has only what its operations need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Edit,
    /// Has `PDFium`, which is C++.
    Text,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Edit => "worker-edit",
            Self::Text => "worker-text",
        }
    }
}

/// A job; a frame for each file follows.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Job {
    pub operation: Operation,
    pub files: usize,
}

/// A result; a frame for each file, or for the text, follows.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Reply {
    Pdf,
    Filled {
        filled: Vec<String>,
        missing: Vec<String>,
    },
    Pdfs(usize),
    Text {
        pages: usize,
    },
    Fields(Vec<FieldInfo>),
}

fn write_frame(to: &mut impl Write, data: &[u8]) -> io::Result<()> {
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

/// The life of a worker process.
pub fn serve(kind: Kind, paths: &Paths, memory: u64) -> io::Result<()> {
    sandbox::limit(memory);
    let mut tools = match kind {
        Kind::Edit => {
            let output = std::env::var(OUTPUT)
                .ok()
                .and_then(|bytes| bytes.parse().ok());
            Tools::for_editing(&paths.fonts, memory).with_largest_output(output.unwrap_or(u64::MAX))
        }
        Kind::Text => Tools::for_text(&paths.pdfium)?,
    };
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    sandbox::enter();
    // An empty frame says that the worker is ready.
    write_frame(&mut output, &[])?;
    output.flush()?;

    let job = match read_frame(&mut input) {
        // It was not needed.
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
        job => job?,
    };
    let job: Job = serde_json::from_slice(&job)?;
    let files = (0..job.files)
        .map(|_| read_frame(&mut input))
        .collect::<io::Result<Vec<_>>>()?;
    let (reply, frames) = split(run(job.operation, files, &mut tools));
    write_frame(&mut output, &serde_json::to_vec(&reply)?)?;
    for frame in frames {
        write_frame(&mut output, &frame)?;
    }
    output.flush()
}

fn split(result: Result<Output>) -> (Result<Reply>, Vec<Vec<u8>>) {
    match result {
        Ok(Output::Pdf(pdf)) => (Ok(Reply::Pdf), vec![pdf]),
        Ok(Output::Filled {
            pdf,
            filled,
            missing,
        }) => (Ok(Reply::Filled { filled, missing }), vec![pdf]),
        Ok(Output::Pdfs(pdfs)) => (Ok(Reply::Pdfs(pdfs.len())), pdfs),
        Ok(Output::Text { text, pages }) => (Ok(Reply::Text { pages }), vec![text.into_bytes()]),
        Ok(Output::Fields(fields)) => (Ok(Reply::Fields(fields)), Vec::new()),
        Err(error) => (Err(error), Vec::new()),
    }
}

impl Reply {
    /// How many frames follow.
    pub fn frames(&self) -> usize {
        match self {
            Self::Pdf | Self::Filled { .. } | Self::Text { .. } => 1,
            Self::Pdfs(count) => *count,
            Self::Fields(_) => 0,
        }
    }

    pub fn join(self, mut frames: Vec<Vec<u8>>) -> Result<Output> {
        Ok(match self {
            Self::Pdfs(_) => Output::Pdfs(frames),
            Self::Fields(fields) => Output::Fields(fields),
            Self::Pdf => Output::Pdf(frames.pop().unwrap_or_default()),
            Self::Filled { filled, missing } => Output::Filled {
                pdf: frames.pop().unwrap_or_default(),
                filled,
                missing,
            },
            Self::Text { pages } => Output::Text {
                text: String::from_utf8(frames.pop().unwrap_or_default())
                    .map_err(|error| Error::Failed(error.to_string()))?,
                pages,
            },
        })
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

    #[test]
    fn results_come_back() {
        for output in [
            Output::Pdf(vec![1]),
            Output::Pdfs(vec![vec![1], vec![2]]),
            Output::Text {
                text: "a".to_owned(),
                pages: 3,
            },
            Output::Fields(Vec::new()),
        ] {
            let (reply, frames) = split(Ok(output.clone()));
            let reply = reply.unwrap();
            assert_eq!(reply.frames(), frames.len());
            assert_eq!(reply.join(frames).unwrap(), output);
        }
    }
}
