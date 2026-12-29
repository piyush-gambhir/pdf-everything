//! What a document holds, read before it is rendered: the languages and characters that decide its
//! fonts, scripts, and CSS that a browser and the engine treat differently without a word.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use html5ever::buffer_queue::BufferQueue;
use html5ever::tokenizer::{
    Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
    states::{Rawtext, Rcdata, ScriptData},
};

use super::css::{self, Declaration};
use super::text::{is_cjk, is_emoji};
use super::{Note, fonts};
use crate::options::PageOptions;

#[derive(Debug, Default)]
pub struct Survey {
    pub cjk: bool,
    pub emoji: bool,
    /// The `lang` of the root element, then those of others.
    pub languages: Vec<String>,
    /// Scripts, which nothing runs: neither this service nor pdf-worker.
    pub scripts: usize,
    pub declarations: Vec<Declaration>,
    blocks: usize,
    /// Attributes that name fonts outside CSS.
    font_attributes: Vec<String>,
    /// Images in formats that the engine shows and a browser does not.
    foreign_images: bool,
    light_attributes: bool,
    /// Buttons, fields, meters: Chromium draws them with their colors even without backgrounds.
    controls: bool,
    /// Images that the engine may fail to read while a browser reads them.
    pub unusual_images: bool,
    /// Elements that the engine draws differently.
    elements: BTreeSet<&'static str>,
    /// Text in SVG, and whether it is of a kind that the engine sets in another font.
    svg_text: bool,
    svg_text_differs: bool,
}

/// Frames start without the page's default font, players show their controls, a `<canvas>` without
/// scripts shows what is inside it, and a `<textarea>` keeps room for a scroll bar.
const ELEMENTS: [&str; 7] = [
    "audio", "canvas", "embed", "iframe", "object", "textarea", "video",
];

/// Prefixed properties that the engine drops without a word, each tried beside Chromium.
const DROPPED: [&str; 18] = [
    "background-origin",
    "background-size",
    "border-image",
    "box-reflect",
    "column-count",
    "column-gap",
    "column-rule",
    "column-span",
    "column-width",
    "columns",
    "filter",
    "opacity",
    "order",
    "perspective",
    "shape-outside",
    "text-combine",
    "text-orientation",
    "text-security",
];
const DROPPED_STARTS: [&str; 14] = [
    "border-after",
    "border-before",
    "border-end",
    "border-start",
    "logical-",
    "margin-",
    "mask",
    "max-logical-",
    "min-logical-",
    "padding-",
    "text-stroke",
    "border-horizontal",
    "border-vertical",
    "ruby",
];

/// The SVG images among the `data:` URLs of a text, decoded.
fn svg_images(text: &str) -> Vec<String> {
    const START: &str = "data:image/svg+xml";
    let mut found = Vec::new();
    for (at, _) in text.match_indices(START) {
        let Some((kind, data)) = text[at + START.len()..].split_once(',') else {
            continue;
        };
        if kind.ends_with("base64") {
            let encoded: Vec<u8> = data
                .bytes()
                .filter(|byte| !byte.is_ascii_whitespace())
                .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
                .collect();
            if let Ok(decoded) = STANDARD_NO_PAD.decode(encoded) {
                found.push(String::from_utf8_lossy(&decoded).into_owned());
            }
        } else {
            let mut bytes = Vec::with_capacity(data.len());
            let mut rest = data.as_bytes();
            while let [first, after @ ..] = rest {
                let escaped = (*first == b'%')
                    .then(|| std::str::from_utf8(after.get(..2)?).ok())
                    .flatten()
                    .and_then(|digits| u8::from_str_radix(digits, 16).ok());
                bytes.push(escaped.unwrap_or(*first));
                rest = if escaped.is_some() {
                    &after[2..]
                } else {
                    after
                };
            }
            found.push(String::from_utf8_lossy(&bytes).into_owned());
        }
    }
    found
}

/// The engine sets all of an SVG text in another font when its own lacks one of the characters;
/// these are in every font of the set.
fn in_every_font(character: char) -> bool {
    character <= '\u{FF}' || "–—‘’“”•…€™".contains(character)
}

/// Nested documents (`srcdoc`) are read to this depth, as deep as the engine lays them out.
const FRAMES: usize = 8;

