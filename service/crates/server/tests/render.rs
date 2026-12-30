//! The service as its callers see it: the real binary, over HTTP.

mod common;

use std::net::TcpListener;
use std::time::{Duration, Instant};

use common::{Service, answer, stand_in};
use serde_json::{Value, json};

const PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

fn breaks(count: usize) -> String {
    (0..count)
        .map(|page| format!("<div style='break-before:page'>page {}</div>", page + 2))
        .collect()
}

/// A document that takes seconds.
fn heavy() -> String {
    format!(
        "<!doctype html><table>{}</table>",
        "<tr><td>row<td>cell<td>cell".repeat(60_000)
    )
}

#[test]
fn renders_and_logs_without_the_document() {
    let service = Service::start(&[]);
    let answer = service.html("<!doctype html><title>Ada</title><p>Passenger: Ada Lovelace</p>");
    assert_eq!(answer.pages(), 1);
    assert_eq!(answer.headers["cache-control"], "no-store");
    assert_eq!(answer.headers["x-pdf-renderer"], "fagus");
    assert_eq!(
        answer.headers["content-length"],
        answer.body.len().to_string()
    );
    let line = service.logged();
    assert_eq!(line["msg"], "render");
    assert_eq!(line["route"], "html");
    assert_eq!(line["outcome"], "ok");
    assert_eq!(line["pages"], 1);
    assert_eq!(line["bytes"], answer.body.len());
    assert!(line["ms"]["total"].is_number());
    assert!(!line.to_string().contains("Ada"));

    let answer = service.post(
        "/v1/render/markdown",
        &json!({ "markdown": "# Hello", "options": { "template": "rca" } }),
    );
    assert_eq!(answer.pages(), 1);
    assert_eq!(service.logged()["route"], "markdown");
}

#[test]
fn reaches_no_network_and_no_files() {
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    probe.set_nonblocking(true).unwrap();
    let base = format!("http://{}", probe.local_addr().unwrap());
    let service = Service::start(&[]);
    let answer = service.html(&format!(
        "<!doctype html><script src='{base}/script'></script>\
         <p>page 1<img src='{base}/image'><img src='{PIXEL}'>{}",
        breaks(2)
    ));
    assert_eq!(answer.pages(), 3);
    let warnings = &answer.headers["x-pdf-warnings"];
    assert!(warnings.contains("script_not_run=1"), "{warnings}");
    assert!(warnings.contains("resource_not_loaded=1"), "{warnings}");
    for part in [
        "<link rel=stylesheet href='{base}/css'>",
        "<style>@import url('{base}/import');</style>",
        "<style>@font-face{font-family:R;src:url('{base}/font')}p{font-family:R}</style>",
        "<style>p{background:url('{base}/bg')}</style>",
        "<meta http-equiv=refresh content='0;url={base}/refresh'>",
        "<img src='file:///etc/passwd'>",
        "<img src='/etc/passwd'>",
        "<iframe src='{base}/frame'></iframe>",
        "<object data='{base}/object'></object>",
        "<svg><image href='{base}/svg'/></svg>",
    ] {
        let part = part.replace("{base}", &base);
        let answer = service.html(&format!("<!doctype html>{part}<p>x"));
        assert_eq!(answer.status, 422, "{part}");
        assert_eq!(answer.json()["error"], "needs_browser", "{part}");
    }
    assert!(probe.accept().is_err(), "something was fetched");
}

#[test]
fn does_not_run_scripts() {
    let service = Service::start(&[]);
    let html = format!(
        "<!doctype html><p>1</p><script>document.body.innerHTML += {:?}</script>",
        breaks(3)
    );
    assert_eq!(service.html(&html).pages(), 1);
}

#[test]
fn keeps_its_limits() {
    let five = format!("<!doctype html><p>1{}", breaks(4));
    let service = Service::start(&[("MAX_PDF_PAGES", "4")]);
    let answer = service.html(&five);
    assert_eq!(answer.status, 422);
    assert_eq!(
        answer.json(),
        json!({ "error": "page_limit_exceeded", "message": "The document has more than 4 pages." })
    );
    assert_eq!(
        Service::start(&[("MAX_PDF_PAGES", "5")])
            .html(&five)
            .pages(),
        5
    );

    let service = Service::start(&[("MAX_PDF_BYTES", "100")]);
    let answer = service.html("<p>x");
    assert_eq!(answer.status, 422);
    assert_eq!(answer.json()["error"], "output_too_large");

    let service = Service::start(&[("MAX_REQUEST_BYTES", "256")]);
    assert_eq!(service.html(&"x".repeat(300)).status, 413);
    assert_eq!(service.html("<p>x").pages(), 1);
}

