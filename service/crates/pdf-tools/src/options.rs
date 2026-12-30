//! The options of each operation, typed, and their reading from JSON with the names, defaults and
//! limits of the public API (`types/src`). Unknown names are ignored there and here.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::{Error, Result};

/// Reads the fields of one JSON object.
#[derive(Clone, Copy)]
pub struct Fields<'a>(&'a Map<String, Value>);

fn wrong<T>(name: &str, expected: &str) -> Result<T> {
    Err(Error::bad(format!("{name}: {expected}")))
}

impl<'a> Fields<'a> {
    pub fn of(options: &'a Value) -> Result<Self> {
        match options {
            Value::Object(map) => Ok(Self(map)),
            _ => Err(Error::bad("options must be a JSON object.")),
        }
    }

    pub fn required(self, name: &str) -> Result<&'a Value> {
        self.0
            .get(name)
            .ok_or_else(|| Error::bad(format!("{name}: required")))
    }

    fn number(self, name: &str, default: f64, least: f64, most: f64) -> Result<f64> {
        let Some(value) = self.0.get(name) else {
            return Ok(default);
        };
        match value.as_f64() {
            Some(number) if (least..=most).contains(&number) => Ok(number),
            _ if most == f64::MAX => wrong(name, &format!("expected a number of at least {least}")),
            _ => wrong(name, &format!("expected a number from {least} to {most}")),
        }
    }

    fn integer(self, name: &str, default: f64, least: f64, most: f64) -> Result<f64> {
        let number = self.number(name, default, least, most)?;
        if number.fract() == 0.0 {
            Ok(number)
        } else {
            wrong(name, "expected a whole number")
        }
    }

    fn boolean(self, name: &str) -> Result<bool> {
        match self.0.get(name) {
            None => Ok(false),
            Some(Value::Bool(value)) => Ok(*value),
            Some(_) => wrong(name, "expected true or false"),
        }
    }

    fn string(self, name: &str, least: usize, most: usize) -> Result<Option<&'a str>> {
        match self.0.get(name) {
            None => Ok(None),
            Some(Value::String(text)) => {
                let length = utf16_len(text);
                if (least..=most).contains(&length) {
                    Ok(Some(text))
                } else {
                    wrong(name, &format!("expected {least} to {most} characters"))
                }
            }
            Some(_) => wrong(name, "expected a text"),
        }
    }

    fn choice<T: Copy>(self, name: &str, choices: &[(&str, T)], default: Option<T>) -> Result<T> {
        match (self.0.get(name), default) {
            (None, Some(default)) => Ok(default),
            (value, _) => value
                .and_then(Value::as_str)
                .and_then(|text| choices.iter().find(|(choice, _)| *choice == text))
                .map(|(_, value)| *value)
                .ok_or_else(|| {
                    let names: Vec<&str> = choices.iter().map(|(choice, _)| *choice).collect();
                    Error::bad(format!("{name}: expected one of {}", names.join(", ")))
                }),
        }
    }

    fn pages(self) -> Result<Option<PageRange>> {
        self.0
            .get("pages")
            .map(|value| PageRange::read("pages", value))
            .transpose()
    }
}

/// As much of a name as an error repeats.
pub fn short(name: &str) -> String {
    name.chars().take(100).collect()
}

/// The length JavaScript gives a text, which the limits are in.
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The largest whole number JavaScript holds exactly.
const LARGEST: u64 = (1 << 53) - 1;

/// Page numbers as people write them: `1-3,5,7-9`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRange(Vec<(u64, u64)>);

impl PageRange {
    fn read(name: &str, value: &Value) -> Result<Self> {
        let Value::String(text) = value else {
            return wrong(name, "expected a text");
        };
        Self::parse(text).map_err(|message| Error::bad(format!("{name}: {message}")))
    }