#[derive(Default)]
struct Reader {
    survey: RefCell<Survey>,
    in_style: Cell<bool>,
    /// How many `<svg>` are open.
    in_svg: Cell<usize>,
    style: RefCell<String>,
    depth: usize,
}

impl Survey {
    pub fn of(html: &str) -> Self {
        Self::at(html, 0)
    }

    fn at(html: &str, depth: usize) -> Self {
        let input = BufferQueue::default();
        input.push_back(html.into());
        let tokenizer = Tokenizer::new(
            Reader {
                depth,
                ..Reader::default()
            },
            TokenizerOpts::default(),
        );
        let _ = tokenizer.feed(&input);
        tokenizer.end();
        tokenizer.sink.survey.into_inner()
    }

    fn see(&mut self, text: &str) {
        if text.is_ascii() || (self.cjk && self.emoji) {
            return;
        }
        for character in text.chars() {
            self.cjk |= is_cjk(character);
            self.emoji |= is_emoji(character);
        }
    }

    fn svg_image(&mut self, text: &str, depth: usize) {
        for image in svg_images(text) {
            self.unusual_images = true;
            let inside = Self::at(&image, depth + 1);
            self.svg_text |= inside.svg_text;
            // Without a font it gets the serif one here, and the sans-serif one in Chromium.
            self.svg_text_differs |= inside.svg_text_differs
                || (inside.svg_text && inside.font_lists().next().is_none());
        }
    }

    fn style(&mut self, css: &str, depth: usize) {
        self.see(css);
        if depth < FRAMES {
            self.svg_image(css, depth);
        }
        for character in css::escaped(css) {
            self.cjk |= is_cjk(character);
            self.emoji |= is_emoji(character);
        }
        self.blocks += 1;
        let mut last = self.blocks;
        for mut declaration in css::declarations(css) {
            declaration.block += self.blocks;
            last = declaration.block;
            self.declarations.push(declaration);
        }
        self.blocks = last;
    }

    /// Whether a rule rounds a table and hides what overflows it: the engine loses its border at
    /// the corners then. A rule that sets borders of tables is about one, whatever its selector.
    fn rounds_a_table(&self) -> bool {
        self.declarations
            .chunk_by(|one, next| one.block == next.block)
            .any(|rule| {
                let has = |name: &str, not: &str| {
                    rule.iter()
                        .any(|declaration| declaration.name == name && declaration.value != not)
                };
                has("border-radius", "0")
                    && has("overflow", "visible")
                    && (rule[0].table || has("border-collapse", "") || has("border-spacing", ""))
            })
    }

    fn merge(&mut self, other: Self) {
        self.cjk |= other.cjk;
        self.emoji |= other.emoji;
        self.languages.extend(other.languages);
        self.scripts += other.scripts;
        let blocks = self.blocks;
        self.declarations
            .extend(other.declarations.into_iter().map(|mut declaration| {
                declaration.block += blocks;
                declaration
            }));
        self.blocks += other.blocks;
        self.font_attributes.extend(other.font_attributes);
        self.foreign_images |= other.foreign_images;
        self.light_attributes |= other.light_attributes;
        self.controls |= other.controls;
        self.elements.extend(other.elements);
        self.unusual_images |= other.unusual_images;
        self.svg_text |= other.svg_text;
        self.svg_text_differs |= other.svg_text_differs;
    }

