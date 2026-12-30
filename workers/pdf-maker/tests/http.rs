//! The service as its callers see it: the real binary, over HTTP.

mod common;

use std::io::Write;
use std::net::TcpListener;
use std::time::{Duration, Instant};

use common::{Service, read_message};
use serde_json::json;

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
    assert_eq!(answer.status, 500);
    assert_eq!(answer.json()["error"], "render_failed");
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

/// A pdf-worker that answers one request, and hands over what it was sent.
fn browser(answer: &'static str) -> (String, std::thread::JoinHandle<(String, String, Vec<u8>)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (first, headers, body) = read_message(&mut stream);
        stream.write_all(answer.as_bytes()).unwrap();
        let token = headers.get("authorization").cloned().unwrap_or_default();
        (first, token, body)
    });
    (url, handle)
}

#[test]
fn passes_documents_on_to_the_browser_worker() {
    let (url, sent) = browser(
        "HTTP/1.1 200 OK\r\ncontent-type: application/pdf\r\nx-pdf-page-count: 7\r\ncontent-length: 8\r\n\r\n%PDF-1.4",
    );
    let service = Service::start(&[
        ("BROWSER_WORKER_URL", &url),
        ("BROWSER_WORKER_TOKEN", "secret"),
    ]);
    let request = json!({ "html": "<p style='-webkit-text-stroke:1px red'>x", "options": { "format": "Letter" } });
    let answer = service.post("/v1/render/html", &request);
    assert_eq!(answer.pages(), 7);
    assert_eq!(answer.headers["x-pdf-renderer"], "chromium");
    let (first, token, body) = sent.join().unwrap();
    assert_eq!(first, "POST /v1/render/html HTTP/1.1");
    assert_eq!(token, "Bearer secret");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        request
    );
    assert_eq!(service.logged()["outcome"], "passed_on");
    // Now it is gone, which is said and not hidden.
    let answer = service.post("/v1/render/html", &request);
    assert_eq!(answer.status, 503);
    assert_eq!(answer.json()["error"], "browser_unavailable");
    // Other documents do not need it.
    assert_eq!(service.html("<p>x").pages(), 1);
}

#[test]
fn passes_the_refusals_of_the_browser_worker_on() {
    let (url, sent) = browser(
        "HTTP/1.1 422 Unprocessable Entity\r\ncontent-type: application/json\r\ncontent-length: 45\r\n\r\n{\"error\":\"page_limit_exceeded\",\"message\":\"x\"}",
    );
    let service = Service::start(&[("BROWSER_WORKER_URL", &url)]);
    let answer = service.html("<video></video>");
    assert_eq!(answer.status, 422);
    assert_eq!(answer.json()["error"], "page_limit_exceeded");
    sent.join().unwrap();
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