#[test]
fn a_document_past_its_time_is_ended_and_the_next_one_works() {
    let service = Service::start(&[("RENDER_DEADLINE_MS", "300")]);
    let began = Instant::now();
    let answer = service.html(&heavy());
    assert_eq!(answer.status, 504);
    assert_eq!(answer.json()["error"], "render_timeout");
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(service.html("<p>after").pages(), 1);
}

#[test]
fn a_document_that_wants_too_much_memory_takes_nothing_down() {
    let service = Service::start(&[("MAX_RENDER_MEMORY_BYTES", "100000000")]);
    let answer = service.html(&heavy());
    assert_eq!(answer.status, 413);
    assert_eq!(answer.json()["error"], "needs_more_memory");
    let message = answer.json()["message"].to_string();
    assert!(message.contains("95 MB") && message.contains("MAX_RENDER_MEMORY_BYTES"));
    assert!(!answer.headers.contains_key("retry-after"));
    assert_eq!(service.html("<p>after").pages(), 1);
}

#[test]
fn hostile_documents_end_in_an_answer() {
    let service = Service::start(&[("RENDER_DEADLINE_MS", "20000")]);
    let documents = [
        "<div>".repeat(100_000),
        format!("<style>{}</style>x", "a{".repeat(50_000)),
        format!(
            "<style>:root{{--a:x;{}}}p::before{{content:var(--z)}}</style><p>",
            ('b'..='z')
                .map(|name| {
                    let before = char::from(name as u8 - 1);
                    format!("--{name}:{}", format!("var(--{before})").repeat(10)) + ";"
                })
                .collect::<String>()
        ),
        format!(
            "<table>{}",
            "<td colspan=1000 rowspan=65534>x".repeat(2_000)
        ),
        "<p style='width:1e30px;height:1e30px;font-size:1e30px;transform:scale(1e30)'>x".to_owned(),
        "\u{0}\u{FFFF}<![CDATA[<!DOCTYPE<<<>>>&#x110000;&#xD800;".to_owned(),
        format!("<svg>{}<rect/>", "<g filter='url(#a)'>".repeat(5_000)),
        format!(
            "<p style='{}'>x",
            "background:url(data:image/svg+xml,<svg><text>x</text></svg>);".repeat(3_000)
        ),
    ];
    for document in documents {
        let answer = service.html(&document);
        assert!(
            [200, 422, 500, 504].contains(&answer.status),
            "{} for {}",
            answer.status,
            &document[..60.min(document.len())]
        );
        assert_eq!(service.html("<p>after").pages(), 1);
    }
    let markdown = format!("{}x", "> ".repeat(20_000));
    let answer = service.post("/v1/render/markdown", &json!({ "markdown": markdown }));
    assert!([200, 422, 500, 504].contains(&answer.status));
    assert_eq!(service.html("<p>after").pages(), 1);
}

