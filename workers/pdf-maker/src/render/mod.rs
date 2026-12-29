//! Renders one document with the engine, with the pages, margins and fonts it would have in
//! Chromium, and says where the result would differ.
//!
//! This is a plain library: a [`Renderer`] takes HTML or Markdown and typed options, and gives a
//! PDF with notes, or a [`Failure`]. It knows nothing of HTTP, Lambda or processes. Those are the
//! crate's feature `service`; without it only this module, `markdown` and `options` are built.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub mod css;
pub mod fonts;
mod paper;
pub mod survey;
pub mod text;

use crate::markdown;
use crate::options::{MarkdownOptions, PageOptions};
use fonts::{Choice, Fonts};
use survey::Survey;

/// Something to know about a result: a code, and the name of the CSS property or the number of
/// things it is about. Never text of the document.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Note {
    pub code: Cow<'static, str>,
    pub detail: String,
}

impl Note {
    pub fn new(code: &'static str, detail: &str) -> Self {
        Self {
            code: code.into(),
            detail: detail.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RenderLimits {
    pub max_pages: usize,
    pub max_output_bytes: usize,
    pub time: Duration,
    pub memory: u64,
}

#[derive(Debug)]
pub struct Rendered {
    pub pdf: Vec<u8>,
    pub pages: usize,
    /// What is missing from the PDF, and from one by Chromium too.
    pub warnings: Vec<Note>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Failure {
    TooManyPages,
    TooLarge {
        bytes: usize,
    },
    OutOfTime,
    OutOfMemory,
    /// The engine would show this document differently.
    NeedsBrowser(Vec<Note>),
    Other(String),
}

/// CSS that Chromium 159 prints and the engine does not know, found by giving the engine every
/// property of Chromium. Other properties unknown to the engine are unknown to Chromium as well,
/// or change nothing on paper.
const NOT_IN_ENGINE: [&str; 18] = [
    "alignment-baseline",
    "baseline-shift",
    "baseline-source",
    "dominant-baseline",
    "flood-color",
    "flood-opacity",
    "font-language-override",
    "font-variant-emoji",
    "lighting-color",
    "object-view-box",
    "overflow-block",
    "overflow-inline",
    "paint-order",
    "ruby-overhang",
    "stop-color",
    "stop-opacity",
    "text-anchor",
    "text-decoration-inset",
];
/// At-rules that Chromium knows and the engine may not.
const CHROMIUM_AT_RULES: [&str; 6] = [
    "font-feature-values",
    "function",
    "position-try",
    "starting-style",
    "supports",
    "view-transition",
];
const NOT_IN_ENGINE_STARTS: [&str; 5] = ["offset", "column-rule-", "row-rule", "rule", "corner-"];

fn only_in_browser(property: &str) -> bool {
    NOT_IN_ENGINE.contains(&property)
        || NOT_IN_ENGINE_STARTS
            .iter()
            .any(|start| property.starts_with(start))
}

/// The page rule that comes before the document's own styles, as Chromium's defaults do: the paper
/// and margins of the request, and the default font. Headless Chromium shows no scroll bars. An
/// important declaration in the first layer wins over every other one.
fn page_rule(options: &PageOptions) -> String {
    let (width, height) = options.format.paper();
    let margin = options.margin;
    let side = |side: Option<f32>| side.unwrap_or(0.0);
    let background = if options.print_background {
        ""
    } else {
        "*,*::before,*::after,::marker,::first-line,::first-letter{background-color:transparent!important;background-image:none!important}"
    };
    format!(
        "<style>@page{{size:{width}pt {height}pt;margin:{}pt {}pt {}pt {}pt}}:where(html){{font-family:sans-serif}}@layer pdf-maker{{*{{scrollbar-width:none!important}}{background}}}</style>",
        side(margin.top),
        side(margin.right),
        side(margin.bottom),
        side(margin.left)
    )
}

/// Where the document's own markup starts: after its doctype, which decides how it is laid out.
fn after_doctype(html: &str) -> usize {
    let mut at = 0;
    loop {
        let rest =
            html[at..].trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\u{FEFF}');
        at = html.len() - rest.len();
        let end = |mark: &str| rest.find(mark).map(|found| at + found + mark.len());
        if rest.starts_with("<!--") {
            match end("-->") {
                Some(next) => at = next,
                None => return 0,
            }
        } else if rest
            .get(..9)
            .is_some_and(|start| start.eq_ignore_ascii_case("<!doctype"))
        {
            return end(">").unwrap_or(0);
        } else if rest.starts_with("<?") {
            match end(">") {
                Some(next) => at = next,
                None => return 0,
            }
        } else {
            return 0;
        }
    }
}

/// CSS with the names renamed that only the engine takes for a font, and with `size: landscape`
/// written out: the engine turns its own A4 there, not the paper of the request.
fn adapt_css(css: &str, options: &PageOptions) -> String {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let mut output = css.to_owned();
    for name in fonts::NOT_IN_CHROMIUM {
        let mut from = 0;
        while let Some(found) = output[from..].find(name) {
            let (start, end) = (from + found, from + found + name.len());
            let starts = output[..start].chars().next_back().is_some_and(|c| {
                c.is_ascii_whitespace() || matches!(c, ',' | ':' | '(' | '"' | '\'')
            });
            let ends = !output[end..].chars().next().is_some_and(word);
            if starts && ends {
                output.insert_str(start, "x-");
                from = end + 2;
            } else {
                from = end;
            }
        }
    }
    let (width, height) = options.format.paper();
    let mut from = 0;
    while let Some(found) = output[from..].find("size") {
        let start = from + found;
        from = start + 4;
        if output[..start].chars().next_back().is_some_and(word) {
            continue;
        }
        let Some(value) = output[from..]
            .trim_start()
            .strip_prefix(':')
            .map(str::trim_start)
        else {
            continue;
        };
        let value_at = output.len() - value.len();
        let keyword = value.split(|c| !word(c)).next().unwrap_or_default();
        let alone = value[keyword.len()..]
            .trim_start()
            .chars()
            .next()
            .is_none_or(|c| matches!(c, ';' | '}' | '!'));
        let size = match keyword.to_ascii_lowercase().as_str() {
            "landscape" if alone => format!("{height}pt {width}pt"),
            "portrait" if alone => format!("{width}pt {height}pt"),
            _ => continue,
        };
        output.replace_range(value_at..value_at + keyword.len(), &size);
    }
    output
}

/// The document as the engine gets it.
fn prepare(html: &str, options: &PageOptions) -> String {
    let start = after_doctype(html);
    let mut output = String::with_capacity(html.len() + 512);
    output.push_str(&html[..start]);
    output.push_str(&page_rule(options));
    let mut rest = &html[start..];
    let find = |text: &str, tag: &str| {
        text.as_bytes()
            .windows(tag.len())
            .position(|part| part.eq_ignore_ascii_case(tag.as_bytes()))
    };
    while let Some(open) = find(rest, "<style") {
        let Some(inside) = rest[open..].find('>').map(|end| open + end + 1) else {
            break;
        };
        let end = find(&rest[inside..], "</style").map_or(rest.len(), |end| inside + end);
        output.push_str(&rest[..inside]);
        output.push_str(&adapt_css(&rest[inside..end], options));
        rest = &rest[end..];
    }
    output.push_str(rest);
    output
}

/// The name between the first backticks of a message of the engine: a CSS property.
fn quoted(message: &str) -> &str {
    message.split('`').nth(1).unwrap_or_default()
}

/// What the engine's messages mean.
#[derive(Debug, Default)]
struct Verdict {
    /// Reasons to use a browser.
    reasons: BTreeSet<Note>,
    /// Things missing with Chromium too.
    warnings: Vec<Note>,
    /// Properties with a value the engine refused, which Chromium may take.
    refused: BTreeSet<String>,
}

impl Verdict {
    fn of(diagnostics: &[fagus::Diagnostic], survey: &Survey) -> Self {
        let mut verdict = Self::default();
        let (mut resources, mut glyphs, mut images, mut syntax) = (0, 0, 0, 0);
        for diagnostic in diagnostics {
            let message = diagnostic.message.as_str();
            // The message of a `style` attribute names its element first.
            let named = |lead: &str| {
                message
                    .split_once(lead)
                    .map_or("", |(_, rest)| quoted(rest))
            };
            match &*diagnostic.code {
                "css.unknown-property" => {
                    let property = named("unknown property ");
                    if only_in_browser(property) {
                        verdict
                            .reasons
                            .insert(Note::new("css_not_supported", property));
                    }
                }
                "css.invalid-value" => {
                    verdict
                        .refused
                        .insert(named("invalid value for ").to_owned());
                }
                // Broken CSS is skipped by the same rules in both.
                "css.parse-error"
                    if [
                        "Unexpected token",
                        "Unexpected end",
                        "Invalid empty selector",
                    ]
                    .iter()
                    .any(|start| message.contains(start))
                        || (message.contains("nknown at rule")
                            && !CHROMIUM_AT_RULES.iter().any(|name| message.contains(name))) =>
                {
                    syntax += 1;
                }
                // Missing with pdf-worker too, which has no network either. A `data:` URL is
                // there, so a browser may read what the engine could not.
                "resource.not-loaded" if !message.contains("`data:") => resources += 1,
                "image.unsupported" | "image.broken" if !survey.unusual_images => images += 1,
                "font.missing-glyph" => glyphs += 1,
                "layout.too-many-pages" => {}
                code => {
                    let code = code.replace(['.', '-'], "_");
                    verdict.reasons.insert(Note {
                        code: code.into(),
                        detail: String::new(),
                    });
                }
            }
        }
        for (code, count) in [
            ("css_syntax", syntax),
            ("image_broken", images),
            ("missing_glyph", glyphs),
            ("resource_not_loaded", resources),
        ] {
            if count > 0 {
                verdict.warnings.push(Note::new(code, &count.to_string()));
            }
        }
        verdict
    }
}

/// Renders documents, keeping its fonts and the engines it used last.
pub struct Renderer {
    fonts: Fonts,
    /// The engine of ordinary documents, and the last one with other fonts.
    ordinary: (Choice, fagus::Engine),
    other: Option<(Choice, fagus::Engine)>,
    /// The creation date of every PDF, instead of the time.
    created: Option<fagus::Date>,
}

impl Renderer {
    pub fn new(fonts: &Path, created: Option<u64>) -> std::io::Result<Self> {
        let fonts = Fonts::open(fonts)?;
        let choice = Choice::default();
        let renderer = Self {
            ordinary: (choice, fonts.engine(choice)?),
            fonts,
            other: None,
            created: created.map(fagus::Date::from_unix),
        };
        // The first document of an engine parses its own style sheet and shapes its first text.
        let _ = renderer
            .ordinary
            .1
            .render(&fagus::Document::html("<!doctype html><p><b>1</b> A"));
        Ok(renderer)
    }

    fn engine(&mut self, choice: Choice) -> std::io::Result<&fagus::Engine> {
        if self.ordinary.0 == choice {
            return Ok(&self.ordinary.1);
        }
        if self.other.as_ref().is_none_or(|(kept, _)| *kept != choice) {
            // The old one goes first: both hold their fonts in memory.
            self.other = None;
            self.other = Some((choice, self.fonts.engine(choice)?));
        }
        Ok(&self.other.as_ref().expect("made above").1)
    }

    fn run(
        &mut self,
        html: &str,
        choice: Choice,
        limits: RenderLimits,
    ) -> Result<fagus::Output, Failure> {
        let created = self.created;
        let engine = self
            .engine(choice)
            .map_err(|error| Failure::Other(error.to_string()))?;
        let mut document = fagus::Document::html(html).limits(
            fagus::Limits::new()
                .memory(Some(limits.memory))
                .time(Some(limits.time)),
        );
        if let Some(created) = created {
            document = document.created(created);
        }
        engine.render(&document).map_err(|error| match error {
            fagus::Error::MemoryBudget { .. } => Failure::OutOfMemory,
            fagus::Error::TimeLimit { .. } => Failure::OutOfTime,
            // The text of other errors may quote the document.
            _ => Failure::Other("The document could not be rendered.".to_owned()),
        })
    }

    /// Renders Markdown in one of the templates.
    pub fn render_markdown(
        &mut self,
        markdown: &str,
        options: &MarkdownOptions,
        limits: RenderLimits,
    ) -> Result<Rendered, Failure> {
        let html = markdown::page(markdown, options.template, options.title.as_deref());
        self.render(&html, &options.page, limits)
    }

    /// Whether the engine refuses a value of `property` that Chromium might take: each value of the
    /// document that is not known to be refused by both is tried on its own.
    fn refuses(&self, property: &str, survey: &Survey) -> bool {
        const MOST: usize = 64;
        let values: BTreeSet<&str> = survey
            .declarations
            .iter()
            .filter(|declaration| {
                declaration.name == property && !css::refused_by_all(&declaration.value)
            })
            .map(|declaration| declaration.value.as_str())
            .collect();
        let known = survey
            .declarations
            .iter()
            .any(|declaration| declaration.name == property);
        if !known || values.len() > MOST || values.iter().any(|value| value.contains("</")) {
            return true;
        }
        let rules: String = values
            .iter()
            .map(|value| {
                // `size` is a descriptor of pages.
                let selector = if property == "size" { "@page" } else { "p" };
                format!("{selector}{{{property}:{value}}}")
            })
            .collect();
        self.ordinary
            .1
            .render(&fagus::Document::html(format!(
                "<!doctype html><style>{rules}</style>"
            )))
            .map_or(true, |output| {
                output
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "css.invalid-value")
            })
    }

    pub fn render(
        &mut self,
        html: &str,
        options: &PageOptions,
        limits: RenderLimits,
    ) -> Result<Rendered, Failure> {
        let (width, height) = options.format.paper();
        let sum = |a: Option<f32>, b: Option<f32>| a.unwrap_or(0.0) + b.unwrap_or(0.0);
        if sum(options.margin.left, options.margin.right) >= width
            || sum(options.margin.top, options.margin.bottom) >= height
        {
            return Err(Failure::Other(
                "The margins leave no room on the page.".to_owned(),
            ));
        }

        let survey = Survey::of(html);
        let mut reasons: BTreeSet<Note> = survey.reasons(options).into_iter().collect();
        let prepared = prepare(html, options);
        let choice = Choice::of(&survey);
        let mut output = self.run(&prepared, choice, limits)?;
        let complete = choice.complete();
        if choice != complete
            && output
                .diagnostics
                .iter()
                .any(|d| d.code == "font.missing-glyph")
        {
            output = self.run(&prepared, complete, limits)?;
        }

        let verdict = Verdict::of(&output.diagnostics, &survey);
        let mut warnings = verdict.warnings;
        reasons.extend(verdict.reasons);
        for property in &verdict.refused {
            if self.refuses(property, &survey) {
                reasons.insert(Note::new("css_value_not_understood", property));
            }
        }
        if output.pages > limits.max_pages {
            return Err(Failure::TooManyPages);
        }
        if !reasons.is_empty() {
            return Err(Failure::NeedsBrowser(reasons.into_iter().collect()));
        }
        if survey.scripts > 0 {
            warnings.push(Note::new("script_not_run", &survey.scripts.to_string()));
        }
        let mut pdf = output.pdf;
        if !options.prefer_css_page_size && survey.sizes_pages() {
            pdf = paper::put_on(pdf, (width, height)).map_err(|_| {
                Failure::Other("The pages could not be put on the paper.".to_owned())
            })?;
        }
        if pdf.len() > limits.max_output_bytes {
            return Err(Failure::TooLarge { bytes: pdf.len() });
        }
        Ok(Rendered {
            pdf,
            pages: output.pages,
            warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{Format, Margin};

    #[test]
    fn the_page_rule_follows_the_doctype() {
        for (html, start) in [
            ("<!doctype html><p>x", 15),
            ("\u{FEFF} <!-- a > b --><!DOCTYPE html>\n<p>", 33),
            ("<?xml version='1.0'?><!DOCTYPE html><p>", 36),
            ("<p>x", 0),
            ("<!-- open", 0),
            ("", 0),
        ] {
            assert_eq!(after_doctype(html), start, "{html}");
        }
        let html = prepare("<!doctype html><html lang=en><p>x", &PageOptions::default());
        assert!(
            html.starts_with(
                "<!doctype html><style>@page{size:596pt 842pt;margin:0pt 0pt 0pt 0pt}"
            )
        );
        assert!(html.ends_with("</style><html lang=en><p>x"));
    }

    #[test]
    fn margins_are_only_defaults() {
        let options = PageOptions {
            format: Format::Letter,
            margin: Margin {
                top: Some(56.0),
                left: Some(28.0),
                ..Margin::default()
            },
            ..PageOptions::default()
        };
        assert!(page_rule(&options).contains("size:612pt 792pt;margin:56pt 0pt 0pt 28pt"));
    }

    #[test]
    fn adapts_only_what_the_engine_reads_differently() {
        let letter = PageOptions {
            format: Format::Letter,
            ..PageOptions::default()
        };
        for (css, adapted) in [
            (
                "@page{size: landscape;margin:1in}",
                "@page{size: 792pt 612pt;margin:1in}",
            ),
            ("@page{size:portrait}", "@page{size:612pt 792pt}"),
            ("@page{size:A5 landscape}", "@page{size:A5 landscape}"),
            (
                "p{font-size:12px}.size{x:landscape}",
                "p{font-size:12px}.size{x:landscape}",
            ),
            (
                "p{font-family:-apple-system,ui-monospace, Menlo}",
                "p{font-family:x--apple-system,x-ui-monospace, Menlo}",
            ),
            (".ui-serif{--f:ui-serif}", ".ui-serif{--f:x-ui-serif}"),
        ] {
            assert_eq!(adapt_css(css, &letter), adapted);
        }
        let html = prepare(
            "<p>size: landscape</p><STYLE>@page{size:landscape}</STYLE>x",
            &letter,
        );
        assert!(html.ends_with("<p>size: landscape</p><STYLE>@page{size:792pt 612pt}</STYLE>x"));
    }

    #[test]
    fn tells_what_both_ignore_from_what_a_browser_shows() {
        let diagnostic = |code: &'static str, message: &str| {
            fagus::Diagnostic::new(fagus::Severity::Warning, code, message, "<style> 1")
        };
        let messages = [
            diagnostic(
                "css.unknown-property",
                "unknown property `colr`; the declaration is ignored",
            ),
            diagnostic(
                "css.unknown-property",
                "`style` attribute of <p>: unknown property `paint-order`; the declaration is ignored",
            ),
            diagnostic(
                "css.invalid-value",
                "invalid value for `width`; the declaration is ignored",
            ),
            diagnostic(
                "resource.not-loaded",
                "image `https://example.com/a.png` could not be loaded",
            ),
            diagnostic("font.missing-glyph", "no font has glyphs for 1 character"),
            diagnostic(
                "css.parse-error",
                "Unexpected token Semicolon; the rule or declaration is ignored",
            ),
        ];
        let verdict = Verdict::of(&messages, &Survey::default());
        assert_eq!(
            verdict.reasons.into_iter().collect::<Vec<_>>(),
            [Note::new("css_not_supported", "paint-order")]
        );
        assert_eq!(verdict.refused.into_iter().collect::<Vec<_>>(), ["width"]);
        assert_eq!(
            verdict.warnings,
            [
                Note::new("css_syntax", "1"),
                Note::new("missing_glyph", "1"),
                Note::new("resource_not_loaded", "1")
            ]
        );
    }
}
