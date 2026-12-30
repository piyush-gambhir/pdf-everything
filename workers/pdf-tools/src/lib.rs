//! The PDF operations of pdf-everything that need no browser.
//!
//! - [`operations`] is the library: an [`operations::Operation`] with typed options, files as
//!   bytes, an [`operations::Output`]. It also reads options by the rules of the public API.
//! - `pool` runs an operation in a process of its own, with limits and cancellation.
//! - `http` is a thin layer on top, with the protocol of `workers/pdf-core-worker`.
//!
//! The last two come with the feature `service`, which is on by default.

#[cfg(feature = "service")]
pub mod config;
pub mod error;
pub mod fonts;
mod forms;
#[cfg(feature = "service")]
pub mod http;
mod images;
mod leftovers;
mod links;
pub mod operations;
mod ops;
pub mod options;
mod organize;
mod pdf;
#[cfg(feature = "service")]
pub mod pool;
#[cfg(feature = "service")]
mod sandbox;
mod stamp;
mod text;
mod transform;
mod used;
#[cfg(feature = "service")]
pub mod worker;

pub use forms::{FieldInfo, FieldType, FieldValue};
