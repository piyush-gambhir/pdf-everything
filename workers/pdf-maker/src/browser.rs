//! Passes documents that need a browser on to a pdf-worker, whose API is the same.

use std::time::Duration;

use bytes::Bytes;

pub struct Answer {
    pub status: u16,
    pub content_type: String,
    pub pages: Option<String>,
    pub body: Bytes,
}

/// Sends the request as it came and returns the answer as it is, whatever its status.
pub async fn pass_on(
    base: &str,
    token: Option<&str>,
    path: &str,
    body: Bytes,
    time: Duration,
    largest: usize,
) -> Result<Answer, String> {
    let url = format!("{base}{path}");
    let authorization = token.map(|token| format!("Bearer {token}"));
    let sent = move || -> Result<Answer, ureq::Error> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(time))
            .build()
            .into();
        let mut request = agent.post(&url).header("content-type", "application/json");
        if let Some(authorization) = &authorization {
            request = request.header("authorization", authorization);
        }
        let mut response = request.send(&body[..])?;
        let header = |name: &str| Some(response.headers().get(name)?.to_str().ok()?.to_owned());
        let (content_type, pages) = (header("content-type"), header("x-pdf-page-count"));
        Ok(Answer {
            status: response.status().as_u16(),
            content_type: content_type.unwrap_or_else(|| "application/octet-stream".to_owned()),
            pages,
            body: response
                .body_mut()
                .with_config()
                .limit(largest as u64)
                .read_to_vec()?
                .into(),
        })
    };
    tokio::task::spawn_blocking(sent)
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}
