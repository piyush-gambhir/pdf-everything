//! The process that handles a job: it reads one from its standard input, writes the reply to its
//! standard output, and ends.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::sandbox::{self, Limits, Policy, Protection, Threads};

/// The settings a worker starts with, in its environment.
pub const SETTINGS: &str = "WORKER_SETTINGS";

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub memory: u64,
    /// The most that a job of this kind can have, should it be tried again with more.
    pub most: u64,
    pub cpu_seconds: u64,
    pub policy: Policy,
    /// The process that started it.
    pub parent: u32,
}

/// The first frame a worker writes: it can take a job, or why not.
pub type Ready = Result<Protection, String>;

pub fn write_frame(to: &mut impl Write, data: &[u8]) -> io::Result<()> {
    let length = u32::try_from(data.len()).map_err(|_| io::Error::other("a frame is too long"))?;
    to.write_all(&length.to_be_bytes())?;
    to.write_all(data)
}

pub fn read_frame(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let mut data = vec![0; u32::from_be_bytes(length) as usize];
    from.read_exact(&mut data)?;
    Ok(data)
}

/// A job or a reply: a short head that says what the files are, and the files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub head: Vec<u8>,
    pub files: Vec<Vec<u8>>,
}

fn write_message(to: &mut impl Write, message: &Message) -> io::Result<()> {
    let count = u32::try_from(message.files.len()).map_err(io::Error::other)?;
    to.write_all(&count.to_be_bytes())?;
    write_frame(to, &message.head)?;
    for file in &message.files {
        write_frame(to, file)?;
    }
    to.flush()
}

fn read_message(from: &mut impl Read) -> io::Result<Message> {
    let mut count = [0; 4];
    from.read_exact(&mut count)?;
    Ok(Message {
        head: read_frame(from)?,
        files: (0..u32::from_be_bytes(count))
            .map(|_| read_frame(from))
            .collect::<io::Result<_>>()?,
    })
}

/// The life of a worker process. `open` gets what it needs from the file system, `run` does the
/// job when neither files nor anything else can be reached any more.
pub fn serve<T>(
    threads: Threads,
    open: impl FnOnce(&Settings) -> io::Result<T>,
    run: impl FnOnce(T, Message) -> io::Result<Message>,
) -> io::Result<()> {
    live(threads, open, run, sandbox::lock)
}

/// The same on a system that has none of the locks, for tests.
#[doc(hidden)]
pub fn serve_unlocked<T>(
    open: impl FnOnce(&Settings) -> io::Result<T>,
    run: impl FnOnce(T, Message) -> io::Result<Message>,
) -> io::Result<()> {
    live(Threads::One, open, run, |protection, _| protection)
}

fn live<T>(
    threads: Threads,
    open: impl FnOnce(&Settings) -> io::Result<T>,
    run: impl FnOnce(T, Message) -> io::Result<Message>,
    lock: impl FnOnce(Protection, Threads) -> Protection,
) -> io::Result<()> {
    let settings: Settings = std::env::var(SETTINGS)
        .map_err(io::Error::other)
        .and_then(|text| Ok(serde_json::from_str(&text)?))?;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let limits = Limits {
        memory: settings.memory,
        cpu_seconds: settings.cpu_seconds,
    };
    let started = sandbox::limit(limits, threads, Some(settings.parent)).and_then(|protection| {
        let tools = open(&settings)?;
        let protection = lock(protection, threads);
        if protection.meets(settings.policy) {
            Ok((tools, protection))
        } else {
            Err(io::Error::other(format!(
                "this system cannot lock a worker down: {}",
                serde_json::to_string(&protection)?
            )))
        }
    });
    let (tools, ready): (_, Ready) = match started {
        Ok((tools, protection)) => (Some(tools), Ok(protection)),
        Err(error) => (None, Err(error.to_string())),
    };
    write_frame(&mut output, &serde_json::to_vec(&ready)?)?;
    output.flush()?;
    let Some(tools) = tools else { return Ok(()) };
    let job = match read_message(&mut input) {
        // It was not needed.
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
        job => job?,
    };
    #[cfg(feature = "crash-test")]
    if job.files.iter().any(|file| {
        let words = b"crash this worker";
        file.windows(words.len()).any(|part| part == words)
    }) {
        std::process::abort();
    }
    write_message(&mut output, &run(tools, job)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_back() {
        let message = Message {
            head: b"head".to_vec(),
            files: vec![b"abc".to_vec(), Vec::new()],
        };
        let mut data = Vec::new();
        write_message(&mut data, &message).unwrap();
        let mut input = data.as_slice();
        assert_eq!(read_message(&mut input).unwrap(), message);
        assert!(read_message(&mut input).is_err());
    }
}
