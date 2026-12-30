//! HTML and Markdown to PDF without a browser.
//!
//! [`render`] is the library: HTML or Markdown and typed options in, a PDF and notes out.
//! `worker`, with the feature of that name, does the same in a process that is locked down.

pub mod markdown;
pub mod options;
pub mod render;
#[cfg(feature = "worker")]
pub mod worker;
