//! Bytes on their way through the process that listens: uploads, jobs and results.
//!
//! Little is kept in memory, the rest in files that have no name and so are gone with the last
//! handle, also after a crash. Both have a total that all requests share. So neither a large
//! document nor many slow clients can fill the memory.

use std::fs::File;
use std::future::poll_fn;
use std::io::{self, Read};
use std::ops::Range;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll, ready};

use bytes::{Bytes, BytesMut};
use tokio::task::{JoinHandle, spawn_blocking};

/// The most of one request that stays in memory.
const SMALL: usize = 1 << 20;
/// The most of all requests that stays in memory; more goes to files however small it is.
const ALL_SMALL: u64 = 64 << 20;
/// How much is read or written at once. A multiple of three, so that parts can become Base64 one by
/// one.
pub const CHUNK: usize = 258 * 1024;

/// Where data waits.
pub struct Spool {
    /// Without a directory everything stays in memory.
    directory: Option<PathBuf>,
    memory_left: AtomicU64,
    files_left: AtomicU64,
}

fn take(left: &AtomicU64, size: u64) -> bool {
    left.try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
        left.checked_sub(size)
    })
    .is_ok()
}

/// What some data counts for in the totals, until nobody holds it.
struct Share {
    spool: Arc<Spool>,
    memory: u64,
    files: u64,
}

impl Drop for Share {
    fn drop(&mut self) {
        self.spool
            .memory_left
            .fetch_add(self.memory, Ordering::AcqRel);
        self.spool
            .files_left
            .fetch_add(self.files, Ordering::AcqRel);
    }
}

impl Spool {
    /// Files in a directory, `most` bytes of them together.
    pub fn new(directory: PathBuf, most: u64) -> Arc<Self> {
        Arc::new(Self {
            directory: Some(directory),
            memory_left: AtomicU64::new(ALL_SMALL),
            files_left: AtomicU64::new(most),
        })
    }

    /// For a service that has no disk and little to do at once, such as a Lambda function.
    pub fn in_memory() -> Arc<Self> {
        Arc::new(Self {
            directory: None,
            memory_left: AtomicU64::new(0),
            files_left: AtomicU64::new(0),
        })
    }

    pub fn writer(self: &Arc<Self>) -> Writer {
        Writer {
            share: Share {
                spool: Arc::clone(self),
                memory: 0,
                files: 0,
            },
            held: BytesMut::new(),
            file: None,
            size: 0,
        }
    }

    /// Whether files can be written, which is better known at the start.
    pub fn check(&self) -> io::Result<()> {
        match &self.directory {
            Some(directory) => tempfile::tempfile_in(directory).map(drop),
            None => Ok(()),
        }
    }
}

/// Whether an error says that there is no room now, for this data or at all.
pub fn is_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

/// Takes data in as it comes.
pub struct Writer {
    share: Share,
    /// All of it, or what is not in the file yet.
    held: BytesMut,
    file: Option<Arc<File>>,
    size: u64,
}

impl Writer {
    pub fn size(&self) -> u64 {
        self.size
    }

    pub async fn push(&mut self, part: &[u8]) -> io::Result<()> {
        self.size += part.len() as u64;
        self.held.extend_from_slice(part);
        if self.share.spool.directory.is_none() {
            return Ok(());
        }
        if self.file.is_none() {
            if self.held.len() <= SMALL && take(&self.share.spool.memory_left, part.len() as u64) {
                self.share.memory += part.len() as u64;
                return Ok(());
            }
            self.write().await?;
            let memory = std::mem::take(&mut self.share.memory);
            self.share
                .spool
                .memory_left
                .fetch_add(memory, Ordering::AcqRel);
        } else if self.held.len() >= CHUNK {
            self.write().await?;
        }
        Ok(())
    }

