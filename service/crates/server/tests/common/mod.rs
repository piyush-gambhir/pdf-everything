//! Starts the real binary for a test, and reads HTTP as its neighbours would.

#![allow(dead_code, reason = "each test file uses a part of it")]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde_json::Value;

pub fn fonts() -> PathBuf {
    let fonts = std::env::var_os("FONTS_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fonts/built/render"),
        PathBuf::from,
    );
    assert!(
        fonts.join("latin").is_dir(),
        "no fonts in {}; see fonts/README.md",
        fonts.display()
    );
    fonts
}

pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub fn command(arguments: &[&str], environment: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pdf-everything"));
    command
        .args(arguments)
        .env_clear()
        .env("FONTS_DIR", fonts())
        .env("SPOOL_DIR", std::env::temp_dir())
        // Most tests are about the engine and the checks behind the gate of tests/gate.rs.
        .env("ACCEPT_UNPROVEN_TEMPLATES", "true")
        .envs(environment.iter().copied())
        .stdout(Stdio::piped());
    command
}

pub struct Service {
    process: Child,
    pub port: u16,
    log: Mutex<Receiver<String>>,
}

pub struct Answer {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&self.body)))
    }

    /// The number of pages; the answer must be a PDF.
    pub fn pages(&self) -> usize {
        assert_eq!(self.status, 200, "{}", String::from_utf8_lossy(&self.body));
        assert_eq!(self.headers["content-type"], "application/pdf");
        assert!(self.body.starts_with(b"%PDF-"));
        self.headers["x-pdf-page-count"].parse().unwrap()
    }
}

/// The first line, headers and body of a message.
pub type Message = (String, HashMap<String, String>, Vec<u8>);

/// Answers one request after another as they are given, and hands over what it was sent.
pub fn stand_in(answers: Vec<Vec<u8>>) -> (String, std::thread::JoinHandle<Vec<Message>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        answers
            .into_iter()
            .map(|answer| {
                let (mut stream, _) = listener.accept().unwrap();
                let message = read_message(&mut stream);
                stream.write_all(&answer).unwrap();
                message
            })
            .collect()
    });
    (url, handle)
}

/// An answer over HTTP.
pub fn answer(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let headers: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let mut answer = format!(
        "HTTP/1.1 {status}\r\nconnection: close\r\ncontent-length: {}\r\n{headers}\r\n",
        body.len()
    )
    .into_bytes();
    answer.extend_from_slice(body);
    answer
}

/// One HTTP message as it stands on a connection: its first line, headers and body.
pub fn read_message(stream: &mut impl Read) -> Message {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let Some((name, value)) = line.trim().split_once(':') else {
            break;
        };
        headers.insert(name.to_lowercase(), value.trim().to_owned());
    }
    let mut body = Vec::new();
    if let Some(length) = headers.get("content-length") {
        body.resize(length.parse().unwrap(), 0);
        reader.read_exact(&mut body).unwrap();
    } else if headers
        .get("transfer-encoding")
        .is_some_and(|kind| kind == "chunked")
    {
        loop {
            let mut size = String::new();
            reader.read_line(&mut size).unwrap();
            let size = usize::from_str_radix(size.trim(), 16).unwrap();
            let mut part = vec![0; size + 2];
            reader.read_exact(&mut part).unwrap();
            if size == 0 {
                break;
            }
            body.extend_from_slice(&part[..size]);
        }
    }
    (first.trim().to_owned(), headers, body)
}

impl Service {
    pub fn start(environment: &[(&str, &str)]) -> Self {
        // Another test may take a free port first: then this one ends, and the next is tried.
        let service = (0..10)
            .find_map(|_| Self::try_start(environment))
            .expect("the service listens");
        assert_eq!(service.get("/ready").status, 200);
        service
    }

    fn try_start(environment: &[(&str, &str)]) -> Option<Self> {
        let port = free_port();
        let mut process = command(&["serve", "render"], environment)
            .env("PORT", port.to_string())
            .spawn()
            .unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let (sender, log) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let listens = log.recv().is_ok_and(|line| line.contains("listening"));
        let service = Self {
            process,
            port,
            log: Mutex::new(log),
        };
        listens.then_some(service)
    }

    pub fn send(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> TcpStream {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\ncontent-length: {}\r\n{headers}\r\n",
            body.len()
        )
        .unwrap();
        stream.write_all(body).unwrap();
        stream
    }

    pub fn request(&self, method: &str, path: &str, headers: &str, body: &[u8]) -> Answer {
        let (first, headers, body) = read_message(&mut self.send(method, path, headers, body));
        Answer {
            status: first.split(' ').nth(1).unwrap().parse().unwrap(),
            headers,
            body,
        }
    }

    pub fn get(&self, path: &str) -> Answer {
        self.request("GET", path, "", b"")
    }

    pub fn post(&self, path: &str, body: &Value) -> Answer {
        self.request(
            "POST",
            path,
            "content-type: application/json\r\n",
            body.to_string().as_bytes(),
        )
    }

    /// The most memory that the process that listens has held, in bytes.
    pub fn most_memory(&self) -> u64 {
        let path = format!("/proc/{}/status", self.process.id());
        let status = std::fs::read_to_string(path).unwrap();
        let line = status
            .lines()
            .find(|line| line.starts_with("VmHWM"))
            .unwrap();
        line.split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u64>()
            .unwrap()
            << 10
    }

    pub fn html(&self, html: &str) -> Answer {
        self.post("/v1/render/html", &serde_json::json!({ "html": html }))
    }

    /// The next line of the log that is about a render.
    pub fn logged(&self) -> Value {
        self.said("render")
    }

    /// The next line of the log with this message.
    pub fn said(&self, message: &str) -> Value {
        loop {
            let line = self
                .log
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(20))
                .unwrap();
            if let Ok(line) = serde_json::from_str::<Value>(&line)
                && line["msg"] == message
            {
                return line;
            }
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
