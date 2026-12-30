//! Only documents that are built like a proven template are drawn.

mod common;

use common::Service;
use pdf_maker::render::template;
use serde_json::{Value, json};

const HTML: &str = "<!doctype html><p class=total>Total 1,200.00";

fn reason(service: &Service, html: &str) -> Value {
    let answer = service.html(html);
    assert_eq!(answer.status, 422);
    answer.json()["reasons"][0].clone()
}

#[test]
fn a_document_of_no_template_needs_a_browser() {
    let service = Service::start(&[("ACCEPT_UNPROVEN_TEMPLATES", "")]);
    assert_eq!(reason(&service, HTML)["code"], "template_not_proven");
}

/// The file that `fidelity/prove.py` would write for `HTML`.
fn file(engine: &str) -> Value {
    let (survey, _) = pdf_maker::render::survey::Survey::of(HTML, &Default::default());
    let mut shape = serde_json::to_value(&survey.shape).unwrap();
    shape["pages"] = json!(1);
    json!({ "engine": engine, "shapes": [shape] })
}

#[test]
fn a_template_file_lets_its_documents_through_and_no_others() {
    let folder = std::env::temp_dir().join(format!("pdf-maker-templates-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("receipt.json"),
        file(&template::engine()).to_string(),
    )
    .unwrap();
    let service = Service::start(&[
        ("ACCEPT_UNPROVEN_TEMPLATES", ""),
        ("TEMPLATES_DIR", folder.to_str().unwrap()),
    ]);
    service.html(HTML).pages();
    service.html(&HTML.replace("1,200.00", "7")).pages();
    for (html, detail) in [
        (
            HTML.replace("class=total", "style=color:red"),
            "element html>body>p",
        ),
        (
            HTML.replace("1,200.00", "1,000,000.00"),
            "long word in html>body>p",
        ),
        (
            HTML.replace("Total", "कुल"),
            "text devanagari in html>body>p",
        ),
        (
            format!("<style>p{{}}</style>{HTML}"),
            "style sheet or options",
        ),
    ] {
        let reason = reason(&service, &html);
        assert_eq!(reason["code"], "template_not_proven");
        assert_eq!(reason["detail"], detail);
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_file_of_another_engine_proves_nothing() {
    let folder = std::env::temp_dir().join(format!("pdf-maker-old-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("receipt.json"), file("fagus 1.4").to_string()).unwrap();
    let service = Service::start(&[
        ("ACCEPT_UNPROVEN_TEMPLATES", ""),
        ("TEMPLATES_DIR", folder.to_str().unwrap()),
    ]);
    assert_eq!(reason(&service, HTML)["code"], "template_not_proven");
    // The operator hears of it.
    let line = service.said("templates");
    assert_eq!(line["files"], 1);
    assert!(
        line["outdated"][0]
            .as_str()
            .unwrap()
            .ends_with("receipt.json")
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_folder_that_is_not_there_has_no_templates() {
    let service = Service::start(&[
        ("ACCEPT_UNPROVEN_TEMPLATES", ""),
        ("TEMPLATES_DIR", "/nowhere/at/all"),
    ]);
    assert_eq!(reason(&service, HTML)["code"], "template_not_proven");
}

/// Documents of accepted parts only that Chromium shows differently: rows on another page, and
/// words on another line. None is built like a proven template. Even as samples of a template of
/// their own, most would be refused or have a text with a line that ends close to the edge.
#[test]
fn parts_that_are_right_alone_are_not_right_together() {
    let service = Service::start(&[("ACCEPT_UNPROVEN_TEMPLATES", "")]);
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |name: &str| {
        let path = folder.join("tests/unproven").join(name);
        std::fs::read_to_string(path).unwrap()
    };
    let limits = pdf_maker::render::RenderLimits {
        max_pages: 100,
        max_output_bytes: 100 << 20,
        time: std::time::Duration::from_secs(60),
        memory: 1 << 30,
    };
    let mut renderer = pdf_maker::render::Renderer::new(&common::fonts(), Some(0))
        .unwrap()
        .proving();
    for (name, is_told) in [
        ("0492", false),
        ("1-028_01", true),
        ("2-111", false),
        ("2-169_01", true),
        ("3-075", true),
        ("4-222", true),
    ] {
        let html = read(&format!("{name}.html"));
        assert_eq!(
            reason(&service, &html)["code"],
            "template_not_proven",
            "{name}"
        );
        if is_told {
            let options = serde_json::from_str(&read(&format!("{name}.json"))).unwrap();
            let options = pdf_maker::options::parse_html(Some(&options)).unwrap();
            match renderer.render(&html, &options, limits) {
                Ok(rendered) => assert!(!rendered.shape.close.is_empty(), "{name}"),
                Err(failure) => assert!(
                    matches!(failure, pdf_maker::render::Failure::NeedsBrowser(_)),
                    "{name}: {failure:?}"
                ),
            }
        }
    }
}

/// Bold labels and plain text that share a line, with middle dots between them: Chromium rounds the
/// width of each part, so it ends the long last line one word earlier than the line-end check took
/// to be safe. That check must find the line close to the edge, or the PDF differs unseen.
#[test]
fn a_line_of_bold_and_plain_parts_is_found_close_to_the_edge() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read =
        |name: &str| std::fs::read_to_string(folder.join("tests/unproven").join(name)).unwrap();
    let options = serde_json::from_str(&read("bold-parts-line.json")).unwrap();
    let options = pdf_maker::options::parse_html(Some(&options)).unwrap();
    let limits = pdf_maker::render::RenderLimits {
        max_pages: 10,
        max_output_bytes: 100 << 20,
        time: std::time::Duration::from_secs(60),
        memory: 1 << 30,
    };
    let mut renderer = pdf_maker::render::Renderer::new(&common::fonts(), Some(0))
        .unwrap()
        .proving();
    let rendered = renderer
        .render(&read("bold-parts-line.html"), &options, limits)
        .unwrap();
    assert!(!rendered.shape.close.is_empty());
}