    /// Moves what is held to the file.
    async fn write(&mut self) -> io::Result<()> {
        let part = self.held.split().freeze();
        let at = self.share.files;
        if !take(&self.share.spool.files_left, part.len() as u64) {
            return Err(io::ErrorKind::QuotaExceeded.into());
        }
        self.share.files += part.len() as u64;
        let (file, spool) = (self.file.take(), Arc::clone(&self.share.spool));
        let file = spawn_blocking(move || -> io::Result<Arc<File>> {
            let file = match (file, &spool.directory) {
                (Some(file), _) => file,
                (None, Some(directory)) => Arc::new(tempfile::tempfile_in(directory)?),
                (None, None) => return Err(io::ErrorKind::Unsupported.into()),
            };
            file.write_all_at(&part, at)?;
            Ok(file)
        })
        .await??;
        self.file = Some(file);
        Ok(())
    }

    pub async fn finish(mut self) -> io::Result<Data> {
        if self.file.is_some() && !self.held.is_empty() {
            self.write().await?;
        }
        let content = match self.file {
            Some(file) => Content::File(file),
            None => Content::Memory(self.held.freeze()),
        };
        Ok(Data {
            content,
            size: self.size,
            _share: Some(Arc::new(self.share)),
        })
    }
}

#[derive(Clone)]
enum Content {
    Memory(Bytes),
    File(Arc<File>),
}

/// Data that has arrived. A copy is another handle.
#[derive(Clone)]
pub struct Data {
    content: Content,
    size: u64,
    _share: Option<Arc<Share>>,
}

impl From<Bytes> for Data {
    fn from(bytes: Bytes) -> Self {
        Self {
            size: bytes.len() as u64,
            content: Content::Memory(bytes),
            _share: None,
        }
    }
}

impl From<Vec<u8>> for Data {
    fn from(bytes: Vec<u8>) -> Self {
        Bytes::from(bytes).into()
    }
}

impl From<String> for Data {
    fn from(text: String) -> Self {
        Bytes::from(text).into()
    }
}

impl From<&'static str> for Data {
    fn from(text: &'static str) -> Self {
        Bytes::from(text).into()
    }
}

impl Data {
    /// A file that belongs to somebody else and has this size.
    pub fn file(file: File, size: u64) -> Self {
        Self {
            content: Content::File(Arc::new(file)),
            size,
            _share: None,
        }
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    /// Reads it on a thread that may wait.
    pub fn reader(&self) -> Reader {
        Reader {
            data: self.clone(),
            at: 0,
        }
    }

    /// All of it at once, for data that is known to be small, or on a thread that may wait.
    pub fn read(&self) -> io::Result<Bytes> {
        if let Content::Memory(bytes) = &self.content {
            return Ok(bytes.clone());
        }
        let mut all = Vec::with_capacity(self.size as usize);
        self.reader().read_to_end(&mut all)?;
        Ok(all.into())
    }

    /// Hands it over part by part, on a thread that may wait.
    pub fn each(&self, mut take: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let mut reader = self.reader();
        let mut part = vec![0; CHUNK];
        loop {
            match reader.read(&mut part)? {
                0 => return Ok(()),
                count => take(&part[..count])?,
            }
        }
    }

    pub fn chunks(&self) -> Chunks {
        self.range(0..self.size)
    }

    pub fn range(&self, range: Range<u64>) -> Chunks {
        Chunks {
            data: self.clone(),
            part: CHUNK,
            at: range.start,
            end: range.end.min(self.size),
            next: None,
        }
    }
}

impl std::fmt::Debug for Data {
    /// Never what is in it.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.size)
    }
}

pub struct Reader {
    data: Data,
    at: u64,
}

impl Read for Reader {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let count = match &self.data.content {
            Content::Memory(bytes) => (&bytes[self.at as usize..]).read(to)?,
            Content::File(file) => file.read_at(to, self.at)?,
        };
        self.at += count as u64;
        Ok(count)
    }
}

/// Data in parts, for whoever takes it at his own speed.
pub struct Chunks {
    data: Data,
    part: usize,
    at: u64,
    end: u64,
    next: Option<JoinHandle<io::Result<Bytes>>>,
}

