//! What can go wrong, with the codes and statuses of pdf-core-worker.

use std::fmt;

use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Error {
    /// The request itself is wrong: a missing file, an option out of its limits, an unusable image.
    BadRequest(String),
    /// The file is not a PDF that can be worked on: damaged, encrypted, empty.
    InvalidPdf(String),
    PageOutOfRange {
        page: u64,
        pages: usize,
    },
    EmptyInput(String),
    /// What it makes is larger than allowed.
    TooLarge(String),
    /// It did not finish in the time it had.
    TimedOut(String),
    /// Anything that is no fault of the caller.
    Failed(String),
}

impl Error {
    pub fn bad(message: impl Into<String>) -> Self {
        Self::BadRequest(message.into())
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::InvalidPdf(message.into())
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::InvalidPdf(_) => "INVALID_PDF",
            Self::PageOutOfRange { .. } => "PAGE_OUT_OF_RANGE",
            Self::EmptyInput(_) => "EMPTY_INPUT",
            Self::TooLarge(_) => "output_too_large",
            Self::TimedOut(_) => "operation_timeout",
            Self::Failed(_) => "operation_failed",
        }
    }

    pub fn status(&self) -> u16 {
        match self {
            Self::BadRequest(_) => 400,
            Self::InvalidPdf(_)
            | Self::PageOutOfRange { .. }
            | Self::EmptyInput(_)
            | Self::TooLarge(_) => 422,
            Self::TimedOut(_) => 504,
            Self::Failed(_) => 500,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadRequest(message)
            | Self::InvalidPdf(message)
            | Self::EmptyInput(message)
            | Self::TooLarge(message)
            | Self::TimedOut(message)
            | Self::Failed(message) => f.write_str(message),
            Self::PageOutOfRange { page, pages } => {
                write!(f, "Page {page} is out of range (1..{pages})")
            }
        }
    }
}

impl std::error::Error for Error {}
