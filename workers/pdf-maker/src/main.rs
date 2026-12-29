use std::io::{Error, ErrorKind, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use pdf_maker::config::Config;
use pdf_maker::http::{App, serve};
use pdf_maker::render::{RenderLimits, Renderer};
use pdf_maker::{lambda, operations, worker};

// musl's own allocator is slow with many small allocations.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const HELP: &str = "pdf-maker: HTML and Markdown to PDF

  pdf-maker [serve]               listen on PORT (8010)
  pdf-maker lambda                answer AWS Lambda
  pdf-maker health                exit 0 when the service on PORT answers
  pdf-maker render FILE OUT [OPTIONS_JSON]
                                  render one .html or .md file

FONTS_DIR is the font set (/fonts).";

/// The process only passes documents on, so one thread is enough.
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

fn render(config: &Config, arguments: &[String]) -> std::io::Result<()> {
    let [input, output, options @ ..] = arguments else {
        return Err(Error::new(ErrorKind::InvalidInput, HELP));
    };
    let is_markdown = Path::new(input)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
    let (operation, field) = if is_markdown {
        (&operations::OPERATIONS[1], "markdown")
    } else {
        (&operations::OPERATIONS[0], "html")
    };
    let mut body = serde_json::Map::new();
    body.insert(field.to_owned(), std::fs::read_to_string(input)?.into());
    if let Some(options) = options.first() {
        body.insert("options".to_owned(), serde_json::from_str(options)?);
    }
    let work = (operation.read)(body).map_err(Error::other)?;
    let limits = config.limits;
    let request = worker::Request {
        job: work.job,
        limits: RenderLimits {
            max_pages: limits.max_pages,
            max_output_bytes: limits.max_output_bytes,
            time: limits.deadline,
            memory: limits.memory,
        },
    };
    let created = std::env::var(worker::DATE)
        .ok()
        .and_then(|date| date.parse().ok());
    let mut renderer = Renderer::new(&config.fonts, created)?;
    let (done, pdf) = worker::run(&mut renderer, &request, &work.source)
        .map_err(|failure| Error::other(format!("{failure:?}")))?;
    for warning in done.warnings {
        eprintln!("{}: {}", warning.code, warning.detail);
    }
    std::fs::write(output, pdf)
}

fn run() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let command = arguments.first().map_or("serve", String::as_str);
    if command == "worker" {
        return Ok(worker::serve()?);
    }
    let config = Config::from_env();
    match command {
        "serve" => Ok(runtime()?.block_on(serve(Arc::new(App::new(config))))?),
        "lambda" => runtime()?.block_on(lambda::serve(config)),
        "health" => Ok(health(config.port)?),
        "render" => Ok(render(&config, &arguments[1..])?),
        _ => {
            println!("{HELP}");
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pdf-maker: {error}");
            ExitCode::FAILURE
        }
    }
}
