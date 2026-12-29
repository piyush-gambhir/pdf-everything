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

#[test]
fn a_pdf_too_large_for_an_answer_is_refused_as_such() {
    // Noise does not compress: a bitmap of 1500 by 1200 pixels makes a PDF of over 5 MB.
    let (width, height) = (1500_u32, 1200_u32);
    let mut bitmap = b"BM".to_vec();
    let size = 54 + width * height * 3;
    for value in [
        size,
        0,
        54,
        40,
        width,
        height,
        0x0018_0001,
        0,
        size - 54,
        2835,
        2835,
        0,
        0,
    ] {
        bitmap.extend(value.to_le_bytes());
    }
    let mut state = 1_u32;
    bitmap.extend((0..size - 54).map(|_| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 24) as u8
    }));
    let html = format!(
        "<img src='data:image/bmp;base64,{}'>",
        STANDARD.encode(bitmap)
    );
    let answers = invoke(
        &[event(&json!({ "html": html }))],
        &[("MAX_REQUEST_BYTES", "20000000")],
    );
    assert_eq!(answers[0]["statusCode"], 422);
    let body: Value = serde_json::from_str(answers[0]["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["error"], "output_too_large");
}