#[test]
fn refuses_a_render_past_the_cap_and_frees_the_place_of_a_client_that_leaves() {
    let service = Service::start(&[("MAX_ACTIVE_RENDERS", "1")]);
    let body = json!({ "html": heavy() }).to_string();
    let first = service.send("POST", "/v1/render/html", "", body.as_bytes());
    std::thread::sleep(Duration::from_millis(300));
    let refused = service.html("<p>x");
    assert_eq!(refused.status, 503);
    assert_eq!(refused.headers["retry-after"], "1");
    assert_eq!(refused.json()["error"], "worker_busy");
    // Health checks go on.
    assert_eq!(service.get("/health").status, 200);

    drop(first);
    let began = Instant::now();
    while service.html("<p>x").status == 503 {
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "the place stays taken"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(service.logged()["outcome"], "cancelled");
}

#[test]
fn renders_side_by_side() {
    let service = Service::start(&[]);
    std::thread::scope(|scope| {
        let all: Vec<_> = (0..4)
            .map(|pages| {
                (
                    pages,
                    scope.spawn({
                        let service = &service;
                        move || {
                            service
                                .html(&format!("<!doctype html><p>1{}", breaks(pages)))
                                .pages()
                        }
                    }),
                )
            })
            .collect();
        for (pages, answer) in all {
            assert_eq!(answer.join().unwrap(), pages + 1);
        }
    });
}

#[test]
fn says_when_a_document_needs_a_browser() {
    let service = Service::start(&[]);
    let answer = service.html("<div style='backdrop-filter:blur(3px)'>x</div>");
    assert_eq!(answer.status, 422);
    let body = answer.json();
    assert_eq!(body["error"], "needs_browser");
    // Not something to try again.
    assert!(body["message"].as_str().unwrap().contains("will not help"));
    assert!(!answer.headers.contains_key("retry-after"));
    assert_eq!(
        body["reasons"],
        json!([{ "code": "not_verified", "detail": "block backdrop-filter blur(<length>)" }])
    );
    let line = service.logged();
    assert_eq!(line["outcome"], "needs_browser");
    assert!(line["reasons"].as_str().unwrap().contains("not_verified="));
}

#[test]
fn css_that_cannot_be_read_needs_a_browser() {
    let service = Service::start(&[]);
    for css in [
        "p{*zoom:1}",
        "p{color:red}}}",
        "p{color:red;;:}",
        "@media (min-width:1px){p{}}",
        "p{{}}",
    ] {
        let answer = service.html(&format!("<!doctype html><style>{css}</style><p>x"));
        assert_eq!(answer.status, 422, "{css}");
        assert_eq!(answer.json()["reasons"][0]["code"], "css_not_read", "{css}");
    }
}

#[test]
fn page_settings_reach_the_renderer() {
    let service = Service::start(&[]);
    let options = json!({
        "format": "Letter",
        "printBackground": false,
        "preferCssPageSize": true,
        "margin": { "top": "12mm", "left": "0.5in" },
        "navigationTimeoutMs": 30000,
    });
    let answer = service.post(
        "/v1/render/html",
        &json!({ "html": "<!doctype html><p>Hello</p>", "options": options }),
    );
    answer.pages();
    let sizes = pdf_maker::render::proof::read(answer.body).unwrap().sizes;
    assert_eq!(sizes, [(612.0, 792.0)]);
    let answer = service.post(
        "/v1/render/markdown",
        &json!({ "markdown": "# Hi", "options": { "template": "rca", "title": "Title of it" } }),
    );
    answer.pages();
    let text = pdf_maker::render::proof::read(answer.body).unwrap().text;
    assert!(text.contains("Hi"), "{text}");
}

#[test]
fn never_refuses_renders_sent_one_at_a_time() {
    let service = Service::start(&[("MAX_ACTIVE_RENDERS", "1"), ("MAX_PDF_PAGES", "1")]);
    for _ in 0..5 {
        assert_eq!(service.html("<!doctype html><video></video>").status, 422);
        let two = format!("<!doctype html><p>1{}", breaks(1));
        assert_eq!(service.html(&two).status, 422);
        assert_eq!(service.html("<!doctype html><p>x").pages(), 1);
    }
}

const PDF: [(&str, &str); 2] = [
    ("content-type", "application/pdf"),
    ("x-pdf-page-count", "7"),
];
const NEEDS_BROWSER: &str = "<p style='-webkit-text-stroke:1px red'>x";

#[test]
fn passes_documents_on_to_the_browser_worker() {
    let (url, sent) = stand_in(vec![answer("200 OK", &PDF, b"%PDF-1.4")]);
    let service = Service::start(&[
        ("BROWSER_WORKER_URL", &url),
        ("BROWSER_WORKER_TOKEN", "secret"),
    ]);
    let request = json!({ "html": NEEDS_BROWSER, "options": { "format": "Letter" } });
    let answer = service.post("/v1/render/html", &request);
    assert_eq!(answer.pages(), 7);
    assert_eq!(answer.headers["x-pdf-renderer"], "chromium");
    assert_eq!(answer.headers["x-pdf-renderer-reason"], "not_verified");
    let (first, headers, body) = sent.join().unwrap().remove(0);
    assert_eq!(first, "POST /v1/render/html HTTP/1.1");
    assert_eq!(headers["authorization"], "Bearer secret");
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), request);
    let line = service.logged();
    assert_eq!(line["outcome"], "passed_on");
    assert_eq!(line["renderer"], "chromium");
    assert!(line["reasons"].as_str().unwrap().contains("not_verified="));
    // Now it is gone, which is said and not hidden.
    let answer = service.post("/v1/render/html", &request);
    assert_eq!(answer.status, 503);
    assert_eq!(answer.json()["error"], "browser_unavailable");
    // Other documents do not need it.
    let answer = service.html("<p>x");
    assert_eq!(answer.pages(), 1);
    assert_eq!(answer.headers["x-pdf-renderer"], "fagus");
    assert!(!answer.headers.contains_key("x-pdf-renderer-reason"));
}

