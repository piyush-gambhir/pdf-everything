//! What a document is made of, as a list of keys: each element, attribute, selector, property and
//! kind of value in it. The engine makes a document only when every key is in `accepted.txt`, and
//! a key is in that file only because a design that uses it looks the same as in Chromium
//! (`fidelity/`). A key that is not there, and CSS that cannot be read, is a reason to use a
//! browser. Nothing here lists what is wrong: what has not been proven is refused.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::OnceLock;

use super::css::{self, Attribute, Combinator, Compound, Declaration, Pseudo, Value};
use super::document::{Document, Element, attribute};
use super::expect::{self, Margins, Node};
use super::template::Shape;
use super::text::{self, is_cjk, is_emoji};
use super::{Note, fonts, image, names};
use crate::options::PageOptions;

fn accepted() -> &'static HashSet<&'static str> {
    static ACCEPTED: OnceLock<HashSet<&'static str>> = OnceLock::new();
    ACCEPTED.get_or_init(|| {
        include_str!("accepted.txt")
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect()
    })
}

#[derive(Debug, Default)]
pub struct Survey {
    pub keys: BTreeSet<String>,
    /// Reasons that are about a combination, not about one key.
    pub reasons: BTreeSet<Note>,
    pub cjk: bool,
    /// The forms of Chinese characters that the languages around them ask for.
    pub han: BTreeSet<fonts::Han>,
    variant: fonts::Han,
    pub emoji: bool,
    /// The `lang` of the root element, then those of others.
    pub languages: Vec<String>,
    pub scripts: usize,
    /// Images that nothing will load: they are on the network.
    pub missing_images: usize,
    /// How the document is built, to hold it against the templates that are proven.
    pub shape: Shape,
    /// The tables and the elements with columns, by their place among the elements.
    pub breakable: Vec<usize>,
    /// The block that the text of each element flows in.
    pub blocks: Vec<usize>,
    /// What must be seen of each element, in the order of the document.
    pub nodes: Vec<Node>,
    pub margins: Margins,
    /// The ids of the items of each flex and grid container, which must be on one page.
    pub beside: Vec<Vec<String>>,
    /// The ids of the underlined parts of lines.
    pub underlined: Vec<String>,
    /// The size of the pages in points, where the document sets it.
    pub page_size: Option<(f32, f32)>,
    has_text: bool,
    font_lists: Vec<Vec<String>>,
    /// The font of the text that is being looked at, and what was seen in it.
    font: Font,
    seen: HashSet<(char, Font)>,
    /// The block of the text that is being looked at, and the signs in the text of each block.
    block: usize,
    signs: HashMap<(usize, Font), BTreeSet<char>>,
}

/// What decides which font a character comes from: the first family that is there, whether fonts
/// of the document come before it, and the style.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Font {
    family: Rc<str>,
    weight: u16,
    italic: bool,
}

impl Default for Font {
    fn default() -> Self {
        Self {
            family: "no family".into(),
            weight: 400,
            italic: false,
        }
    }
}

impl std::fmt::Display for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.family)?;
        f.write_str(match self.weight {
            0..600 => "",
            600..=700 => " bold",
            _ => " heavy",
        })?;
        f.write_str(if self.italic { " italic" } else { "" })
    }
}

impl Font {
    /// The font of an element or its generated content in one with this font.
    fn inside(
        &self,
        tag: &str,
        declarations: &[Rc<Declaration>],
        embedded: &HashSet<String>,
    ) -> Self {
        let mut font = self.clone();
        match tag {
            "b" | "strong" => font.weight = bolder(font.weight),
            "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => font.weight = 700,
            "i" | "em" | "cite" | "var" | "dfn" | "address" => font.italic = true,
            "code" | "kbd" | "samp" | "tt" | "pre" => font.family = "monospace".into(),
            _ => {}
        }
        for declaration in declarations {
            let values = &declaration.values;
            let word = match values.as_slice() {
                [Value::Ident(word)] => word.as_str(),
                _ => "",
            };
            match declaration.name.as_str() {
                "font-weight" => font.weigh(&values[..], self.weight),
                "font-style" if word != "inherit" => {
                    font.italic = ["italic", "oblique"].contains(&word);
                }
                "font-family" if word != "inherit" => {
                    font.family = family(css::families(values), embedded);
                }
                "font" if word != "inherit" => {
                    if let Some(all) = css::font(values) {
                        font.weight = 400;
                        font.italic = false;
                        for value in all.before {
                            match value {
                                Value::Ident(word) if word == "italic" || word == "oblique" => {
                                    font.italic = true;
                                }
                                value => font.weigh(std::slice::from_ref(value), self.weight),
                            }
                        }
                        font.family = family(css::families(all.families), embedded);
                    }
                }
                _ => {}
            }
        }
        font
    }

    /// Sets the weight that a declaration gives, for an element in one with the weight `outer`.
    fn weigh(&mut self, values: &[Value], outer: u16) {
        self.weight = match values {
            [Value::Number(weight)] => *weight as u16,
            [Value::Ident(word)] => match word.as_str() {
                "bold" => 700,
                "normal" | "initial" => 400,
                "bolder" => bolder(outer),
                "lighter" if outer < 550 => 100,
                "lighter" if outer < 750 => 400,
                "lighter" => 700,
                "inherit" | "unset" => outer,
                _ => return,
            },
            _ => return,
        };
    }
}

/// The weight of `bolder` in text of another weight.
fn bolder(outer: u16) -> u16 {
    match outer {
        0..350 => 400,
        350..550 => 700,
        _ => 900,
    }
}

