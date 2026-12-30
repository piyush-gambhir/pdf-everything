//! The process that runs one operation, without network and files and with little memory.

use std::io;
use std::path::PathBuf;

use isolation::sandbox::Threads;
use isolation::worker::Message;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::operations::{Operation, Output, Tools, run};
use crate::request;

/// The settings a worker starts with, in its environment.
pub const FONTS: &str = "FONTS_DIR";
pub const PDFIUM: &str = "PDFIUM_LIBRARY";
/// Optional: the most bytes of a result, which the pool also checks when it reads one.
pub const OUTPUT: &str = "PDF_WORKER_OUTPUT";

/// What to do with the files that follow.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Job {
    Operation(Operation),
    /// The operation of this name. The one file is a body of the internal protocol, which holds
    /// the options and the files.
    Request(String),
}

/// What the files are that follow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Done {
    Pdf,
    Filled {
        filled: Vec<String>,
        missing: Vec<String>,
    },
    Pdfs,
    /// A text in UTF-8.
    Text {
        pages: usize,
    },
    /// The fields of a form as JSON.
    Fields,
}

/// The head of a reply.
pub type Reply = Result<Done>;

fn setting(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap_or_default().into()
}

/// The life of a process for everything but text extraction.
pub fn serve() -> io::Result<()> {
    isolation::worker::serve(
        Threads::One,
        // What is refused before it is tried must not fit into the most there is.
        |settings| {
            let output = std::env::var(OUTPUT)
                .ok()
                .and_then(|bytes| bytes.parse().ok());
            let tools = Tools::for_editing(&setting(FONTS), settings.most);
            Ok(tools.with_largest_output(output.unwrap_or(u64::MAX)))
        },
        answer,
    )
}

/// The life of a process for text extraction. It has `PDFium`, which is C++.
#[cfg(feature = "text")]
pub fn serve_text() -> io::Result<()> {
    isolation::worker::serve(Threads::One, |_| Tools::for_text(&setting(PDFIUM)), answer)
}

fn answer(mut tools: Tools, message: Message) -> io::Result<Message> {
    let job: Job = serde_json::from_slice(&message.head)?;
    let (reply, files) = match perform(job, message.files, &mut tools).map(split) {
        Ok(split) => {
            let (done, files) = split?;
            (Ok(done), files)
        }
        Err(error) => (Err(error), Vec::new()),
    };
    Ok(Message {
        head: serde_json::to_vec::<Reply>(&reply)?,
        files,
    })
}

fn perform(job: Job, mut files: Vec<Vec<u8>>, tools: &mut Tools) -> Result<Output> {
    match job {
        Job::Operation(operation) => run(operation, files, tools),
        Job::Request(name) => {
            let body = files.pop().unwrap_or_default();
            let (files, options) = request::unpack(&body)?;
            drop(body);
            let operation = Operation::parse(&name, &options)
                .unwrap_or_else(|| Err(Error::bad("There is no such operation.")))?;
            run(operation, files, tools)
        }
    }
}

fn split(output: Output) -> io::Result<(Done, Vec<Vec<u8>>)> {
    Ok(match output {
        Output::Pdf(pdf) => (Done::Pdf, vec![pdf]),
        Output::Filled {
            pdf,
            filled,
            missing,
        } => (Done::Filled { filled, missing }, vec![pdf]),
        Output::Pdfs(pdfs) => (Done::Pdfs, pdfs),
        Output::Text { text, pages } => (Done::Text { pages }, vec![text.into_bytes()]),
        Output::Fields(fields) => (Done::Fields, vec![serde_json::to_vec(&fields)?]),
    })
}
