//! Stored files: their content on disk by checksum, and an index in SQLite. Both are as the
//! service before this one left them.

use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use isolation::data::Data;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::task::spawn_blocking;
use uuid::Uuid;

use crate::time::iso;

/// Far longer than any upload takes to store.
const STALE: Duration = Duration::from_secs(3600);

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS files (
        id TEXT PRIMARY KEY,
        sha256 TEXT NOT NULL,
        size INTEGER NOT NULL,
        mime TEXT NOT NULL,
        original_name TEXT NOT NULL,
        created_at TEXT NOT NULL,
        expires_at TEXT NOT NULL,
        path TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_files_sha ON files(sha256);
    CREATE INDEX IF NOT EXISTS idx_files_expires ON files(expires_at);
    CREATE TABLE IF NOT EXISTS pending_unlinks (sha256 TEXT PRIMARY KEY, path TEXT NOT NULL);
    CREATE TRIGGER IF NOT EXISTS enqueue_orphan AFTER DELETE ON files
    WHEN NOT EXISTS (SELECT 1 FROM files WHERE sha256 = OLD.sha256)
    BEGIN
        INSERT OR IGNORE INTO pending_unlinks VALUES (OLD.sha256, OLD.path);
    END;
    CREATE TRIGGER IF NOT EXISTS cancel_unlink AFTER INSERT ON files
    BEGIN
        DELETE FROM pending_unlinks WHERE sha256 = NEW.sha256;
    END;";

/// A stored file, as the public API describes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub id: String,
    pub sha256: String,
    pub size: u64,
    pub mime: String,
    pub original_name: String,
    pub created_at: String,
    pub expires_at: String,
}

/// The clock, which tests set.
pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

struct Inner {
    root: PathBuf,
    temporary: PathBuf,
    ttl: Duration,
    /// Of all content together, in bytes.
    most: u64,
    clock: Clock,
    /// Whoever holds it changes files and index together.
    index: Mutex<Connection>,
}

#[derive(Clone)]
pub struct Storage(Arc<Inner>);

fn failed(error: rusqlite::Error) -> io::Error {
    io::Error::other(error)
}

fn meta(row: &Row<'_>) -> rusqlite::Result<(Meta, String)> {
    let meta = Meta {
        id: row.get("id")?,
        sha256: row.get("sha256")?,
        size: row.get::<_, i64>("size")?.unsigned_abs(),
        mime: row.get("mime")?,
        original_name: row.get("original_name")?,
        created_at: row.get("created_at")?,
        expires_at: row.get("expires_at")?,
    };
    Ok((meta, row.get("path")?))
}

/// The size check also rejects a file that a crash cut short.
fn has_size(path: &Path, size: u64) -> bool {
    fs::metadata(path).is_ok_and(|file| file.len() == size)
}

/// Removes a temporary file that was not moved into its place.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Storage {
    /// Keeps files for `ttl`, `most` bytes of them together.
    pub fn open(root: &Path, ttl: Duration, most: u64) -> io::Result<Self> {
        Self::with_clock(root, ttl, most, Arc::new(SystemTime::now))
    }

    pub fn with_clock(root: &Path, ttl: Duration, most: u64, clock: Clock) -> io::Result<Self> {
        let root = std::path::absolute(root)?;
        let temporary = root.join(".tmp");
        let explain =
            |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", root.display()));
        fs::create_dir_all(&temporary).map_err(explain)?;
        let index = Connection::open(root.join(".metadata.sqlite")).map_err(failed)?;
        index.busy_timeout(Duration::from_secs(5)).map_err(failed)?;
        index
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(failed)?;
        index.execute_batch(SCHEMA).map_err(failed)?;
        Ok(Self(Arc::new(Inner {
            root,
            temporary,
            ttl,
            most,
            clock,
            index: Mutex::new(index),
        })))
    }

    /// Works on a thread that may wait for the disk.
    async fn with<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Inner) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let inner = Arc::clone(&self.0);
        spawn_blocking(move || work(&inner)).await?
    }

    pub async fn put(&self, data: Data, original_name: String, mime: String) -> io::Result<Meta> {
        self.with(move |inner| inner.put(&data, original_name, mime))
            .await
    }

    /// The description of a file that has not expired.
    pub async fn meta(&self, id: String) -> io::Result<Option<Meta>> {
        self.with(move |inner| Ok(inner.active(&id)?.map(|(meta, _)| meta)))
            .await
    }

    /// The same with its content, which stays whole when the file is deleted meanwhile.
    pub async fn get(&self, id: String) -> io::Result<Option<(Meta, Data)>> {
        self.with(move |inner| {
            let Some((meta, path)) = inner.active(&id)? else {
                return Ok(None);
            };
            let file = match File::open(inner.root.join(path)) {
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
                file => file?,
            };
            let size = file.metadata()?.len();
            if size != meta.size {
                return Err(io::Error::other(format!(
                    "Stored file {id} has {size} bytes, expected {}",
                    meta.size
                )));
            }
            Ok(Some((meta, Data::file(file, size))))
        })
        .await
    }

    pub async fn delete(&self, id: String) -> io::Result<bool> {
        self.with(move |inner| inner.delete(&id)).await
    }

    /// Removes what has expired, and returns how many files that were.
    pub async fn clean(&self) -> io::Result<usize> {
        self.with(Inner::clean).await
    }
}

