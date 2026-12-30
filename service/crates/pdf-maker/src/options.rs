//! The page settings a request may choose, with the names, rules and messages of pdf-worker.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::markdown::Template;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    A4,
    Letter,
    Legal,
}

impl Format {
    /// The paper in whole points, as Chromium rounds it: A4 is 8.27 by 11.69 inches there.
    pub fn paper(self) -> (f32, f32) {
        match self {
            Self::A4 => (596.0, 842.0),
            Self::Letter => (612.0, 792.0),
            Self::Legal => (612.0, 1008.0),
        }
    }
}

/// Margins in points: top, right, bottom, left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Margin {
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub left: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageOptions {
    pub format: Format,
    pub print_background: bool,
    pub prefer_css_page_size: bool,
    pub margin: Margin,
    /// The longest the document may take to be laid out.
    pub navigation_timeout: Duration,
}

impl Default for PageOptions {
    fn default() -> Self {
        Self {
            format: Format::default(),
            print_background: true,
            prefer_css_page_size: false,
            margin: Margin::default(),
            navigation_timeout: Duration::from_secs(30),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MarkdownOptions {
    pub page: PageOptions,
    pub template: Template,
    pub title: Option<String>,
}

impl Default for MarkdownOptions {
    fn default() -> Self {
        // 20 mm, as Chromium cuts it to whole points.
        let side = Some(56.0);
        Self {
            page: PageOptions {
                margin: Margin {
                    top: side,
                    right: side,
                    bottom: side,
                    left: side,
                },
                ..PageOptions::default()
            },
            template: Template::default(),
            title: None,
        }
    }
}

const PAGE_KEYS: [&str; 5] = [
    "format",
    "printBackground",
    "preferCssPageSize",
    "margin",
    "navigationTimeoutMs",
];
const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

fn refuse_unknown(value: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    match value.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(key) => Err(format!(
            "Unknown {what} \"{key}\". Allowed: {}.",
            allowed.join(", ")
        )),
        None => Ok(()),
    }
}

/// A length such as `12mm` in points. Chromium cuts the margins it is given to whole points.
fn length(value: &str) -> Option<f32> {
    let value = value.trim().to_ascii_lowercase();
    let unit_at = value
        .find(|c: char| c.is_ascii_alphabetic())
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(unit_at);
    let (whole, fraction) = number
        .split_once('.')
        .map_or((number, None), |(a, b)| (a, Some(b)));
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let whole_fits = digits(whole) && whole.len() <= 4 && (fraction.is_some() || !whole.is_empty());
    let fraction_fits = fraction.is_none_or(|text| digits(text) && (1..=4).contains(&text.len()));
    if !whole_fits || !fraction_fits {
        return None;
    }
    let pixels = match unit {
        "" | "px" => 1.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        _ => return None,
    };
    let number: f64 = format!("0{number}").parse().ok()?;
    // The small addition keeps lengths that are whole points from falling below them.
    Some((number * pixels * 0.75 + 1e-6).floor() as f32)
}

fn margin(value: &Value, default: Margin) -> Result<Margin, String> {
    let Some(value) = value.as_object() else {
        return Err("Option \"margin\" must be an object.".to_owned());
    };
    refuse_unknown(value, &SIDES, "margin side")?;
    let side = |name: &str, default: Option<f32>| match value.get(name) {
        None => Ok(default),
        Some(given) => given.as_str().and_then(length).map(Some).ok_or_else(|| {
            format!("Margin \"{name}\" must be a length such as \"0\", \"12mm\" or \"0.5in\".")
        }),
    };
    Ok(Margin {
        top: side("top", default.top)?,
        right: side("right", default.right)?,
        bottom: side("bottom", default.bottom)?,
        left: side("left", default.left)?,
    })
}

/// The settings of a request over those that hold without them.
fn page(value: &Map<String, Value>, mut options: PageOptions) -> Result<PageOptions, String> {
    if let Some(format) = value.get("format") {
        options.format = match format.as_str() {
            Some("A4") => Format::A4,
            Some("Letter") => Format::Letter,
            Some("Legal") => Format::Legal,
            _ => return Err("Option \"format\" must be one of A4, Letter, Legal.".to_owned()),
        };
    }
    for (name, field) in [
        ("printBackground", &mut options.print_background),
        ("preferCssPageSize", &mut options.prefer_css_page_size),
    ] {
        if let Some(given) = value.get(name) {
            *field = given
                .as_bool()
                .ok_or_else(|| format!("Option \"{name}\" must be true or false."))?;
        }
    }
    if let Some(given) = value.get("margin") {
        options.margin = margin(given, options.margin)?;
    }
    if let Some(given) = value.get("navigationTimeoutMs") {
        let ms = given
            .as_f64()
            .filter(|ms| ms.fract() == 0.0 && (1_000.0..=120_000.0).contains(ms))
            .ok_or("Option \"navigationTimeoutMs\" must be a whole number from 1000 to 120000.")?;
        options.navigation_timeout = Duration::from_millis(ms as u64);
    }
    Ok(options)
}

fn object(raw: &Value) -> Result<&Map<String, Value>, String> {
    raw.as_object()
        .ok_or_else(|| "Field \"options\" must be an object.".to_owned())
}

pub fn parse_html(raw: Option<&Value>) -> Result<PageOptions, String> {
    let Some(raw) = raw else {
        return Ok(PageOptions::default());
    };
    let raw = object(raw)?;
    refuse_unknown(raw, &PAGE_KEYS, "option")?;
    page(raw, PageOptions::default())
}

pub fn parse_markdown(raw: Option<&Value>) -> Result<MarkdownOptions, String> {
    let Some(raw) = raw else {
        return Ok(MarkdownOptions::default());
    };
    let raw = object(raw)?;
    let keys: Vec<&str> = PAGE_KEYS.into_iter().chain(["template", "title"]).collect();
    refuse_unknown(raw, &keys, "option")?;
    let mut options = MarkdownOptions::default();
    options.page = page(raw, options.page)?;
    if let Some(given) = raw.get("template") {
        options.template = given.as_str().and_then(Template::named).ok_or_else(|| {
            let shown = given
                .as_str()
                .map_or_else(|| given.to_string(), str::to_owned);
            format!(
                "Unknown template \"{shown}\". Valid templates: {}.",
                Template::NAMES.join(", ")
            )
        })?;
    }
    if let Some(given) = raw.get("title") {
        let title = given
            .as_str()
            .filter(|title| title.encode_utf16().count() <= 500)
            .ok_or("Option \"title\" must be text of at most 500 characters.")?;
        options.title = Some(title.to_owned());
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn defaults_are_those_of_the_browser_worker() {
        let options = parse_html(None).unwrap();
        assert_eq!(options.format, Format::A4);
        assert!(options.print_background);
        assert!(!options.prefer_css_page_size);
        assert_eq!(options.margin, Margin::default());
        assert_eq!(parse_html(Some(&json!({}))).unwrap(), options);
        let options = parse_html(Some(&json!({"navigationTimeoutMs": 1000}))).unwrap();
        assert_eq!(options.navigation_timeout, Duration::from_secs(1));
    }

    #[test]
    fn reads_lengths_as_chromium_does() {
        for (text, points) in [
            ("0", 0.0),
            ("10mm", 28.0),
            ("20mm", 56.0),
            ("0.5in", 36.0),
            (".5IN", 36.0),
            ("1cm", 28.0),
            ("32.1mm", 90.0),
            ("96px", 72.0),
            ("96", 72.0),
            (" 1in ", 72.0),
        ] {
            assert_eq!(length(text), Some(points), "{text}");
        }
        for text in [
            "",
            ".",
            "1.",
            "-1mm",
            "1pt",
            "1e3px",
            "12345px",
            "calc(1px)",
            "1 mm",
            "1.12345in",
        ] {
            assert_eq!(length(text), None, "{text}");
        }
    }

    #[test]
    fn refuses_what_the_browser_worker_refuses() {
        for (options, part) in [
            (json!({"executablePath": "/bin/sh"}), "executablePath"),
            (json!({"format": "Tabloid"}), "format"),
            (json!({"format": null}), "format"),
            (json!({"margin": {"top": "calc(1px)"}}), "top"),
            (json!({"margin": {"gutter": "1mm"}}), "gutter"),
            (json!({"margin": []}), "margin"),
            (json!({"printBackground": "yes"}), "printBackground"),
            (
                json!({"navigationTimeoutMs": 999_999}),
                "navigationTimeoutMs",
            ),
            (
                json!({"navigationTimeoutMs": 1000.5}),
                "navigationTimeoutMs",
            ),
            (json!({"template": "rca"}), "template"),
            (json!("invalid"), "options"),
            (json!(null), "options"),
        ] {
            let message = parse_html(Some(&options)).unwrap_err();
            assert!(message.contains(part), "{options}: {message}");
        }
    }

    #[test]
    fn reads_markdown_options() {
        let options = parse_markdown(Some(&json!({"template": "rca", "title": "RCA"}))).unwrap();
        assert_eq!(options.template, Template::Rca);
        assert_eq!(options.title.as_deref(), Some("RCA"));
        assert_eq!(options.page.margin.top, Some(56.0));
        let options = parse_markdown(Some(&json!({"margin": {"top": "0"}}))).unwrap();
        assert_eq!(
            (options.page.margin.top, options.page.margin.left),
            (Some(0.0), Some(56.0))
        );
        let message = parse_markdown(Some(&json!({"template": "corporate"}))).unwrap_err();
        assert_eq!(
            message,
            "Unknown template \"corporate\". Valid templates: github, academic, rca."
        );
        assert!(parse_markdown(Some(&json!({"title": "x".repeat(501)}))).is_err());
    }
}
