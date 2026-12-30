//! The Lambda side against a stand-in for the Lambda runtime API, with the events that callers send
//! with a plain `Invoke`.

mod common;

use std::io::Write;
use std::net::TcpListener;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{command, read_message};
use serde_json::{Value, json};

/// The function as Lambda starts it: not as root.
fn function(environment: &[(&str, &str)]) -> Command {
    let mut function = command(&["lambda"], environment);
    function.uid(1000).gid(1000);
    function
}

/// Gives the events to the function one after another and returns its answers, which are JSON
/// unless they are streamed.
fn invoke(events: &[Value], environment: &[(&str, &str)]) -> Vec<Value> {
    raw(events, environment)
        .iter()
        .map(|answer| serde_json::from_slice(answer).unwrap())
        .collect()
}

fn raw(events: &[Value], environment: &[(&str, &str)]) -> Vec<Vec<u8>> {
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
    let mut function = function(&settings).spawn().unwrap();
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
            // An event that cannot be read ends in `/error`.
            assert!(first.contains("/invocation/r1/"), "{first}");
            answers.push(body);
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

/// A document whose PDF has 5 MB: noise, which no compression makes smaller.
fn large() -> Value {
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
    json!({
        "html": format!(
            "<!doctype html><img src='data:image/png;base64,{}' alt=''>",
            STANDARD.encode(png)
        ),
    })
}

/// More than the event of a real function could hold: only the answer matters here.
const LARGE: (&str, &str) = ("MAX_RENDER_REQUEST_BYTES", "10000000");

#[test]
fn a_pdf_too_large_for_a_buffered_answer_is_refused_as_such() {
    for mode in [&[LARGE][..], &[LARGE, ("AWS_LWA_INVOKE_MODE", "buffered")]] {
        let answers = invoke(&[event(&large())], mode);
        assert_eq!(answers[0]["statusCode"], 422);
        let body: Value = serde_json::from_str(answers[0]["body"].as_str().unwrap()).unwrap();
        assert_eq!(body["error"], "output_too_large");
    }
}

/// The settings of a function that ran the worker before this one behind a streaming URL.
#[test]
fn streams_answers_of_any_size_when_it_is_told_to() {
    for name in ["AWS_LWA_INVOKE_MODE", "LAMBDA_INVOKE_MODE"] {
        let small = event(&json!({ "html": "<p>x" }));
        let answers = raw(
            &[event(&large()), small],
            &[LARGE, (name, "response_stream")],
        );
        for (answer, least) in answers.iter().zip([4_715_595, 100]) {
            let end = answer.windows(8).position(|part| part == [0; 8]).unwrap();
            let head: Value = serde_json::from_slice(&answer[..end]).unwrap();
            assert_eq!(head["statusCode"], 200);
            assert_eq!(header(&head, "content-type"), "application/pdf");
            assert_eq!(header(&head, "x-pdf-page-count"), "1");
            let pdf = &answer[end + 8..];
            assert!(pdf.starts_with(b"%PDF-"));
            assert!(pdf.len() > least, "{}", pdf.len());
        }
    }
}

#[test]
fn takes_events_with_a_stage_with_base64_and_of_a_rest_api() {
    let body = json!({ "html": "<!doctype html><p>x" });
    let mut staged = event(&body);
    staged["requestContext"]["stage"] = "prod".into();
    staged["rawPath"] = "/prod/v1/render/html".into();
    // As a caller may write it by hand.
    let mut without = event(&body);
    without["requestContext"]["stage"] = "prod".into();
    let mut encoded = event(&body);
    encoded["body"] = STANDARD.encode(body.to_string()).into();
    encoded["isBase64Encoded"] = true.into();
    let rest = json!({
        "resource": "/{proxy+}", "path": "/v1/render/html", "httpMethod": "POST",
        "headers": { "Content-Type": "application/json" },
        "multiValueHeaders": { "Content-Type": ["application/json"] },
        "requestContext": {
            "stage": "prod", "path": "/prod/v1/render/html", "httpMethod": "POST",
            "requestId": "r", "identity": { "sourceIp": "127.0.0.1" },
        },
        "body": body.to_string(), "isBase64Encoded": false,
    });
    let answers = invoke(&[staged, without, encoded, rest], &[]);
    for answer in &answers {
        assert_eq!(answer["statusCode"], 200, "{answer}");
        assert_eq!(answer["isBase64Encoded"], true);
    }
}

#[test]
fn refuses_other_events_clearly_and_goes_on() {
    let answers = invoke(
        &[
            json!({ "Records": [] }),
            json!({ "html": "<p>x" }),
            event(&json!({ "html": "<p>x" })),
        ],
        &[],
    );
    for answer in &answers[..2] {
        let message = answer["errorMessage"].as_str().unwrap();
        assert!(message.contains("API Gateway"), "{message}");
    }
    assert_eq!(answers[2]["statusCode"], 200);
}

#[test]
fn says_what_protects_the_workers() {
    let mut health = event(&json!({}));
    health["rawPath"] = "/ready".into();
    health["requestContext"]["http"]["path"] = "/ready".into();
    health["requestContext"]["http"]["method"] = "GET".into();
    let answers = invoke(&[health], &[]);
    let body: Value = serde_json::from_str(answers[0]["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["sandbox"]["policy"], "limits");
    assert_eq!(body["sandbox"]["state"], "limits");
}

/// An environment in which no worker starts would fail every event. Lambda makes a new one when the
/// program ends.
#[test]
fn ends_when_no_worker_starts() {
    let mut function = function(&[
        ("FONTS_DIR", "/nowhere"),
        ("AWS_LAMBDA_RUNTIME_API", "127.0.0.1:9"),
        ("AWS_LAMBDA_FUNCTION_NAME", "pdf"),
        ("AWS_LAMBDA_FUNCTION_VERSION", "1"),
        ("AWS_LAMBDA_FUNCTION_MEMORY_SIZE", "512"),
    ])
    .spawn()
    .unwrap();
    let began = std::time::Instant::now();
    while function.try_wait().unwrap().is_none() {
        assert!(began.elapsed() < Duration::from_secs(10), "it goes on");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!function.wait().unwrap().success());
}

/// A document may have broken out of a worker that crashed. Its answer still arrives, and then the
/// environment ends, so that no other document comes to it.
#[test]
fn ends_after_the_answer_when_a_worker_crashed() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let mut function = function(&[
        ("AWS_LAMBDA_RUNTIME_API", address.as_str()),
        ("AWS_LAMBDA_FUNCTION_NAME", "pdf"),
        ("AWS_LAMBDA_FUNCTION_VERSION", "1"),
        ("AWS_LAMBDA_FUNCTION_MEMORY_SIZE", "1024"),
        ("AWS_LAMBDA_LOG_GROUP_NAME", "g"),
        ("AWS_LAMBDA_LOG_STREAM_NAME", "s"),
    ])
    .spawn()
    .unwrap();
    let (mut stream, _) = listener.accept().unwrap();
    assert!(read_message(&mut stream).0.contains("/invocation/next"));
    // The worker that waits. It stands still until it is told to crash.
    let path = format!("/proc/{0}/task/{0}/children", function.id());
    let workers = std::fs::read_to_string(path).unwrap();
    let workers: Vec<&str> = workers.split_whitespace().collect();
    assert_eq!(workers.len(), 1);
    let signal = |name: &str| {
        let sent = Command::new("kill").args([name, workers[0]]).status();
        assert!(sent.unwrap().success());
    };
    signal("-STOP");
    let event = event(&json!({ "html": "<p>x" })).to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nlambda-runtime-aws-request-id: r1\r\nlambda-runtime-deadline-ms: 4102444800000\r\nlambda-runtime-invoked-function-arn: arn\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{event}",
        event.len()
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    signal("-ILL");
    signal("-CONT");
    let (mut stream, _) = listener.accept().unwrap();
    let (first, _, body) = read_message(&mut stream);
    assert!(first.contains("/invocation/r1/response"), "{first}");
    let answer: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["statusCode"], 500);
    assert!(function.try_wait().unwrap().is_none(), "it ended before");
    stream
        .write_all(b"HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
        .unwrap();
    assert!(!function.wait().unwrap().success());
    // It asked for nothing more.
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err());
}