impl Inner {
    fn index(&self) -> MutexGuard<'_, Connection> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> String {
        iso((self.clock)())
    }

    fn active(&self, id: &str) -> io::Result<Option<(Meta, String)>> {
        self.index()
            .query_row(
                "SELECT * FROM files WHERE id = ? AND expires_at > ?",
                [id, &self.now()],
                meta,
            )
            .optional()
            .map_err(failed)
    }

    /// Hashes and writes before the index is held, so that nobody waits for a large file.
    fn put(&self, data: &Data, original_name: String, mime: String) -> io::Result<Meta> {
        let mut hash = Sha256::new();
        data.each(|part| {
            hash.update(part);
            Ok(())
        })?;
        let sha256: String = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let relative = format!("{}/{sha256}", &sha256[..2]);
        let path = self.root.join(&relative);
        let temporary = Temporary(self.temporary.join(Uuid::new_v4().to_string()));
        let write = || {
            let mut file = File::create_new(&temporary.0)?;
            data.each(|part| file.write_all(part))
        };

        let mut there = has_size(&path, data.size());
        if !there {
            write()?;
        }
        let index = self.index();
        if there && !has_size(&path, data.size()) {
            // It was deleted meanwhile.
            there = false;
            write()?;
        }
        if !there {
            // Content that several files share counts once.
            let stored: i64 = index
                .query_row(
                    "SELECT COALESCE(SUM(size), 0) FROM
                     (SELECT MAX(size) AS size FROM files GROUP BY sha256)",
                    [],
                    |row| row.get(0),
                )
                .map_err(failed)?;
            if stored.unsigned_abs() + data.size() > self.most {
                return Err(ErrorKind::QuotaExceeded.into());
            }
            if let Some(directory) = path.parent() {
                fs::create_dir_all(directory)?;
            }
            fs::rename(&temporary.0, &path)?;
        }
        let now = (self.clock)();
        let meta = Meta {
            id: Uuid::new_v4().to_string(),
            sha256,
            size: data.size(),
            mime,
            original_name,
            created_at: iso(now),
            expires_at: iso(now + self.ttl),
        };
        index
            .execute(
                "INSERT INTO files
                 (id, sha256, size, mime, original_name, created_at, expires_at, path)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    meta.id,
                    meta.sha256,
                    meta.size.cast_signed(),
                    meta.mime,
                    meta.original_name,
                    meta.created_at,
                    meta.expires_at,
                    relative
                ],
            )
            .map_err(failed)?;
        Ok(meta)
    }

    fn delete(&self, id: &str) -> io::Result<bool> {
        let index = self.index();
        let sha256: Option<String> = index
            .query_row(
                "DELETE FROM files WHERE id = ? RETURNING sha256",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(failed)?;
        let Some(sha256) = sha256 else {
            return Ok(false);
        };
        let path: Option<String> = index
            .query_row(
                "SELECT path FROM pending_unlinks WHERE sha256 = ?",
                [&sha256],
                |row| row.get(0),
            )
            .optional()
            .map_err(failed)?;
        if let Some(path) = path {
            self.unlink(&index, &sha256, &path)?;
        }
        Ok(true)
    }

    /// Removes content that no file refers to. The index notes it in the same step in which the
    /// last file goes, so it is tried again after a restart or an error of the disk.
    fn unlink(&self, index: &Connection, sha256: &str, path: &str) -> io::Result<()> {
        match fs::remove_file(self.root.join(path)) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                eprintln!("pdf-everything: file removal failed, will retry: {error}");
                Ok(())
            }
            _ => index
                .execute("DELETE FROM pending_unlinks WHERE sha256 = ?", [sha256])
                .map(drop)
                .map_err(failed),
        }
    }

    /// What a crash left behind, by age: another process may still write here during a restart.
    fn remove_stale(&self) -> io::Result<()> {
        for entry in fs::read_dir(&self.temporary)? {
            let entry = entry?;
            let old = entry
                .metadata()
                .and_then(|file| file.modified())
                .is_ok_and(|time| {
                    (self.clock)()
                        .duration_since(time)
                        .is_ok_and(|age| age > STALE)
                });
            if old {
                let _ = fs::remove_file(entry.path());
            }
        }
        Ok(())
    }

    fn clean(&self) -> io::Result<usize> {
        if let Err(error) = self.remove_stale() {
            eprintln!("pdf-everything: temporary files were not cleaned up: {error}");
        }
        let index = self.index();
        let expired = index
            .execute("DELETE FROM files WHERE expires_at <= ?", [self.now()])
            .map_err(failed)?;
        let pending: Vec<(String, String)> = index
            .prepare("SELECT sha256, path FROM pending_unlinks")
            .and_then(|mut all| {
                all.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect()
            })
            .map_err(failed)?;
        for (sha256, path) in pending {
            self.unlink(&index, &sha256, &path)?;
        }
        Ok(expired)
    }
}
