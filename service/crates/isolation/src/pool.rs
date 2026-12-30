//! Starts worker processes and gives each one job.
//!
//! One waits ready, so that a job does not wait for its start. A job has a [`Place`], of which
//! there are few; it is free again only when its process is gone.

use std::ffi::OsString;
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinHandle;

use crate::data::{CHUNK, Data, Spool, is_full};
use crate::sandbox::{Policy, Protection};
use crate::worker::{self, Ready, Settings};

/// The longest start of a process that waits for a job.
const START: Duration = Duration::from_secs(10);
/// How often the memory of a worker is looked at.
const LOOK: Duration = Duration::from_millis(50);
/// The most that is kept of what a worker says about itself.
const LARGEST_COMPLAINT: u64 = 8 << 10;
/// The most a reply may hold beside its files.
const LARGEST_HEAD: usize = 16 << 20;

/// The memory that all jobs together may use, of whatever kind they are.
#[derive(Debug)]
pub struct Budget(StdMutex<u64>);

impl Budget {
    pub fn new(bytes: u64) -> Arc<Self> {
        Arc::new(Self(StdMutex::new(bytes)))
    }

    fn free(&self) -> MutexGuard<'_, u64> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What each job of a kind may use, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Portion {
    /// Kept for it from its start on.
    pub share: u64,
    /// The most that it can have, when others leave it.
    pub most: u64,
    /// What it always leaves for the jobs of another kind.
    pub keep: u64,
}

/// The jobs that may run at once.
#[derive(Clone)]
pub struct Places {
    free: Arc<Semaphore>,
    total: usize,
    portion: Portion,
    budget: Arc<Budget>,
}

/// Room for one job: its number and its memory. Both are free when nobody holds it any more.
#[derive(Clone)]
pub struct Place(Arc<Room>);

struct Room {
    _permit: OwnedSemaphorePermit,
    portion: Portion,
    budget: Arc<Budget>,
    held: StdMutex<u64>,
}

impl Drop for Room {
    fn drop(&mut self) {
        let held = *self.held.lock().unwrap_or_else(PoisonError::into_inner);
        *self.budget.free() += held;
    }
}

/// Whether a job that needs more memory than it had can have more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Growth {
    /// It has more now.
    More,
    /// Not now: other jobs have it.
    Crowded,
    /// It had the most there is.
    Never,
}

impl Place {
    pub fn memory(&self) -> u64 {
        *self.0.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn most(&self) -> u64 {
        self.0.portion.most
    }

    /// Takes what is free, in two steps: first it leaves a share for one more of its kind, then
    /// it takes up to the most. The memory of all jobs never adds up to more than the budget.
    pub fn grow(&self) -> Growth {
        let portion = &self.0.portion;
        let mut held = self.0.held.lock().unwrap_or_else(PoisonError::into_inner);
        let first = portion.most.saturating_sub(portion.share);
        let (aim, keep) = if *held < first {
            (first, portion.keep + portion.share)
        } else {
            (portion.most, portion.keep)
        };
        let wanted = aim.saturating_sub(*held);
        if wanted == 0 {
            return Growth::Never;
        }
        let mut free = self.0.budget.free();
        let more = free.saturating_sub(keep).min(wanted);
        // A little more than now is not worth another try, unless it is all there is.
        if more < wanted && more < *held / 2 || more == 0 {
            return Growth::Crowded;
        }
        *free -= more;
        *held += more;
        Growth::More
    }
}

impl Places {
    pub fn new(total: usize, portion: Portion, budget: &Arc<Budget>) -> Self {
        Self {
            free: Arc::new(Semaphore::new(total)),
            total,
            portion,
            budget: Arc::clone(budget),
        }
    }

    /// Places for what uses no memory to speak of.
    pub fn light(total: usize) -> Self {
        let none = Portion {
            share: 0,
            most: 0,
            keep: 0,
        };
        Self::new(total, none, &Budget::new(0))
    }

