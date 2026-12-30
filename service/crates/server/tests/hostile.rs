//! Documents made to cost much for little: each must be answered soon, and the next one well.

mod common;

use std::time::{Duration, Instant};

use common::{Answer, Service};
use serde_json::json;

/// Far more than any of them needs, and far less than the time of a render that hangs.
const SOON: Duration = Duration::from_secs(if cfg!(debug_assertions) { 20 } else { 5 });

fn soon(service: &Service, name: &str, body: &serde_json::Value, path: &str) -> Answer {
    let began = Instant::now();
    let answer = service.post(path, body);
    let took = began.elapsed();
    assert!(took < SOON, "{name} took {took:?}");
    let error = answer.json()["error"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert_eq!(answer.status, 422, "{name}: {error}");
    println!("{name}: {took:?} {error}");
    service.html("<!doctype html><p>next").pages();
    answer
}

fn html(service: &Service, name: &str, html: &str) -> Answer {
    soon(service, name, &json!({ "html": html }), "/v1/render/html")
}

fn style(css: &str) -> String {
    format!("<!doctype html><style>{css}</style><p>x")
}

#[test]
fn long_style_sheets_are_read_once() {
    let service = Service::start(&[]);
    for (name, css) in [
        ("fonts", "ui-serif,".repeat(480_000)),
        (
            "font families",
            "p{font-family:ui-serif,math}".repeat(150_000),
        ),
        ("sizes", "size:portrait;".repeat(330_000)),
        (
            "page sizes",
            "@page{size:portrait;marks:crop}".repeat(150_000),
        ),
        ("drawings", "data:image/svg+xml,".repeat(150_000)),
        (
            "properties",
            "p{".to_owned() + &"-webkit-mask-x:1;".repeat(250_000) + "}",
        ),
        (
            "has",
            (0..2000)
                .map(|n| format!("div:has(~ div .x{n}) p{{color:red}}"))
                .collect(),
        ),
        ("siblings", "p ~ p ~ p ~ b{color:red}".repeat(1000)),
        (
            "functions",
            format!(
                "p{{width:{}1px{}}}",
                "calc(".repeat(50_000),
                ")".repeat(50_000)
            ),
        ),
        ("blocks", "a{".repeat(100_000)),
        ("media", "@media print{".repeat(100_000)),
        (
            "selectors",
            format!(
                "{}a{}{{color:red}}",
                ":is(".repeat(50_000),
                ")".repeat(50_000)
            ),
        ),
    ] {
        html(&service, name, &(style(&css) + &"<p>a</p>".repeat(20_000)));
    }
}

#[test]
fn deep_documents_are_refused() {
    let service = Service::start(&[]);
    let deep = "<div>".repeat(200_000);
    html(&service, "blocks", &deep);
    let columns = "<div style='display:inline-block;width:fit-content;columns:2'>".repeat(200);
    html(&service, "columns", &(columns + "x"));
    let quotes = "> ".repeat(100_000);
    for (name, markdown) in [("blocks", &deep), ("quotes", &quotes)] {
        for template in ["github", "rca"] {
            let body = json!({ "markdown": markdown, "options": { "template": template } });
            soon(&service, name, &body, "/v1/render/markdown");
        }
    }
}

#[test]
fn nested_boxes_that_shrink_do_not_take_the_time_of_the_engine() {
    let service = Service::start(&[]);
    for tag in [
        "<div style='display:inline-block'>",
        "<div style='display:flex'>",
        "<div style='display:grid;grid-template-columns:auto auto'>",
        "<div style='float:left'>",
        "<div style='display:inline-block;width:max-content'>",
        "<table><tr><td>",
    ] {
        for depth in [10, 20, 30, 60, 90] {
            let began = Instant::now();
            let html = format!("<!doctype html>{}x", tag.repeat(depth));
            let answer = service.html(&html);
            let took = began.elapsed();
            println!("{tag} {depth}: {} {took:?}", answer.status);
            assert!(took < SOON, "{tag} {depth} took {took:?}");
        }
    }
}

#[test]
fn many_like_things_take_no_square_of_time() {
    let service = Service::start(&[("MAX_PDF_PAGES", "1")]);
    let faces: String = (0..60_000)
        .map(|n| format!("@font-face{{font-family:f{n};src:url(x)}}"))
        .collect();
    for (name, body) in [
        ("tables", "<table></table>".repeat(40_000)),
        ("causes", "<h3>RC-1</h3>".repeat(10_000)),
        (
            "items",
            format!("<ul><li>{}", "<!--x--><b>y</b>".repeat(50_000)),
        ),
        (
            "links",
            format!("<head>{}</head>", "<link>".repeat(400_000)),
        ),
        ("languages", "<p lang=ja>x".repeat(30_000)),
        (
            "faces",
            format!(
                "<style>{faces}</style>{}",
                "<p style='font-family:a,b,math'>x".repeat(30_000)
            ),
        ),
    ] {
        let page = format!("<!doctype html>{body}<div style='height:2000px'>x</div>");
        html(&service, name, &page);
        let body = json!({ "markdown": page, "options": { "template": "rca" } });
        soon(&service, name, &body, "/v1/render/markdown");
    }
}

/// What a reason says reaches the caller and the logs.
#[test]
fn reasons_hold_no_words_of_the_document() {
    let service = Service::start(&[]);
    for body in [
        "<style>p{corner-Jane-Doe:1}</style><p>x",
        "<style>p{color:JaneDoe}</style><p>x",
        "<style>p{color:JaneDoe(1)}</style><p>x",
        "<style>p{width:1janedoe}</style><p>x",
        "<style>p{--janedoe:1}</style><p>x",
        "<style>p:janedoe{color:red}</style><p>x",
        "<style>p::janedoe{color:red}</style><p>x",
        "<style>@janedoe{}</style><p>x",
        "<style>@page janedoe{size:a4}</style><p>x",
        "<style>@page{@janedoe{color:red}}</style><p>x",
        "<style>@font-face{janedoe:1}</style><p>x",
        "<janedoe>x</janedoe>",
        "<p janedoe=1>x",
        "<p align=janedoe>x",
        "<p align='janedoe(2)'>x",
        "<p lang=janedoe>x",
        "<p style='font-family:janedoe,math'>x",
        "<meta name=color-scheme content=janedoe>x",
        "<meta http-equiv=janedoe>x",
        "<svg><janedoe/></svg>",
        "<template>janedoe</template>",
    ] {
        let answer = service.html(&format!("<!doctype html>{body}"));
        assert_eq!(answer.status, 422, "{body}");
        let said = String::from_utf8_lossy(&answer.body).to_lowercase();
        assert!(said.contains("needs_browser"), "{body}: {said}");
        assert!(!said.contains("jane"), "{body}: {said}");
    }
    let many: String = (0..60_000).map(|n| format!("corner-{n}:1;")).collect();
    let answer = service.html(&format!("<!doctype html><style>p{{{many}}}</style><p>x"));
    assert!(answer.body.len() < 4000);
}