#[test]
fn a_pdf_of_the_browser_worker_keeps_to_the_same_limits() {
    let without_count = [("content-type", "application/pdf")];
    let two = b"%PDF-1.4 <</Type /Pages>> <</Type /Page\n>> <</Type /Page\n>>";
    let (url, _) = stand_in(vec![
        answer("200 OK", &PDF, &[b'x'; 2000]),
        answer("200 OK", &PDF, b"%PDF-1.4"),
        answer("200 OK", &without_count, two),
        answer("200 OK", &without_count, b"%PDF-1.4"),
    ]);
    let service = Service::start(&[
        ("BROWSER_WORKER_URL", &url),
        ("MAX_PDF_BYTES", "1000"),
        ("MAX_PDF_PAGES", "6"),
    ]);
    let said = |status, code| {
        let answer = service.html(NEEDS_BROWSER);
        assert_eq!(
            (answer.status, &answer.json()["error"]),
            (status, &json!(code))
        );
    };
    said(422, "output_too_large");
    said(422, "page_limit_exceeded");
    // A worker that does not say how many pages there are is not trusted blindly either.
    assert_eq!(service.html(NEEDS_BROWSER).pages(), 2);
    said(503, "browser_unavailable");
}

#[test]
fn passes_the_refusals_of_the_browser_worker_on() {
    let refusals = [
        ("422 Unprocessable Entity", "page_limit_exceeded"),
        ("503 Service Unavailable", "worker_busy"),
        ("500 Internal Server Error", "render_failed"),
        ("504 Gateway Timeout", "render_timeout"),
    ];
    let mut answers: Vec<_> = refusals
        .iter()
        .map(|(status, code)| {
            let body = json!({ "error": code, "message": "x" }).to_string();
            answer(status, &[], body.as_bytes())
        })
        .collect();
    // This one is about its token, not about the document.
    answers.push(answer(
        "401 Unauthorized",
        &[],
        br#"{"error":"unauthorized","message":"x"}"#,
    ));
    let (url, _) = stand_in(answers);
    let service = Service::start(&[("BROWSER_WORKER_URL", &url)]);
    for (status, code) in refusals {
        let answer = service.html(NEEDS_BROWSER);
        assert!(status.starts_with(&answer.status.to_string()));
        assert_eq!(answer.json()["error"], code);
        let again = answer.headers.get("retry-after").map(String::as_str);
        assert_eq!(again, (code == "worker_busy").then_some("1"));
    }
    let answer = service.html(NEEDS_BROWSER);
    assert_eq!(answer.json()["error"], "browser_unavailable");
}

#[test]
fn a_browser_worker_that_does_not_answer_in_time_is_a_timeout() {
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let service = Service::start(&[
        ("BROWSER_WORKER_URL", &url),
        ("BROWSER_DEADLINE_MS", "1500"),
    ]);
    let answer = service.html(NEEDS_BROWSER);
    assert_eq!(answer.status, 504);
    assert_eq!(answer.json()["error"], "render_timeout");
}

/// The answer of a function as AWS Lambda hands it over.
fn invoked(status: u16, headers: &Value, body: &str, base64: bool) -> Vec<u8> {
    let payload = json!({
        "statusCode": status, "headers": headers, "body": body, "isBase64Encoded": base64,
    });
    answer("200 OK", &[], payload.to_string().as_bytes())
}