/// The families of a list that matter for a character: the fonts of the document, then the first
/// of the system. Any name the system does not know stands for the same font.
fn family(names: Option<Vec<String>>, embedded: &HashSet<String>) -> Rc<str> {
    let mut own = "";
    for name in names.unwrap_or_default() {
        if embedded.contains(&name) {
            own = "embedded and ";
        } else if fonts::GENERIC.contains(&name.as_str())
            || fonts::INSTALLED.contains(&name.as_str())
        {
            return format!("{own}{name}").into();
        } else if !fonts::NOT_IN_CHROMIUM.contains(&name.as_str()) {
            return format!("{own}other family").into();
        }
    }
    format!("{own}no family").into()
}

const COLORS: &str = " aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white whitesmoke yellow yellowgreen ";

fn names_color(name: &str) -> bool {
    COLORS.contains(&format!(" {name} "))
}

fn hash_kind(digits: &str) -> &'static str {
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return "<bad-color>";
    }
    match digits.len() {
        3 | 6 => "<color>",
        4 | 8 => "<color-alpha>",
        _ => "<bad-color>",
    }
}

const MOST_REASONS: usize = 20;

/// Lengths past this are not found in documents, and engines differ in what they do with them.
const LONGEST: f32 = 4000.0;

fn signed(value: f32, kind: &str) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else if value < 0.0 {
        format!("-{kind}")
    } else {
        kind.to_owned()
    }
}

/// A length in CSS pixels, where its unit has a fixed size.
pub fn pixels(value: f32, unit: &str) -> Option<f32> {
    Some(
        value
            * match unit {
                "px" => 1.0,
                "pt" => 96.0 / 72.0,
                "pc" => 16.0,
                "in" => 96.0,
                "cm" => 96.0 / 2.54,
                "mm" => 96.0 / 25.4,
                _ => return None,
            },
    )
}

/// The kind of a value: values of one kind differ only in how much.
fn kinds(property: &str, value: &Value, found: &mut Vec<String>) {
    let kind = match value {
        Value::Comma => return,
        Value::Ident(name) if names_color(name) => "<color>".to_owned(),
        Value::Ident(name) => names::name(name, "unknown value").into_owned(),
        Value::Text(_) => "<text>".to_owned(),
        Value::Number(value) if property == "opacity" => if *value < 0.1 {
            "<unreadable>"
        } else if *value < 1.0 {
            "<part>"
        } else {
            "1"
        }
        .to_owned(),
        Value::Number(value) => signed(*value, "<number>"),
        Value::Percent(value) if value.abs() > 100.0 => "<percent-over>".to_owned(),
        Value::Percent(value) => signed(*value, "<percent>"),
        Value::Length(value, unit) if value.abs() > LONGEST => "<long>".to_owned(),
        Value::Length(value, unit) => match unit.as_str() {
            "em" => signed(*value, "<em>"),
            "rem" => signed(*value, "<rem>"),
            // Lines have whole pixels: how others are rounded depends on where they are.
            unit if property.starts_with("border")
                && !property.contains("radius")
                && pixels(*value, unit)
                    .is_some_and(|width| (width - width.round()).abs() > 0.01) =>
            {
                "<length-part>".to_owned()
            }
            unit if pixels(1.0, unit).is_some() => signed(*value, "<length>"),
            unit => format!("<{}>", names::name(unit, "unknown unit")),
        },
        Value::Hash(digits) => hash_kind(digits).to_owned(),
        Value::Url(url) => format!("url({})", image::kind(url)),
        Value::Slash => "/".to_owned(),
        Value::Other(other) => other.to_string(),
        Value::Function(name, inner) => {
            let plain = inner
                .iter()
                .all(|value| matches!(value, Value::Number(_) | Value::Comma));
            let parts = inner.iter().filter(|value| **value != Value::Comma).count();
            match name.as_str() {
                "rgb" | "rgba" if plain && parts == 3 => "<color>".to_owned(),
                "rgb" | "rgba" if plain && parts == 4 => "<color-alpha>".to_owned(),
                // Counters have names of their own, but those of pages are others.
                "counter" | "counters" => {
                    let what = match inner.as_slice() {
                        [Value::Ident(of)] if of == "page" || of == "pages" => of.as_str(),
                        [Value::Ident(_)] => "<name>",
                        [Value::Ident(_), Value::Comma, Value::Text(_)] => "<name>,<text>",
                        _ => "unknown value",
                    };
                    format!("{name}({what})")
                }
                _ => {
                    let name = names::name(name, "unknown function");
                    if parts == 0 {
                        found.push(format!("{name}()"));
                    }
                    for value in inner {
                        let mut nested = Vec::new();
                        kinds(property, value, &mut nested);
                        found.extend(nested.into_iter().map(|kind| format!("{name}({kind})")));
                    }
                    return;
                }
            }
        }
    };
    found.push(kind);
}

/// Which elements are laid out alike: a property that works on one of them works on the others.
fn group(element: &Element) -> &'static str {
    let by_tag = match element.tag.as_str() {
        "html" | "body" => "body",
        "table" => "table",
        "thead" | "tbody" | "tfoot" | "tr" => "row",
        "td" | "th" => "cell",
        "col" | "colgroup" => "column",
        "caption" => "caption",
        "img" => "image",
        "li" | "dt" | "dd" => "item",
        "ul" | "ol" | "dl" => "list",
        "br" | "hr" => "rule",
        "input" => "control",
        tag if tag.starts_with("svg:") => "svg",
        "a" | "abbr" | "b" | "bdi" | "bdo" | "cite" | "code" | "del" | "dfn" | "em" | "font"
        | "i" | "ins" | "kbd" | "label" | "mark" | "q" | "s" | "samp" | "small" | "span"
        | "strike" | "strong" | "sub" | "sup" | "time" | "tt" | "u" | "var" => "inline",
        _ => "block",
    };
    match element.keyword("display") {
        Some("block" | "inline-block" | "flex" | "grid") if by_tag == "inline" => "block",
        Some("inline") if by_tag == "block" => "inline",
        _ => by_tag,
    }
}

