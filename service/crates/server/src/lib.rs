//! The PDF service. One process listens and never reads a document: each goes to a process of its
//! own (`isolation`).
//!
//! - [`api`] is the public API: `/api/v1/**`, stored files, the OpenAPI document.
//! - [`render_protocol`] and [`tools_protocol`] are the internal protocols of the two workers that
//!   this service took the place of, each on a port of its own. [`lambda`] is the first on AWS.
//! - [`renders`] and [`tools`] are what all of them call.

pub mod api;
pub mod app;
pub mod aws;
pub mod browser;
pub mod client;
pub mod config;
pub mod json;
pub mod lambda;
pub mod net;
pub mod render_protocol;
pub mod renders;
pub mod samples;
pub mod storage;
pub mod time;
pub mod tools;
pub mod tools_protocol;
pub mod web;
