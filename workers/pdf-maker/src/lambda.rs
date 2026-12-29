//! Answers AWS Lambda directly: events of an API Gateway HTTP API or a function URL (payload
//! version 2.0), which callers may also send with a plain `Invoke`.

use std::sync::Arc;

use crate::config::Config;
use crate::http::{App, router};

/// A buffered answer may have 6 MB (6,291,556 bytes), in which the PDF is Base64 and the rest is
/// JSON with a few headers.
const LARGEST_BUFFERED_PDF: usize = (6_291_556 - 4096) / 4 * 3;

pub async fn serve(config: Config) -> Result<(), lambda_http::Error> {
    let streams = std::env::var("LAMBDA_INVOKE_MODE")
        .is_ok_and(|mode| mode.trim().eq_ignore_ascii_case("response_stream"));
    let mut app = App::new(config);
    if !streams {
        app = app.with_largest_answer(LARGEST_BUFFERED_PDF);
    }
    // Lambda gives the start of a function a whole processor: the first worker starts there.
    app.pool.prepare().await?;
    let service = router(Arc::new(app));
    if streams {
        lambda_http::run_with_streaming_response(service).await
    } else {
        lambda_http::run(service).await
    }
}