    pub fn total(&self) -> usize {
        self.total
    }

    /// Whether a job runs.
    fn in_use(&self) -> bool {
        self.free.available_permits() < self.total
    }

    /// Does not wait: a service that is full says so.
    pub fn enter(&self) -> Option<Place> {
        let permit = Arc::clone(&self.free).try_acquire_owned().ok()?;
        let share = self.portion.share;
        let mut free = self.budget.free();
        *free = free.checked_sub(share)?;
        drop(free);
        Some(Place(Arc::new(Room {
            _permit: permit,
            portion: self.portion,
            budget: Arc::clone(&self.budget),
            held: StdMutex::new(share),
        })))
    }
}

/// The program of the workers, and what they may use.
#[derive(Clone, Debug)]
pub struct Program {
    pub path: PathBuf,
    /// Tells the program which worker to be.
    pub argument: &'static str,
    /// All of its environment. That of the service holds its tokens.
    pub environment: Vec<(&'static str, OsString)>,
    pub policy: Policy,
    /// The longest job.
    pub time: Duration,
    /// How many processors it uses at once.
    pub threads: u32,
    /// In bytes, all files of a result together.
    pub output: u64,
}

/// Why there is no reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// No process could be started.
    Start(String),
    TimedOut,
    OutOfMemory,
    /// The result is larger than allowed.
    TooLarge,
    /// The service has no room to keep the result.
    NoRoom,
    /// It ended while it worked, as a program with a fault does.
    Ended,
}

#[derive(Debug)]
pub struct Reply {
    pub head: Vec<u8>,
    pub files: Vec<Data>,
}

/// Whether a job found a worker waiting for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Warm,
    Launch,
}

struct Worker {
    process: Child,
    input: ChildStdin,
    output: ChildStdout,
    /// What it writes to its standard error, which can hold text of the document.
    complaint: JoinHandle<String>,
}

pub struct Pool {
    program: Program,
    spool: Arc<Spool>,
    /// The jobs that this pool shares its limit with.
    places: Places,
    /// The one that waits. Locked while it starts, so that only one starts at a time.
    waiting: Mutex<Option<Worker>>,
    /// Whether a job waits for the one that starts now.
    claimed: AtomicBool,
    /// Whether a worker broke off with a signal, as one does that a document has taken over.
    crashed: AtomicBool,
    /// How the last start went.
    last: StdMutex<Result<Protection, String>>,
}

/// A worker with its job. Whatever ends it, also that nobody waits for it any more, its process is
/// killed at once, and its place is free when it is gone.
struct Running {
    pool: Arc<Pool>,
    worker: Option<Worker>,
    place: Option<Place>,
}

impl Running {
    /// Ends the process, after some time for one that is about to end on its own.
    async fn end(mut self, patience: Duration) -> io::Result<ExitStatus> {
        let Some(worker) = &mut self.worker else {
            return Err(io::ErrorKind::NotFound.into());
        };
        let status = match tokio::time::timeout(patience, worker.process.wait()).await {
            Ok(status) => status,
            Err(_) => {
                worker.process.start_kill()?;
                worker.process.wait().await
            }
        };
        self.worker = None;
        status
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let pool = Arc::clone(&self.pool);
        // Free at once when the process is gone already.
        let gone = self.worker.take().and_then(|mut worker| {
            let _ = worker.process.start_kill();
            Some((worker, self.place.take()?))
        });
        self.place = None;
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        runtime.spawn(async move {
            if let Some((mut worker, place)) = gone {
                let _ = worker.process.wait().await;
                drop(place);
            }
            if let Err(error) = pool.prepare().await {
                let kind = pool.program.argument;
                eprintln!("pdf-everything: the next {kind} did not start: {error}");
            }
        });
    }
}