/// How an element lays out its children.
fn layout(element: &Element) -> &'static str {
    match (element.keyword("display"), group(element)) {
        (Some("flex" | "inline-flex"), _) => "flex",
        (Some("grid" | "inline-grid"), _) => "grid",
        (_, group) => group,
    }
}

fn known_tag(tag: &str) -> Cow<'_, str> {
    let local = tag.rsplit(':').next().unwrap_or_default().to_lowercase();
    if names::known(&local) {
        tag.into()
    } else {
        "unknown".into()
    }
}

fn number_kind(value: &str) -> String {
    let value = value.trim();
    let (number, unit) = value.split_at(
        value
            .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
            .unwrap_or(value.len()),
    );
    match (number.parse::<f32>(), unit) {
        (Ok(number), _) if number.abs() > LONGEST => "<long>".to_owned(),
        (Ok(number), "") => signed(number, "<number>"),
        (Ok(number), "%") if number.abs() <= 100.0 => signed(number, "<percent>"),
        (Ok(number), "px") => signed(number, "<length>"),
        _ => "<other>".to_owned(),
    }
}

fn color_kind(value: &str) -> &'static str {
    let value = value.trim().to_lowercase();
    match value.strip_prefix('#') {
        Some(digits) => hash_kind(digits),
        None if names_color(&value) => "<color>",
        None if value == "none" => "none",
        None if value == "currentcolor" => "currentcolor",
        None if value.starts_with("url(#") => "url(#)",
        None => "<bad-color>",
    }
}

const NUMBERS: [&str; 34] = [
    "border",
    "cellpadding",
    "cellspacing",
    "colspan",
    "cx",
    "cy",
    "dx",
    "dy",
    "font-size",
    "fy",
    "fx",
    "height",
    "hspace",
    "offset",
    "r",
    "rowspan",
    "rx",
    "ry",
    "size",
    "span",
    "start",
    "stroke-width",
    "tabindex",
    "value",
    "vspace",
    "width",
    "x",
    "x1",
    "x2",
    "y",
    "y1",
    "y2",
    "opacity",
    "stop-opacity",
];
const TINTS: [&str; 6] = [
    "bgcolor",
    "bordercolor",
    "color",
    "fill",
    "stop-color",
    "stroke",
];
/// Attributes that change nothing on paper.
const SILENT: [&str; 13] = [
    "alt", "class", "content", "datetime", "for", "headers", "href", "id", "name", "rel", "role",
    "target", "title",
];

impl Survey {
    pub fn of(html: &str, options: &PageOptions) -> (Self, Document) {
        let mut document = Document::read(html);
        let mut survey = Self {
            shape: Shape::of(&document, options),
            ..Self::default()
        };
        survey.take(&mut document, options, 0);
        (survey, document)
    }

    fn key(&mut self, key: String) {
        self.keys.insert(key);
    }

    fn reason(&mut self, code: &'static str, detail: &str) {
        self.reasons.insert(Note::new(code, detail));
    }

    fn see(&mut self, text: &str) {
        let font = self.font.clone();
        for character in text.chars() {
            if text::may_mix(character) {
                self.signs
                    .entry((self.block, font.clone()))
                    .or_default()
                    .insert(character);
            }
            if is_cjk(character) {
                self.cjk = true;
                self.han.insert(self.variant);
            }
            self.emoji |= is_emoji(character);
            if (!character.is_ascii() || character.is_ascii_control())
                && self.seen.insert((character, font.clone()))
            {
                let name = text::script(character);
                self.key(if text::in_every_font(character) {
                    name.into_owned()
                } else {
                    format!("{name} in {font}")
                });
            }
        }
    }

    fn take(&mut self, document: &mut Document, options: &PageOptions, depth: usize) {
        self.scripts += document.scripts;
        for (code, what) in &document.unread {
            self.reason(code, what);
        }
        self.key(format!("doctype {}", document.doctype));
        self.selectors(document);
        self.fonts(document);
        self.pages(document, options);
        self.elements(document, depth);
        if depth == 0 {
            // They are found by their ids, which the document must not see.
            if document.sees_ids {
                self.reason("selector_not_verified", "[id]");
            }
            match expect::nodes(document) {
                Ok(nodes) => self.nodes = nodes,
                Err(what) => self.reason("text_not_known", what),
            }
            match Margins::of(document) {
                Ok(margins) => self.margins = margins,
                Err(what) => self.reason("text_not_known", what),
            }
            self.name(document);
        }
        self.mixtures();
        if !options.print_background {
            self.without_backgrounds(document);
        }
        self.combinations();
    }

    /// Chromium looks for a font for the characters of a line that the font of the text lacks, and
    /// the first one that is found serves the others too. So each mixture is something of its own.
    fn mixtures(&mut self) {
        for ((_, font), signs) in std::mem::take(&mut self.signs) {
            let names: BTreeSet<_> = signs.iter().map(|sign| text::script(*sign)).collect();
            if names.len() < 2 {
                continue;
            }
            let names: Vec<_> = names
                .iter()
                .map(|name| name.trim_start_matches("text "))
                .collect();
            self.key(if names.len() > 12 {
                "many signs in one line".to_owned()
            } else {
                format!("{} in {font}", names.join(" with "))
            });
        }
    }

    fn selectors(&mut self, document: &Document) {
        for selector in &document.selectors {
            for (index, (combinator, compound)) in selector.compounds.iter().enumerate() {
                if index > 0 {
                    self.key(format!(
                        "selector {}",
                        match combinator {
                            Combinator::Descendant => "descendant",
                            Combinator::Child => ">",
                            Combinator::Next => "+",
                            Combinator::Later => "~",
                        }
                    ));
                }
                self.compound(compound);
            }
            if let Some(name) = &selector.pseudo_element {
                self.key(format!("selector ::{}", names::name(name, "unknown")));
            }
        }
    }

