//! Answers AWS Lambda directly: events of a function URL or an API Gateway, HTTP API (payload
//! version 2.0) and REST API (1.0), which callers may also send with a plain `Invoke`. Only documents are rendered
//! there: a file of any size does not fit into an event.

use std::pin::Pin;
use std::sync::Arc;

use isolation::data::Spool;
use lambda_http::lambda_runtime::Runtime;
use lambda_http::request::RequestContext;
use lambda_http::tower::ServiceExt;
use lambda_http::tower::util::MapFutureLayer;
use lambda_http::{Adapter, Error, Request, RequestExt, StreamAdapter, service_fn};

use crate::app::App;
use crate::config::{Config, token_hint};
use crate::render_protocol::router;

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A buffered answer may have 6 MB (6,291,556 bytes), in which the PDF is Base64 and the rest is
/// JSON with a few headers.
const LARGEST_BUFFERED_PDF: u64 = (6_291_556 - 4096) / 4 * 3;

/// Whether answers are streamed. `AWS_LWA_INVOKE_MODE` is what the functions have that ran the
/// worker before this one; both have to agree with the mode of the function URL.
fn streams() -> Result<bool, String> {
    let given = ["LAMBDA_INVOKE_MODE", "AWS_LWA_INVOKE_MODE"]
        .into_iter()
        .find_map(|name| Some((name, std::env::var(name).ok()?)));
    let Some((name, mode)) = given else {
        return Ok(false);
    };
    match mode.trim().to_ascii_lowercase().as_str() {
        "" | "buffered" => Ok(false),
        "response_stream" => Ok(true),
        _ => Err(format!(
            "{name} must be \"buffered\" or \"response_stream\", not \"{mode}\"."
        )),
    }
}

/// The path without the name of the stage, which an API Gateway puts before it.
fn without_stage(mut request: Request) -> Request {
    let stage = match request.request_context_ref() {
        Some(RequestContext::ApiGatewayV1(context)) => context.stage.clone(),
        Some(RequestContext::ApiGatewayV2(context)) => context.stage.clone(),
        _ => None,
    };
    let path = request.uri().path();
    let short = stage
        .and_then(|stage| path.strip_prefix(&format!("/{stage}")).map(str::to_owned))
        .filter(|path| path.starts_with('/'))
        .and_then(|path| path.parse().ok());
    if let Some(short) = short {
        *request.uri_mut() = short;
    }
    request
}

/// Ends this program when a worker crashed, once its answer has been sent. Lambda gives the next
/// document to the same environment, where that worker may have reached more than its own process,
/// and starts another one when this one is gone.
fn clean<F>(app: &Arc<App>) -> MapFutureLayer<impl Fn(F) -> BoxFuture<F::Output> + Clone + use<F>>
where
    F: Future + Send + 'static,
{
    let app = Arc::clone(app);
    MapFutureLayer::new(move |invocation: F| {
        let app = Arc::clone(&app);
        Box::pin(async move {
            let answered = invocation.await;
            if app.renders.pool.crashed() {
                eprintln!("pdf-everything: a worker crashed: this environment ends");
                std::process::exit(1);
            }
            answered
        }) as BoxFuture<F::Output>
    })
}

pub async fn serve(mut config: Config) -> Result<(), Error> {
    let streams = streams()?;
    if !streams {
        config.render.largest_answer = Some(LARGEST_BUFFERED_PDF);
    }
    // An environment in which no worker starts would fail all that follow: when it ends, Lambda
    // makes another.
    config.render.end_without_workers = true;
    let app = App::new(config, Spool::in_memory())?;
    // Lambda gives the start of a function a whole processor: the first worker starts there.
    app.announce().await?;
    println!(
        "pdf-everything on AWS Lambda, answers {}.{}",
        if streams { "streamed" } else { "buffered" },
        token_hint("API_TOKEN", app.config.render.token.as_deref()),
    );
    let router = router(Arc::clone(&app));
    let service = service_fn(move |request: Request| {
        let router = router.clone();
        async move { router.oneshot(without_stage(request)).await }
    });
    if streams {
        let service = StreamAdapter::from(service);
        Runtime::new(service).layer(clean(&app)).run().await
    } else {
        Runtime::new(Adapter::from(service))
            .layer(clean(&app))
            .run()
            .await
    }
}
