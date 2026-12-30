//! Stored files and their index: the tests that the storage of the service before this one had,
//! with the same clock and directory tricks, and one with its database.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use isolation::data::Data;
use pdf_everything::storage::{Meta, Storage};
use tempfile::TempDir;

const HOUR: Duration = Duration::from_secs(3600);
const MOST: u64 = 100 << 20;
const INPUT: &[u8] = b"shared PDF bytes";

struct Fixture {
    root: TempDir,
    now: Arc<Mutex<SystemTime>>,
    storage: Storage,
}

impl Fixture {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let now = Arc::new(Mutex::new(SystemTime::now()));
        let storage = open(root.path(), &now);
        Self { root, now, storage }
    }

    fn restart(&mut self) {
        self.storage = open(self.root.path(), &self.now);
    }

    fn pass(&self, time: Duration) {
        *self.now.lock().unwrap() += time;
    }

    async fn put(&self, content: &[u8]) -> Meta {
        self.try_put(content).await.unwrap()
    }

    async fn try_put(&self, content: &[u8]) -> std::io::Result<Meta> {
        let data = Data::from(content.to_vec());
        self.storage
            .put(data, "input.pdf".into(), "application/pdf".into())
            .await
    }

    async fn content(&self, file: &Meta) -> Option<Vec<u8>> {
        let (meta, data) = self.storage.get(file.id.clone()).await.unwrap()?;
        assert_eq!(&meta, file);
        Some(data.read().unwrap().to_vec())
    }

    async fn delete(&self, file: &Meta) -> bool {
        self.storage.delete(file.id.clone()).await.unwrap()
    }

    fn path(&self, file: &Meta) -> PathBuf {
        self.root.path().join(&file.sha256[..2]).join(&file.sha256)
    }

    fn temporary(&self) -> Vec<String> {
        fs::read_dir(self.root.path().join(".tmp"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

fn open(root: &Path, now: &Arc<Mutex<SystemTime>>) -> Storage {
    let now = Arc::clone(now);
    Storage::with_clock(root, HOUR, MOST, Arc::new(move || *now.lock().unwrap())).unwrap()
}

#[tokio::test]
async fn stops_serving_content_and_metadata_exactly_at_expiry() {
    let here = Fixture::new();
    let file = here.put(INPUT).await;
    assert_eq!(here.content(&file).await.unwrap(), INPUT);
    here.pass(HOUR - Duration::from_millis(1));
    assert!(here.content(&file).await.is_some());
    here.pass(Duration::from_millis(1));
    assert!(here.content(&file).await.is_none());
    assert!(here.storage.meta(file.id).await.unwrap().is_none());
}

#[tokio::test]
async fn keeps_shared_bytes_until_the_final_reference_expires() {
    let here = Fixture::new();
    let first = here.put(INPUT).await;
    here.pass(HOUR / 2);
    let second = here.put(INPUT).await;
    here.pass(HOUR / 2);
    assert_eq!(here.storage.clean().await.unwrap(), 1);
    assert_eq!(here.content(&second).await.unwrap(), INPUT);
    here.pass(HOUR / 2);
    assert_eq!(here.storage.clean().await.unwrap(), 1);
    assert!(!here.path(&first).exists());
}

/// Removal that fails is tried again after a restart, unless the bytes are shared again.
#[tokio::test]
async fn retries_a_failed_removal_after_a_restart() {
    for by_expiry in [false, true] {
        let mut here = Fixture::new();
        let first = here.put(INPUT).await;
        let other = here.put(b"other").await;
        for file in [&first, &other] {
            // A directory cannot be removed as a file.
            fs::remove_file(here.path(file)).unwrap();
            fs::create_dir(here.path(file)).unwrap();
        }
        if by_expiry {
            here.pass(HOUR);
            assert_eq!(here.storage.clean().await.unwrap(), 2);
        } else {
            assert!(here.delete(&first).await && here.delete(&other).await);
        }
        assert!(here.content(&first).await.is_none());
        for file in [&first, &other] {
            fs::remove_dir(here.path(file)).unwrap();
            fs::write(here.path(file), INPUT).unwrap();
        }
        here.restart();
        let replacement = here.put(INPUT).await;
        assert_eq!(here.storage.clean().await.unwrap(), 0);
        assert_eq!(here.content(&replacement).await.unwrap(), INPUT);
        assert!(!here.path(&other).exists());
    }
}

#[tokio::test]
async fn finishes_small_uploads_while_a_large_one_is_stored() {
    let here = Fixture::new();
    let large = vec![0; 64 << 20];
    let storage = here.storage.clone();
    let large = tokio::spawn(async move {
        storage
            .put(large.into(), "large".into(), "x".into())
            .await
            .unwrap()
    });
    tokio::task::yield_now().await;
    let small = here.put(INPUT).await;
    assert!(here.delete(&small).await);
    assert!(!large.is_finished());
    let large = large.await.unwrap();
    assert_eq!(large.size, 64 << 20);
    let (_, data) = here.storage.get(large.id).await.unwrap().unwrap();
    assert_eq!(data.size(), 64 << 20);
}

#[tokio::test]
async fn stores_concurrent_uploads_of_the_same_bytes_once() {
    let here = Fixture::new();
    let (a, b, c) = tokio::join!(here.put(INPUT), here.put(INPUT), here.put(INPUT));
    assert!(a.id != b.id && b.id != c.id);
    for file in [&a, &b, &c] {
        assert_eq!(here.content(file).await.unwrap(), INPUT);
    }
    let directory = here.path(&a).parent().unwrap().to_owned();
    assert_eq!(fs::read_dir(directory).unwrap().count(), 1);
    assert!(here.temporary().is_empty());
}

#[tokio::test]
async fn does_not_rewrite_bytes_that_are_stored() {
    let here = Fixture::new();
    let first = here.put(INPUT).await;
    let before = fs::metadata(here.path(&first)).unwrap().ino();
    here.put(INPUT).await;
    assert_eq!(fs::metadata(here.path(&first)).unwrap().ino(), before);
}

#[tokio::test]
async fn keeps_an_upload_whose_bytes_are_deleted_at_the_same_time() {
    let here = Fixture::new();
    for _ in 0..100 {
        let first = here.put(INPUT).await;
        let (deleted, again) = tokio::join!(here.delete(&first), here.put(INPUT));
        assert!(deleted);
        assert_eq!(here.content(&again).await.unwrap(), INPUT);
        assert!(here.delete(&again).await);
    }
}

#[tokio::test]
async fn replaces_a_file_that_a_crash_cut_short() {
    let here = Fixture::new();
    let first = here.put(INPUT).await;
    fs::write(here.path(&first), "abc").unwrap();
    // A damaged file is an error, not a short answer.
    assert!(here.storage.get(first.id).await.is_err());
    let second = here.put(INPUT).await;
    assert_eq!(here.content(&second).await.unwrap(), INPUT);
}

#[tokio::test]
async fn removes_the_temporary_file_of_an_upload_that_fails() {
    let here = Fixture::new();
    let first = here.put(INPUT).await;
    let directory = here.path(&first).parent().unwrap().to_owned();
    fs::remove_dir_all(&directory).unwrap();
    fs::write(&directory, "not a directory").unwrap();
    assert!(here.try_put(INPUT).await.is_err());
    assert!(here.temporary().is_empty());
}

#[tokio::test]
async fn removes_what_a_crash_left_but_not_what_another_process_writes() {
    let here = Fixture::new();
    let temporary = here.root.path().join(".tmp");
    let old = fs::File::create(temporary.join("leftover")).unwrap();
    old.set_modified(SystemTime::now() - 2 * HOUR).unwrap();
    fs::write(temporary.join("in-progress"), "partial").unwrap();
    here.storage.clean().await.unwrap();
    assert_eq!(here.temporary(), ["in-progress"]);
}

#[tokio::test]
async fn cleans_up_several_references_without_removing_active_bytes() {
    let here = Fixture::new();
    let first = here.put(INPUT).await;
    here.put(INPUT).await;
    let other = here.put(b"distinct PDF bytes").await;
    here.pass(HOUR / 2);
    let active = here.put(INPUT).await;
    here.pass(HOUR / 2);
    assert_eq!(here.storage.clean().await.unwrap(), 3);
    assert_eq!(here.content(&active).await.unwrap(), INPUT);
    assert!(!here.path(&other).exists());
    assert!(here.path(&first).exists());
    assert_eq!(here.storage.clean().await.unwrap(), 0);
}

#[tokio::test]
async fn has_nothing_when_the_bytes_are_gone() {
    let here = Fixture::new();
    let file = here.put(INPUT).await;
    fs::remove_file(here.path(&file)).unwrap();
    assert!(here.content(&file).await.is_none());
}

#[tokio::test]
async fn has_a_limit_for_all_files_together() {
    let here = Fixture::new();
    let part = vec![1; 60 << 20];
    let first = here.put(&part).await;
    // The same content again takes no room, other content does.
    let again = here.put(&part).await;
    let other = vec![2; 60 << 20];
    let error = here.try_put(&other).await.unwrap_err();
    assert!(isolation::data::is_full(&error), "{error}");
    assert!(here.temporary().is_empty());
    assert!(here.delete(&first).await);
    assert!(here.try_put(&other).await.is_err());
    assert!(here.delete(&again).await);
    here.put(&other).await;
}
