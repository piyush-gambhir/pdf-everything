//! The operations as a library: typed options and the bytes of files in, a typed result out.
//!
//! [`run`] works in the calling process and has no limits of its own. `pool::Pool` runs
//! the same in a process that is locked down, with limits on time and memory, and stops when its
//! future is dropped. Neither knows about HTTP, JSON bodies or Base64.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::fonts::FontFiles;
use crate::forms::{self, FieldInfo};
use crate::options::{
    self, Convert, Crop, Fill, Images, PageNumbers, PageRange, Resize, Rotate, Watermark,
};
use crate::text::TextReader;
use crate::{images, organize, stamp, transform};

pub const NAMES: [&str; 17] = [
    "merge",
    "split",
    "rotate",
    "remove-pages",
    "extract-pages",
    "reorder",
    "crop",
    "watermark",
    "page-numbers",
    "metadata",
    "images-to-pdf",
    "extract-text",
    "resize-pages",
    "page-size-convert",
    "forms-fill",
    "forms-flatten",
    "forms-extract",
];

/// What to do, with all it needs to know apart from the files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Operation {
    Merge,
    /// Without ranges, a file for each page.
    Split(Option<Vec<PageRange>>),
    Rotate(Rotate),
    RemovePages(PageRange),
    ExtractPages(PageRange),
    /// The pages by their number, from 1.
    Reorder(Vec<u64>),
    Crop(Crop),
    Watermark(Watermark),
    PageNumbers(PageNumbers),
    /// Entries of the information dictionary by their names in a PDF.
    Metadata(Vec<(String, String)>),
    ImagesToPdf(Images),
    ExtractText {
        keep_blank_lines: bool,
    },
    ResizePages(Resize),
    ConvertPageSize(Convert),
    FillForm(Fill),
    FlattenForm,
    ExtractForm,
}

impl Operation {
    /// Reads an operation from its public name and JSON options, by the rules of the public API.
    /// `None` when there is no operation of that name.
    pub fn parse(name: &str, options: &Value) -> Option<Result<Self>> {
        Some(match name {
            "merge" => options::merge(options).map(|()| Self::Merge),
            "split" => options::split(options).map(Self::Split),
            "rotate" => options::rotate(options).map(Self::Rotate),
            "remove-pages" => options::pages(options).map(Self::RemovePages),
            "extract-pages" => options::pages(options).map(Self::ExtractPages),
            "reorder" => options::reorder(options).map(Self::Reorder),
            "crop" => options::crop(options).map(Self::Crop),
            "watermark" => options::watermark(options).map(Self::Watermark),
            "page-numbers" => options::page_numbers(options).map(Self::PageNumbers),
            "metadata" => options::metadata(options).map(Self::Metadata),
            "images-to-pdf" => options::images(options).map(Self::ImagesToPdf),
            "extract-text" => options::extract_text(options)
                .map(|keep_blank_lines| Self::ExtractText { keep_blank_lines }),
            "resize-pages" => options::resize(options).map(Self::ResizePages),
            "page-size-convert" => options::convert(options).map(Self::ConvertPageSize),
            "forms-fill" => options::fill(options).map(Self::FillForm),
            "forms-flatten" => Ok(Self::FlattenForm),
            "forms-extract" => Ok(Self::ExtractForm),
            _ => return None,
        })
    }