#[test]
fn passes_documents_on_to_a_function() {
    let headers = json!({ "content-type": "application/pdf", "X-PDF-Page-Count": "2" });
    let busy = json!({ "error": "worker_busy", "message": "x" }).to_string();
    let failed = |kind: &str| {
        let body = json!({ "errorType": kind, "errorMessage": "x" }).to_string();
        answer(
            "200 OK",
            &[("X-Amz-Function-Error", "Unhandled")],
            body.as_bytes(),
        )
    };
    let (url, sent) = stand_in(vec![
        invoked(200, &headers, "JVBERi0xLjQ=", true),
        invoked(503, &json!({}), &busy, false),
        answer("429 Too Many Requests", &[], b"{}"),
        failed("Function.ResponseSizeTooLarge"),
        failed("Runtime.ExitError"),
        answer("403 Forbidden", &[], b"{}"),
    ]);
    let service = Service::start(&[
        ("BROWSER_WORKER_FUNCTION", "chromium:live"),
        ("AWS_ENDPOINT_URL_LAMBDA", &url),
        ("AWS_REGION", "eu-west-1"),
        ("AWS_ACCESS_KEY_ID", "AKIDEXAMPLE"),
        ("AWS_SECRET_ACCESS_KEY", "example"),
        ("AWS_SESSION_TOKEN", "session"),
    ]);
    let request = json!({ "html": NEEDS_BROWSER, "options": { "format": "Letter" } });
    let first = service.post("/v1/render/html", &request);
    assert_eq!(first.pages(), 2);
    assert_eq!(first.body, b"%PDF-1.4");
    for (status, code) in [
        (503, "worker_busy"),
        (503, "worker_busy"),
        (422, "output_too_large"),
        (503, "browser_unavailable"),
        (503, "browser_unavailable"),
    ] {
        let answer = service.html(NEEDS_BROWSER);
        assert_eq!(
            (answer.status, &answer.json()["error"]),
            (status, &json!(code))
        );
    }
    let (first, headers, body) = sent.join().unwrap().remove(0);
    assert_eq!(
        first,
        "POST /2015-03-31/functions/chromium%3Alive/invocations HTTP/1.1"
    );
    assert_eq!(headers["x-amz-security-token"], "session");
    let signed = &headers["authorization"];
    assert!(
        signed.contains("/eu-west-1/lambda/aws4_request"),
        "{signed}"
    );
    assert!(signed.contains("SignedHeaders=host;x-amz-date;x-amz-security-token"));
    let event: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(event["version"], "2.0");
    assert_eq!(event["rawPath"], "/v1/render/html");
    assert_eq!(event["requestContext"]["http"]["method"], "POST");
    let sent: Value = serde_json::from_str(event["body"].as_str().unwrap()).unwrap();
    assert_eq!(sent, request);
}

/// A function runs to its end whoever waits for it, so its place stays taken until then.
#[test]
fn a_function_keeps_its_place_until_it_ends() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let service = Service::start(&[
        ("BROWSER_WORKER_FUNCTION", "chromium"),
        ("AWS_ENDPOINT_URL_LAMBDA", &url),
        ("AWS_REGION", "eu-west-1"),
        ("AWS_ACCESS_KEY_ID", "AKIDEXAMPLE"),
        ("AWS_SECRET_ACCESS_KEY", "example"),
        ("MAX_ACTIVE_BROWSER_RENDERS", "1"),
    ]);
    let body = json!({ "html": NEEDS_BROWSER }).to_string();
    let caller = service.send("POST", "/v1/render/html", "", body.as_bytes());
    let (mut invocation, _) = listener.accept().unwrap();
    common::read_message(&mut invocation);
    drop(caller);
    std::thread::sleep(Duration::from_millis(300));
    for _ in 0..3 {
        assert_eq!(service.html(NEEDS_BROWSER).json()["error"], "worker_busy");
    }
    let headers = json!({ "content-type": "application/pdf", "x-pdf-page-count": "1" });
    let answer = invoked(200, &headers, "JVBERi0xLjQ=", true);
    std::io::Write::write_all(&mut invocation, &answer).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    // Now the next one is invoked.
    let _caller = service.send("POST", "/v1/render/html", "", body.as_bytes());
    listener.accept().unwrap();
}

#[test]
fn answers_of_the_browser_do_not_stay_in_memory() {
    let pdf = vec![b'x'; 20 << 20];
    let (url, _) = stand_in(vec![answer("200 OK", &PDF, &pdf); 6]);
    let service = Service::start(&[("BROWSER_WORKER_URL", &url)]);
    let body = json!({ "html": NEEDS_BROWSER }).to_string();
    // Nobody reads them.
    let unread: Vec<_> = (0..6)
        .map(|_| {
            let stream = service.send("POST", "/v1/render/html", "", body.as_bytes());
            stream.peek(&mut [0; 1]).unwrap();
            stream
        })
        .collect();
    assert_eq!(unread.len(), 6);
    assert!(
        service.most_memory() < 60 << 20,
        "{}",
        service.most_memory()
    );
}

