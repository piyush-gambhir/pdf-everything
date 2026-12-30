//! Text extraction with `PDFium`, which runs in a process of its own because it is C++.

use std::path::Path;

use pdfium_render::prelude::{Pdfium, PdfiumError, PdfiumInternalError};

use crate::error::{Error, Result};

pub struct Extracted {
    pub text: String,
    pub pages: usize,
}

pub struct TextReader(Pdfium);

impl TextReader {
    /// Loads the library. A process can do this once.
    pub fn open(library: &Path) -> std::io::Result<Self> {
        Pdfium::bind_to_library(library)
            .map(|bindings| Self(Pdfium::new(bindings)))
            .map_err(|error| std::io::Error::other(format!("{}: {error}", library.display())))
    }

    /// The text of all pages, with an empty line between them.
    pub fn extract(&self, file: &[u8], keep_blank_lines: bool) -> Result<Extracted> {
        let document =
            self.0
                .load_pdf_from_byte_slice(file, None)
                .map_err(|error| match error {
                    PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
                        Error::invalid("The PDF opens only with a password.")
                    }
                    _ => Error::invalid("The file cannot be read as a PDF."),
                })?;
        let mut text = String::new();
        let pages = document.pages();
        let count = pages.len();
        for index in 0..count {
            if index > 0 {
                text.push_str("\n\n");
            }
            // Without this, the text of the pages after it would seem to be all there is.
            let page = pages
                .get(index)
                .map_err(|_| Error::invalid(format!("Page {} cannot be read.", index + 1)))?;
            let content = page
                .text()
                .map_err(|_| Error::invalid(format!("Page {} cannot be read.", index + 1)))?;
            // Notes for the printer beside the visible page are not part of the document.
            let area = page.boundaries().bounding().ok().map(|area| area.bounds);
            let mut outside = false;
            for char in content.chars().iter() {
                let code = char.unicode_value();
                let is_space = char::from_u32(code).is_some_and(char::is_whitespace);
                if !is_space {
                    outside = match (area, char.origin()) {
                        (Some(area), Ok((x, y))) => !area.contains_x(x) || !area.contains_y(y),
                        _ => false,
                    };
                }
                if !outside {
                    push(&mut text, code);
                }
            }
        }
        if count == 0 {
            return Err(Error::invalid("The PDF has no readable pages."));
        }
        if !keep_blank_lines {
            text = without_blank_lines(&text);
        }
        Ok(Extracted {
            text,
            pages: count as usize,
        })
    }
}

fn push(text: &mut String, code: u32) {
    match char::from_u32(code) {
        // A hyphen at the end of a line, where PDFium joins the word.
        Some('\u{2}' | '\u{FFFE}') => text.push_str("-\n"),
        Some('\r' | '\0') | None => {}
        Some(char) => text.push(char),
    }
}

/// At most one empty line in a row.
fn without_blank_lines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut ends = 0;
    for char in text.chars() {
        ends = if char == '\n' { ends + 1 } else { 0 };
        if ends <= 2 {
            out.push(char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_blank_lines() {
        assert_eq!(without_blank_lines("a\n\n\n\nb\nc\n\n"), "a\n\nb\nc\n\n");
    }

    #[test]
    fn writes_lines_as_the_api_does() {
        let mut text = String::new();
        for char in "docu\u{2}ment\r\nnext\0".chars() {
            push(&mut text, u32::from(char));
        }
        assert_eq!(text, "docu-\nment\nnext");
    }
}
