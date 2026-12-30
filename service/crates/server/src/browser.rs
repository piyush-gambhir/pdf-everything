//! Passes documents that need a browser on to a pdf-worker with Chromium: to its address, or to a
//! Lambda function by its name.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::http::{Method, StatusCode};
use base64_simd::STANDARD;
use bytes::Bytes;
use isolation::data::{Data, Spool};
use isolation::pool::Place;
use serde_json::{Value, json};

use crate::aws;
use crate::client::{self, Client};
use crate::web::{Refusal, storage_failed};

/// The largest event a function takes when its caller waits for the answer.
const LARGEST_EVENT: usize = 6_291_456;
/// No function runs longer.
const LONGEST_INVOCATION: Duration = Duration::from_secs(15 * 60);

/// Where such documents go.
#[derive(Clone, Debug)]
pub enum Browser {
    /// The base address of a pdf-worker.
    Url(String),
    /// The name or ARN of a function, also with an alias (`name:live`).
    Function(String),
}

pub struct Answer {
    pub pdf: Data,
    pub pages: usize,
}

/// What a worker answered.
struct Raw {
    status: u16,
    content_type: String,
    pages: Option<String>,
    body: Data,
}

/// Why there was no answer.
enum Fault {
    Late,
    Busy,
    /// The answer did not fit through.
    TooLarge,
    Storage(std::io::Error),
    /// The document does not fit into an event.
    TooLargeToSend,
    /// For the log: the address may be in it.
    Other(String),
}

impl From<client::Error> for Fault {
    fn from(error: client::Error) -> Self {
        match error {
            client::Error::Late => Self::Late,
            client::Error::TooLarge => Self::TooLarge,
            client::Error::Storage(error) => Self::Storage(error),
            client::Error::Other(message) => Self::Other(message),
        }
    }
}