#[test]
fn takes_the_credentials_of_the_task() {
    let role = json!({ "AccessKeyId": "TASK", "SecretAccessKey": "s", "Token": "t" });
    let (credentials, asked) = stand_in(vec![answer("200 OK", &[], role.to_string().as_bytes())]);
    let headers = json!({ "content-type": "application/pdf", "x-pdf-page-count": "1" });
    let (url, sent) = stand_in(vec![invoked(200, &headers, "JVBERi0xLjQ=", true)]);
    let service = Service::start(&[
        ("BROWSER_WORKER_FUNCTION", "chromium"),
        ("AWS_ENDPOINT_URL_LAMBDA", &url),
        ("AWS_REGION", "eu-west-1"),
        ("AWS_CONTAINER_CREDENTIALS_FULL_URI", &credentials),
        ("AWS_CONTAINER_AUTHORIZATION_TOKEN", "container"),
    ]);
    assert_eq!(service.html(NEEDS_BROWSER).pages(), 1);
    assert_eq!(asked.join().unwrap()[0].1["authorization"], "container");
    assert!(sent.join().unwrap()[0].1["authorization"].contains("Credential=TASK/"));
}

#[test]
fn the_browser_worker_hears_that_the_caller_left() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let service = Service::start(&[
        ("BROWSER_WORKER_URL", &url),
        ("MAX_ACTIVE_BROWSER_RENDERS", "1"),
    ]);
    let body = json!({ "html": NEEDS_BROWSER }).to_string();
    let caller = service.send("POST", "/v1/render/html", "", body.as_bytes());
    let (mut passed_on, _) = listener.accept().unwrap();
    common::read_message(&mut passed_on);
    // The browser has all that it may have, and others go on.
    let refused = service.html(NEEDS_BROWSER);
    assert_eq!(refused.json()["error"], "worker_busy");
    assert_eq!(service.html("<p>x").pages(), 1);
    drop(caller);
    passed_on
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let end = std::io::Read::read(&mut passed_on, &mut [0; 10]);
    assert!(matches!(end, Ok(0)), "{end:?}");
}

#[test]
fn the_log_has_no_text_of_a_document() {
    let service = Service::start(&[]);
    service.html(
        "<p style=\"font-family:'Jane Doe SemiBold';backdrop-filter:blur(1px);--jane:doe\">x",
    );
    let line = service.logged().to_string();
    assert!(line.contains("backdrop-filter"), "{line}");
    assert!(!line.to_lowercase().contains("jane"), "{line}");
}

#[test]
fn small_values_do_not_fill_the_memory() {
    let service = Service::start(&[]);
    let zeros = "0,".repeat(2_000_000);
    // Unknown fields are not even built.
    let body = format!("{{\"html\":\"<p>x\",\"other\":[{zeros}0]}}");
    let answer = service.request("POST", "/v1/render/html", "", body.as_bytes());
    assert_eq!(answer.pages(), 1);
    let body = format!("{{\"html\":\"<p>x\",\"options\":[{zeros}0]}}");
    let answer = service.request("POST", "/v1/render/html", "", body.as_bytes());
    assert_eq!(answer.status, 400);
    assert!(
        service.most_memory() < 60 << 20,
        "{}",
        service.most_memory()
    );
}

/// A client that sends one byte and waits has no place.
#[test]
fn slow_senders_lock_nobody_out() {
    let service = Service::start(&[("MAX_ACTIVE_RENDERS", "1")]);
    let _slow: Vec<_> = (0..20)
        .map(|_| {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", service.port)).unwrap();
            let head = "POST /v1/render/html HTTP/1.1\r\nhost: x\r\ncontent-length: 1000\r\n\r\n{";
            std::io::Write::write_all(&mut stream, head.as_bytes()).unwrap();
            stream
        })
        .collect();
    assert_eq!(service.html("<p>x").pages(), 1);
}

#[test]
fn does_not_start_without_its_workers() {
    let mut process = common::command(&["serve", "render"], &[("FONTS_DIR", "/nowhere")])
        .env("PORT", common::free_port().to_string())
        .spawn()
        .unwrap();
    let began = Instant::now();
    while process.try_wait().unwrap().is_none() {
        assert!(began.elapsed() < Duration::from_secs(10), "it goes on");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!process.wait().unwrap().success());
}

