//! Worker processes. A job has one to itself, so that a document which crashes it, fills its memory
//! or never ends takes nothing else along.

use std::process::Stdio;
use std::sync::Mutex;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::config::Config;
use crate::render::Failure;
use crate::worker::{self, Done, Reply, Request};

/// Workers that wait for the next job; more are started when there are more jobs at once.
const WAITING: usize = 2;

struct Worker {
    process: Child,
    input: ChildStdin,
    output: ChildStdout,
}

pub struct Pool {
    waiting: Mutex<Vec<Worker>>,
    fonts: std::path::PathBuf,
    memory: u64,
    /// The most a reply may hold beside its PDF.
    largest_reply: usize,
}

/// Whether a job found a worker waiting for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Warm,
    Launch,
}

impl Worker {
    async fn frame(&mut self, largest: usize) -> std::io::Result<Vec<u8>> {
        let length = self.output.read_u32().await? as usize;
        if length > largest {
            return Err(std::io::Error::other("the reply is too long"));
        }
        let mut data = vec![0; length];
        self.output.read_exact(&mut data).await?;
        Ok(data)
    }

    async fn send(&mut self, request: &[u8], source: &[u8]) -> std::io::Result<()> {
        for part in [request, source] {
            self.input.write_u32(part.len() as u32).await?;
            self.input.write_all(part).await?;
        }
        self.input.flush().await
    }

    async fn job(
        &mut self,
        request: &[u8],
        source: &[u8],
        largest: usize,
    ) -> std::io::Result<(Reply, Vec<u8>)> {
        self.send(request, source).await?;
        let reply = serde_json::from_slice(&self.frame(largest).await?)?;
        Ok((reply, self.frame(largest).await?))
    }
}

impl Pool {
    pub fn new(config: &Config) -> Self {
        Self {
            waiting: Mutex::default(),
            fonts: config.fonts.clone(),
            memory: config.limits.memory,
            largest_reply: config.limits.max_output_bytes + (1 << 20),
        }
    }

    async fn launch(&self) -> std::io::Result<Worker> {
        let mut command = Command::new(std::env::current_exe()?);
        // The environment of the service holds its token.
        command
            .arg("worker")
            .env_clear()
            .env(worker::FONTS, &self.fonts)
            .env(worker::MEMORY, self.memory.to_string())
            // The allocator of the Linux images would reserve 1 GiB at once, which counts
            // against the limit that a worker sets itself.
            .env("MIMALLOC_ARENA_RESERVE", "64MiB")
            .env("MIMALLOC_ARENA_EAGER_COMMIT", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        for name in [worker::DATE, worker::TEMPLATES, worker::UNPROVEN] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        let mut process = command.spawn()?;
        let missing = || std::io::Error::other("the worker has no pipes");
        let mut worker = Worker {
            input: process.stdin.take().ok_or_else(missing)?,
            output: process.stdout.take().ok_or_else(missing)?,
            process,
        };
        worker.frame(0).await.map_err(|error| {
            std::io::Error::other(format!("The rendering process did not start: {error}."))
        })?;
        Ok(worker)
    }

    fn take(&self) -> Option<Worker> {
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while let Some(mut worker) = waiting.pop() {
            // One that ended while it waited is of no use.
            if matches!(worker.process.try_wait(), Ok(None)) {
                return Some(worker);
            }
        }
        None
    }

    fn keep(&self, worker: Worker) {
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if waiting.len() < WAITING {
            waiting.push(worker);
        }
    }

    /// Makes sure that a worker is waiting.
    pub async fn prepare(&self) -> std::io::Result<()> {
        let worker = match self.take() {
            Some(worker) => worker,
            None => self.launch().await?,
        };
        self.keep(worker);
        Ok(())
    }

    /// Runs a job. Dropping the future ends the worker, and with it the job.
    pub async fn run(
        &self,
        request: &Request,
        source: &str,
        started: impl FnOnce(Start),
    ) -> Result<(Done, Vec<u8>), Failure> {
        let (mut worker, start) = match self.take() {
            Some(worker) => (worker, Start::Warm),
            None => (
                self.launch()
                    .await
                    .map_err(|error| Failure::Other(error.to_string()))?,
                Start::Launch,
            ),
        };
        started(start);
        let request =
            serde_json::to_vec(request).map_err(|error| Failure::Other(error.to_string()))?;
        match worker
            .job(&request, source.as_bytes(), self.largest_reply)
            .await
        {
            Ok((reply, pdf)) => {
                // A worker that has grown gives its memory back by ending.
                if reply.memory < self.memory / 2 {
                    self.keep(worker);
                }
                reply.result.map(|done| (done, pdf))
            }
            // It ended under the document: out of memory, or a fault in the engine.
            Err(_) => Err(Failure::Other(
                "The rendering process ended while it worked on this document.".to_owned(),
            )),
        }
    }
}