/// The client of all calls: it reads the certificates of the web only once.
fn client() -> Result<Client, client::Error> {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = Client::new()?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

/// What to ask for.
struct Question {
    client: Client,
    spool: Arc<Spool>,
    path: &'static str,
    token: Option<String>,
    body: Bytes,
    time: Duration,
}

async fn ask(url: &str, question: Question, largest: u64) -> Result<Raw, Fault> {
    let token = question.token.map(|token| format!("Bearer {token}"));
    let mut headers = vec![("content-type", "application/json")];
    headers.extend(token.iter().map(|token| ("authorization", token.as_str())));
    let url = format!("{url}{}", question.path);
    let answer = question
        .client
        .send(
            client::Ask {
                method: Method::POST,
                url: &url,
                headers: &headers,
                body: question.body,
                time: question.time,
                largest,
            },
            &question.spool,
        )
        .await?;
    let header = |name: &str| Some(answer.headers.get(name)?.to_str().ok()?.to_owned());
    Ok(Raw {
        status: answer.status.as_u16(),
        content_type: header("content-type").unwrap_or_default(),
        pages: header("x-pdf-page-count"),
        body: answer.body,
    })
}

/// The event an API Gateway HTTP API would send.
fn event(path: &str, token: Option<&str>, body: &str) -> Value {
    let mut headers = json!({ "content-type": "application/json", "host": "localhost" });
    if let Some(token) = token {
        headers["authorization"] = format!("Bearer {token}").into();
    }
    json!({
        "version": "2.0",
        "routeKey": "$default",
        "rawPath": path,
        "rawQueryString": "",
        "headers": headers,
        "requestContext": {
            "accountId": "anonymous",
            "apiId": "pdf-everything",
            "domainName": "localhost",
            "domainPrefix": "localhost",
            "http": {
                "method": "POST",
                "path": path,
                "protocol": "HTTP/1.1",
                "sourceIp": "127.0.0.1",
                "userAgent": "pdf-everything",
            },
            "requestId": uuid::Uuid::new_v4().to_string(),
            "routeKey": "$default",
            "stage": "$default",
            "time": "",
            "timeEpoch": 0,
        },
        "body": body,
        "isBase64Encoded": false,
    })
}

async fn invoke(function: &str, question: Question) -> Result<Raw, Fault> {
    let body = String::from_utf8_lossy(&question.body);
    let event = event(question.path, question.token.as_deref(), &body).to_string();
    if event.len() > LARGEST_EVENT {
        return Err(Fault::TooLargeToSend);
    }
    let answer = aws::invoke(
        &question.client,
        function,
        event.into(),
        question.time,
        &question.spool,
    )
    .await?;
    // At most 6 MB, and only as many at once as there are places.
    let payload = answer.payload.read().map_err(Fault::Storage)?;
    let payload: Value = serde_json::from_slice(&payload).unwrap_or_default();
    let other = |text: &str| Fault::Other(format!("{text}: {}", answer.status));
    if answer.failed {
        let kind = payload["errorType"].as_str().unwrap_or_default();
        return Err(match kind {
            "Function.ResponseSizeTooLarge" => Fault::TooLarge,
            "Sandbox.Timedout" => Fault::Late,
            kind => Fault::Other(format!("the function failed: {kind}")),
        });
    }
    match answer.status {
        200 => {}
        429 => return Err(Fault::Busy),
        _ => return Err(other("AWS Lambda refused the call")),
    }
    let header = |name: &str| {
        payload["headers"]
            .as_object()?
            .iter()
            .find_map(|(key, value)| {
                key.eq_ignore_ascii_case(name)
                    .then(|| value.as_str().map(str::to_owned))
                    .flatten()
            })
    };
    let body = payload["body"].as_str().unwrap_or_default();
    let body = if payload["isBase64Encoded"] == true {
        STANDARD
            .decode_to_vec(body)
            .map_err(|_| other("the function answered with broken Base64"))?
    } else {
        body.as_bytes().to_vec()
    };
    let mut writer = question.spool.writer();
    writer.push(&body).await.map_err(Fault::Storage)?;
    let body = writer.finish().await.map_err(Fault::Storage)?;
    Ok(Raw {
        status: payload["statusCode"]
            .as_u64()
            .and_then(|status| u16::try_from(status).ok())
            .ok_or_else(|| other("the function did not answer as an HTTP API"))?,
        content_type: header("content-type").unwrap_or_default(),
        pages: header("x-pdf-page-count"),
        body,
    })
}

/// The page objects of a PDF by Chromium, which writes them as they are. For a worker that does
/// not say how many there are.
fn count_pages(pdf: &Data) -> std::io::Result<usize> {
    const MARK: usize = 12;
    let mut count = 0;
    // The end of a part goes before the next one, so that none is missed in between.
    let mut held: Vec<u8> = Vec::new();
    pdf.each(|part| {
        held.extend_from_slice(part);
        count += held
            .windows(MARK)
            .filter(|part| part.starts_with(b"/Type /Page") && part[MARK - 1] != b's')
            .count();
        held.drain(..held.len().saturating_sub(MARK - 1));
        Ok(())
    })?;
    Ok(count)
}

fn unavailable(message: &str) -> Refusal {
    Refusal::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "browser_unavailable",
        format!("This document needs a browser to look as it should. {message}"),
    )
}

/// The refusals of a worker that mean the same here.
fn refusal(raw: &Raw) -> Option<Refusal> {
    // One is short; anything else is none.
    let body = (raw.body.size() < 1 << 16).then(|| raw.body.read())?.ok()?;
    let body: Value = serde_json::from_slice(&body).ok()?;
    let (code, message) = (body["error"].as_str()?, body["message"].as_str()?);
    let known = [
        (400, "bad_request"),
        (413, "payload_too_large"),
        (422, "page_limit_exceeded"),
        (422, "output_too_large"),
        (500, "render_failed"),
        (503, "worker_busy"),
        (504, "render_timeout"),
    ];
    known.contains(&(raw.status, code)).then_some(())?;
    let status = StatusCode::from_u16(raw.status).ok()?;
    Some(Refusal::new(status, code.to_owned(), message))
}

