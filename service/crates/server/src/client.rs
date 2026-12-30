//! Requests of this program to others. One whose future is dropped ends its connection, so that
//! the other side can stop as well.

use std::sync::Arc;
use std::time::Duration;

use axum::http::{HeaderMap, Method, Request, StatusCode};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client as Pooled;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use isolation::data::{Data, Spool};

#[derive(Debug)]
pub enum Error {
    Late,
    TooLarge,
    /// There is no room for it.
    Storage(std::io::Error),
    /// For the log: the address may be in it.
    Other(String),
}

pub struct Answer {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Data,
}

/// What to send, and what may come back.
pub struct Ask<'a> {
    pub method: Method,
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: Bytes,
    /// For all of it.
    pub time: Duration,
    /// In bytes, the answer.
    pub largest: u64,
}

#[derive(Clone)]
pub struct Client(Pooled<HttpsConnector<HttpConnector>, Full<Bytes>>);

impl Client {
    #[expect(
        deprecated,
        reason = "ring is already here; its successors bring a C build"
    )]
    pub fn new() -> Result<Self, Error> {
        let connector = HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(rustls::crypto::ring::default_provider())
            .map_err(|error| Error::Other(error.to_string()))?
            .https_or_http()
            .enable_http1()
            .build();
        // Each request has a connection of its own: they are few, and far between.
        let client = Pooled::builder(TokioExecutor::new())
            .pool_max_idle_per_host(0)
            .build(connector);
        Ok(Self(client))
    }

    pub async fn send(&self, ask: Ask<'_>, spool: &Arc<Spool>) -> Result<Answer, Error> {
        let other = |error: &dyn std::error::Error| Error::Other(error.to_string());
        let mut request = Request::builder().method(ask.method).uri(ask.url);
        for (name, value) in ask.headers {
            request = request.header(*name, *value);
        }
        let request = request
            .body(Full::new(ask.body))
            .map_err(|error| other(&error))?;
        let exchange = async {
            let response = self
                .0
                .request(request)
                .await
                .map_err(|error| other(&error))?;
            let (parts, mut body) = response.into_parts();
            // It waits where all results wait, and counts as they do.
            let mut writer = spool.writer();
            while let Some(frame) = body.frame().await {
                let Ok(part) = frame.map_err(|error| other(&error))?.into_data() else {
                    continue;
                };
                if writer.size() + part.len() as u64 > ask.largest {
                    return Err(Error::TooLarge);
                }
                writer.push(&part).await.map_err(Error::Storage)?;
            }
            let body = writer.finish().await.map_err(Error::Storage)?;
            Ok(Answer {
                status: parts.status,
                headers: parts.headers,
                body,
            })
        };
        tokio::time::timeout(ask.time, exchange)
            .await
            .unwrap_or(Err(Error::Late))
    }
}
