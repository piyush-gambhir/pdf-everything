//! The PDF operations of pdf-everything that need no browser.
//!
//! - [`operations`] is the library: an [`operations::Operation`] with typed options, files as
//!   bytes, an [`operations::Output`]. It also reads options by the rules of the public API.
//! - `worker`, with the feature of that name, runs an operation in a process that is locked down.
//! - `request` reads the JSON body of the internal protocol, there and not where others share it.

pub mod error;
pub mod fonts;
mod forms;
mod images;
mod leftovers;
mod links;
pub mod operations;
mod ops;
pub mod options;
mod organize;
mod pdf;
#[cfg(feature = "worker")]
mod request;
mod stamp;
#[cfg(feature = "text")]
mod text;
mod transform;
mod used;
#[cfg(feature = "worker")]
pub mod worker;

pub use forms::{FieldInfo, FieldType, FieldValue};