    pub fn parse(text: &str) -> std::result::Result<Self, &'static str> {
        const FORM: &str = "Use \"1-3,5,7-9\" format";
        const ORDER: &str = "Page numbers must be positive and ranges cannot run backwards";
        let number = |digits: &str| -> std::result::Result<u64, &'static str> {
            if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(FORM);
            }
            match digits.parse() {
                Ok(number) if (1..=LARGEST).contains(&number) => Ok(number),
                _ => Err(ORDER),
            }
        };
        let mut ranges = Vec::new();
        for (index, part) in text.split(',').enumerate() {
            let part = if index == 0 { part } else { part.trim_start() };
            let (first, last) = match part.split_once('-') {
                Some((first, last)) => (number(first)?, number(last)?),
                None => (number(part)?, number(part)?),
            };
            if last < first {
                return Err(ORDER);
            }
            ranges.push((first, last));
        }
        Ok(Self(ranges))
    }

    /// The pages of a document in the order they were written, each once, counted from zero.
    pub fn as_written(&self, total: usize) -> Vec<usize> {
        // The pages that are taken, as parts without gaps: ranges can repeat any number of times,
        // and a document can have far more pages than were asked for.
        let mut taken: BTreeMap<usize, usize> = BTreeMap::new();
        let mut pages = Vec::new();
        for (first, last) in &self.0 {
            let end = (*last).min(total as u64) as usize;
            let mut at = (*first).min(total as u64 + 1) as usize - 1;
            if at >= end {
                continue;
            }
            let mut start = at;
            if let Some((from, to)) = taken.range(..=at).next_back()
                && *to >= at
            {
                (start, at) = (*from, *to);
            }
            // Each part that is met becomes one with this, so that it is met only once.
            while let Some((from, to)) = taken.range(at..).next()
                && *from <= end
            {
                let (from, to) = (*from, *to);
                pages.extend(at..from);
                at = to;
                taken.remove(&from);
            }
            pages.extend(at..end);
            taken.insert(start, at.max(end));
        }
        pages
    }

    /// The same in the order of the document.
    pub fn in_order(&self, total: usize) -> Vec<usize> {
        let mut pages = self.as_written(total);
        pages.sort_unstable();
        pages
    }
}