    fn element(&mut self, tag: &Tag, depth: usize) {
        let element = &*tag.name;
        self.controls |=
            ["button", "input", "meter", "progress", "select", "textarea"].contains(&element);
        self.elements
            .extend(ELEMENTS.into_iter().find(|name| *name == element));
        let mut kind = None;
        for attribute in &tag.attrs {
            let value = &*attribute.value;
            self.see(value);
            match &*attribute.name.local {
                "lang" | "xml:lang" if element == "html" => {
                    self.languages.insert(0, value.trim().to_lowercase());
                }
                "lang" | "xml:lang" => self.languages.push(value.trim().to_lowercase()),
                "style" => {
                    let before = self.declarations.len();
                    self.style(value, depth);
                    for declaration in &mut self.declarations[before..] {
                        declaration.table = element == "table";
                    }
                }
                "type" => kind = Some(value.trim().to_lowercase()),
                "face" | "font-family" => self.font_attributes.push(value.to_lowercase()),
                "color" if element == "font" => {
                    self.light_attributes |= !css::stays_dark(&value.to_lowercase());
                }
                "text" if element == "body" => {
                    self.light_attributes |= !css::stays_dark(&value.to_lowercase());
                }
                "srcdoc" if depth < FRAMES => self.merge(Self::at(value, depth + 1)),
                "src" | "data" | "href" | "srcset" => {
                    if depth < FRAMES {
                        self.svg_image(value, depth);
                    }
                    let start = value.get(..24).unwrap_or(value).to_lowercase();
                    self.foreign_images |= ["data:image/tiff", "data:application/pdf"]
                        .iter()
                        .any(|kind| start.starts_with(kind));
                }
                _ => {}
            }
        }
        let runs = kind.is_none_or(|kind| {
            kind.is_empty()
                || kind == "module"
                || kind.contains("javascript")
                || kind.contains("ecmascript")
        });
        if element == "script" && runs {
            self.scripts += 1;
        }
    }

    /// The families of every font list of the document.
    fn font_lists(&self) -> impl Iterator<Item = Vec<&str>> {
        let declared = self.declarations.iter().filter_map(|declaration| {
            match declaration.name.as_str() {
                "font-family" => Some(declaration.value.as_str()),
                // The families follow the size, the only part that cannot be missing.
                "font" => declaration
                    .value
                    .split_once(|c: char| c.is_ascii_digit())
                    .and_then(|(_, rest)| rest.split_once(' '))
                    .map(|(_, families)| families),
                _ => None,
            }
        });
        declared
            .chain(self.font_attributes.iter().map(String::as_str))
            .map(|list| css::list(list).into_iter().map(css::unquoted).collect())
    }

    /// Whether the document names a family that contains `part`.
    pub fn names_font(&self, part: &str) -> bool {
        self.font_lists().flatten().any(|name| name.contains(part))
    }

    /// Whether it asks for the serif font.
    pub fn uses_serif(&self) -> bool {
        self.font_lists()
            .flatten()
            .any(|name| name == "serif" || name.contains("noto serif"))
            // A list in a variable is not looked into.
            || self
                .declarations
                .iter()
                .any(|d| d.name.starts_with("--") && css::list(&d.value).contains(&"serif"))
    }

    /// Whether the document sets the size of its pages.
    pub fn sizes_pages(&self) -> bool {
        self.declarations
            .iter()
            .any(|declaration| declaration.name == "size")
    }

