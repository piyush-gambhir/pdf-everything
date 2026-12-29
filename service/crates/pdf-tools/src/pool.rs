//! Runs operations with limits, each in a process of its own.
//!
//! A process handles one job and ends. So a file that crashes it, fills its memory or never ends
//! takes nothing else along, and nothing of it is left when the next file comes. One process
//! waits ready, so that a job does not wait for its start.

use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::error::{Error, Result};
use crate::operations::{Operation, Output, Paths};
use crate::worker::{self, Job, Kind, Reply};

/// What one operation may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub time: Duration,
    /// In bytes, for all that a worker holds: the file, what is made of it, and the result.
    pub memory: u64,
    /// In bytes, all files of a result together.
    pub output: usize,
}

struct Worker {
    process: Child,
    input: ChildStdin,
    output: ChildStdout,
}

pub struct Pool {
    program: std::path::PathBuf,
    paths: Paths,
    limits: Limits,
    /// At most one of each kind.
    waiting: Mutex<Vec<(Kind, Worker)>>,
}

impl Worker {
    async fn frame(&mut self, largest: usize) -> std::io::Result<Option<Vec<u8>>> {
        let length = self.output.read_u32().await? as usize;
        if length > largest {
            return Ok(None);
        }
        let mut data = vec![0; length];
        self.output.read_exact(&mut data).await?;
        Ok(Some(data))
    }

    async fn send(&mut self, data: &[u8]) -> std::io::Result<()> {
        let length =
            u32::try_from(data.len()).map_err(|_| std::io::Error::other("a file is too long"))?;
        self.input.write_u32(length).await?;
        self.input.write_all(data).await
    }

    async fn job(
        &mut self,
        operation: Operation,
        files: Vec<Bytes>,
        largest: usize,
    ) -> std::io::Result<Result<Output>> {
        let too_large = || {
            Ok(Err(Error::Failed(format!(
                "The result is larger than {largest} bytes."
            ))))
        };
        let job = Job {
            operation,
            files: files.len(),
        };
        self.send(&serde_json::to_vec(&job)?).await?;
        for file in files {
            self.send(&file).await?;
        }
        self.input.flush().await?;
        let Some(reply) = self.frame(largest).await? else {
            return too_large();
        };
        let reply: Reply = match serde_json::from_slice::<Result<Reply>>(&reply)? {
            Ok(reply) => reply,
            Err(error) => return Ok(Err(error)),
        };
        let mut left = largest;
        let mut frames = Vec::new();
        for _ in 0..reply.frames() {
            let Some(frame) = self.frame(left).await? else {
                return too_large();
            };
            left -= frame.len();
            frames.push(frame);
        }
        Ok(reply.join(frames))
    }
}

impl Pool {
    /// `program` is an executable that runs [`worker::serve`] when its first argument is the name
    /// of a [`Kind`], as the one of this crate does.
    pub fn new(program: std::path::PathBuf, paths: Paths, limits: Limits) -> Self {
        Self {
            program,
            paths,
            limits,
            waiting: Mutex::default(),
        }
    }

    async fn launch(&self, kind: Kind) -> std::io::Result<Worker> {
        let mut process = Command::new(&self.program)
            .arg(kind.name())
            // The environment of the service holds its token.
            .env_clear()
            .env(worker::FONTS, &self.paths.fonts)
            .env(worker::PDFIUM, &self.paths.pdfium)
            .env(worker::MEMORY, self.limits.memory.to_string())
            // mimalloc would claim 1 GB at the start, which counts against the limit.
            .env("MIMALLOC_ARENA_EAGER_COMMIT", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let missing = || std::io::Error::other("the worker has no pipes");
        let mut worker = Worker {
            input: process.stdin.take().ok_or_else(missing)?,
            output: process.stdout.take().ok_or_else(missing)?,
            process,
        };
        worker.frame(0).await?;
        Ok(worker)
    }

    fn take(&self, kind: Kind) -> Option<Worker> {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let at = waiting.iter().position(|(of, _)| *of == kind)?;
        let (_, mut worker) = waiting.swap_remove(at);
        // One that ended while it waited is of no use.
        matches!(worker.process.try_wait(), Ok(None)).then_some(worker)
    }

    /// Makes sure that a worker of a kind waits.
    pub async fn prepare(&self, kind: Kind) -> std::io::Result<()> {
        let worker = match self.take(kind) {
            Some(worker) => worker,
            None => self.launch(kind).await?,
        };
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        if !waiting.iter().any(|(of, _)| *of == kind) {
            waiting.push((kind, worker));
        }
        Ok(())
    }

    /// Runs an operation. Dropping the future ends the worker, and with it the operation.
    pub async fn run(self: &Arc<Self>, operation: Operation, files: Vec<Bytes>) -> Result<Output> {
        let kind = if operation.reads_text() {
            Kind::Text
        } else {
            Kind::Edit
        };
        let mut worker = match self.take(kind) {
            Some(worker) => worker,
            None => self.launch(kind).await.map_err(|error| {
                Error::Failed(format!("The worker process did not start: {error}."))
            })?,
        };
        let job = worker.job(operation, files, self.limits.output);
        let result = match tokio::time::timeout(self.limits.time, job).await {
            Ok(Ok(result)) => result,
            // It ended under the file.
            Ok(Err(_)) => Err(Error::Failed(ending(&mut worker.process).await)),
            Err(_) => Err(Error::TimedOut(format!(
                "The operation did not finish within {} ms.",
                self.limits.time.as_millis()
            ))),
        };
        let pool = Arc::clone(self);
        tokio::spawn(async move {
            let _ = worker.process.kill().await;
            if let Err(error) = pool.prepare(kind).await {
                eprintln!("pdf-tools: the next worker did not start: {error}");
            }
        });
        result
    }
}

/// Why a worker ended.
async fn ending(process: &mut Child) -> String {
    let waited = tokio::time::timeout(Duration::from_secs(1), process.wait()).await;
    let out_of_memory = match waited {
        #[cfg(unix)]
        Ok(Ok(status)) => {
            use std::os::unix::process::ExitStatusExt;
            // Rust aborts when it gets no memory (6), the system kills (9).
            matches!(status.signal(), Some(6 | 9))
        }
        _ => false,
    };
    if out_of_memory {
        "The file needs more memory than one operation may use.".to_owned()
    } else {
        "The worker process ended while it worked on this file.".to_owned()
    }
}
