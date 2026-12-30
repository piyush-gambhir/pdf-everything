//! The Lambda side against a stand-in for the Lambda runtime API, with the events that callers send
//! with a plain `Invoke`.

mod common;

use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{command, read_message};
use serde_json::{Value, json};

/// Gives the events to the function one after another and returns its answers.
fn invoke(events: &[Value], environment: &[(&str, &str)]) -> Vec<Value> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let mut settings = vec![
        ("AWS_LAMBDA_RUNTIME_API", address.as_str()),
        ("AWS_LAMBDA_FUNCTION_NAME", "pdf"),
        ("AWS_LAMBDA_FUNCTION_VERSION", "1"),
        ("AWS_LAMBDA_FUNCTION_MEMORY_SIZE", "512"),
        ("AWS_LAMBDA_LOG_GROUP_NAME", "g"),
        ("AWS_LAMBDA_LOG_STREAM_NAME", "s"),
    ];
    settings.extend(environment);
    let mut function = command(&["lambda"], &settings).spawn().unwrap();
    let mut answers = Vec::new();
    let mut waiting = events.iter();
    while answers.len() < events.len() {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(60)))
            .unwrap();
        let (first, _, body) = read_message(&mut stream);
        if first.contains("/invocation/next") {
            let event = waiting.next().unwrap().to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nlambda-runtime-aws-request-id: r1\r\nlambda-runtime-deadline-ms: 4102444800000\r\nlambda-runtime-invoked-function-arn: arn\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{event}",
                event.len()
            )
            .unwrap();
        } else {
            assert!(
                first.contains("/invocation/r1/response"),
                "{first}: {}",
                String::from_utf8_lossy(&body)
            );
            answers.push(serde_json::from_slice(&body).unwrap());
            stream
                .write_all(
                    b"HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                )
                .unwrap();
        }
    }
    let _ = function.kill();
    let _ = function.wait();
    answers
}

/// As one caller sends it.
fn event(body: &Value) -> Value {
    json!({
        "version": "2.0", "routeKey": "$default", "rawPath": "/v1/render/html", "rawQueryString": "",
        "headers": { "content-type": "application/json" },
        "requestContext": {
            "accountId": "anonymous", "apiId": "backend", "domainName": "pdf.internal", "domainPrefix": "pdf",
            "http": { "method": "POST", "path": "/v1/render/html", "protocol": "HTTP/1.1", "sourceIp": "127.0.0.1", "userAgent": "backend" },
            "requestId": "00000000-0000-4000-8000-000000000000", "routeKey": "$default", "stage": "$default",
            "time": "Wed, 30 Dec 2026 00:00:00 GMT", "timeEpoch": 1_798_588_800_000_u64,
        },
        "body": body.to_string(), "isBase64Encoded": false,
    })
}

/// As the other one does, with fewer fields.
fn short_event(body: &Value) -> Value {
    json!({
        "version": "2.0", "routeKey": "$default", "rawPath": "/v1/render/html", "rawQueryString": "",
        "headers": { "host": "localhost", "content-type": "application/json", "accept": "application/pdf" },
        "requestContext": {
            "domainName": "localhost", "stage": "$default", "requestId": "r", "timeEpoch": 1_798_588_800_000_u64,
            "http": { "method": "POST", "path": "/v1/render/html", "protocol": "HTTP/1.1", "sourceIp": "127.0.0.1", "userAgent": "x" },
        },
        "body": body.to_string(), "isBase64Encoded": false,
    })
}

fn header<'a>(answer: &'a Value, name: &str) -> &'a str {
    answer["headers"][name].as_str().unwrap_or_default()
}

#[test]
fn answers_the_events_of_both_callers() {
    let letter = json!({ "html": "<!doctype html><p>x", "options": { "format": "Letter", "preferCssPageSize": true, "printBackground": true } });
    let a4 = json!({ "html": "<!doctype html><p>x", "options": { "format": "A4", "printBackground": true, "margin": { "top": "0", "right": "0", "bottom": "0", "left": "0" }, "navigationTimeoutMs": 30_000 } });
    let answers = invoke(
        &[
            event(&letter),
            short_event(&a4),
            event(&json!({ "html": "" })),
            event(&json!({ "html": "<canvas></canvas>" })),
        ],
        &[],
    );
    for answer in &answers[..2] {
        assert_eq!(answer["statusCode"], 200);
        assert!(header(answer, "content-type").starts_with("application/pdf"));
        assert_eq!(header(answer, "x-pdf-page-count"), "1");
        assert_eq!(answer["isBase64Encoded"], true);
        let pdf = STANDARD.decode(answer["body"].as_str().unwrap()).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }
    for (answer, status, code) in [
        (&answers[2], 400, "bad_request"),
        (&answers[3], 422, "needs_browser"),
    ] {
        assert_eq!(answer["statusCode"], status);
        assert_eq!(answer["isBase64Encoded"], false);
        let body: Value = serde_json::from_str(answer["body"].as_str().unwrap()).unwrap();
        assert_eq!(body["error"], code);
    }
}

/// A part of a PNG file with its length and checksum.
fn chunk(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let named = [name, data].concat();
    let mut sum = u32::MAX;
    for byte in &named {
        sum ^= u32::from(*byte);
        for _ in 0..8 {
            sum = (sum >> 1) ^ (0xEDB8_8320 & (sum & 1).wrapping_neg());
        }
    }
    [
        &(data.len() as u32).to_be_bytes()[..],
        &named,
        &(!sum).to_be_bytes(),
    ]
    .concat()
}

/// Data in the zlib format without compression.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks = data.chunks(65_535);
    let last = blocks.len() - 1;
    for (number, block) in blocks.enumerate() {
        let size = block.len() as u16;
        out.push(u8::from(number == last));
        out.extend(size.to_le_bytes());
        out.extend((!size).to_le_bytes());
        out.extend(block);
    }
    let (mut a, mut b) = (1_u32, 0_u32);
    for byte in data {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

#[test]
fn a_pdf_too_large_for_an_answer_is_refused_as_such() {
    // Noise, which no compression makes smaller.
    let (width, height) = (1600_u32, 1000_u32);
    let mut state = 1_u32;
    let mut rows = Vec::new();
    for _ in 0..height {
        rows.push(0);
        rows.extend((0..width * 3).map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        }));
    }
    let head = [width.to_be_bytes(), height.to_be_bytes()].concat();
    let png = [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(b"IHDR", &[&head[..], &[8, 2, 0, 0, 0]].concat()),
        chunk(b"IDAT", &stored(&rows)),
        chunk(b"IEND", &[]),
    ]
    .concat();
    let html = format!(
        "<!doctype html><img src='data:image/png;base64,{}' alt=''>",
        STANDARD.encode(png)
    );
    let answers = invoke(
        &[event(&json!({ "html": html }))],
        &[("MAX_REQUEST_BYTES", "20000000")],
    );
    assert_eq!(answers[0]["statusCode"], 422);
    let body: Value = serde_json::from_str(answers[0]["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["error"], "output_too_large");
}