    /// Whether it needs `PDFium`.
    pub fn reads_text(&self) -> bool {
        matches!(self, Self::ExtractText { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    Pdf(Vec<u8>),
    Filled {
        pdf: Vec<u8>,
        filled: Vec<String>,
        /// Names that are not in the form, or whose value is of another type.
        missing: Vec<String>,
    },
    Pdfs(Vec<Vec<u8>>),
    Text {
        text: String,
        pages: usize,
    },
    Fields(Vec<FieldInfo>),
}

/// Where the parts are that do not belong to the program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    /// A directory with the Noto fonts.
    pub fonts: PathBuf,
    /// The `PDFium` library.
    pub pdfium: PathBuf,
}

/// What operations use beside their input. Opened once, before a process gives up its files.
pub struct Tools {
    fonts: FontFiles,
    text: Option<TextReader>,
    /// How much memory there is, in bytes, for what would otherwise be found out by failing.
    memory: u64,
    /// The most bytes that a result may have.
    output: u64,
}

impl Tools {
    /// For everything but text extraction.
    pub fn for_editing(fonts: &Path, memory: u64) -> Self {
        Self {
            fonts: FontFiles::open(fonts),
            text: None,
            memory,
            output: u64::MAX,
        }
    }

    /// Stops an operation that makes many files when they get too large, before it has them all.
    #[must_use]
    pub fn with_largest_output(mut self, bytes: u64) -> Self {
        self.output = bytes;
        self
    }

    /// For text extraction only.
    pub fn for_text(pdfium: &Path) -> std::io::Result<Self> {
        Ok(Self {
            fonts: FontFiles::default(),
            text: Some(TextReader::open(pdfium)?),
            memory: 0,
            output: u64::MAX,
        })
    }
}

fn one(files: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    let mut files = files.into_iter();
    match (files.next(), files.next()) {
        (Some(file), None) => Ok(file),
        _ => Err(Error::bad(
            "This operation requires exactly one input file.",
        )),
    }
}

pub fn run(operation: Operation, files: Vec<Vec<u8>>, tools: &mut Tools) -> Result<Output> {
    let fonts = &mut tools.fonts;
    match operation {
        Operation::Merge => organize::merge(files).map(Output::Pdf),
        Operation::Split(ranges) => {
            let largest = tools.output.min(tools.memory / 2);
            organize::split(&one(files)?, ranges.as_deref(), largest).map(Output::Pdfs)
        }
        Operation::Rotate(options) => transform::rotate(&one(files)?, &options).map(Output::Pdf),
        Operation::RemovePages(pages) => organize::remove(&one(files)?, &pages).map(Output::Pdf),
        Operation::ExtractPages(pages) => organize::extract(&one(files)?, &pages).map(Output::Pdf),
        Operation::Reorder(order) => organize::reorder(&one(files)?, &order).map(Output::Pdf),
        Operation::Crop(options) => transform::crop(&one(files)?, &options).map(Output::Pdf),
        Operation::Watermark(options) => {
            stamp::watermark(&one(files)?, &options, fonts).map(Output::Pdf)
        }
        Operation::PageNumbers(options) => {
            stamp::page_numbers(&one(files)?, &options, fonts).map(Output::Pdf)
        }
        Operation::Metadata(entries) => {
            transform::metadata(&one(files)?, &entries).map(Output::Pdf)
        }
        Operation::ImagesToPdf(options) => {
            images::to_pdf(files, &options, fonts, tools.memory).map(Output::Pdf)
        }
        Operation::ExtractText { keep_blank_lines } => {
            let file = one(files)?;
            let Some(reader) = &tools.text else {
                return Err(Error::Failed("PDFium is not loaded.".to_owned()));
            };
            let extracted = reader.extract(&file, keep_blank_lines)?;
            Ok(Output::Text {
                text: extracted.text,
                pages: extracted.pages,
            })
        }
        Operation::ResizePages(options) => {
            transform::resize(&one(files)?, &options).map(Output::Pdf)
        }
        Operation::ConvertPageSize(options) => {
            transform::convert(&one(files)?, &options).map(Output::Pdf)
        }
        Operation::FillForm(options) => {
            forms::fill(&one(files)?, options.values, options.flatten, fonts)
        }
        Operation::FlattenForm => forms::flatten(&one(files)?, fonts).map(Output::Pdf),
        Operation::ExtractForm => forms::extract(&one(files)?).map(Output::Fields),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_name_has_an_operation() {
        for name in NAMES {
            assert!(Operation::parse(name, &json!({})).is_some(), "{name}");
        }
        assert!(Operation::parse("unknown", &json!({})).is_none());
    }

    #[test]
    fn typed_options_survive_the_pipe() {
        let options = json!({ "fields": { "a": "x", "b": true, "c": ["y"] }, "flatten": true });
        let fill = Operation::parse("forms-fill", &options).unwrap().unwrap();
        let sent = serde_json::to_vec(&fill).unwrap();
        assert_eq!(serde_json::from_slice::<Operation>(&sent).unwrap(), fill);
    }
}
