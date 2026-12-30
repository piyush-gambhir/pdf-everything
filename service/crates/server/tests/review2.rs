//! The examples of the second review: PDFs that said something else than their document, or showed
//! it elsewhere than Chromium. All of them are drawn right or refused, also with the wide list.

mod common;

use common::{Answer, Service};
use pdf_maker::render::proof;
use serde_json::json;

fn text(answer: &Answer) -> String {
    answer.pages();
    let seen = proof::read(answer.body.clone()).expect("a PDF that can be read");
    seen.text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn page(body: &str) -> String {
    format!("<!doctype html>{body}")
}

fn refused(service: &Service, html: &str) {
    let answer = service.html(html);
    assert_eq!(answer.status, 422, "drawn: {html}");
    assert_eq!(answer.json()["error"], "needs_browser", "{html}");
}

#[test]
fn a_ids_of_ours_are_not_seen_by_the_document() {
    let service = Service::start(&[]);
    for html in [
        "<style>p[id]::before{content:'PAID '}</style><div style='display:flex'><p>Balance $99</p></div>",
        "<style>[id]{color:white}</style><p><u>FINAL TOTAL $123</u></p>",
        "<style>p[ID=x]{color:red}</style><p>Balance",
    ] {
        refused(&service, &page(html));
    }
}

#[test]
fn b_names_in_another_case_without_a_doctype() {
    let service = Service::start(&[]);
    for html in [
        "<style>.old{display:none}</style><p class=OLD>Due $125</p><p>Paid</p>",
        "<style>#old{display:none}</style><p id=OLD>Due $125</p><p>Paid</p>",
        "<style>.old{display:none}</style><table><tr class=OLD><td>Due $125</table><p>Paid</p>",
    ] {
        refused(&service, html);
    }
    let answer = service.html("<style>.old{display:none}</style><p class=old>Due</p><p>Paid</p>");
    assert_eq!(text(&answer), "Paid");
}

#[test]
fn c_values_of_attributes_in_another_case() {
    let service = Service::start(&[]);
    for css in [
        "color:transparent;-webkit-text-stroke:1px black",
        "writing-mode:vertical-rl",
    ] {
        refused(
            &service,
            &page(&format!(
                "<style>td[align=right]{{{css}}}</style><table><tr><td align=RIGHT>Due $120</table>"
            )),
        );
    }
}

#[test]
fn d_a_repeated_head_proves_nothing_about_another_place() {
    let service = Service::start(&[]);
    let table = format!(
        "<table><thead><tr><th>Invoice 1111111111</th></tr></thead>{}</table>",
        "<tr><td>Fee</td></tr>".repeat(55)
    );
    for font in ["-apple-system,\"sans-serif\",Manrope", "Manrope"] {
        let html = page(&format!(
            "{table}<div style='font:700 16px {font};width:66px;white-space:nowrap;overflow:hidden'>1111111111</div>"
        ));
        refused(&service, &html);
    }
    refused(
        &service,
        &page("<p style='font-family:\"sans-serif\",Manrope'>1111111111"),
    );
}

#[test]
fn e_an_amount_beside_joined_letters_is_there_in_full() {
    let service = Service::start(&[]);
    let clipped = |width: usize, text: &str| {
        page(&format!(
            "<div style='font:16px Open Sans;width:{width}px;white-space:nowrap;overflow:hidden'>{text}</div>"
        ))
    };
    refused(&service, &clipped(24, "राशि:₹120"));
    refused(&service, &clipped(58, "राशि:1111111"));
    refused(&service, &clipped(40, "المبلغ 120.50"));
    assert!(text(&service.html(&clipped(300, "राशि:₹120"))).contains("₹120"));
}

#[test]
fn f_functions_without_arguments_count() {
    let service = Service::start(&[]);
    refused(
        &service,
        &page(
            "<svg width=90 height=90 style='filter:invert()'><rect width=90 height=90 fill=white /></svg>",
        ),
    );
    refused(&service, &page("<p style='filter:blur()'>x"));
}

#[test]
fn g_the_margins_do_not_hang_on_the_head() {
    let service = Service::start(&[]);
    let margin = json!({ "top": "1in", "right": "1in", "bottom": "1in", "left": "1in" });
    let body = "<body><p>Invoice #105</p><p>Total $455.20</p>";
    let bytes = |head: &str| {
        let html = format!("<!doctype html>{head}{body}");
        let answer = service.post(
            "/v1/render/html",
            &json!({ "html": html, "options": { "margin": margin } }),
        );
        answer.pages();
        answer.body.len()
    };
    let plain = bytes("<head></head>");
    assert_eq!(bytes("<head data-template=billing></head>"), plain);
    assert_eq!(bytes("<!-- <head> --><head></head>"), plain);
    let without = service.html(&format!("<!doctype html>{body}")).body.len();
    assert_ne!(without, 0);
}

#[test]
fn h_i_tables_and_columns_over_a_page_end_need_a_template() {
    let service = Service::start(&[]);
    refused(
        &service,
        &page(&format!(
            "<table>{}</table>",
            "<tr><td>Fee</td></tr>".repeat(80)
        )),
    );
    refused(
        &service,
        &page(&format!(
            "<div style='column-count:2'>{}</div>",
            "Invoice 2026-0417 for two seats. ".repeat(400)
        )),
    );
    service
        .html(&page(&format!(
            "<table>{}</table>",
            "<tr><td>Fee</td></tr>".repeat(8)
        )))
        .pages();
}

#[test]
fn j_a_hidden_language_changes_no_letter() {
    let service = Service::start(&[]);
    let name = "<p style='font:32px Open Sans'>佐藤</p>";
    let alone = service.html(&page(name));
    alone.pages();
    let beside = service.html(&page(&format!(
        "{name}<p lang=ja style='display:none'>合計</p>"
    )));
    assert_eq!(beside.body.len(), alone.body.len());
    refused(&service, &page(&format!("{name}<p lang=ja>佐藤</p>")));
}

#[test]
fn k_style_sheets_with_titles_are_refused() {
    let service = Service::start(&[]);
    refused(
        &service,
        &page(
            "<style title=A>p{color:red}</style><style title=B>p{display:none}</style><p>Balance $120</p>",
        ),
    );
}

#[test]
fn l_page_counters_stand_in_page_margins_only() {
    let service = Service::start(&[]);
    refused(
        &service,
        &page(
            "<style>p::before{content:'Page ' counter(page) ' of ' counter(pages)}</style><p> Terms</p>",
        ),
    );
    let answer = service.html(&page(
        "<style>@page{margin:20mm;@bottom-right{content:'Page ' counter(page) ' of ' counter(pages)}}</style><p>Terms</p><p style='break-before:page'>More</p>",
    ));
    let text = text(&answer);
    assert!(
        text.contains("Page 1 of 2") && text.contains("Page 2 of 2"),
        "{text}"
    );
}

#[test]
fn m_markdown_keeps_what_is_struck_out() {
    let service = Service::start(&[]);
    for markdown in [
        "~~Old price ~$100~~ New $80",
        "Invoice [123][x]\r\r[x]: <>",
        "Invoice [123][x]\r\n\r\n[x]: <>",
    ] {
        let answer = service.post("/v1/render/markdown", &json!({ "markdown": markdown }));
        assert_eq!(answer.status, 422, "{markdown:?}");
        assert_eq!(answer.json()["reasons"][0]["code"], "markdown_not_verified");
    }
    let answer = service.post("/v1/render/markdown", &json!({ "markdown": "About ~$100" }));
    assert!(text(&answer).contains("~$100"));
}

/// What the finished PDF must not hide, whoever asked for it.
#[test]
fn nothing_is_hidden_covered_or_cut() {
    let service = Service::start(&[]);
    let image = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEElEQVR4nGP8zwACTGCSAQANHQEDgslx/wAAAABJRU5ErkJggg==";
    for html in [
        "<p style='color:#fff'>Total $5".to_owned(),
        "<p style='color:#fefefe'>Total $5".to_owned(),
        "<p style='color:#0000'>Total $5".to_owned(),
        "<p style='color:rgba(0,0,0,0)'>Total $5".to_owned(),
        "<p style='background:#123456;color:#133557'>Total $5".to_owned(),
        "<div style='position:relative'><p>Invoice $42</p><div style='position:absolute;top:0;right:0;background:white;width:100%;height:80px'></div></div>".to_owned(),
        format!("<div style='height:1px;overflow:hidden'><img width=90 height=90 src='{image}'></div>"),
        "<div style='width:60px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis'>Total 1,200.00</div>".to_owned(),
    ] {
        refused(&service, &page(&html));
    }
    for html in [
        "<p style='background:#123456;color:#fff'>Total $5",
        "<p><s>Total $5</s> <u>Total $4</u>",
        "<p style='text-transform:uppercase'>Total $5",
    ] {
        service.html(&page(html)).pages();
    }
}
