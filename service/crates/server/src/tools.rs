//! The operations that need no browser, for the public API and the internal protocol alike.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use isolation::data::{Data, Spool};
use isolation::pool::{Budget, Fault, Growth, Place, Places, Pool, Program};
use isolation::sandbox::Policy;
use pdf_tools::worker::{self, Done, Job, Reply};

use crate::config::Tools as Config;
use crate::web::Refusal;

/// The argument that makes this program a worker for all operations but text extraction.
pub const WORKER: &str = "worker-edit";
/// The same for text extraction. Only this process loads PDFium, which is C++.
pub const TEXT_WORKER: &str = "worker-text";

pub struct Tools {
    pub config: Config,
    pub edit: Arc<Pool>,
    pub text: Arc<Pool>,
    places: Places,
}

impl Tools {
    pub fn new(
        config: Config,
        policy: Policy,
        budget: &Arc<Budget>,
        spool: &Arc<Spool>,
    ) -> std::io::Result<Self> {
        let path = std::env::current_exe()?;
        let program = |argument, environment| Program {
            path: path.clone(),
            argument,
            environment,
            policy,
            time: config.time,
            threads: 1,
            output: config.max_output_bytes,
        };
        let output = config.max_output_bytes.to_string();
        let edit = program(
            WORKER,
            vec![
                (worker::FONTS, config.fonts.clone().into()),
                (worker::OUTPUT, output.into()),
            ],
        );
        let text = program(
            TEXT_WORKER,
            vec![(worker::PDFIUM, config.pdfium.clone().into())],
        );
        let places = Places::new(config.max_active, config.memory, budget);
        Ok(Self {
            edit: Pool::new(edit, places.clone(), Arc::clone(spool)),
            text: Pool::new(text, places.clone(), Arc::clone(spool)),
            places,
            config,
        })
    }

    /// Makes sure that both kinds of worker start.
    pub async fn prepare(&self) -> std::io::Result<()> {
        self.edit.prepare().await?;
        self.text.prepare().await.map_err(|error| {
            std::io::Error::other(format!("text extraction does not work: {error}"))
        })
    }

    pub async fn ready(&self) -> std::io::Result<()> {
        self.edit.ready().await?;
        self.text.ready().await.map_err(|error| {
            std::io::Error::other(format!("text extraction does not work: {error}"))
        })
    }

    /// A place for one operation, or the answer that all are taken.
    pub fn enter(&self) -> Result<Place, Refusal> {
        self.places
            .enter()
            .ok_or_else(|| Refusal::busy("operations", self.places.total()))
    }

    pub fn late(time: Duration) -> Refusal {
        Refusal::new(
            StatusCode::GATEWAY_TIMEOUT,
            "operation_timeout",
            format!(
                "The operation did not finish within {} ms.",
                time.as_millis()
            ),
        )
    }

    /// Runs an operation. Dropping the future ends the work.
    pub async fn run(
        &self,
        place: Place,
        name: &str,
        job: &Job,
        files: &[Data],
    ) -> Result<(Done, Vec<Data>), Refusal> {
        let pool = if name == "extract-text" {
            &self.text
        } else {
            &self.edit
        };
        let failed = |message: String| {
            Refusal::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "operation_failed",
                message,
            )
        };
        let time = self.config.time;
        let result = async {
            let head = serde_json::to_vec(job).map_err(|error| failed(error.to_string()))?;
            let began = Instant::now();
            // Again with more memory when there is some, in what is left of the time.
            let reply = loop {
                let left = time.saturating_sub(began.elapsed());
                let reply = pool.run(place.clone(), &head, files, left, |_| ()).await;
                if !matches!(reply, Err(Fault::OutOfMemory)) {
                    break reply;
                }
                match place.grow() {
                    Growth::More => {}
                    growth => {
                        let setting = "MAX_OPERATION_MEMORY_BYTES";
                        return Err(Refusal::memory(growth, &place, setting));
                    }
                }
            };
            drop(place);
            let reply = reply.map_err(|fault| match fault {
                Fault::Start(message) => {
                    failed(format!("The worker process did not start: {message}."))
                }
                Fault::TimedOut => Self::late(time),
                Fault::TooLarge => Refusal::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "output_too_large",
                    format!(
                        "The result is larger than {} bytes.",
                        self.config.max_output_bytes
                    ),
                ),
                Fault::NoRoom => Refusal::no_room(),
                Fault::OutOfMemory | Fault::Ended => {
                    failed("The worker process ended while it worked on this file.".to_owned())
                }
            })?;
            let done: Reply =
                serde_json::from_slice(&reply.head).map_err(|error| failed(error.to_string()))?;
            done.map(|done| (done, reply.files)).map_err(|error| {
                let status = StatusCode::from_u16(error.status())
                    .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                Refusal::new(status, error.code(), error.to_string())
            })
        }
        .await;
        if let Err(refusal) = &result
            && refusal.status.is_server_error()
        {
            // Its message can hold text of the document.
            eprintln!(
                "pdf-everything: {name}: {} {}",
                refusal.status.as_u16(),
                refusal.code
            );
        }
        result
    }
}
