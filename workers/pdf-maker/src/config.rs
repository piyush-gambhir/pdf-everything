//! Settings, all from the environment. The names shared with pdf-worker mean the same here.

use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub api_token: Option<String>,
    pub max_request_bytes: usize,
    pub max_active_renders: usize,
    pub log_renders: bool,
    pub limits: Limits,
    pub fonts: PathBuf,
    /// Where documents go that need a browser: the base address of a pdf-worker.
    pub browser_url: Option<String>,
    pub browser_token: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_pages: usize,
    pub max_output_bytes: usize,
    pub deadline: Duration,
    /// The memory one document may use, in bytes.
    pub memory: u64,
}

const MIB: u64 = 1 << 20;

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_pages: 200,
            max_output_bytes: 25 * 1024 * 1024,
            deadline: Duration::from_secs(50),
            memory: 512 * MIB,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: 8010,
            api_token: None,
            max_request_bytes: 5 * 1024 * 1024,
            max_active_renders: 4,
            log_renders: true,
            limits: Limits::default(),
            fonts: PathBuf::from("/fonts"),
            browser_url: None,
            browser_token: None,
        }
    }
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

/// The memory this process and its workers may use together, where something limits it.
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

/// What one document may use of it: the rest is for the listening process and the system.
fn memory_per_document(available: Option<u64>) -> u64 {
    available.map_or(512 * MIB, |bytes| {
        bytes.saturating_sub(48 * MIB).clamp(96 * MIB, 1024 * MIB)
    })
}

impl Config {
    pub fn from_env() -> Self {
        let defaults = Self::default();
        let size =
            |name: &str, default: usize| positive(name).map_or(default, |value| value as usize);
        let off = |value: &str| {
            ["0", "false", "off", "no"]
                .iter()
                .any(|word| value.eq_ignore_ascii_case(word))
        };
        Self {
            port: positive("PORT")
                .and_then(|port| u16::try_from(port).ok())
                .unwrap_or(defaults.port),
            api_token: text("API_TOKEN"),
            max_request_bytes: size("MAX_REQUEST_BYTES", defaults.max_request_bytes),
            max_active_renders: size("MAX_ACTIVE_RENDERS", defaults.max_active_renders),
            log_renders: !text("RENDER_TIMING_LOG").is_some_and(|value| off(&value)),
            limits: Limits {
                max_pages: size("MAX_PDF_PAGES", defaults.limits.max_pages),
                max_output_bytes: size("MAX_PDF_BYTES", defaults.limits.max_output_bytes),
                deadline: positive("RENDER_DEADLINE_MS")
                    .map_or(defaults.limits.deadline, Duration::from_millis),
                memory: positive("MAX_RENDER_MEMORY_BYTES")
                    .unwrap_or_else(|| memory_per_document(available_memory())),
            },
            fonts: text("FONTS_DIR").map_or(defaults.fonts, PathBuf::from),
            browser_url: text("BROWSER_WORKER_URL").map(|url| url.trim_end_matches('/').to_owned()),
            browser_token: text("BROWSER_WORKER_TOKEN"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_room_beside_a_document() {
        assert_eq!(memory_per_document(None), 512 * MIB);
        assert_eq!(memory_per_document(Some(256 * MIB)), 208 * MIB);
        assert_eq!(memory_per_document(Some(128 * MIB)), 96 * MIB);
        assert_eq!(memory_per_document(Some(4096 * MIB)), 1024 * MIB);
    }
}