impl Worker {
    async fn frame(&mut self, largest: usize) -> io::Result<Vec<u8>> {
        let length = self.output.read_u32().await? as usize;
        if length > largest {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let mut data = vec![0; length];
        self.output.read_exact(&mut data).await?;
        Ok(data)
    }

    async fn ready(&mut self) -> io::Result<Protection> {
        let ready: Ready = serde_json::from_slice(&self.frame(1 << 16).await?)?;
        ready.map_err(io::Error::other)
    }

    async fn send(&mut self, head: &[u8], files: &[Data]) -> io::Result<()> {
        let length = |size: u64| u32::try_from(size).map_err(io::Error::other);
        self.input.write_u32(length(files.len() as u64)?).await?;
        self.input.write_u32(length(head.len() as u64)?).await?;
        self.input.write_all(head).await?;
        for file in files {
            self.input.write_u32(length(file.size())?).await?;
            let mut chunks = file.chunks();
            while let Some(part) = chunks.next().await {
                self.input.write_all(&part?).await?;
            }
        }
        self.input.flush().await
    }

    async fn receive(&mut self, spool: &Arc<Spool>, mut left: u64) -> io::Result<Reply> {
        let count = self.output.read_u32().await?;
        let head = self.frame(LARGEST_HEAD).await?;
        let mut files = Vec::new();
        let mut part = Vec::with_capacity(CHUNK);
        for _ in 0..count {
            let size = u64::from(self.output.read_u32().await?);
            left = left.checked_sub(size).ok_or(io::ErrorKind::FileTooLarge)?;
            let mut writer = spool.writer();
            while writer.size() < size {
                part.clear();
                let most = (size - writer.size()).min(CHUNK as u64);
                if (&mut self.output).take(most).read_buf(&mut part).await? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                writer.push(&part).await?;
            }
            files.push(writer.finish().await?);
        }
        Ok(Reply { head, files })
    }
}

impl Pool {
    pub fn new(program: Program, places: Places, spool: Arc<Spool>) -> Arc<Self> {
        Arc::new(Self {
            program,
            places,
            spool,
            waiting: Mutex::default(),
            claimed: AtomicBool::new(false),
            crashed: AtomicBool::new(false),
            last: StdMutex::new(Err("no worker has started yet".to_owned())),
        })
    }