/// The pages an operation is for: those that were named, or all.
pub fn selected(pages: Option<&PageRange>, total: usize) -> Vec<usize> {
    pages.map_or_else(|| (0..total).collect(), |range| range.in_order(total))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Across {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Down {
    Top,
    Middle,
    Bottom,
}

pub type Position = (Down, Across);

const POSITIONS: [(&str, Position); 9] = [
    ("top-left", (Down::Top, Across::Left)),
    ("top-center", (Down::Top, Across::Center)),
    ("top-right", (Down::Top, Across::Right)),
    ("middle-left", (Down::Middle, Across::Left)),
    ("middle-center", (Down::Middle, Across::Center)),
    ("middle-right", (Down::Middle, Across::Right)),
    ("bottom-left", (Down::Bottom, Across::Left)),
    ("bottom-center", (Down::Bottom, Across::Center)),
    ("bottom-right", (Down::Bottom, Across::Right)),
];

pub fn merge(options: &Value) -> Result<()> {
    Fields::of(options)?
        .string("outputFilename", 1, 200)
        .map(drop)
}

/// The parts of a split, or `None` for a file from each page.
pub fn split(options: &Value) -> Result<Option<Vec<PageRange>>> {
    let fields = Fields::of(options)?;
    let each = fields.choice("mode", &[("ranges", false), ("each", true)], None)?;
    if each {
        return Ok(None);
    }
    match fields.required("ranges")? {
        Value::Array(ranges) if !ranges.is_empty() => ranges
            .iter()
            .map(|range| PageRange::read("ranges", range))
            .collect::<Result<_>>()
            .map(Some),
        _ => wrong("ranges", "expected at least one range"),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rotate {
    pub angle: i64,
    pub pages: Option<PageRange>,
}

pub fn rotate(options: &Value) -> Result<Rotate> {
    let fields = Fields::of(options)?;
    let angle = match fields.required("angle")?.as_f64() {
        Some(angle) if [90.0, 180.0, 270.0].contains(&angle) => angle as i64,
        _ => return wrong("angle", "expected 90, 180 or 270"),
    };
    Ok(Rotate {
        angle,
        pages: fields.pages()?,
    })
}

/// The pages of `remove-pages` and `extract-pages`, which have to be named.
pub fn pages(options: &Value) -> Result<PageRange> {
    PageRange::read("pages", Fields::of(options)?.required("pages")?)
}

pub fn reorder(options: &Value) -> Result<Vec<u64>> {
    const EXPECTED: &str = "expected at least one page number, all of them positive";
    match Fields::of(options)?.required("order")? {
        Value::Array(order) if !order.is_empty() => order
            .iter()
            .map(|page| {
                page.as_f64()
                    .filter(|page| (1.0..=LARGEST as f64).contains(page) && page.fract() == 0.0)
                    .map(|page| page as u64)
                    .ok_or_else(|| Error::bad(format!("order: {EXPECTED}")))
            })
            .collect(),
        _ => wrong("order", EXPECTED),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
    pub pages: Option<PageRange>,
}

pub fn crop(options: &Value) -> Result<Crop> {
    let fields = Fields::of(options)?;
    let margins = match fields.required("marginPoints")? {
        Value::Object(margins) => Fields(margins),
        _ => return wrong("marginPoints", "expected an object"),
    };
    let side = |name| margins.number(name, 0.0, 0.0, f64::MAX);
    Ok(Crop {
        top: side("top")?,
        right: side("right")?,
        bottom: side("bottom")?,
        left: side("left")?,
        pages: fields.pages()?,
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Watermark {
    pub text: String,
    pub position: Position,
    pub font_size: f64,
    pub opacity: f64,
    pub rotation: f64,
    pub pages: Option<PageRange>,
}

pub fn watermark(options: &Value) -> Result<Watermark> {
    let fields = Fields::of(options)?;
    let Some(text) = fields.string("text", 1, 200)? else {
        return wrong("text", "required");
    };
    Ok(Watermark {
        text: text.to_owned(),
        position: fields.choice("position", &POSITIONS, Some((Down::Middle, Across::Center)))?,
        font_size: fields.integer("fontSize", 60.0, 8.0, 400.0)?,
        opacity: fields.number("opacity", 0.25, 0.05, 1.0)?,
        rotation: fields.number("rotation", -45.0, -180.0, 180.0)?,
        pages: fields.pages()?,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NumberFormat {
    N,
    NOfM,
    PageN,
    PageNOfM,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageNumbers {
    pub format: NumberFormat,
    pub position: Position,
    pub font_size: f64,
    pub margin: f64,
    pub start: u64,
    pub pages: Option<PageRange>,
}

pub fn page_numbers(options: &Value) -> Result<PageNumbers> {
    let fields = Fields::of(options)?;
    Ok(PageNumbers {
        format: fields.choice(
            "format",
            &[
                ("n", NumberFormat::N),
                ("n_of_m", NumberFormat::NOfM),
                ("page_n", NumberFormat::PageN),
                ("page_n_of_m", NumberFormat::PageNOfM),
            ],
            Some(NumberFormat::PageNOfM),
        )?,
        position: fields.choice("position", &POSITIONS, Some((Down::Bottom, Across::Center)))?,
        font_size: fields.integer("fontSize", 11.0, 6.0, 72.0)?,
        margin: fields.integer("margin", 28.0, 0.0, 200.0)?,
        start: fields.integer("startNumber", 1.0, 1.0, 9_007_199_254_740_991.0)? as u64,
        pages: fields.pages()?,
    })
}

/// The entries of the information dictionary to set, by their names in the PDF.
pub fn metadata(options: &Value) -> Result<Vec<(String, String)>> {
    let fields = Fields::of(options)?;
    let mut entries = Vec::new();
    for (name, key, most) in [
        ("title", "Title", 500),
        ("author", "Author", 200),
        ("subject", "Subject", 500),
        ("producer", "Producer", 200),
        ("creator", "Creator", 200),
    ] {
        if let Some(text) = fields.string(name, 0, most)? {
            entries.push((key.to_owned(), text.to_owned()));
        }
    }
    if let Some(value) = fields.0.get("keywords") {
        let words = value
            .as_array()
            .filter(|words| words.len() <= 50)
            .and_then(|words| {
                words
                    .iter()
                    .map(|word| {
                        word.as_str()
                            .filter(|word| (1..=100).contains(&utf16_len(word)))
                    })
                    .collect::<Option<Vec<&str>>>()
            });
        match words {
            Some(words) => entries.push(("Keywords".to_owned(), words.join(" "))),
            None => {
                return wrong(
                    "keywords",
                    "expected at most 50 texts of 1 to 100 characters",
                );
            }
        }
    }
    Ok(entries)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orientation {
    Portrait,
    Landscape,
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fit {
    Contain,
    Cover,
    Stretch,
}

const SIZES: [(&str, (f64, f64)); 5] = [
    ("a4", (595.0, 842.0)),
    ("a3", (842.0, 1191.0)),
    ("a5", (420.0, 595.0)),
    ("letter", (612.0, 792.0)),
    ("legal", (612.0, 1008.0)),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Images {
    /// `None` makes each page as large as its image.
    pub page_size: Option<(f64, f64)>,
    pub orientation: Orientation,
    pub margin: f64,
    pub fit: Fit,
}

pub fn images(options: &Value) -> Result<Images> {
    let fields = Fields::of(options)?;
    let mut sizes: Vec<(&str, Option<(f64, f64)>)> = SIZES
        .iter()
        .map(|(name, size)| (*name, Some(*size)))
        .collect();
    sizes.push(("auto", None));
    Ok(Images {
        page_size: fields.choice("pageSize", &sizes, Some(Some(SIZES[0].1)))?,
        orientation: fields.choice(
            "orientation",
            &[
                ("portrait", Orientation::Portrait),
                ("landscape", Orientation::Landscape),
                ("auto", Orientation::Auto),
            ],
            Some(Orientation::Auto),
        )?,
        margin: fields.integer("margin", 20.0, 0.0, 144.0)?,
        fit: fields.choice(
            "fit",
            &[
                ("contain", Fit::Contain),
                ("cover", Fit::Cover),
                ("stretch", Fit::Stretch),
            ],
            Some(Fit::Contain),
        )?,
    })
}

/// Whether to keep more than one empty line in a row.
pub fn extract_text(options: &Value) -> Result<bool> {
    Fields::of(options)?.boolean("preserveBlankLines")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resize {
    pub scale: f64,
    pub pages: Option<PageRange>,
}

pub fn resize(options: &Value) -> Result<Resize> {
    let fields = Fields::of(options)?;
    Ok(Resize {
        scale: fields.number("scale", 1.0, 0.1, 4.0)?,
        pages: fields.pages()?,
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Convert {
    pub size: (f64, f64),
    /// Whether the content is made to fit, or only the paper changes.
    pub scale: bool,
    pub pages: Option<PageRange>,
}

pub fn convert(options: &Value) -> Result<Convert> {
    let fields = Fields::of(options)?;
    let (width, height) = fields.choice("targetSize", &SIZES, None)?;
    let landscape = fields.choice(
        "orientation",
        &[("portrait", false), ("landscape", true)],
        Some(false),
    )?;
    Ok(Convert {
        size: if landscape {
            (height, width)
        } else {
            (width, height)
        },
        scale: fields.choice(
            "fitMode",
            &[("scale", true), ("box-only", false)],
            Some(true),
        )?,
        pages: fields.pages()?,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FormValue {
    Text(String),
    Ticked(bool),
    Chosen(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    pub values: Vec<(String, FormValue)>,
    pub flatten: bool,
}

pub fn fill(options: &Value) -> Result<Fill> {
    let fields = Fields::of(options)?;
    let Value::Object(given) = fields.required("fields")? else {
        return wrong("fields", "expected an object");
    };
    let values = given
        .iter()
        .map(|(name, value)| {
            let value = match value {
                Value::String(text) => Some(FormValue::Text(text.clone())),
                Value::Bool(ticked) => Some(FormValue::Ticked(*ticked)),
                Value::Array(chosen) => chosen
                    .iter()
                    .map(|value| value.as_str().map(str::to_owned))
                    .collect::<Option<_>>()
                    .map(FormValue::Chosen),
                _ => None,
            };
            value.map(|value| (name.clone(), value)).ok_or_else(|| {
                Error::bad(format!(
                    "fields.{}: expected a text, true, false or a list of texts",
                    short(name)
                ))
            })
        })
        .collect::<Result<_>>()?;
    Ok(Fill {
        values,
        flatten: fields.boolean("flatten")?,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_page_ranges() {
        let pages = |text: &str| PageRange::parse(text).map(|range| range.as_written(5));
        assert_eq!(pages("3,1-2, 3,5-9"), Ok(vec![2, 0, 1, 4]));
        assert_eq!(pages("7"), Ok(vec![]));
        assert_eq!(pages("1-9007199254740991"), Ok(vec![0, 1, 2, 3, 4]));
        for wrong in [
            "",
            "0",
            "4-2",
            "a",
            "1,",
            ",1",
            "1 ,2",
            " 1",
            "1-",
            "-1",
            "1-2-3",
            "1.5",
            "9007199254740992",
            "1\n",
        ] {
            assert!(pages(wrong).is_err(), "{wrong:?}");
        }
        assert_eq!(PageRange::parse("3,1").unwrap().in_order(5), [0, 2]);
    }

    #[test]
    fn a_short_range_of_a_long_document_is_quick() {
        let began = std::time::Instant::now();
        let range = PageRange::parse("7,3-5,4-6,1-2,2-9").unwrap();
        for _ in 0..50_000 {
            assert_eq!(range.as_written(200_000), [6, 2, 3, 4, 5, 0, 1, 7, 8]);
        }
        assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    }

    #[test]
    fn has_the_defaults_and_limits_of_the_api() {
        let mark = watermark(&json!({ "text": "x", "unknown": 1 })).unwrap();
        assert_eq!(mark.position, (Down::Middle, Across::Center));
        assert_eq!(
            (mark.font_size, mark.opacity, mark.rotation),
            (60.0, 0.25, -45.0)
        );
        for wrong in [
            json!({}),
            json!({ "text": "" }),
            json!({ "text": "x".repeat(201) }),
            json!({ "text": "x", "fontSize": 7 }),
            json!({ "text": "x", "fontSize": 20.5 }),
            json!({ "text": "x", "opacity": 0 }),
            json!({ "text": "x", "position": "middle" }),
            json!({ "text": "x", "pages": null }),
            json!([]),
        ] {
            assert!(watermark(&wrong).is_err(), "{wrong}");
        }
        assert!(split(&json!({ "mode": "each" })).unwrap().is_none());
        assert!(split(&json!({})).is_err());
        assert!(split(&json!({ "mode": "ranges", "ranges": [] })).is_err());
        assert!(rotate(&json!({ "angle": 45 })).is_err());
        assert!(crop(&json!({})).is_err());
        assert!(crop(&json!({ "marginPoints": {} })).is_ok());
        assert!(convert(&json!({ "targetSize": "auto" })).is_err());
        assert!(
            images(&json!({ "pageSize": "auto" }))
                .unwrap()
                .page_size
                .is_none()
        );
        assert!(fill(&json!({ "fields": { "a": 1 } })).is_err());
    }
}
