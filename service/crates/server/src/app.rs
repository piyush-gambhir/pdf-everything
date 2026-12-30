//! What all routes share.

use std::io;
use std::sync::Arc;

use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use isolation::data::Spool;
use isolation::pool::Budget;
use isolation::sandbox::{Policy, Protection};
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::api::docs::Docs;
use crate::config::{Config, Service};
use crate::renders::Renders;
use crate::storage::Storage;
use crate::tools::Tools;
use crate::web::{Refusal, answer};

/// How many bodies are read as JSON at once: each can take much more memory than its size.
const THINKING: usize = 2;

/// The header of health checks that says how the workers are protected.
pub const SANDBOX: HeaderName = HeaderName::from_static("x-pdf-sandbox");

pub struct App {
    pub config: Config,
    pub renders: Renders,
    pub tools: Tools,
    pub spool: Arc<Spool>,
    /// Only the public API has stored files and documentation.
    pub storage: Option<Storage>,
    pub docs: Docs,
    thinking: Semaphore,
}

impl App {
    pub fn new(config: Config, spool: Arc<Spool>) -> io::Result<Arc<Self>> {
        let api = config.services.contains(&Service::Api);
        let budget = Budget::new(config.budget);
        Ok(Arc::new(Self {
            renders: Renders::new(config.render.clone(), config.policy, &budget, &spool)?,
            tools: Tools::new(config.tools.clone(), config.policy, &budget, &spool)?,
            storage: api
                .then(|| Storage::open(&config.api.storage, config.api.ttl, config.api.max_stored))
                .transpose()?,
            docs: if api {
                Docs::open(&config.api.docs)
            } else {
                Docs::default()
            },
            thinking: Semaphore::new(THINKING),
            spool,
            config,
        }))
    }

    pub fn serves(&self, service: Service) -> bool {
        self.config.services.contains(&service)
    }

    /// Does work that takes the processor for a while, away from the thread that listens.
    pub async fn think<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, Refusal> + Send + 'static,
    ) -> Result<T, Refusal> {
        let _permit = self.thinking.acquire().await;
        tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| {
            Err(Refusal::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "operation_failed",
                "The request could not be read.",
            ))
        })
    }

    /// Starts one worker of each kind that is needed.
    pub async fn prepare(&self) -> io::Result<()> {
        if self.serves(Service::Api) || self.serves(Service::Render) {
            self.renders.pool.prepare().await?;
        }
        if self.serves(Service::Api) || self.serves(Service::Tools) {
            self.tools.prepare().await?;
        }
        Ok(())
    }

    /// Whether every kind of work could begin now.
    pub async fn ready(&self) -> io::Result<()> {
        if self.serves(Service::Api) || self.serves(Service::Render) {
            self.renders.pool.ready().await?;
        }
        if self.serves(Service::Api) || self.serves(Service::Tools) {
            self.tools.ready().await?;
        }
        Ok(())
    }

    /// The answer of the internal protocols to that question.
    pub fn readiness(&self, ready: io::Result<()>) -> Response {
        let sandbox = self.sandbox();
        match ready {
            Ok(()) => answer(
                StatusCode::OK,
                &json!({ "status": "ready", "sandbox": sandbox }),
            ),
            Err(error) => answer(
                StatusCode::SERVICE_UNAVAILABLE,
                &json!({
                    "status": "not_ready", "message": error.to_string(), "sandbox": sandbox,
                }),
            ),
        }
    }

    fn protections(&self) -> Vec<(&'static str, Option<Protection>)> {
        let mut all = Vec::new();
        if self.serves(Service::Api) || self.serves(Service::Render) {
            all.push(("render", self.renders.pool.protection().ok()));
        }
        if self.serves(Service::Api) || self.serves(Service::Tools) {
            all.push(("edit", self.tools.edit.protection().ok()));
            all.push(("text", self.tools.text.protection().ok()));
        }
        all
    }

    /// In short how the workers are protected: `locked`, `limits` (what AWS Lambda allows),
    /// `reduced` or `starting`.
    pub fn state(&self) -> &'static str {
        let all = self.protections();
        if all.iter().any(|(_, protection)| protection.is_none()) {
            return "starting";
        }
        let all_meet = |policy| {
            all.iter()
                .all(|(_, protection)| protection.is_some_and(|holds| holds.meets(policy)))
        };
        // Where limits are what is asked for, nothing more is claimed.
        if self.config.policy == Policy::Limits && all_meet(Policy::Limits) {
            "limits"
        } else if all_meet(Policy::Required) {
            "locked"
        } else {
            "reduced"
        }
    }

    /// Adds that to the answer of a health check, whose body is as it always was.
    pub fn with_state(&self, mut response: Response) -> Response {
        let state = HeaderValue::from_static(self.state());
        response.headers_mut().insert(SANDBOX, state);
        response
    }

    /// All about how the workers are protected, for `/ready` and the log.
    pub fn sandbox(&self) -> Value {
        let workers: serde_json::Map<String, Value> = self
            .protections()
            .into_iter()
            .map(|(name, protection)| (name.to_owned(), json!(protection)))
            .collect();
        json!({
            "policy": self.config.policy,
            "state": self.state(),
            "workers": workers,
        })
    }

    /// Starts the first workers, and says how they are protected. A service that cannot start them
    /// cannot do anything, and is to end.
    pub async fn announce(&self) -> io::Result<()> {
        self.prepare().await?;
        println!(
            "{}",
            json!({ "level": "info", "msg": "sandbox", "sandbox": self.sandbox() })
        );
        if self.serves(Service::Api) || self.serves(Service::Render) {
            let (count, old) = self.renders.templates();
            println!(
                "{}",
                json!({ "level": "info", "msg": "templates", "files": count, "outdated": old })
            );
            if !old.is_empty() {
                eprintln!(
                    "pdf-everything: {} of {count} template files are for another version and count \
                     for nothing: prove them again.",
                    old.len()
                );
            }
        }
        Ok(())
    }
}