    fn compound(&mut self, compound: &Compound) {
        for (used, name) in [
            (compound.tag.is_some(), "element"),
            (compound.universal, "*"),
            (!compound.ids.is_empty(), "id"),
            (!compound.classes.is_empty(), "class"),
        ] {
            if used {
                self.key(format!("selector {name}"));
            }
        }
        for (_, test) in &compound.attributes {
            match test {
                Attribute::Present => self.key("selector [name]".to_owned()),
                Attribute::Equal(_) => self.key("selector [name=value]".to_owned()),
                // What it applies to is not known here, so nothing in its rule was looked at. No
                // design can prove such a selector.
                Attribute::Other => self.reason("selector_not_verified", "[other]"),
            }
        }
        for pseudo in &compound.pseudo_classes {
            let name = match pseudo {
                Pseudo::FirstChild => "first-child",
                Pseudo::LastChild => "last-child",
                Pseudo::OnlyChild => "only-child",
                Pseudo::Root => "root",
                Pseudo::Nth(..) => "nth-child()",
                // The same.
                Pseudo::Other(name) => {
                    let name = names::name(name, "unknown").into_owned();
                    self.reason("selector_not_verified", &name);
                    continue;
                }
            };
            self.key(format!("selector :{name}"));
        }
    }

    fn fonts(&mut self, document: &mut Document) {
        for face in &document.fonts {
            for declaration in face {
                if declaration.name == "font-family" {
                    if let Some(names) = css::families(&declaration.values) {
                        self.font_lists.push(names);
                    }
                    self.key("font-face font-family".to_owned());
                    continue;
                }
                // `U+0-FF` is several tokens; every range is one kind.
                if declaration.name == "unicode-range" {
                    self.key("font-face unicode-range".to_owned());
                    continue;
                }
                let mut found = Vec::new();
                for value in &declaration.values {
                    kinds(&declaration.name, value, &mut found);
                }
                for kind in found {
                    self.key(format!(
                        "font-face {} {kind}",
                        names::name(&declaration.name, "unknown property")
                    ));
                }
            }
        }
    }