/// What a document is sent with.
pub struct Way {
    /// One of the places for documents that a browser has.
    pub place: Place,
    pub spool: Arc<Spool>,
    pub time: Duration,
    /// The largest PDF.
    pub largest: u64,
}

/// Has a browser render a document. `late` is the answer when the time is over. Dropping the future
/// ends the call, which a pdf-worker takes as a client that left. A function goes on to its end
/// whoever waits, so its place stays taken until then.
pub async fn pass_on(
    browser: &Browser,
    token: Option<&str>,
    path: &'static str,
    body: Bytes,
    way: Way,
    late: Refusal,
) -> Result<Answer, Refusal> {
    let Way {
        place,
        spool,
        time,
        largest,
    } = way;
    if time.is_zero() {
        return Err(late);
    }
    let question = |time| -> Result<Question, Fault> {
        Ok(Question {
            client: client()?,
            spool,
            path,
            token: token.map(str::to_owned),
            body,
            time,
        })
    };
    let sent = async {
        match browser {
            // One byte more tells a PDF that is too large from one that just fits.
            Browser::Url(url) => {
                let _place = place;
                ask(url, question(time)?, largest + 1).await
            }
            Browser::Function(name) => {
                let (name, question) = (name.clone(), question(LONGEST_INVOCATION)?);
                let call = tokio::spawn(async move {
                    let _place = place;
                    invoke(&name, question).await
                });
                match tokio::time::timeout(time, call).await {
                    Err(_) => Err(Fault::Late),
                    Ok(Err(error)) => Err(Fault::Other(error.to_string())),
                    Ok(Ok(answer)) => answer,
                }
            }
        }
    }
    .await;
    let too_large = || {
        Refusal::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "output_too_large",
            format!("The PDF is larger than the limit of {largest} bytes."),
        )
    };
    let raw = sent.map_err(|fault| match fault {
        Fault::Late => late,
        Fault::Busy => Refusal::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "worker_busy",
            "All browser workers are busy; retry shortly.",
        ),
        Fault::TooLarge => too_large(),
        Fault::Storage(error) => storage_failed(&error),
        Fault::TooLargeToSend => Refusal::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "This document needs a browser, and is too large to be sent to the one there is.",
        ),
        Fault::Other(error) => {
            eprintln!("pdf-everything: the browser worker did not answer: {error}");
            unavailable("The browser worker did not answer.")
        }
    })?;
    if raw.status == 200 && raw.content_type.starts_with("application/pdf") {
        if raw.body.size() > largest {
            return Err(too_large());
        }
        let said = raw.pages.and_then(|pages| pages.trim().parse().ok());
        let pages = match said {
            Some(pages) => pages,
            None => {
                let pdf = raw.body.clone();
                let counted = tokio::task::spawn_blocking(move || count_pages(&pdf)).await;
                counted.ok().and_then(Result::ok).unwrap_or(0)
            }
        };
        if pages > 0 {
            return Ok(Answer {
                pdf: raw.body,
                pages,
            });
        }
        eprintln!("pdf-everything: the browser worker sent a PDF without pages");
        return Err(unavailable("The browser worker could not render it."));
    }
    Err(refusal(&raw).unwrap_or_else(|| {
        eprintln!("pdf-everything: the browser worker answered {}", raw.status);
        unavailable("The browser worker could not render it.")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_pages_of_chromium() {
        let pdf = b"<</Type /Pages\n/Count 2>> <</Type /Page\n/Parent 1>> <</Type /Page>>";
        assert_eq!(count_pages(&pdf.to_vec().into()).unwrap(), 2);
        // Also where one part ends and the next begins.
        let mut long = vec![b' '; isolation::data::CHUNK - 5];
        long.extend_from_slice(pdf);
        long.splice(isolation::data::CHUNK - 5.., *b"/Type /Page /Type /Page ");
        assert_eq!(count_pages(&long.into()).unwrap(), 2);
    }
}
