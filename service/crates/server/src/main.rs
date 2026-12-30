use std::io::{Error, ErrorKind, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use isolation::data::Spool;
use isolation::sandbox;
use pdf_everything::api;
use pdf_everything::app::App;
use pdf_everything::config::{Config, Service, token_hint};
use pdf_everything::{lambda, net, render_protocol, renders, samples, tools, tools_protocol};
use pdf_maker::options;
use pdf_maker::render::RenderLimits;
use pdf_maker::worker::{Job, Request};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

// musl's own allocator is slow with many small allocations.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

const HELP: &str = "pdf-everything: PDF operations over HTTP

  pdf-everything serve [api] [render] [tools]
                         listen: the public API on API_PORT (3001), the internal protocols on
                         RENDER_PORT (8010) and TOOLS_PORT (8020); all three without a name
  pdf-everything lambda  render HTML and Markdown on AWS Lambda
  pdf-everything health  exit 0 when what listens in this container answers
  pdf-everything render FILE OUT [OPTIONS_JSON]
                         render one .html or .md file
  pdf-everything check DIRECTORY OUT
                         render every document of a folder as the service does, and write why one
                         needs a browser to OUT/keys.json
  pdf-everything prove DIRECTORY OUT
                         the same for samples of a template, for fidelity/prove.py; `try` is for
                         fidelity/accept.py

The settings are environment variables; see the documentation.";

type Failure = Box<dyn std::error::Error + Send + Sync>;

/// One thread listens. It only passes data on, and the workers live as long as the thread that
/// started them (`isolation::pool`).
fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(64)
        .build()
}

