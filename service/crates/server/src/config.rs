//! Settings, all from the environment. The names of the three services before this one still work.

use std::path::PathBuf;
use std::time::Duration;

use isolation::pool::Portion;
use isolation::sandbox::Policy;

use crate::browser::Browser;
use crate::net::CONNECTION;

const MIB: u64 = 1 << 20;

/// What the program can listen for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    /// The public API.
    Api,
    /// The internal protocol that renders HTML and Markdown.
    Render,
    /// The internal protocol of the other operations.
    Tools,
}

impl Service {
    pub const ALL: [Self; 3] = [Self::Api, Self::Render, Self::Tools];

    pub fn name(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Render => "render",
            Self::Tools => "tools",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub services: Vec<Service>,
    pub api: Api,
    pub render: Render,
    pub tools: Tools,
    pub policy: Policy,
    /// The memory of all jobs together, in bytes.
    pub budget: u64,
    /// The connections at once, on all ports.
    pub connections: usize,
    /// The memory of the container, where something limits it.
    pub memory: Option<u64>,
    /// Where large requests and results wait, in files without a name.
    pub spool: PathBuf,
    pub spool_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct Api {
    pub port: u16,
    pub storage: PathBuf,
    pub ttl: Duration,
    /// The most of stored files together, in bytes.
    pub max_stored: u64,
    /// As it was given, for the message.
    pub max_upload_mb: f64,
    pub max_json_bytes: u64,
    /// The origins that may call with credentials; any may without when there are none.
    pub origins: Vec<String>,
    pub docs: PathBuf,
}

impl Api {
    pub fn max_upload_bytes(&self) -> u64 {
        (self.max_upload_mb * MIB as f64) as u64
    }
}

#[derive(Clone, Debug)]
pub struct Render {
    pub port: u16,
    pub token: Option<String>,
    pub max_request_bytes: u64,
    pub max_active: usize,
    pub max_pages: usize,
    pub max_output_bytes: u64,
    pub time: Duration,
    /// How long the public API waits.
    pub public_time: Duration,
    /// For one document.
    pub memory: Portion,
    pub fonts: PathBuf,
    pub log: bool,
    /// Where documents go that need a browser.
    pub browser: Option<Browser>,
    pub browser_token: Option<String>,
    /// How many documents a browser has at once. Meanwhile only the
    /// document itself is kept here.
    pub max_browser: usize,
    /// The longest that a request may take whose document goes to a browser, from its start on.
    pub browser_time: Duration,
    /// The templates whose documents are drawn here. A worker reads them before it is locked up.
    pub templates: Option<PathBuf>,
    /// Also draw documents of no proven template, whose parts are accepted one by one.
    pub unproven: bool,
    /// The largest PDF that fits into an answer, where the transport limits it.
    pub largest_answer: Option<u64>,
    /// Ends the program when no worker can be started, so that something else starts it again.
    pub end_without_workers: bool,
}

#[derive(Clone, Debug)]
pub struct Tools {
    pub port: u16,
    pub token: Option<String>,
    pub max_request_bytes: u64,
    pub max_active: usize,
    pub max_output_bytes: u64,
    pub time: Duration,
    pub public_time: Duration,
    pub memory: Portion,
    pub fonts: PathBuf,
    /// The library that reads text.
    pub pdfium: PathBuf,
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

fn path(name: &str, default: &str) -> PathBuf {
    text(name).map_or_else(|| default.into(), PathBuf::from)
}

fn milliseconds(name: &str, default: u64) -> Duration {
    Duration::from_millis(positive(name).unwrap_or(default))
}

/// A size such as `8mb`, as the public API took it before.
fn size(text: &str) -> Option<u64> {
    let text = text.to_ascii_lowercase();
    let at = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let number: f64 = text[..at].parse().ok()?;
    let unit = match text[at..].trim() {
        "" | "b" => 1,
        "kb" => 1 << 10,
        "mb" => MIB,
        "gb" => 1 << 30,
        _ => return None,
    };
    Some((number * unit as f64) as u64).filter(|size| *size > 0)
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

/// How the memory of the container is divided, so that all jobs that may run at once fit into it,
/// with the processes that wait and the one that listens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shares {
    renders: usize,
    operations: usize,
    render: Portion,
    operation: Portion,
    /// For all jobs together, in bytes.
    budget: u64,
}

/// What the process that listens may need: what it keeps of requests, and buffers.
const LISTENER: u64 = 128 * MIB;
/// What a process holds that waits for a job.
const WAITING: u64 = 32 * MIB;
/// The least with which ordinary documents work.
const LEAST: u64 = 96 * MIB;

/// The connections at once, for which a sixteenth of the memory is kept.
fn connections(available: Option<u64>) -> usize {
    let available = available.unwrap_or(4096 * MIB);
    (available / 16 / CONNECTION).clamp(64, 512) as usize
}

/// Files of an operation can be a hundred times larger than a document to render, so it gets two
/// shares. When there is not enough for the usual number of jobs, there are fewer at once.
fn divide(
    available: Option<u64>,
    connections: usize,
    renders: Option<usize>,
    operations: Option<usize>,
) -> Shares {
    let (mut r, mut o) = (renders.unwrap_or(4), operations.unwrap_or(2));
    let kinds = u64::from(r > 0) + 2 * u64::from(o > 0);
    let available = available.unwrap_or(4096 * MIB);
    let left =
        available.saturating_sub(LISTENER + kinds * WAITING + connections as u64 * CONNECTION);
    let share = |r: usize, o: usize| left / (r + 2 * o).max(1) as u64;
    while share(r, o) < LEAST {
        // What was asked for by name stays.
        if renders.is_none() && r > 1 {
            r -= 1;
        } else if operations.is_none() && o > 1 {
            o -= 1;
        } else {
            break;
        }
    }
    let share = share(r, o);
    let render = share.max(LEAST);
    let operation = (2 * share).max(LEAST);
    let budget = left.max(r as u64 * render + o as u64 * operation);
    // One of the other kind can still come, whatever a job has.
    let portion = |share: u64, other: u64, others: usize| {
        let keep = other * u64::from(others > 0);
        Portion {
            share,
            most: budget.saturating_sub(keep).max(share),
            keep,
        }
    };
    Shares {
        renders: r,
        operations: o,
        render: portion(render, operation, o),
        operation: portion(operation, render, r),
        budget,
    }
}

/// A limit that was set by hand holds instead of what the container would allow.
fn by_hand(portion: Portion, name: &str, budget: &mut u64) -> Portion {
    let Some(most) = positive(name) else {
        return portion;
    };
    *budget = (*budget).max(most + portion.keep);
    Portion {
        share: portion.share.min(most),
        most,
        ..portion
    }
}

/// What the log says at the start about who may call.
pub fn token_hint(name: &str, token: Option<&str>) -> String {
    if token.is_some() {
        " Bearer token required.".to_owned()
    } else {
        format!(" No {name}: anyone who reaches it can use it.")
    }
}

impl Config {
    /// For these services. One that is alone also takes the names that its old image had and that
    /// two of them shared: `PORT` and `MAX_REQUEST_BYTES`.
    pub fn from_env(services: Vec<Service>) -> Result<Self, String> {
        let first = services.first().copied();
        let alone = |service| services.len() == 1 && first == Some(service);
        let port = |service, name: &str, default| -> Result<u16, String> {
            let given =
                text(name).or_else(|| (first == Some(service)).then(|| text("PORT")).flatten());
            given.map_or(Ok(default), |port| {
                port.parse()
                    .map_err(|_| format!("{name}: \"{port}\" is not a port."))
            })
        };
        let largest = |service, name: &str, default| {
            positive(name)
                .or_else(|| {
                    alone(service)
                        .then(|| positive("MAX_REQUEST_BYTES"))
                        .flatten()
                })
                .unwrap_or(default)
        };
        let off = |value: String| {
            ["0", "false", "off", "no"]
                .iter()
                .any(|word| value.eq_ignore_ascii_case(word))
        };
        let hours: f64 = text("FILE_TTL_HOURS").map_or(Ok(24.0), |hours| {
            hours
                .parse()
                .ok()
                .filter(|hours| *hours > 0.0 && *hours < 1e9)
                .ok_or("FILE_TTL_HOURS must be a positive number")
        })?;
        let on_lambda = text("AWS_LAMBDA_FUNCTION_MEMORY_SIZE").is_some();
        let policy = match text("SANDBOX").as_deref() {
            None if on_lambda => Policy::Limits,
            None | Some("required") => Policy::Required,
            Some("limits") => Policy::Limits,
            Some("available") => Policy::Available,
            Some(other) => {
                return Err(format!(
                    "SANDBOX must be \"required\", \"limits\" or \"available\", not \"{other}\"."
                ));
            }
        };
        let browser = match (text("BROWSER_WORKER_URL"), text("BROWSER_WORKER_FUNCTION")) {
            (Some(url), None) => Some(Browser::Url(url.trim_end_matches('/').to_owned())),
            (None, Some(function)) => Some(Browser::Function(function)),
            (None, None) => None,
            (Some(_), Some(_)) => {
                return Err(
                    "Set BROWSER_WORKER_URL or BROWSER_WORKER_FUNCTION, not both.".to_owned(),
                );
            }
        };
        let storage = path("STORAGE_DIR", "./storage");
        let has = |service| services.contains(&Service::Api) || services.contains(&service);
        let places = |service, name| {
            if has(service) {
                positive(name).map(|places| places as usize)
            } else {
                Some(0)
            }
        };
        // On AWS Lambda one request comes at a time.
        let available = available_memory();
        let connections = if on_lambda { 0 } else { connections(available) };
        let shares = divide(
            available,
            connections,
            on_lambda
                .then_some(1)
                .or_else(|| places(Service::Render, "MAX_ACTIVE_RENDERS")),
            places(Service::Tools, "MAX_ACTIVE_OPERATIONS"),
        );
        let mut budget = shares.budget;
        let render = by_hand(shares.render, "MAX_RENDER_MEMORY_BYTES", &mut budget);
        let operation = by_hand(shares.operation, "MAX_OPERATION_MEMORY_BYTES", &mut budget);
        Ok(Self {
            budget,
            connections,
            memory: available,
            api: Api {
                port: port(Service::Api, "API_PORT", 3001)?,
                ttl: Duration::from_secs_f64(hours * 3600.0),
                max_stored: positive("MAX_STORAGE_BYTES").unwrap_or(10 * 1024 * MIB),
                max_upload_mb: text("MAX_UPLOAD_MB")
                    .and_then(|size| size.parse().ok())
                    .filter(|size: &f64| size.is_finite() && *size > 0.0)
                    .unwrap_or(100.0),
                max_json_bytes: text("API_JSON_BODY_LIMIT")
                    .and_then(|limit| size(&limit))
                    .unwrap_or(8 * MIB),
                origins: text("CORS_ORIGIN")
                    .iter()
                    .flat_map(|list| list.split(','))
                    .map(|origin| origin.trim().to_owned())
                    .filter(|origin| !origin.is_empty())
                    .collect(),
                docs: path("DOCS_DIR", "/docs"),
                storage: storage.clone(),
            },
            render: Render {
                port: port(Service::Render, "RENDER_PORT", 8010)?,
                token: text("API_TOKEN"),
                max_request_bytes: largest(Service::Render, "MAX_RENDER_REQUEST_BYTES", 5 * MIB),
                max_active: shares.renders,
                max_pages: positive("MAX_PDF_PAGES").unwrap_or(200) as usize,
                max_output_bytes: positive("MAX_PDF_BYTES").unwrap_or(25 * MIB),
                time: milliseconds("RENDER_DEADLINE_MS", 30_000),
                public_time: milliseconds("PDF_RENDER_WORKER_TIMEOUT_MS", 60_000),
                memory: render,
                fonts: path("FONTS_DIR", "/fonts/render"),
                log: !text("RENDER_TIMING_LOG").is_some_and(off),
                browser,
                browser_token: text("BROWSER_WORKER_TOKEN"),
                max_browser: positive("MAX_ACTIVE_BROWSER_RENDERS").unwrap_or(4) as usize,
                browser_time: milliseconds("BROWSER_DEADLINE_MS", 55_000),
                templates: text("TEMPLATES_DIR").map(PathBuf::from),
                unproven: match text("ACCEPT_UNPROVEN_TEMPLATES").as_deref() {
                    None | Some("false") => false,
                    Some("true") => true,
                    Some(other) => {
                        return Err(format!(
                            "ACCEPT_UNPROVEN_TEMPLATES must be \"true\" or \"false\", not \"{other}\"."
                        ));
                    }
                },
                largest_answer: None,
                end_without_workers: false,
            },
            tools: Tools {
                port: port(Service::Tools, "TOOLS_PORT", 8020)?,
                token: text("WORKER_API_TOKEN"),
                max_request_bytes: largest(Service::Tools, "MAX_TOOLS_REQUEST_BYTES", 150 * MIB),
                max_active: shares.operations,
                max_output_bytes: positive("MAX_OUTPUT_BYTES").unwrap_or(256 * MIB),
                // Before the public API gives up.
                time: milliseconds("OPERATION_TIMEOUT_MS", 110_000),
                public_time: milliseconds("PDF_CORE_WORKER_TIMEOUT_MS", 120_000),
                memory: operation,
                fonts: path("STAMP_FONTS_DIR", "/fonts/stamps"),
                pdfium: path("PDFIUM_LIBRARY", "/usr/local/lib/libpdfium.so"),
            },
            policy,
            spool: text("SPOOL_DIR").map_or_else(|| storage.join(".tmp"), PathBuf::from),
            spool_bytes: positive("MAX_SPOOL_BYTES").unwrap_or(2048 * MIB),
            services,
        })
    }

    /// Whether the memory is enough for what is served. With less, ordinary documents would fail.
    pub fn check(&self) -> Result<(), String> {
        /// 1 GB as platforms count it that mean 1000 MB.
        const ALL: u64 = 950 * MIB;
        let both = [Service::Render, Service::Tools]
            .iter()
            .all(|service| self.services.contains(service));
        let all = both || self.services.contains(&Service::Api);
        match self.memory {
            Some(memory) if all && memory < ALL => Err(format!(
                "All services together need at least 1 GB of memory, and this container has {} MB.",
                memory / MIB
            )),
            _ => Ok(()),
        }
    }

    pub fn port(&self, service: Service) -> u16 {
        match service {
            Service::Api => self.api.port,
            Service::Render => self.render.port,
            Service::Tools => self.tools.port,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_jobs_together_fit_into_the_container() {
        for megabytes in [1024, 1536, 2048, 4096, 16_384] {
            let available = Some(megabytes * MIB);
            let connections = connections(available);
            let shares = divide(available, connections, None, None);
            let jobs = shares.renders as u64 * shares.render.share
                + shares.operations as u64 * shares.operation.share;
            assert!(jobs <= shares.budget);
            // One with the most, and one of each kind beside it.
            for portion in [shares.render, shares.operation] {
                assert!(portion.most + portion.keep <= shares.budget, "{shares:?}");
            }
            let all = LISTENER + 3 * WAITING + connections as u64 * CONNECTION + shares.budget;
            assert!(all <= megabytes * MIB, "{megabytes}: {shares:?}");
            assert!(shares.renders >= 1 && shares.operations >= 1);
        }
        assert_eq!(connections(Some(1024 * MIB)), 128);
        assert_eq!(connections(Some(2048 * MIB)), 256);
        let usual = divide(Some(2048 * MIB), 256, None, None);
        assert_eq!((usual.renders, usual.operations), (4, 2));
        assert_eq!(usual.render.share / MIB, 212);
        assert_eq!(usual.operation.most / MIB, 1484);
        // On AWS Lambda, which has no connections.
        let one = divide(Some(512 * MIB), 0, Some(1), Some(0));
        assert_eq!((one.render.share, one.render.most), (352 * MIB, 352 * MIB));
        let asked = divide(Some(512 * MIB), 64, Some(4), Some(0));
        assert_eq!((asked.renders, asked.render.share), (4, LEAST));
    }

    #[test]
    fn reads_sizes() {
        for (text, bytes) in [
            ("8mb", Some(8 * MIB)),
            ("1.5 KB", Some(1536)),
            ("100", Some(100)),
            ("0", None),
            ("x", None),
            ("8tb", None),
        ] {
            assert_eq!(size(text), bytes, "{text}");
        }
    }
}
