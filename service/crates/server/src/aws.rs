//! One call to AWS: `Invoke` of a Lambda function, signed with the role of the task or function
//! that this program runs as. The SDK for it would be larger than all the rest of the program.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::http::Method;
use bytes::Bytes;
use isolation::data::{Data, Spool};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::client::{self, Ask, Client};
use crate::time::iso;

/// The most that is read of an answer: one of a function has at most 6 MB.
const LARGEST: u64 = 16 << 20;

fn missing(what: &str) -> client::Error {
    client::Error::Other(what.to_owned())
}

pub struct Answer {
    pub status: u16,
    /// The function ended with an error, which the payload describes.
    pub failed: bool,
    pub payload: Data,
}

struct Credentials {
    id: String,
    secret: String,
    token: Option<String>,
}

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// From the environment, as a Lambda function has them, or from the address that ECS and EKS give
/// to a container. Asked for each call: they change every few hours, and the address is near.
async fn credentials(
    client: &Client,
    time: Duration,
    spool: &Arc<Spool>,
) -> Result<Credentials, client::Error> {
    if let (Some(id), Some(secret)) = (
        setting("AWS_ACCESS_KEY_ID"),
        setting("AWS_SECRET_ACCESS_KEY"),
    ) {
        return Ok(Credentials {
            id,
            secret,
            token: setting("AWS_SESSION_TOKEN"),
        });
    }
    let url = setting("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI")
        .map(|path| format!("http://169.254.170.2{path}"))
        .or_else(|| setting("AWS_CONTAINER_CREDENTIALS_FULL_URI"))
        .ok_or_else(|| missing("there are no AWS credentials in this container"))?;
    let token = setting("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .or_else(|| setting("AWS_CONTAINER_AUTHORIZATION_TOKEN"));
    let headers: Vec<(&str, &str)> = token
        .iter()
        .map(|token| ("authorization", token.trim()))
        .collect();
    let answer = client
        .send(
            Ask {
                method: Method::GET,
                url: &url,
                headers: &headers,
                body: Bytes::new(),
                time,
                largest: LARGEST,
            },
            spool,
        )
        .await?;
    let answer: Value =
        serde_json::from_slice(&answer.body.read().unwrap_or_default()).unwrap_or_default();
    let field = |name: &str| answer[name].as_str().map(str::to_owned);
    match (field("AccessKeyId"), field("SecretAccessKey")) {
        (Some(id), Some(secret)) => Ok(Credentials {
            id,
            secret,
            token: field("Token"),
        }),
        _ => Err(missing("the container got no AWS credentials")),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha256(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut block = [0; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner = Sha256::new()
        .chain_update(block.map(|byte| byte ^ 0x36))
        .chain_update(data)
        .finalize();
    Sha256::new()
        .chain_update(block.map(|byte| byte ^ 0x5c))
        .chain_update(inner)
        .finalize()
        .to_vec()
}

/// `%` and the code for everything that is not a letter, a digit or one of `-._~`, or in `keep`.
pub fn encode(text: &str, keep: &[u8]) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || keep.contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

struct Call<'a> {
    host: &'a str,
    /// As it is sent, already encoded.
    path: &'a str,
    region: &'a str,
    service: &'a str,
    /// `20261230T081530Z`
    time: &'a str,
    /// Headers beside `host` and `x-amz-date`, in the order of their names.
    headers: &'a [(&'a str, &'a str)],
    body: &'a [u8],
}

/// The `Authorization` header of signature version 4.
fn sign(call: &Call<'_>, method: &str, id: &str, secret: &str) -> String {
    let mut headers = vec![("host", call.host), ("x-amz-date", call.time)];
    headers.extend(call.headers);
    headers.sort_unstable();
    let listed: String = headers
        .iter()
        .map(|(name, value)| format!("{name}:{value}\n"))
        .collect();
    let names: Vec<&str> = headers.iter().map(|(name, _)| *name).collect();
    let names = names.join(";");
    // The path is encoded once more, as for every service but S3.
    let path = encode(call.path, b"/");
    let request = format!(
        "{method}\n{path}\n\n{listed}\n{names}\n{}",
        sha256(call.body)
    );
    let day = &call.time[..8];
    let scope = format!("{day}/{}/{}/aws4_request", call.region, call.service);
    let text = format!(
        "AWS4-HMAC-SHA256\n{}\n{scope}\n{}",
        call.time,
        sha256(request.as_bytes())
    );
    let key = [call.region, call.service, "aws4_request"].iter().fold(
        hmac(format!("AWS4{secret}").as_bytes(), day.as_bytes()),
        |key, part| hmac(&key, part.as_bytes()),
    );
    format!(
        "AWS4-HMAC-SHA256 Credential={id}/{scope}, SignedHeaders={names}, Signature={}",
        hex(&hmac(&key, text.as_bytes()))
    )
}

/// Calls a function and waits for its answer. `function` is a name or an ARN, with or without an
/// alias.
pub async fn invoke(
    client: &Client,
    function: &str,
    event: Bytes,
    time: Duration,
    spool: &Arc<Spool>,
) -> Result<Answer, client::Error> {
    let region = function
        .strip_prefix("arn:")
        .and_then(|arn| arn.split(':').nth(2).map(str::to_owned))
        .or_else(|| setting("AWS_REGION"))
        .or_else(|| setting("AWS_DEFAULT_REGION"))
        .ok_or_else(|| missing("AWS_REGION is not set"))?;
    let base = setting("AWS_ENDPOINT_URL_LAMBDA")
        .unwrap_or_else(|| format!("https://lambda.{region}.amazonaws.com"));
    let base = base.trim_end_matches('/');
    let host = base.split_once("://").map_or(base, |(_, host)| host);
    let path = format!(
        "/2015-03-31/functions/{}/invocations",
        encode(function, b"")
    );
    let credentials = credentials(client, time, spool).await?;
    let now = iso(SystemTime::now().max(UNIX_EPOCH));
    let digits: String = now[..19]
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let now = digits + "Z";
    let mut headers: Vec<(&str, &str)> = credentials
        .token
        .iter()
        .map(|token| ("x-amz-security-token", token.as_str()))
        .collect();
    let call = Call {
        host,
        path: &path,
        region: &region,
        service: "lambda",
        time: &now,
        headers: &headers,
        body: &event,
    };
    let signed = sign(&call, "POST", &credentials.id, &credentials.secret);
    headers.extend([
        ("host", host),
        ("x-amz-date", now.as_str()),
        ("authorization", signed.as_str()),
    ]);
    let url = format!("{base}{path}");
    let answer = client
        .send(
            Ask {
                method: Method::POST,
                url: &url,
                headers: &headers,
                body: event,
                time,
                largest: LARGEST,
            },
            spool,
        )
        .await?;
    Ok(Answer {
        status: answer.status.as_u16(),
        failed: answer.headers.contains_key("x-amz-function-error"),
        payload: answer.body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `post-vanilla` of the test suite that AWS publishes for signature version 4.
    #[test]
    fn signs_as_aws_does() {
        let call = Call {
            host: "example.amazonaws.com",
            path: "/",
            region: "us-east-1",
            service: "service",
            time: "20150830T123600Z",
            headers: &[],
            body: b"",
        };
        let signed = sign(
            &call,
            "POST",
            "AKIDEXAMPLE",
            "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
        );
        assert_eq!(
            signed,
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, SignedHeaders=host;x-amz-date, Signature=5da7c1a2acd57cee7505fc6676e4e544621c30862966e37dddb68e92efbe5d6b"
        );
        assert_eq!(encode("a:b c/ü", b""), "a%3Ab%20c%2F%C3%BC");
    }
}
