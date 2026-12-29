//! Settings, all from the environment. The names shared with pdf-core-worker mean the same here.

use std::path::PathBuf;
use std::time::Duration;

use crate::operations::Paths;
use crate::pool::Limits;
use crate::worker;

const MIB: u64 = 1 << 20;

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub api_token: Option<String>,
    pub max_request_bytes: usize,
    pub max_active_operations: usize,
    pub limits: Limits,
    pub paths: Paths,
}

fn text(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn positive(name: &str) -> Option<u64> {
    text(name)?.parse().ok().filter(|value| *value > 0)
}

/// The memory of this process and its workers together, where something limits it.
fn available_memory() -> Option<u64> {
    if let Some(mebibytes) = positive("AWS_LAMBDA_FUNCTION_MEMORY_SIZE") {
        return Some(mebibytes * MIB);
    }
    std::fs::read_to_string("/sys/fs/cgroup/memory.max")
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// What one operation may use of it: the rest is for the listening process.
fn memory_per_operation(available: Option<u64>, active: u64) -> u64 {
    available.map_or(1024 * MIB, |bytes| {
        (bytes.saturating_sub(64 * MIB) / active.max(1)).clamp(128 * MIB, 2048 * MIB)
    })
}

pub fn paths() -> Paths {
    let path = |name, default: &str| text(name).map_or_else(|| default.into(), PathBuf::from);
    Paths {
        fonts: path(worker::FONTS, "/fonts"),
        pdfium: path(worker::PDFIUM, "/usr/local/lib/libpdfium.so"),
    }
}

/// The limit a worker process is started with.
pub fn worker_memory() -> u64 {
    positive(worker::MEMORY).unwrap_or(1024 * MIB)
}

impl Config {
    pub fn from_env() -> Self {
        let active = positive("MAX_ACTIVE_OPERATIONS").unwrap_or(2);
        Self {
            port: text("PORT")
                .and_then(|port| port.parse().ok())
                .unwrap_or(8020),
            api_token: text("WORKER_API_TOKEN"),
            max_request_bytes: positive("MAX_REQUEST_BYTES").unwrap_or(150 * MIB) as usize,
            max_active_operations: active as usize,
            limits: Limits {
                // Before the public API gives up, after 120 seconds.
                time: Duration::from_millis(positive("OPERATION_TIMEOUT_MS").unwrap_or(110_000)),
                memory: positive("MAX_OPERATION_MEMORY_BYTES")
                    .unwrap_or_else(|| memory_per_operation(available_memory(), active)),
                output: positive("MAX_OUTPUT_BYTES").unwrap_or(256 * MIB) as usize,
            },
            paths: paths(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_the_memory_out() {
        assert_eq!(memory_per_operation(None, 2), 1024 * MIB);
        assert_eq!(memory_per_operation(Some(2048 * MIB), 2), 992 * MIB);
        assert_eq!(memory_per_operation(Some(256 * MIB), 2), 128 * MIB);
        assert_eq!(memory_per_operation(Some(1 << 40), 2), 2048 * MIB);
    }
}