    /// The families of a list. Names that Chromium passes over get another name for the engine,
    /// which would take them for one of its own.
    fn families(&mut self, values: &[Value], declared: &HashSet<String>) -> Option<String> {
        let Some(names) = css::families(values) else {
            self.reason("css_not_read", "font-family");
            return None;
        };
        // In quotes, a generic name is that of a font.
        for value in values {
            if let Value::Text(name) = value
                && let Some(name) = fonts::GENERIC
                    .iter()
                    .find(|one| name.trim().eq_ignore_ascii_case(one))
            {
                self.reason("font_name", name);
            }
        }
        for name in &names {
            if fonts::SECOND_NAMES.contains(&name.as_str()) && !declared.contains(name) {
                self.reason("font_name", name);
            }
            if fonts::GENERIC.contains(&name.as_str()) || fonts::INSTALLED.contains(&name.as_str())
            {
                self.key(format!("font {name}"));
            }
        }
        let changed = names
            .iter()
            .any(|name| fonts::NOT_IN_CHROMIUM.contains(&name.as_str()));
        let written = names
            .iter()
            .map(|name| {
                if fonts::NOT_IN_CHROMIUM.contains(&name.as_str()) {
                    format!("'x-{name}'")
                } else if fonts::GENERIC.contains(&name.as_str()) {
                    name.clone()
                } else {
                    format!("'{}'", name.replace(['\'', '\\'], ""))
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        self.font_lists.push(names);
        changed.then_some(written)
    }

    fn pages(&mut self, document: &mut Document, options: &PageOptions) {
        let paper = options.format.paper();
        for page in &document.pages {
            let selector = if page.selector.is_empty() {
                "page".to_owned()
            } else {
                format!("page {}", names::page(&page.selector))
            };
            self.key(selector.clone());
            for declaration in &page.declarations {
                self.declaration(&selector, declaration);
                if declaration.name == "size" {
                    let Some(size) = page_size(&declaration.values, paper) else {
                        self.reason("css_value_not_understood", "size");
                        continue;
                    };
                    let mentions_paper = declaration.values.iter().any(|value| {
                        matches!(value, Value::Ident(name) if ["auto", "landscape", "portrait"].contains(&name.as_str()))
                    }) && declaration.values.len() == 1;
                    if mentions_paper {
                        let new = format!(
                            "{}pt {}pt{}",
                            size.0,
                            size.1,
                            if declaration.important {
                                "!important"
                            } else {
                                ""
                            }
                        );
                        document.styles[page.styles]
                            .edits
                            .push((declaration.value_range.clone(), new));
                    }
                    let auto = matches!(declaration.values.as_slice(), [Value::Ident(name)] if name == "auto");
                    if self.page_size.is_some_and(|other| other != size) {
                        self.reason("several_page_sizes", "size");
                    }
                    if !auto {
                        self.page_size = Some(size);
                        if !options.prefer_css_page_size
                            && size != paper
                            && size != (paper.1, paper.0)
                        {
                            self.key(format!(
                                "page {:.0}x{:.0} on {:?}",
                                size.0, size.1, options.format
                            ));
                        }
                    }
                }
            }
            for (name, declarations) in &page.boxes {
                for declaration in declarations {
                    self.declaration(
                        &format!("page @{}", names::name(name, "unknown")),
                        declaration,
                    );
                }
            }
        }
    }

    /// The keys of a declaration on a group of elements.
    fn declaration(&mut self, group: &str, declaration: &Declaration) {
        let name = declaration.name.as_str();
        if !names::known(name) && !name.starts_with("mso-") {
            self.key("unknown property".to_owned());
            return;
        }
        // Neither knows the properties of Microsoft Office.
        if name.starts_with("mso-") {
            return;
        }
        if declaration.values.is_empty() {
            self.reason("css_not_read", name);
        }
        let own_names = ["counter-reset", "counter-increment"].contains(&name);
        let mut found = Vec::new();
        for value in &declaration.values {
            if let Value::Text(text) = value {
                self.see(text);
            }
            if own_names && matches!(value, Value::Ident(name) if name != "none") {
                found.push("<name>".to_owned());
            } else {
                kinds(name, value, &mut found);
            }
        }
        for kind in found {
            self.key(format!("{group} {name} {kind}"));
        }
    }

    /// The declarations of an element or of its generated content.
    fn declarations(
        &mut self,
        group: &str,
        declarations: &[Rc<Declaration>],
        declared: &HashSet<String>,
    ) -> Vec<(Rc<Declaration>, String)> {
        let mut renamed = Vec::new();
        for declaration in declarations {
            let plain = !matches!(
                declaration.values.as_slice(),
                [Value::Ident(name)] if ["inherit", "initial", "unset", "revert"].contains(&name.as_str())
            );
            match declaration.name.as_str() {
                "font-family" if plain => {
                    if let Some(new) = self.families(&declaration.values, declared) {
                        renamed.push((Rc::clone(declaration), new));
                    }
                }
                "font" if plain => {
                    let Some(font) = css::font(&declaration.values) else {
                        self.reason("css_not_read", "font");
                        continue;
                    };
                    let part = |name: &str, values: Vec<Value>| Declaration {
                        name: name.to_owned(),
                        values,
                        ..(**declaration).clone()
                    };
                    self.declaration(
                        group,
                        &part(
                            "font",
                            font.before
                                .iter()
                                .cloned()
                                .chain([font.size.clone()])
                                .collect(),
                        ),
                    );
                    if let Some(height) = font.line_height {
                        self.declaration(group, &part("line-height", vec![height.clone()]));
                    }
                    if let Some(new) = self.families(font.families, declared) {
                        let start: String = font
                            .before
                            .iter()
                            .chain([font.size])
                            .filter_map(written)
                            .collect::<Vec<_>>()
                            .join(" ");
                        let height = font
                            .line_height
                            .and_then(written)
                            .map_or(String::new(), |height| format!("/{height}"));
                        renamed.push((Rc::clone(declaration), format!("{start}{height} {new}")));
                    }
                }
                _ => self.declaration(group, declaration),
            }
        }
        renamed
    }

    fn elements(&mut self, document: &mut Document, depth: usize) {
        let declared: HashSet<String> = self.font_lists.iter().flatten().cloned().collect();
        let mut fonts: Vec<Font> = Vec::with_capacity(document.elements.len());
        let mut blocks: Vec<usize> = Vec::with_capacity(document.elements.len());
        let mut variants: Vec<fonts::Han> = Vec::with_capacity(document.elements.len());
        let mut changes: Vec<(Rc<Declaration>, String)> = Vec::new();
        // A rule says the same of every element of a group.
        let mut read: HashSet<(String, *const Declaration)> = HashSet::new();
        let mut unread = |group: &str, declarations: &[Rc<Declaration>]| -> Vec<Rc<Declaration>> {
            declarations
                .iter()
                .filter(|one| read.insert((group.to_owned(), Rc::as_ptr(one))))
                .cloned()
                .collect()
        };
        // For each element: hidden, without size.
        let mut state: Vec<(bool, bool)> = Vec::with_capacity(document.elements.len());
        // Whether an item has shown an element already.
        let mut begun = vec![false; document.elements.len()];
        for index in 0..document.elements.len() {
            let element = &document.elements[index];
            let (hidden, no_size) = element
                .parent
                .map_or_else(Default::default, |parent| state[parent]);
            let head = matches!(
                element.tag.as_str(),
                "head" | "title" | "style" | "script" | "meta" | "base"
            );
            let hidden = hidden || head || element.keyword("display") == Some("none");
            let size = element
                .declarations
                .iter()
                .rev()
                .find(|declaration| ["font-size", "font"].contains(&declaration.name.as_str()));
            let no_size = size.map_or(no_size, |size| {
                size.values.iter().any(|value| {
                    matches!(value, Value::Length(0.0, _)) || *value == Value::Number(0.0)
                })
            });
            state.push((hidden, no_size));
            let mut font = element
                .parent
                .map_or_else(Font::default, |parent| fonts[parent].clone())
                .inside(&element.tag, &element.declarations, &declared);
            for name in ["face", "font-family"] {
                if let Some(list) = attribute(&element.node, name) {
                    font.family = family(Some(listed(&list)), &declared);
                }
            }
            fonts.push(font.clone());
            blocks.push(match element.parent {
                Some(parent) if group(element) == "inline" => blocks[parent],
                _ => index,
            });
            self.block = blocks[index];
            let outer = element
                .parent
                .map_or_else(Default::default, |parent| variants[parent]);
            self.variant = attribute(&element.node, "lang").map_or(outer, |language| {
                fonts::Han::of(&language.to_lowercase()).unwrap_or_default()
            });
            variants.push(self.variant);

            self.key(format!("element {}", known_tag(&element.tag)));
            self.attributes(element, hidden, depth);
            if hidden {
                // It leaves no mark, but the element that hides it must do so in the engine too.
                if element.keyword("display") == Some("none") {
                    self.key(format!("{} display none", group(element)));
                }
                continue;
            }
            let group = group(element);
            if let Some(parent) = element.parent {
                let parent = &document.elements[parent];
                // Where an item starts with a block, its marker stands beside the block.
                let first = if group == "block"
                    || parent.tag != "li"
                    || std::mem::replace(&mut begun[element.parent.unwrap_or_default()], true)
                    || !starts(element, parent)
                {
                    ""
                } else {
                    // Numbers and bullets differ here.
                    match parent
                        .parent
                        .map(|list| document.elements[list].tag.as_str())
                    {
                        Some("ul") => " first in ul",
                        _ => " first",
                    }
                };
                self.key(format!("{} in {}{first}", layout(element), layout(parent)));
            }
            let declarations = element.declarations.clone();
            let generated = element.generated.clone();
            self.font = font.clone();
            changes.extend(self.declarations(group, &unread(group, &declarations), &declared));
            for (name, declarations) in &generated {
                let group = format!("::{}", names::name(name, "unknown"));
                self.font = font.inside("", declarations, &declared);
                for value in declarations.iter().flat_map(|one| &one.values) {
                    if let Value::Text(text) = value {
                        self.see(text);
                    }
                }
                let new = unread(&group, declarations);
                changes.extend(self.declarations(&group, &new, &declared));
            }
            let text = document.text(index);
            self.font = font;
            self.see(&text);
            if !no_size && !text.trim().is_empty() {
                self.key(format!("text in {}", layout(&document.elements[index])));
                let Font { family, weight, .. } = &self.font;
                self.key(format!("weight {weight} in {family}"));
                self.has_text = true;
            }
        }
        self.blocks = blocks;
        rename(document, changes);
    }

    /// Names what the engine is asked about after the layout: see `beside` and `underlined`.
    fn name(&mut self, document: &Document) {
        let mut items: HashMap<usize, Vec<String>> = HashMap::new();
        for (index, element) in document.elements.iter().enumerate() {
            let line = element.declarations.iter().rev().find(|declaration| {
                ["text-decoration", "text-decoration-line"].contains(&declaration.name.as_str())
            });
            let by_tag = matches!(
                element.tag.as_str(),
                "a" | "u" | "ins" | "s" | "del" | "strike"
            );
            if group(element) == "inline"
                && line.map_or(by_tag, |line| {
                    line.values != [Value::Ident("none".to_owned())]
                })
            {
                self.underlined.push(document.name(index));
            }
            let has_columns = element.declarations.iter().any(|declaration| {
                ["columns", "column-count", "column-width"].contains(&declaration.name.as_str())
            });
            if has_columns || element.tag == "table" {
                self.breakable.push(index);
            }
            let Some(parent) = element.parent else {
                continue;
            };
            if ["flex", "grid"].contains(&layout(&document.elements[parent]))
                && !element.tag.starts_with("svg:")
            {
                items.entry(parent).or_default().push(document.name(index));
            }
        }
        self.beside
            .extend(items.into_values().filter(|items| items.len() > 1));
    }

    fn attributes(&mut self, element: &Element, hidden: bool, depth: usize) {
        let markup5ever_rcdom::NodeData::Element { attrs, .. } = &element.node.data else {
            return;
        };
        // A script leaves nothing on the page, whatever it says of itself.
        if element.tag == "script" {
            return;
        }
        let attributes = attrs.borrow().clone();
        for one in &attributes {
            let name = one.name.local.to_string();
            let value = one.value.trim().to_owned();
            // Handlers never run.
            if name.starts_with("data-") || name.starts_with("aria-") || name.starts_with("on") {
                continue;
            }
            let kind = match name.as_str() {
                "style" => continue,
                "lang" | "xml:lang" => {
                    let language = value.to_lowercase();
                    let primary = language
                        .split(['-', '_'])
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                    if !primary.is_empty() {
                        let is_code = primary.len() < 4
                            && primary.bytes().all(|byte| byte.is_ascii_lowercase());
                        self.key(format!(
                            "lang {}",
                            if is_code { &primary } else { "unknown" }
                        ));
                    }
                    // The language of what nobody sees chooses no font.
                    if element.tag == "html" {
                        self.languages.insert(0, language);
                    } else if !hidden {
                        self.languages.push(language);
                    }
                    continue;
                }
                "src" if element.tag == "img" => {
                    let kind = image::kind(&value);
                    if !hidden && kind == "network" {
                        self.missing_images += 1;
                    }
                    if kind == "svg" {
                        self.drawing(&value, depth);
                    }
                    kind
                }
                "http-equiv" | "charset" if element.tag == "meta" => {
                    self.key(format!("meta {name}"));
                    if name == "http-equiv" {
                        self.key(format!(
                            "meta {}",
                            names::all(&value.to_lowercase(), "unknown")
                        ));
                    }
                    continue;
                }
                "name" if element.tag == "meta" => {
                    // Only this one changes how a page looks on paper.
                    if value.eq_ignore_ascii_case("color-scheme") {
                        let scheme = attribute(&element.node, "content").unwrap_or_default();
                        self.key(format!(
                            "color-scheme {}",
                            names::all(&scheme.trim().to_lowercase(), "unknown")
                        ));
                    }
                    continue;
                }
                "xmlns" | "xmlns:xlink" | "version" | "xlink" => continue,
                name if SILENT.contains(&name) => continue,
                "face" | "font-family" => {
                    let names = listed(&value);
                    for name in &names {
                        if fonts::SECOND_NAMES.contains(&name.as_str())
                            || fonts::NOT_IN_CHROMIUM.contains(&name.as_str())
                        {
                            self.reason("font_name", name);
                        }
                    }
                    self.font_lists.push(names);
                    "<list>".to_owned()
                }
                "d" | "points" | "viewBox" | "stroke-dasharray" => "<numbers>".to_owned(),
                name if TINTS.contains(&name) => color_kind(&value).to_owned(),
                name if NUMBERS.contains(&name) => number_kind(&value),
                _ if value.contains('(') => {
                    let functions: BTreeSet<_> = value
                        .split('(')
                        .map(|part| part.rsplit([')', ' ', ',']).next().unwrap_or_default())
                        .filter(|part| !part.is_empty())
                        .map(|part| names::name(part, "<other>"))
                        .collect();
                    functions.into_iter().collect::<Vec<_>>().join("()")
                }
                _ => names::all(&value.to_lowercase(), "<other>").into_owned(),
            };
            self.key(if names::known(&name.to_lowercase()) {
                format!("attribute {} {name} {kind}", known_tag(&element.tag))
            } else {
                "unknown attribute".to_owned()
            });
        }
    }

    /// An SVG image is judged like inline SVG. Its text does not inherit a font.
    fn drawing(&mut self, url: &str, depth: usize) {
        let Some(svg) = image::svg(url).filter(|_| depth == 0) else {
            self.reason("image_not_read", "svg");
            return;
        };
        let mut document = Document::read(&svg);
        let mut inside = Self::default();
        inside.take(&mut document, &PageOptions::default(), depth + 1);
        let own_text = inside.has_text;
        if own_text && inside.font_lists.is_empty() {
            self.reason("svg_text", "font");
        }
        inside.keys.remove("doctype none");
        self.keys
            .extend(inside.keys.into_iter().map(|key| format!("image {key}")));
        self.reasons.extend(inside.reasons);
        self.cjk |= inside.cjk;
        self.emoji |= inside.emoji;
    }

    /// Without backgrounds: Chromium leaves them out, also those marked important, and darkens
    /// light text. The document is changed to say that itself.
    fn without_backgrounds(&mut self, document: &mut Document) {
        if self
            .keys
            .iter()
            .any(|key| key.contains("print-color-adjust exact"))
        {
            self.reason("background_kept_by_document", "print-color-adjust");
        }
        for element in &document.elements {
            // Chromium draws these with their own colors, or paints white where they are.
            let drawn = ["input", "mark"].contains(&element.tag.as_str());
            let above = matches!(element.keyword("position"), Some("absolute" | "fixed"));
            let has_background = element
                .declarations
                .iter()
                .any(|declaration| declaration.name.starts_with("background"));
            if drawn || (above && has_background) {
                self.reason("control_without_background", &known_tag(&element.tag));
            }
        }
        if document.pages.iter().any(|page| {
            page.declarations
                .iter()
                .any(|one| one.name.starts_with("background"))
        }) {
            self.reason("background_kept_by_document", "@page");
        }
        for index in 0..document.elements.len() {
            for (name, kind) in [("bgcolor", ""), ("color", "font"), ("text", "body")] {
                let element = &document.elements[index];
                if attribute(&element.node, name).is_none()
                    || !(kind.is_empty() || kind == element.tag)
                {
                    continue;
                }
                if name == "bgcolor" {
                    document.set_attribute(index, name, "");
                } else {
                    self.reason("light_text_without_background", name);
                }
            }
        }
        let mut changes = Vec::new();
        for styles in &document.styles {
            let read = match styles.place {
                super::document::Place::Attribute(_) => {
                    css::inline(&styles.text).unwrap_or_default()
                }
                super::document::Place::Sheet(_) => {
                    every(&css::sheet(&styles.text).unwrap_or_default())
                }
            };
            let mut edits = Vec::new();
            for declaration in read {
                if declaration.name.starts_with("background") {
                    edits.push((declaration.range.clone(), String::new()));
                } else if declaration.name == "color" {
                    match darkened(&declaration.values) {
                        Ok(None) => {}
                        Ok(Some(dark)) => {
                            let important = if declaration.important {
                                "!important"
                            } else {
                                ""
                            };
                            edits.push((
                                declaration.value_range.clone(),
                                format!("{dark}{important}"),
                            ));
                        }
                        Err(()) => self.reason("light_text_without_background", "color"),
                    }
                }
            }
            changes.push(edits);
        }
        for (styles, edits) in document.styles.iter_mut().zip(changes) {
            styles.edits.extend(edits);
        }
    }

    /// What is only wrong together.
    fn combinations(&mut self) {
        if self.han.len() > 1 {
            self.reason("several_east_asian_languages", "lang");
        }
        let has = |part: &str| self.keys.iter().any(|key| key.starts_with(part));
        if has("attribute table border <") && has("cell border-") {
            self.key("cell border in table with border attribute".to_owned());
        }
        // The engine sets all of an SVG text in another font when its own lacks a character, and
        // does not go on to the next family of a list.
        let svg_text = self.keys.contains("text in svg");
        if svg_text
            && self
                .font_lists
                .iter()
                .any(|list| list.first().is_some_and(|name| name == "inter") && list.len() > 1)
        {
            self.reason("svg_text", "inter");
        }
    }

    pub fn names_font(&self, part: &str) -> bool {
        self.font_lists
            .iter()
            .flatten()
            .any(|name| name.contains(part))
    }

    pub fn uses_serif(&self) -> bool {
        self.font_lists
            .iter()
            .flatten()
            .any(|name| name == "serif" || name.contains("noto serif"))
    }

    /// Why the engine must not make this document.
    pub fn refusals(&self) -> BTreeSet<Note> {
        let mut reasons = self.reasons.clone();
        for key in &self.keys {
            // What has no name says nothing about the next thing without one.
            if !accepted().contains(key.as_str()) || key.contains("unknown") {
                reasons.insert(Note::new("not_verified", key));
            }
        }
        // A few tell the reader enough.
        reasons.into_iter().take(MOST_REASONS).collect()
    }
}

/// The declarations of all rules, those inside `@media print` too.
fn every(rules: &[css::Rule]) -> Vec<Declaration> {
    rules
        .iter()
        .flat_map(|rule| match rule {
            css::Rule::Style { declarations, .. } => declarations.clone(),
            css::Rule::Media(inner) => every(inner),
            _ => Vec::new(),
        })
        .collect()
}

/// A value of a font shorthand as text.
fn written(value: &Value) -> Option<String> {
    Some(match value {
        Value::Ident(name) => name.clone(),
        Value::Number(number) => number.to_string(),
        Value::Percent(number) => format!("{number}%"),
        Value::Length(number, unit) => format!("{number}{unit}"),
        _ => return None,
    })
}

/// Gives declarations their new values, wherever their rule or attribute stands.
fn rename(document: &mut Document, list: Vec<(Rc<Declaration>, String)>) {
    if list.is_empty() {
        return;
    }
    let mut changes: HashMap<_, Vec<_>> = HashMap::new();
    for (declaration, new) in list {
        let there: &mut Vec<_> = changes
            .entry((declaration.range.start, declaration.range.end))
            .or_default();
        // Many attributes say the same at the same place.
        if !there.iter().any(|(other, _)| *other == declaration) {
            there.push((declaration, new));
        }
    }
    for styles in &mut document.styles {
        let read = match styles.place {
            super::document::Place::Attribute(_) => css::inline(&styles.text).unwrap_or_default(),
            super::document::Place::Sheet(_) => {
                every(&css::sheet(&styles.text).unwrap_or_default())
            }
        };
        for declaration in read {
            let new = changes
                .get(&(declaration.range.start, declaration.range.end))
                .and_then(|there| there.iter().find(|(changed, _)| **changed == declaration));
            if let Some((_, new)) = new {
                let important = if declaration.important {
                    "!important"
                } else {
                    ""
                };
                styles
                    .edits
                    .push((declaration.value_range.clone(), format!("{new}{important}")));
            }
        }
    }
}

/// The families of an attribute.
fn listed(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|name| name.trim().trim_matches(['"', '\'']).to_lowercase())
        .collect()
}

/// Whether nothing but space stands in the parent before an element.
fn starts(element: &Element, parent: &Element) -> bool {
    let children = parent.node.children.borrow();
    let first = children.iter().find(|child| match &child.data {
        markup5ever_rcdom::NodeData::Text { contents } => !contents.borrow().trim().is_empty(),
        markup5ever_rcdom::NodeData::Element { .. } => true,
        _ => false,
    });
    first.is_some_and(|first| std::rc::Rc::ptr_eq(first, &element.node))
}

/// The size of a page in points, as `size` says it for a paper.
fn page_size(values: &[Value], paper: (f32, f32)) -> Option<(f32, f32)> {
    let points = |value: &Value| match value {
        Value::Length(value, unit) if *value > 0.0 => Some(pixels(*value, unit)? * 0.75),
        _ => None,
    };
    let mut size = None;
    let mut turned = None;
    let mut lengths = Vec::new();
    for value in values {
        match value {
            Value::Ident(name) => match name.as_str() {
                "auto" if values.len() == 1 => size = Some(paper),
                "landscape" => turned = Some(true),
                "portrait" => turned = Some(false),
                "a3" => size = Some((841.89, 1190.55)),
                "a4" => size = Some((595.28, 841.89)),
                "a5" => size = Some((419.53, 595.28)),
                "letter" => size = Some((612.0, 792.0)),
                "legal" => size = Some((612.0, 1008.0)),
                _ => return None,
            },
            value => lengths.push(points(value)?),
        }
    }
    match (lengths.as_slice(), size, turned) {
        ([side], None, None) => Some((*side, *side)),
        ([width, height], None, None) => Some((*width, *height)),
        ([], size, turned) => {
            let (a, b) = size.or(turned.map(|_| paper))?;
            Some(match turned {
                Some(true) => (a.max(b), a.min(b)),
                Some(false) => (a.min(b), a.max(b)),
                None => (a, b),
            })
        }
        _ => None,
    }
}

/// The color that Chromium prints text in when it leaves the backgrounds out: `None` where it
/// stays. Blink darkens what is close to white (`TextColorForWhiteBackground`).
fn darkened(values: &[Value]) -> Result<Option<String>, ()> {
    let channels: Vec<f32> = match values {
        [Value::Hash(digits)] if digits.len() == 3 => digits
            .chars()
            .filter_map(|digit| digit.to_digit(16))
            .map(|digit| (digit * 17) as f32)
            .collect(),
        [Value::Hash(digits)] if digits.len() == 6 => (0..3)
            .filter_map(|at| u8::from_str_radix(digits.get(at * 2..at * 2 + 2)?, 16).ok())
            .map(f32::from)
            .collect(),
        [Value::Ident(name)] => match name.as_str() {
            "white" => vec![255.0; 3],
            "inherit" | "black" => return Ok(None),
            _ => return Err(()),
        },
        [Value::Function(name, inner)] if name == "rgb" => inner
            .iter()
            .filter_map(|value| match value {
                Value::Number(number) => Some(*number),
                _ => None,
            })
            .collect(),
        _ => return Err(()),
    };
    let [red, green, blue] = channels[..] else {
        return Err(());
    };
    let from_white: f32 = [red, green, blue]
        .iter()
        .map(|channel| (255.0 - channel).powi(2))
        .sum();
    if from_white > 65_025.0 {
        return Ok(None);
    }
    let brightest = red.max(green).max(blue) / 255.0;
    let factor = ((brightest - 0.33) / brightest).max(0.0);
    let [red, green, blue] = [red, green, blue].map(|channel| (channel * factor).round() as u8);
    Ok(Some(format!("#{red:02x}{green:02x}{blue:02x}")))
}
