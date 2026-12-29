//! HTML and Markdown to PDF without a browser, with the HTTP API of `workers/pdf-worker`.
//!
//! The process that listens never touches a document: it hands each one to a worker process of its
//! own (`pool`, `worker`), which it can end at any moment. `operations` lists what the service can
//! do; another PDF operation is a new entry there and a new `worker::Job`.
//!
//! [`render`] stands on its own: with `default-features = false` the crate is only the renderer.

pub mod markdown;
pub mod options;
pub mod render;

#[cfg(feature = "service")]
pub mod browser;
#[cfg(feature = "service")]
pub mod config;
#[cfg(feature = "service")]
pub mod http;
#[cfg(feature = "service")]
pub mod lambda;
#[cfg(feature = "service")]
pub mod operations;
#[cfg(feature = "service")]
pub mod pool;
#[cfg(feature = "service")]
pub mod sandbox;
#[cfg(feature = "service")]
pub mod worker;