    /// Why only a browser would show this document as Chromium does, as far as reading it tells.
    pub fn reasons(&self, options: &PageOptions) -> Vec<Note> {
        let mut reasons = BTreeSet::new();
        for Declaration { name, value, .. } in &self.declarations {
            let unprefixed = name.strip_prefix("-webkit-").unwrap_or(name);
            if unprefixed == "backdrop-filter" && value != "none" {
                reasons.insert(Note::new("css_not_supported", unprefixed));
            }
            let dropped = name.starts_with("-webkit-")
                && (DROPPED.contains(&unprefixed)
                    || DROPPED_STARTS
                        .iter()
                        .any(|start| unprefixed.starts_with(start)))
                && !self
                    .declarations
                    .iter()
                    .any(|other| other.name == unprefixed && other.value == *value);
            let in_space = (unprefixed == "perspective" && value != "none")
                || (unprefixed == "transform" && value.contains("perspective("));
            if dropped || in_space {
                reasons.insert(Note::new("css_not_supported", name));
            }
            if (["font", "font-family", "all"].contains(&name.as_str()) && value == "initial")
                || (name == "font-family" && value.contains("-webkit-standard"))
            {
                reasons.insert(Note::new("font_name", name));
            }
            // The engine prints these, and browsers ignore them.
            let print_only = matches!(
                name.as_str(),
                "string-set" | "hanging-punctuation" | "float-reference"
            ) || ["bookmark-", "footnote-", "-fagus-"]
                .iter()
                .any(|start| name.starts_with(start))
                || (name == "float" && value == "footnote")
                || (name == "position" && value.starts_with("running("))
                || (name == "content"
                    && [
                        "target-counter",
                        "target-text(",
                        "leader(",
                        "element(",
                        "string(",
                    ]
                    .iter()
                    .any(|function| value.contains(function)));
            if print_only {
                reasons.insert(Note::new("css_browsers_ignore", name));
            }
            if !options.print_background {
                if name.ends_with("print-color-adjust") && value == "exact" {
                    reasons.insert(Note::new("background_kept_by_document", name));
                }
                if name == "color" && !css::stays_dark(value) {
                    reasons.insert(Note::new("light_text_without_background", name));
                }
            }
        }
        if !options.print_background && self.light_attributes {
            reasons.insert(Note::new("light_text_without_background", "color"));
        }
        if !options.print_background && self.controls {
            reasons.insert(Note::new("control_without_background", "form"));
        }
        for element in &self.elements {
            reasons.insert(Note::new("element_not_supported", element));
        }
        if self.rounds_a_table() {
            reasons.insert(Note::new("rounded_table", "border-radius"));
        }
        if self.svg_text_differs {
            reasons.insert(Note::new("svg_text", "font"));
        }
        if self.foreign_images {
            reasons.insert(Note::new("image_browsers_do_not_show", "tiff or pdf"));
        }
        let declared: Vec<&str> = self
            .declarations
            .iter()
            .filter(|declaration| declaration.name == css::FONT_FACE)
            .map(|declaration| css::unquoted(&declaration.value))
            .collect();
        for list in self.font_lists() {
            if let Some(name) = fonts::misread(&list, &declared) {
                reasons.insert(Note::new("font_name", &name));
            }
            // SVG text does not go on to the next family of a list.
            if self.svg_text
                && list.first() == Some(&"inter")
                && !declared.contains(&"inter")
                && list.iter().any(|name| {
                    fonts::INSTALLED.contains(name)
                        || declared.contains(name)
                        || *name == "serif"
                        || *name == "monospace"
                })
            {
                reasons.insert(Note::new("svg_text", "inter"));
            }
        }
        let chinese_or_japanese: BTreeSet<_> = self
            .languages
            .iter()
            .filter_map(|language| fonts::Han::of(language))
            .collect();
        if self.cjk && chinese_or_japanese.len() > 1 {
            reasons.insert(Note::new("several_east_asian_languages", "lang"));
        }
        reasons.into_iter().collect()
    }
}