impl Chunks {
    /// Smaller parts, for who has many of these at once.
    #[must_use]
    pub fn in_parts_of(mut self, size: usize) -> Self {
        self.part = size;
        self
    }

    pub fn left(&self) -> u64 {
        self.end.saturating_sub(self.at)
    }

    pub fn poll_next(&mut self, context: &mut Context<'_>) -> Poll<Option<io::Result<Bytes>>> {
        if self.left() == 0 {
            return Poll::Ready(None);
        }
        let size = self.left().min(self.part as u64) as usize;
        let part = match &self.data.content {
            Content::Memory(bytes) => bytes.slice(self.at as usize..self.at as usize + size),
            Content::File(file) => {
                let (file, at) = (file, self.at);
                let next = self.next.get_or_insert_with(|| {
                    let file = Arc::clone(file);
                    spawn_blocking(move || {
                        let mut part = vec![0; size];
                        file.read_exact_at(&mut part, at)?;
                        Ok(part.into())
                    })
                });
                let read = ready!(std::pin::Pin::new(next).poll(context));
                self.next = None;
                match read.map_err(io::Error::from).flatten() {
                    Ok(part) => part,
                    Err(error) => return Poll::Ready(Some(Err(error))),
                }
            }
        };
        self.at += size as u64;
        Poll::Ready(Some(Ok(part)))
    }

    pub async fn next(&mut self) -> Option<io::Result<Bytes>> {
        poll_fn(|context| self.poll_next(context)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn collect(mut chunks: Chunks) -> Vec<u8> {
        let mut all = Vec::new();
        while let Some(part) = chunks.next().await {
            all.extend_from_slice(&part.unwrap());
        }
        all
    }

    #[tokio::test]
    async fn keeps_little_in_memory_and_much_in_files() {
        let directory = tempfile::tempdir().unwrap();
        let spool = Spool::new(directory.path().to_owned(), 10 << 20);
        let all: Vec<u8> = (0..3_000_000_u32).map(|n| (n % 251) as u8).collect();
        for (size, in_file) in [
            (0, false),
            (SMALL, false),
            (SMALL + 1, true),
            (3_000_000, true),
        ] {
            let mut writer = spool.writer();
            for part in all[..size].chunks(70_001) {
                writer.push(part).await.unwrap();
            }
            let data = writer.finish().await.unwrap();
            assert_eq!(matches!(data.content, Content::File(_)), in_file);
            assert_eq!(data.size(), size as u64);
            assert!(collect(data.chunks()).await == all[..size]);
            assert!(data.read().unwrap() == all[..size]);
            if size > 10 {
                assert_eq!(collect(data.range(3..10)).await, all[3..10]);
            }
            // Nobody can find the file.
            assert_eq!(directory.path().read_dir().unwrap().count(), 0);
        }
        assert_eq!(spool.files_left.load(Ordering::Relaxed), 10 << 20);
        assert_eq!(spool.memory_left.load(Ordering::Relaxed), ALL_SMALL);
    }

    #[tokio::test]
    async fn has_a_total_for_all() {
        let directory = tempfile::tempdir().unwrap();
        let spool = Spool::new(directory.path().to_owned(), 5 << 20);
        let part = vec![1; 4 << 20];
        let mut one = spool.writer();
        one.push(&part).await.unwrap();
        let kept = one.finish().await.unwrap();
        let mut other = spool.writer();
        assert!(is_full(&other.push(&part).await.unwrap_err()));
        drop((kept, other));
        let mut later = spool.writer();
        later.push(&part).await.unwrap();

        // Many small ones do not fill the memory either.
        let spool = Spool::new(directory.path().to_owned(), 1 << 30);
        let mut waiting = Vec::new();
        for _ in 0..200 {
            let mut writer = spool.writer();
            writer.push(&part[..SMALL / 2]).await.unwrap();
            waiting.push(writer.finish().await.unwrap());
        }
        let in_memory = waiting
            .iter()
            .filter(|data| matches!(data.content, Content::Memory(_)))
            .count();
        assert_eq!(in_memory, 128);
    }
}
