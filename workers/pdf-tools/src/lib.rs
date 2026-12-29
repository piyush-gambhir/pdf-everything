//! The PDF operations of pdf-everything that need no browser.
//!
//! - [`operations`] is the library: an [`operations::Operation`] with typed options, files as
//!   bytes, an [`operations::Output`]. It also reads options by the rules of the public API.
//! - [`pool`] runs an operation in a process of its own, with limits and cancellation.
//! - [`http`] is a thin layer on top, with the protocol of `workers/pdf-core-worker`.

pub mod config;
pub mod error;
pub mod fonts;
mod forms;
pub mod http;
mod images;
pub mod operations;
mod ops;
pub mod options;
mod organize;
mod pdf;
pub mod pool;
mod sandbox;
mod stamp;
mod text;
mod transform;
pub mod worker;

pub use forms::{FieldInfo, FieldType, FieldValue};