fn services(names: &[String]) -> Result<Vec<Service>, Failure> {
    let mut services = names
        .iter()
        .map(|name| {
            Service::ALL
                .into_iter()
                .find(|service| service.name() == name)
                .ok_or_else(|| Failure::from(format!("there is no service \"{name}\"\n\n{HELP}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if services.is_empty() {
        services = Service::ALL.to_vec();
    }
    Ok(services)
}

async fn told_to_end() {
    use tokio::signal::unix::{SignalKind, signal};
    let Ok(mut end) = signal(SignalKind::terminate()) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = end.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
}

async fn serve(config: Config) -> Result<(), Failure> {
    config.check()?;
    net::raise_file_limit();
    std::fs::create_dir_all(&config.spool)
        .and_then(|()| Spool::new(config.spool.clone(), 0).check())
        .map_err(|error| {
            format!(
                "cannot write to {}: {error}. Set STORAGE_DIR or SPOOL_DIR.",
                config.spool.display()
            )
        })?;
    let spool = Spool::new(config.spool.clone(), config.spool_bytes);
    let app = App::new(config, spool)?;
    let (stop, end) = tokio::sync::watch::channel(false);
    let mut servers = Vec::new();
    let connections = Arc::new(Semaphore::new(app.config.connections));
    for service in &app.config.services {
        let (router, token) = match service {
            Service::Api => (api::router(Arc::clone(&app)), None),
            Service::Render => (
                render_protocol::router(Arc::clone(&app)),
                Some(("API_TOKEN", &app.config.render.token)),
            ),
            Service::Tools => (
                tools_protocol::router(Arc::clone(&app)),
                Some(("WORKER_API_TOKEN", &app.config.tools.token)),
            ),
        };
        let port = app.config.port(*service);
        let listener = TcpListener::bind(("0.0.0.0", port))
            .await
            .map_err(|error| format!("port {port}: {error}"))?;
        let hint = token.map_or_else(String::new, |(name, token)| {
            token_hint(name, token.as_deref())
        });
        println!(
            "pdf-everything {} listening on :{}.{hint}",
            service.name(),
            listener.local_addr()?.port()
        );
        servers.push(tokio::spawn(net::serve(
            listener,
            router,
            Arc::clone(&connections),
            end.clone(),
        )));
    }
    if let Some(storage) = app.storage.clone() {
        tokio::spawn(async move {
            loop {
                if let Err(error) = storage.clean().await {
                    eprintln!("pdf-everything: file cleanup failed: {error}");
                }
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
    }
    // Without workers, or without what has to protect them, there is nothing to serve.
    let work = async {
        app.announce()
            .await
            .map_err(|error| format!("cannot work here: {error}"))?;
        std::future::pending::<Result<(), Failure>>().await
    };
    tokio::select! {
        failure = work => return failure,
        () = told_to_end() => {}
    }
    let _ = stop.send(true);
    for server in servers {
        let _ = server.await;
    }
    Ok(())
}

fn ask(port: u16, path: &str) -> std::io::Result<()> {
    let mut connection = std::net::TcpStream::connect(("127.0.0.1", port))?;
    connection.set_read_timeout(Some(Duration::from_secs(4)))?;
    write!(
        connection,
        "GET {path} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n"
    )?;
    let mut answer = [0; 12];
    connection.read_exact(&mut answer)?;
    if answer.ends_with(b" 200") {
        Ok(())
    } else {
        Err(Error::other("the service is not healthy"))
    }
}

/// Asks what listens in the same container, whose image has no other program for it.
fn health() -> Result<(), Failure> {
    let mut answered = false;
    for service in Service::ALL {
        let port = Config::from_env(vec![service])?.port(service);
        let path = if service == Service::Api {
            "/api/health"
        } else {
            "/health"
        };
        match ask(port, path) {
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => {}
            answer => {
                answer?;
                answered = true;
            }
        }
    }
    if answered {
        Ok(())
    } else {
        Err("nothing listens".into())
    }
}

fn render(arguments: &[String]) -> Result<(), Failure> {
    let [input, output, given @ ..] = arguments else {
        return Err(HELP.into());
    };
    let config = Config::from_env(vec![Service::Render])?.render;
    let given = given
        .first()
        .map(|text| serde_json::from_str::<serde_json::Value>(text))
        .transpose()?;
    let is_markdown = Path::new(input)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"));
    let job = if is_markdown {
        Job::Markdown(options::parse_markdown(given.as_ref())?)
    } else {
        Job::Html(options::parse_html(given.as_ref())?)
    };
    let request = Request {
        job,
        limits: RenderLimits {
            max_pages: config.max_pages,
            max_output_bytes: config.max_output_bytes as usize,
            time: config.time,
            memory: config.memory.most,
        },
    };
    let mut renderer = pdf_maker::worker::renderer(&config.fonts)?;
    let source = std::fs::read_to_string(input)?;
    let (done, pdf) = pdf_maker::worker::run(&mut renderer, &request, &source)
        .map_err(|failure| format!("{failure:?}"))?;
    for warning in done.warnings {
        eprintln!("{}: {}", warning.code, warning.detail);
    }
    std::fs::write(output, pdf)?;
    Ok(())
}

fn run() -> Result<(), Failure> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (command, rest) = arguments
        .split_first()
        .map_or(("serve", &[][..]), |(command, rest)| (command, rest));
    match command {
        renders::WORKER => return Ok(pdf_maker::worker::serve()?),
        tools::WORKER => return Ok(pdf_tools::worker::serve()?),
        tools::TEXT_WORKER => return Ok(pdf_tools::worker::serve_text()?),
        _ => {}
    }
    #[cfg(feature = "crash-test")]
    eprintln!("pdf-everything: THIS IS A TEST BUILD: any document can crash its worker");
    match command {
        "serve" => {
            sandbox::hide();
            runtime()?.block_on(serve(Config::from_env(services(rest)?)?))
        }
        "lambda" => {
            sandbox::hide();
            let config = Config::from_env(vec![Service::Render])?;
            runtime()?.block_on(lambda::serve(config))
        }
        "health" => health(),
        "render" => render(rest),
        "check" | "prove" | "try" => {
            let [designs, out] = rest else {
                return Err(HELP.into());
            };
            let fonts = Config::from_env(vec![Service::Render])?.render.fonts;
            Ok(samples::render(
                &fonts,
                Path::new(designs),
                Path::new(out),
                command,
            )?)
        }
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
            eprintln!("pdf-everything: {error}");
            ExitCode::FAILURE
        }
    }
}
