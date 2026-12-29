use std::io::{Error, Read, Write};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use pdf_tools::config::{self, Config};
use pdf_tools::http::{App, serve};
use pdf_tools::worker::{self, Kind};

// musl's own allocator is slow with many small allocations.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const HELP: &str = "pdf-tools: the PDF operations that need no browser

  pdf-tools [serve]    listen on PORT (8020)
  pdf-tools health     exit 0 when the service on PORT answers";

/// The process only passes files on, so one thread is enough.
fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// Asks the service in the same container, whose image has no other program for it.
fn health(port: u16) -> std::io::Result<()> {
    let mut connection = std::net::TcpStream::connect(("127.0.0.1", port))?;
    connection.set_read_timeout(Some(Duration::from_secs(4)))?;
    connection
        .write_all(b"GET /health HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")?;
    let mut answer = [0; 12];
    connection.read_exact(&mut answer)?;
    if answer.ends_with(b" 200") {
        Ok(())
    } else {
        Err(Error::other("the service is not healthy"))
    }
}

fn main() -> ExitCode {
    let command = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "serve".to_owned());
    let kind = [Kind::Edit, Kind::Text]
        .into_iter()
        .find(|kind| kind.name() == command);
    let done = match (kind, command.as_str()) {
        (Some(kind), _) => worker::serve(kind, &config::paths(), config::worker_memory()),
        (_, "serve") => runtime()
            .and_then(|runtime| runtime.block_on(serve(Arc::new(App::new(Config::from_env())?)))),
        (_, "health") => health(Config::from_env().port),
        _ => {
            println!("{HELP}");
            Ok(())
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pdf-tools: {error}");
            ExitCode::FAILURE
        }
    }
}
