//! One test for each finding of the review of 30 December 2026: documents that once came back as a
//! PDF without a word, and were wrong. Each must come back right, or be refused with the reason.

mod common;

use common::{Answer, Service};
use pdf_maker::render::proof;
use serde_json::{Value, json};

fn page(body: &str) -> String {
    format!("<!doctype html><html lang=en><body>{body}")
}

fn text(answer: &Answer) -> String {
    let seen = proof::read(answer.body.clone()).expect("a PDF that can be read");
    seen.text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sizes(answer: &Answer) -> Vec<(i32, i32)> {
    answer.pages();
    let seen = proof::read(answer.body.clone()).expect("a PDF that can be read");
    let whole = |side: f32| side.round() as i32;
    seen.sizes
        .iter()
        .map(|size| (whole(size.0), whole(size.1)))
        .collect()
}

/// The answer says that a browser is needed, and why.
fn refused(answer: &Answer, why: &str) {
    let shown = String::from_utf8_lossy(&answer.body);
    assert_eq!(answer.status, 422, "not refused: {why}");
    let body: Value = answer.json();
    assert_eq!(body["error"], "needs_browser", "{shown}");
    assert!(
        body["reasons"].to_string().contains(why),
        "{why} in {shown}"
    );
}

fn letter(service: &Service, html: &str) -> Answer {
    let options = json!({ "format": "Letter", "preferCssPageSize": true });
    service.post(
        "/v1/render/html",
        &json!({ "html": html, "options": options }),
    )
}

const QR: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP8zwACTGCSAQANHQEDgslx/wAAAABJRU5ErkJggg==";

#[test]
fn finding_1_styles_for_the_screen_hide_nothing_on_paper() {
    let service = Service::start(&[]);
    for attributes in [
        "media=screen",
        "media='only screen and (max-width:600px)'",
        "type=text/plain",
    ] {
        let html = page(&format!(
            "<style {attributes}>#total{{display:none}}</style><p>Invoice 7</p><p id=total>Total $24.00</p>"
        ));
        let answer = service.html(&html);
        answer.pages();
        assert!(text(&answer).contains("Total $24.00"), "{attributes}");
    }
    refused(
        &service.html(&page("<style media='(min-width:1px)'>p{color:red}</style>")),
        "media_not_verified",
    );
    refused(
        &service.html(
            "<!doctype html><link rel=stylesheet href='data:text/css,p{display:none}'><p>Total",
        ),
        "link stylesheet",
    );
}

#[test]
fn finding_2_the_report_template_keeps_a_wide_table_whole() {
    let service = Service::start(&[]);
    let table = |length: usize| {
        format!(
            "Product | Amount\n--- | ---\n{} | $200.00",
            "X".repeat(length)
        )
    };
    for length in [10, 60, 90, 120] {
        let request = json!({ "markdown": table(length), "options": { "template": "rca" } });
        let answer = service.post("/v1/render/markdown", &request);
        if answer.status == 200 {
            let text = text(&answer);
            assert!(text.contains("$200.00"), "{length}: {text}");
            assert_eq!(text.matches('X').count(), length);
        } else {
            refused(&answer, "proof_failed");
        }
    }
}

#[test]
fn finding_3_the_font_shorthand_is_taken_apart() {
    let service = Service::start(&[]);
    let box_ = "width:76px;overflow:hidden;white-space:nowrap";
    let answer = service.html(&page(&format!(
        "<div style='font:700 16px -apple-system,Manrope;{box_}'>1111111111</div>"
    )));
    assert_eq!(text(&answer), "1111111111");
    // The same without the name that Chromium passes over looks the same.
    let plain = service.html(&page(&format!(
        "<div style='font:700 16px Manrope;{box_}'>1111111111</div>"
    )));
    assert_eq!(answer.body.len(), plain.body.len());
}

#[test]
fn finding_4_a_stroke_that_is_not_drawn_is_never_taken_for_drawn() {
    let service = Service::start(&[]);
    for css in [
        "color:transparent;-webkit-text-stroke:1px black;text-stroke:1px black",
        "-webkit-text-stroke:1px black",
        "color:transparent",
    ] {
        refused(
            &service.html(&page(&format!("<p style='{css}'>Total $120</p>"))),
            "not_verified",
        );
    }
}

#[test]
fn finding_5_feature_queries_are_not_answered_by_the_engine() {
    let service = Service::start(&[]);
    for query in [
        "(-webkit-text-stroke:1px black)",
        "(float:footnote)",
        "(display:grid)",
    ] {
        let html = page(&format!(
            "<style>@supports {query}{{.old{{display:none}}}}</style><p class=old>Balance $100</p><p>Paid</p>"
        ));
        refused(&service.html(&html), "@supports");
    }
}

#[test]
fn finding_6_no_image_is_lost() {
    let service = Service::start(&[]);
    refused(
        &service.html(&page(&format!(
            "<input type=image width=100 height=100 alt=QR src='{QR}'>"
        ))),
        "not_verified",
    );
    refused(
        &service.html(&page("<svg width=90 height=90 style='filter:invert(1)'><rect width=90 height=90 fill=white /></svg>")),
        "filter",
    );
    // A picture that is cut short may be more than nothing in a browser.
    refused(
        &service.html(&page(&format!("<img src='{}' alt=QR>", &QR[..80]))),
        "broken",
    );
    let answer = service.html(&page(&format!(
        "<p>Code <img src='{QR}' width=100 height=100 alt=QR></p>"
    )));
    answer.pages();
    assert_eq!(proof::read(answer.body).unwrap().images, 1);
}

#[test]
fn finding_7_pages_have_the_paper_that_was_asked_for() {
    let service = Service::start(&[]);
    let paid = |css: &str| page(&format!("<style>{css}</style>Paid"));
    assert_eq!(
        sizes(&letter(&service, &paid("@page{size:auto}"))),
        [(612, 792)]
    );
    assert_eq!(
        sizes(&letter(&service, &paid("@page{SIZE:Landscape}"))),
        [(792, 612)]
    );
    assert_eq!(
        sizes(&letter(&service, &paid("@page{size:A5}"))),
        [(420, 595)]
    );
    // Without the wish for the size of the document, its page lies on the paper.
    assert_eq!(sizes(&service.html(&paid("@page{size:A5}"))), [(596, 842)]);
    refused(&letter(&service, &paid("@page{marks:crop}")), "marks");
    refused(
        &service.html(
            "<!doctype html><link rel=stylesheet href='data:text/css,%40page%7Bsize%3AA5%7D'>Paid",
        ),
        "link stylesheet",
    );
    let legal = |css: &str| {
        let html = page(&format!(
            "<style>{css}body{{margin:0}}</style><div style='height:1200px'>Invoice</div>Paid"
        ));
        let request = json!({ "html": html, "options": { "format": "Legal" } });
        service.post("/v1/render/html", &request).pages()
    };
    assert_eq!(legal("@page{size:auto}"), legal(""));
}

#[test]
fn finding_10_breaks_make_no_blank_pages() {
    let service = Service::start(&[]);
    for css in [
        "break-before:right",
        "page-break-before:left",
        "break-before:recto",
    ] {
        refused(
            &service.html(&page(&format!(
                "<p>Invoice</p><div style='{css}'>Total</div>"
            ))),
            "not_verified",
        );
    }
    let answer = service.html(&page(
        "<p>Invoice</p><div style='break-before:page'>Total</div>",
    ));
    assert_eq!(answer.pages(), 2);
}

#[test]
fn finding_11_what_a_document_says_is_not_changed() {
    let service = Service::start(&[]);
    for words in [
        "size: landscape; 2 seats",
        "ui-serif, -apple-system",
        "@media screen{",
    ] {
        let html = page(&format!(
            "<style>p::after{{content:\"{words}\"}}@page{{size:landscape}}</style><p>Ticket </p>"
        ));
        let answer = service.html(&html);
        answer.pages();
        assert!(text(&answer).contains(words), "{words}: {}", text(&answer));
    }
}

#[test]
fn finding_12_noscript_needs_a_browser() {
    let service = Service::start(&[]);
    refused(
        &service.html(&page("<noscript><b>Paid</b></noscript>")),
        "element noscript",
    );
    refused(
        &service.html("<noscript>Ticket #123</noscript>"),
        "element noscript",
    );
}

#[test]
fn finding_13_without_backgrounds_none_is_left() {
    let service = Service::start(&[]);
    let without = |html: &str| {
        let request = json!({ "html": html, "options": { "printBackground": false } });
        service.post("/v1/render/html", &request)
    };
    let boxed = |background: &str| {
        page(&format!(
            "<div style='width:100px;height:100px;{background}'>Paid</div>"
        ))
    };
    let answer = without(&boxed("background:red!important"));
    answer.pages();
    // It is as large as the one that never had a background: nothing else is drawn.
    assert_eq!(answer.body.len(), without(&boxed("")).body.len());
    refused(
        &without(&page("<style>@page{background:red}</style>Paid")),
        "@page",
    );
    for template in ["github", "academic", "rca"] {
        let options = json!({ "printBackground": false, "template": template });
        let request = json!({ "markdown": "# Paid\n\n`a` b\n\n| a | b |\n|---|---|\n| 1 | 2 |", "options": options });
        service.post("/v1/render/markdown", &request).pages();
    }
}

#[test]
fn finding_14_a_document_that_needs_a_browser_says_so_before_any_limit() {
    let service = Service::start(&[("MAX_PDF_PAGES", "1"), ("MAX_PDF_BYTES", "10")]);
    let html = page("<p>1</p><div style='break-before:right'>2</div>");
    refused(&service.html(&html), "not_verified");
}

#[test]
fn finding_18_a_document_cut_at_the_limit_of_the_engine_is_too_long() {
    let service = Service::start(&[("MAX_PDF_PAGES", "10000"), ("MAX_PDF_BYTES", "99999999")]);
    // The longest height that is accepted, many times over.
    let html = page(&format!(
        "<style>body{{margin:0}}</style>{}FINAL TOTAL",
        "<div style='height:4000px'>x</div>".repeat(3200)
    ));
    let answer = service.html(&html);
    assert_eq!(
        answer.status,
        422,
        "{} pages",
        answer.headers.get("x-pdf-page-count").map_or("no", |n| n)
    );
    assert_eq!(answer.json()["error"], "page_limit_exceeded");
}

#[test]
fn small_margins_are_converted_exactly() {
    let service = Service::start(&[]);
    // 32.1 mm is 90.99 points, of which Chromium takes 90: the block just fits on the page.
    let html = page("<style>body{margin:0}</style><div style='height:936px'>Block</div>");
    let options = json!({ "format": "Letter", "margin": { "top": "32.1mm" } });
    let answer = service.post(
        "/v1/render/html",
        &json!({ "html": html, "options": options }),
    );
    assert_eq!(answer.pages(), 1);
}

#[test]
fn small_markdown_is_read_as_before_or_refused() {
    let service = Service::start(&[]);
    let answer = service.post(
        "/v1/render/markdown",
        &json!({ "markdown": "Invoice [123][x]\n\n[x]: <>" }),
    );
    refused(&answer, "markdown_not_verified");
    let answer = service.post(
        "/v1/render/markdown",
        &json!({ "markdown": "Invoice [123][number]\n\n[number]: https://example.com" }),
    );
    assert_eq!(text(&answer), "Invoice 123");
}

/// Faults of the engine that the comparison with Chromium found after the review.
#[test]
fn what_the_engine_shows_differently_is_refused() {
    let service = Service::start(&[]);
    let grid = format!(
        "<div style='display:grid;grid-template-columns:1fr 1fr'>{}</div>",
        "<div>A</div>".repeat(200)
    );
    let wide = "word ".repeat(100);
    for (html, why) in [
        // The page ends elsewhere.
        (page(&grid), "cut_by_page"),
        // The space at the end of the line is underlined too.
        (page(&format!("<p><a href='#a'>{wide}</a>")), "cut_by_line"),
        // The letters come from another font.
        (
            page("<p style='font-family:Manrope'>Łódź"),
            "latin extended in manrope",
        ),
        (page("<p style='font-family:Arial'>… •"), "U+2026"),
        // One bullet is lost, the other is of the wrong kind.
        (
            page("<ul><li><ul><li>x</ul></ul>"),
            "list in item first in ul",
        ),
        (
            page("<table><tr style='break-after:page'><td>x</table>"),
            "row break-after page",
        ),
    ] {
        refused(&service.html(&html), why);
    }
}

/// What such a rule applies to is not known, so nothing in it has been looked at.
#[test]
fn rules_with_other_selectors_are_refused() {
    let service = Service::start(&[]);
    for selector in [
        "p:not(.x)",
        ":is(p)",
        ":where(p)",
        "p:empty",
        "p:first-of-type",
        "p:nth-last-child(1)",
        "p:nth-child(1 of p)",
        "[class^=a]",
        "p:hover",
        "::first-line",
    ] {
        let html = page(&format!(
            "<style>{selector}{{writing-mode:vertical-rl;color:transparent}}</style><p class=ab>Total 5"
        ));
        refused(&service.html(&html), "");
    }
}

/// `<strong>` in bold text is bolder: Open Sans has a face for that.
#[test]
fn bold_in_bold_is_bolder() {
    let service = Service::start(&[]);
    let sum = |html: &str| service.html(&page(html)).body.len();
    let nested = sum("<p style='font-weight:700'><strong>58,946.61</strong>");
    assert_eq!(nested, sum("<p style='font-weight:900'>58,946.61"));
    assert_ne!(nested, sum("<p style='font-weight:700'>58,946.61"));
}