    /// Starts a process. It dies with the thread that calls this, so that must be one that stays.
    /// `memory` is for all that it holds: the job, what is made of it, and the result.
    fn launch(&self, memory: u64) -> io::Result<Worker> {
        let settings = Settings {
            memory,
            most: self.places.portion.most,
            cpu_seconds: (self.program.time.as_secs() + 1) * u64::from(self.program.threads) + 5,
            policy: self.program.policy,
            parent: std::process::id(),
        };
        let mut process = Command::new(&self.program.path)
            .arg(self.program.argument)
            .env_clear()
            .envs(
                self.program
                    .environment
                    .iter()
                    .map(|(name, value)| (name, value)),
            )
            .env(worker::SETTINGS, serde_json::to_string(&settings)?)
            // mimalloc would claim 1 GB at the start, which counts against the limit.
            .env("MIMALLOC_ARENA_RESERVE", "64MiB")
            .env("MIMALLOC_ARENA_EAGER_COMMIT", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let missing = || io::Error::other("the worker has no pipes");
        Ok(Worker {
            input: process.stdin.take().ok_or_else(missing)?,
            output: process.stdout.take().ok_or_else(missing)?,
            complaint: tokio::spawn(listen(process.stderr.take().ok_or_else(missing)?)),
            process,
        })
    }

    fn remember(&self, last: Result<Protection, String>) {
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = last;
    }

    /// What protects the workers, or why the last one did not start.
    pub fn protection(&self) -> Result<Protection, String> {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether a worker has ever crashed. Where nothing but limits is around the workers, that one
    /// may have reached this process as well.
    pub fn crashed(&self) -> bool {
        self.crashed.load(Ordering::Relaxed)
    }

    fn failed(&self, error: &io::Error) -> Fault {
        self.remember(Err(error.to_string()));
        Fault::Start(error.to_string())
    }

    /// Starts a process and waits until it can take a job.
    async fn begin(&self) -> io::Result<Worker> {
        let started = async {
            let mut worker = self.launch(self.places.portion.share)?;
            let protection = worker.ready().await?;
            Ok((worker, protection))
        };
        let started = tokio::time::timeout(START, started)
            .await
            .unwrap_or_else(|_| Err(io::Error::other("it took too long")));
        match started {
            Ok((worker, protection)) => {
                self.remember(Ok(protection));
                Ok(worker)
            }
            Err(error) => {
                self.remember(Err(error.to_string()));
                Err(error)
            }
        }
    }

    /// Makes sure that a worker waits. Those who ask while it starts wait for the same one.
    pub async fn prepare(&self) -> io::Result<()> {
        let mut waiting = self.waiting.lock().await;
        if let Some(worker) = &mut *waiting
            && matches!(worker.process.try_wait(), Ok(None))
        {
            return Ok(());
        }
        *waiting = None;
        *waiting = Some(self.begin().await?);
        Ok(())
    }

    /// Whether a job could run now. While jobs run, that is known, and nothing is started for the
    /// question: a job needs the processor and the memory more.
    pub async fn ready(&self) -> io::Result<()> {
        if self.places.in_use() {
            return self.protection().map(drop).map_err(io::Error::other);
        }
        self.prepare().await
    }

    /// The worker that waits. When it is just starting, the first who comes waits for it, and
    /// others start their own.
    async fn take(&self) -> Option<Worker> {
        let mut waiting = match self.waiting.try_lock() {
            Ok(waiting) => waiting,
            Err(_) if self.claimed.swap(true, Ordering::AcqRel) => return None,
            Err(_) => {
                let _claim = Claim(&self.claimed);
                self.waiting.lock().await
            }
        };
        let mut worker = waiting.take()?;
        // One that ended while it waited is of no use.
        matches!(worker.process.try_wait(), Ok(None)).then_some(worker)
    }

    /// Runs a job. `time` counts from now and includes the start of a process, if one is needed.
    /// Dropping the future ends the process, and with it the job.
    pub async fn run(
        self: &Arc<Self>,
        place: Place,
        head: &[u8],
        files: &[Data],
        time: Duration,
        started: impl FnOnce(Start),
    ) -> Result<Reply, Fault> {
        let memory = place.memory();
        let mut running = Running {
            pool: Arc::clone(self),
            worker: None,
            place: Some(place),
        };
        // The process that has the job.
        let id = AtomicU32::new(0);
        let exchange = async {
            // One that waits has the limit of a share.
            let waited = if memory == self.places.portion.share {
                self.take().await
            } else {
                None
            };
            let start = if waited.is_some() {
                Start::Warm
            } else {
                Start::Launch
            };
            let worker = match waited {
                Some(worker) => worker,
                None => self.launch(memory).map_err(|error| self.failed(&error))?,
            };
            let worker = running.worker.insert(worker);
            if start == Start::Launch {
                let ready = worker.ready().await;
                self.remember(Ok(ready.map_err(|error| self.failed(&error))?));
            }
            started(start);
            id.store(worker.process.id().unwrap_or(0), Ordering::Relaxed);
            let sent = worker.send(head, files).await;
            let reply = match sent {
                Ok(()) => worker.receive(&self.spool, self.program.output).await,
                Err(error) => Err(error),
            };
            reply.map_err(|error| match error.kind() {
                io::ErrorKind::FileTooLarge => Fault::TooLarge,
                _ if is_full(&error) => Fault::NoRoom,
                _ => Fault::Ended,
            })
        };
        let too_large = async {
            loop {
                tokio::time::sleep(LOOK).await;
                if held(id.load(Ordering::Relaxed)).is_some_and(|held| held > memory) {
                    return Err(Fault::OutOfMemory);
                }
            }
        };
        let either = async {
            tokio::select! {
                result = exchange => result,
                fault = too_large => fault,
            }
        };
        let result = tokio::time::timeout(time.min(self.program.time), either)
            .await
            .unwrap_or(Err(Fault::TimedOut));
        match result {
            Ok(reply) => {
                let _ = running.end(Duration::ZERO).await;
                Ok(reply)
            }
            Err(Fault::Ended) => {
                let complaint = running.worker.as_mut().map(|worker| {
                    std::mem::replace(&mut worker.complaint, tokio::spawn(async { String::new() }))
                });
                let status = running.end(Duration::from_secs(1)).await;
                let complaint = match complaint {
                    Some(complaint) => complaint.await.unwrap_or_default(),
                    None => String::new(),
                };
                Err(status.map_or(Fault::Ended, |status| {
                    let fault = cause(self.program.argument, status, &complaint);
                    if fault == Fault::Ended && status.signal().is_some() {
                        self.crashed.store(true, Ordering::Relaxed);
                    }
                    fault
                }))
            }
            Err(fault) => {
                let _ = running.end(Duration::ZERO).await;
                Err(fault)
            }
        }
    }
}

/// The memory that only this process holds, in bytes. Files that it reads are not counted: the
/// system can take that memory back.
///
/// Not from `statm`, which counts in pages: how large they are, a kernel before 6.4 only says in a
/// file that `sandbox::hide` closes.
fn held(id: u32) -> Option<u64> {
    // Zero while there is no process yet: then there is no such file either.
    let text = std::fs::read_to_string(format!("/proc/{id}/status")).ok()?;
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix("RssAnon:"))?;
    let kilobytes: u64 = line.trim().strip_suffix(" kB")?.parse().ok()?;
    Some(kilobytes << 10)
}

/// Takes in what a worker complains about, the start of it, so that it never has to wait.
async fn listen(mut from: ChildStderr) -> String {
    let mut start = Vec::new();
    let _ = (&mut from)
        .take(LARGEST_COMPLAINT)
        .read_to_end(&mut start)
        .await;
    let _ = tokio::io::copy(&mut from, &mut tokio::io::sink()).await;
    String::from_utf8_lossy(&start).into_owned()
}

/// Why a worker ended. Of its complaint only the place in the source goes to the log: the rest may
/// be text of the document.
fn cause(name: &str, status: ExitStatus, complaint: &str) -> Fault {
    if let Some(place) = fault_in(complaint) {
        eprintln!("pdf-everything: {name} has a fault at {place}");
    }
    if complaint.contains("memory allocation of ") {
        return Fault::OutOfMemory;
    }
    match status.signal() {
        // The system takes memory back.
        Some(9) => Fault::OutOfMemory,
        // It used all of its processor time.
        Some(24) => Fault::TimedOut,
        _ => Fault::Ended,
    }
}

/// `src/x.rs:1:2` of `thread 'main' panicked at src/x.rs:1:2:`
fn fault_in(complaint: &str) -> Option<&str> {
    let place = complaint.split("panicked at ").nth(1)?.lines().next()?;
    let place = place.trim_end_matches(':');
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"/._-:".contains(&byte);
    (place.contains(".rs:") && place.len() < 200 && place.bytes().all(plain)).then_some(place)
}

/// Lets the next one wait for a worker that starts.
struct Claim<'a>(&'a AtomicBool);

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_place_of_a_fault_is_logged() {
        let said = "\nthread 'main' (7) panicked at crates/a/src/b.rs:10:5:\nJane Doe owes 5\n";
        assert_eq!(fault_in(said), Some("crates/a/src/b.rs:10:5"));
        for other in ["Jane Doe", "panicked at Jane Doe.rs:1", ""] {
            assert_eq!(fault_in(other), None);
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn sees_the_memory_of_a_process() {
        let id = std::process::id();
        let before = held(id).unwrap();
        let more = vec![1_u8; 50 << 20];
        assert!(held(id).unwrap() - before > 45 << 20);
        drop(more);
        assert_eq!(held(0), None);
    }
}