impl TokenSink for Reader {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        match token {
            Token::CharacterTokens(text) => {
                if self.in_style.get() {
                    self.style.borrow_mut().push_str(&text);
                } else {
                    let mut survey = self.survey.borrow_mut();
                    survey.see(&text);
                    if self.in_svg.get() > 0 && !text.trim().is_empty() {
                        survey.svg_text = true;
                        survey.svg_text_differs |= !text.chars().all(in_every_font);
                    }
                }
            }
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => {
                self.survey.borrow_mut().element(&tag, self.depth);
                match &*tag.name {
                    "svg" if !tag.self_closing => self.in_svg.set(self.in_svg.get() + 1),
                    "style" => {
                        self.in_style.set(true);
                        return TokenSinkResult::RawData(Rawtext);
                    }
                    "script" => return TokenSinkResult::RawData(ScriptData),
                    "title" | "textarea" => return TokenSinkResult::RawData(Rcdata),
                    "xmp" | "iframe" | "noembed" | "noframes" => {
                        return TokenSinkResult::RawData(Rawtext);
                    }
                    _ => {}
                }
            }
            Token::TagToken(tag) if &*tag.name == "style" => {
                self.in_style.set(false);
                let css = self.style.take();
                self.survey.borrow_mut().style(&css, self.depth);
            }
            Token::TagToken(tag) if &*tag.name == "svg" => {
                self.in_svg.set(self.in_svg.get().saturating_sub(1));
            }
            Token::EOFToken => {
                let css = self.style.take();
                self.survey.borrow_mut().style(&css, self.depth);
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reasons(html: &str, options: &PageOptions) -> Vec<String> {
        Survey::of(html)
            .reasons(options)
            .into_iter()
            .map(|note| note.code.into_owned())
            .collect()
    }

    #[test]
    fn reads_languages_characters_and_scripts() {
        let survey = Survey::of(
            "<!doctype html><p lang=hi>x</p><html lang=EN><script>'中'</script><script type='application/json'>{}</script>\
             <title>&#20013;</title><style>p::before{content:'\\1F600'}</style>",
        );
        assert_eq!(survey.languages, ["en", "hi"]);
        assert_eq!(survey.scripts, 1);
        assert!(survey.cjk && survey.emoji);
        let plain = Survey::of("<p style='color:red'>Total ₹ 100 → नमस्ते</p>");
        assert!(!plain.cjk && !plain.emoji);
        assert_eq!(plain.declarations.len(), 1);
    }

    #[test]
    fn finds_what_only_a_browser_shows() {
        let options = PageOptions::default();
        assert_eq!(
            reasons("<style>.a{backdrop-filter:blur(2px)}</style>", &options),
            ["css_not_supported"]
        );
        assert_eq!(
            reasons(
                "<iframe srcdoc=\"<p style='float:footnote'>\"></iframe>",
                &options
            ),
            ["css_browsers_ignore", "element_not_supported"]
        );
        for fine in [
            "<style>.footnote{color:red}.a{backdrop-filter:none}</style>",
            "<p>backdrop-filter: blur(1px)</p>",
            "<style>@page{@bottom-right{content:counter(page)}}</style>",
        ] {
            assert!(reasons(fine, &options).is_empty(), "{fine}");
        }
    }

    #[test]
    fn light_text_needs_its_background() {
        let html = "<th style='background:#123;color:#fff'>x</th>";
        assert!(reasons(html, &PageOptions::default()).is_empty());
        let without = PageOptions {
            print_background: false,
            ..PageOptions::default()
        };
        assert_eq!(reasons(html, &without), ["light_text_without_background"]);
        assert!(reasons("<p style='color:#333;background:#eee'>x</p>", &without).is_empty());
    }

    #[test]
    fn says_when_font_names_mean_something_else_here() {
        let options = PageOptions::default();
        assert!(
            reasons(
                "<p style=\"font-family:-apple-system,Arial,sans-serif\">x</p>",
                &options
            )
            .is_empty()
        );
        assert_eq!(
            reasons(
                "<p style=\"font-family:-apple-system,'Open Sans'\">x</p>",
                &options
            ),
            ["font_name"]
        );
        assert_eq!(
            reasons(
                "<p style=\"font:12px/1.5 'Open Sans SemiBold'\">x</p>",
                &options
            ),
            ["font_name"]
        );
    }

    #[test]
    fn finds_what_the_engine_drops_without_a_word() {
        let options = PageOptions::default();
        for (html, code) in [
            (
                "<p style='-webkit-text-stroke:1px red'>",
                "css_not_supported",
            ),
            (
                "<p style='transform:perspective(9px) rotateY(3deg)'>",
                "css_not_supported",
            ),
            ("<p style='font-family:initial'>", "font_name"),
            (
                "<style>.x table{border-radius:4px;overflow:hidden}</style>",
                "rounded_table",
            ),
            (
                "<table style='overflow:hidden;border-radius:4px'>",
                "rounded_table",
            ),
            ("<svg><text>Total ₹ 5</text></svg>", "svg_text"),
            (
                "<img src=\"data:image/svg+xml,%3Csvg%3E%3Ctext%3Ex%3C/text%3E%3C/svg%3E\">",
                "svg_text",
            ),
            (
                "<p style=\"background:url('data:image/svg+xml;base64,PHN2Zz48dGV4dD54PC90ZXh0Pjwvc3ZnPg==')\">",
                "svg_text",
            ),
        ] {
            assert_eq!(reasons(html, &options), [code], "{html}");
        }
        for fine in [
            "<style>a{-webkit-filter:none;filter:none;-webkit-box-shadow:0 0 1px}</style>",
            "<style>table{border-radius:4px}.card{border-radius:4px;overflow:hidden}</style>",
            "<svg><text>Café – 5 €</text></svg><p>₹</p>",
            "<img src=\"data:image/svg+xml,<svg><text font-family='Arial'>x</text></svg>\">",
        ] {
            assert!(reasons(fine, &options).is_empty(), "{fine}");
        }
    }

    #[test]
    fn several_han_languages_need_several_fonts() {
        let options = PageOptions::default();
        let html = "<html lang=ja><p>骨</p><p lang=zh-CN>骨</p>";
        assert_eq!(reasons(html, &options), ["several_east_asian_languages"]);
        assert!(reasons("<html lang=en><p lang=ja>骨</p>", &options).is_empty());
    }
}