#[test]
fn the_same_document_gives_the_same_bytes() {
    let html = "<!doctype html><html lang=en><h1>Rechnung</h1><p>नमस्ते العربية 中文 😀 <b>bold</b>";
    let date = [("SOURCE_DATE_EPOCH", "1767225600")];
    let (one, other) = (Service::start(&date), Service::start(&date));
    let first = one.html(html).body;
    assert!(first == one.html(html).body);
    assert!(first == other.html(html).body);
}

#[test]
fn guards_only_the_render_routes() {
    let service = Service::start(&[("API_TOKEN", "secret")]);
    let body = br#"{"html":"<p>x"}"#;
    let send = |headers: &str| {
        service
            .request("POST", "/v1/render/html", headers, body)
            .status
    };
    assert_eq!(send(""), 401);
    assert_eq!(send("authorization: Bearer wrong\r\n"), 401);
    assert_eq!(send("authorization: Bearer secret\r\n"), 200);
    for path in ["/health", "/ready", "/v1/templates"] {
        assert_eq!(service.get(path).status, 200);
    }
}

/// The renderer on its own, as another Rust service would use it.
#[test]
fn renders_as_a_library() {
    use pdf_maker::options::{MarkdownOptions, PageOptions};
    use pdf_maker::render::{Failure, RenderLimits, Renderer};
    let limits = RenderLimits {
        max_pages: 10,
        max_output_bytes: 1 << 20,
        time: Duration::from_secs(10),
        memory: 256 << 20,
    };
    // Its own Markdown templates are proven, and nothing else.
    let mut renderer = Renderer::new(&common::fonts(), None).unwrap();
    let rendered = renderer
        .render_markdown("# x", &MarkdownOptions::default(), limits)
        .unwrap();
    assert_eq!(rendered.pages, 1);
    let html = "<p>x<script>1</script>";
    let failure = renderer
        .render(html, &PageOptions::default(), limits)
        .unwrap_err();
    assert!(
        matches!(failure, Failure::NeedsBrowser(reasons) if reasons[0].code == "template_not_proven")
    );
    let mut renderer = renderer.accepting_unproven_templates();
    let rendered = renderer
        .render(html, &PageOptions::default(), limits)
        .unwrap();
    assert_eq!(
        (rendered.pages, &*rendered.warnings[0].code),
        (1, "script_not_run")
    );
    assert!(rendered.pdf.starts_with(b"%PDF-"));
    let failure = renderer
        .render("<canvas>", &PageOptions::default(), limits)
        .unwrap_err();
    assert!(
        matches!(failure, Failure::NeedsBrowser(reasons) if reasons.iter().any(|one| one.detail == "element canvas"))
    );
}

/// Most documents may go to a browser: then many are on their way at once, and none is kept
/// waiting by the places or the memory of those that are drawn here.
#[test]
fn many_documents_wait_for_the_browser_at_once() {
    const MANY: usize = 12;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let many = MANY.to_string();
    let service = Service::start(&[
        ("BROWSER_WORKER_URL", &url),
        ("MAX_ACTIVE_BROWSER_RENDERS", &many),
        ("MAX_ACTIVE_RENDERS", "2"),
    ]);
    let filler = "x".repeat(2 << 20);
    let body = json!({ "html": format!("{NEEDS_BROWSER}<!--{filler}-->") }).to_string();
    let mut waiting = Vec::new();
    for _ in 0..MANY {
        let caller = service.send("POST", "/v1/render/html", "", body.as_bytes());
        let (mut passed_on, _) = listener.accept().unwrap();
        common::read_message(&mut passed_on);
        waiting.push((caller, passed_on));
    }
    assert_eq!(service.html("<p>x").pages(), 1);
    assert_eq!(service.html(NEEDS_BROWSER).json()["error"], "worker_busy");
    for (mut caller, mut passed_on) in waiting {
        std::io::Write::write_all(&mut passed_on, &answer("200 OK", &PDF, b"%PDF-1.4")).unwrap();
        let (first, headers, _) = common::read_message(&mut caller);
        assert!(first.contains("200"), "{first}");
        assert_eq!(headers["x-pdf-renderer"], "chromium");
    }
    assert!(
        service.most_memory() < 120 << 20,
        "{}",
        service.most_memory()
    );
}
