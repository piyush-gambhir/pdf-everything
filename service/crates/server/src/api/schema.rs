//! The options of each operation: names, defaults and limits. An error is a list of issues, which
//! have the form and the words of zod, the library that checked them before: clients read them.

use serde_json::{Map, Number, Value, json};

/// The largest whole number that JavaScript holds exactly.
const LARGEST: f64 = 9_007_199_254_740_991.0;

/// What a value must be.
pub enum Kind {
    Text {
        least: usize,
        most: usize,
    },
    /// Page numbers as people write them: `1-3,5,7-9`.
    Pages,
    Number {
        whole: bool,
        least: Option<f64>,
        most: Option<f64>,
        /// Whether `least` itself is not enough.
        above: bool,
    },
    Boolean,
    Choice(&'static [&'static str]),
    /// One of these numbers.
    Numbers(&'static [i64]),
    List {
        of: &'static Kind,
        least: usize,
        most: usize,
    },
    Object(&'static [Field]),
    /// `{ mode: 'ranges', ranges }` or `{ mode: 'each' }`.
    Split,
    /// Names with a text, true or false, or a list of texts.
    FormValues,
}

pub enum Without {
    Required,
    Optional,
    Default(&'static str),
}

pub struct Field {
    name: &'static str,
    kind: Kind,
    without: Without,
}

const fn required(name: &'static str, kind: Kind) -> Field {
    Field {
        name,
        kind,
        without: Without::Required,
    }
}

const fn optional(name: &'static str, kind: Kind) -> Field {
    Field {
        name,
        kind,
        without: Without::Optional,
    }
}

/// `value` is JSON.
const fn or(name: &'static str, value: &'static str, kind: Kind) -> Field {
    Field {
        name,
        kind,
        without: Without::Default(value),
    }
}

const fn text(least: usize, most: usize) -> Kind {
    Kind::Text { least, most }
}

const ANY: usize = usize::MAX;

const fn whole(least: f64, most: f64) -> Kind {
    Kind::Number {
        whole: true,
        least: Some(least),
        most: Some(most),
        above: false,
    }
}

const fn number(least: f64, most: Option<f64>) -> Kind {
    Kind::Number {
        whole: false,
        least: Some(least),
        most,
        above: false,
    }
}

const POSITIONS: Kind = Kind::Choice(&[
    "top-left",
    "top-center",
    "top-right",
    "middle-left",
    "middle-center",
    "middle-right",
    "bottom-left",
    "bottom-center",
    "bottom-right",
]);

pub const MERGE: Kind = Kind::Object(&[optional("outputFilename", text(1, 200))]);
pub const SPLIT: Kind = Kind::Split;
pub const ROTATE: Kind = Kind::Object(&[
    required("angle", Kind::Numbers(&[90, 180, 270])),
    optional("pages", Kind::Pages),
]);
pub const PAGES: Kind = Kind::Object(&[required("pages", Kind::Pages)]);
pub const REORDER: Kind = Kind::Object(&[required(
    "order",
    Kind::List {
        of: &Kind::Number {
            whole: true,
            least: Some(0.0),
            most: None,
            above: true,
        },
        least: 1,
        most: ANY,
    },
)]);
pub const CROP: Kind = Kind::Object(&[
    required(
        "marginPoints",
        Kind::Object(&[
            or("top", "0", number(0.0, None)),
            or("right", "0", number(0.0, None)),
            or("bottom", "0", number(0.0, None)),
            or("left", "0", number(0.0, None)),
        ]),
    ),
    optional("pages", Kind::Pages),
]);
pub const WATERMARK: Kind = Kind::Object(&[
    required("text", text(1, 200)),
    or("position", "\"middle-center\"", POSITIONS),
    or("fontSize", "60", whole(8.0, 400.0)),
    or("opacity", "0.25", number(0.05, Some(1.0))),
    or("rotation", "-45", number(-180.0, Some(180.0))),
    optional("pages", Kind::Pages),
]);
pub const PAGE_NUMBERS: Kind = Kind::Object(&[
    or(
        "format",
        "\"page_n_of_m\"",
        Kind::Choice(&["n", "n_of_m", "page_n", "page_n_of_m"]),
    ),
    or("position", "\"bottom-center\"", POSITIONS),
    or("fontSize", "11", whole(6.0, 72.0)),
    or("margin", "28", whole(0.0, 200.0)),
    or(
        "startNumber",
        "1",
        Kind::Number {
            whole: true,
            least: Some(1.0),
            most: None,
            above: false,
        },
    ),
    optional("pages", Kind::Pages),
]);
pub const METADATA: Kind = Kind::Object(&[
    optional("title", text(0, 500)),
    optional("author", text(0, 200)),
    optional("subject", text(0, 500)),
    optional(
        "keywords",
        Kind::List {
            of: &text(1, 100),
            least: 0,
            most: 50,
        },
    ),
    optional("producer", text(0, 200)),
    optional("creator", text(0, 200)),
]);
pub const IMAGES: Kind = Kind::Object(&[
    or(
        "pageSize",
        "\"a4\"",
        Kind::Choice(&["a4", "a3", "a5", "letter", "legal", "auto"]),
    ),
    or(
        "orientation",
        "\"auto\"",
        Kind::Choice(&["portrait", "landscape", "auto"]),
    ),
    or("margin", "20", whole(0.0, 144.0)),
    or(
        "fit",
        "\"contain\"",
        Kind::Choice(&["contain", "cover", "stretch"]),
    ),
]);
pub const EXTRACT_TEXT: Kind = Kind::Object(&[or("preserveBlankLines", "false", Kind::Boolean)]);
pub const RESIZE: Kind = Kind::Object(&[
    or("scale", "1", number(0.1, Some(4.0))),
    optional("pages", Kind::Pages),
]);
pub const CONVERT: Kind = Kind::Object(&[
    required(
        "targetSize",
        Kind::Choice(&["a4", "a3", "a5", "letter", "legal"]),
    ),
    or(
        "orientation",
        "\"portrait\"",
        Kind::Choice(&["portrait", "landscape"]),
    ),
    or("fitMode", "\"scale\"", Kind::Choice(&["scale", "box-only"])),
    optional("pages", Kind::Pages),
]);
pub const FILL: Kind = Kind::Object(&[
    required("fields", Kind::FormValues),
    or("flatten", "false", Kind::Boolean),
]);

const FORMAT: Field = or("format", "\"A4\"", Kind::Choice(&["A4", "Letter", "Legal"]));
const BACKGROUND: Field = or("printBackground", "true", Kind::Boolean);
const MARGIN: Field = optional(
    "margin",
    Kind::Object(&[
        optional("top", text(0, ANY)),
        optional("right", text(0, ANY)),
        optional("bottom", text(0, ANY)),
        optional("left", text(0, ANY)),
    ]),
);
const NAVIGATION: Field = or("navigationTimeoutMs", "30000", whole(1000.0, 120_000.0));
const DOCUMENT: usize = 5_000_000;

pub const HTML: Kind = Kind::Object(&[
    FORMAT,
    BACKGROUND,
    MARGIN,
    NAVIGATION,
    required("html", text(1, DOCUMENT)),
]);
pub const MARKDOWN: Kind = Kind::Object(&[
    FORMAT,
    BACKGROUND,
    MARGIN,
    NAVIGATION,
    required("markdown", text(1, DOCUMENT)),
    or(
        "template",
        "\"github\"",
        Kind::Choice(&["github", "academic", "rca"]),
    ),
    or("title", "\"Document\"", text(0, 500)),
]);

/// Checks a value and gives it with its defaults, without names that nobody knows.
pub fn check(kind: &Kind, value: Option<&Value>) -> Result<Value, Vec<Value>> {
    let mut checker = Checker::default();
    let value = checker.value(kind, value);
    if checker.issues.is_empty() {
        Ok(value)
    } else {
        Err(checker.issues)
    }
}

#[derive(Default)]
struct Checker {
    path: Vec<Value>,
    issues: Vec<Value>,
}

fn name_of(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

/// A number as JavaScript writes it: `1`, not `1.0`.
fn plain(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() <= LARGEST {
        (number as i64).into()
    } else {
        Number::from_f64(number).map_or(Value::Null, Value::Number)
    }
}

/// `Number(text)` of JavaScript for what is between commas and hyphens; `None` is `NaN`.
fn javascript_number(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0.0);
    }
    text.bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.')
        .then(|| text.parse().ok())
        .flatten()
}

/// Whether the numbers of a page range are positive and none runs backwards, whatever is wrong
/// with its form.
fn in_order(range: &str) -> bool {
    range.split(',').all(|part| {
        let mut numbers = part.trim().split('-');
        let first = numbers.next().unwrap_or_default();
        let last = numbers.next().unwrap_or(first);
        let safe = |text| {
            javascript_number(text).filter(|number| number.fract() == 0.0 && *number <= LARGEST)
        };
        matches!((safe(first), safe(last)), (Some(first), Some(last)) if first >= 1.0 && last >= first)
    })
}

/// `^(\d+(-\d+)?)(,\s*\d+(-\d+)?)*$`
fn has_form(range: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    range.split(',').enumerate().all(|(index, part)| {
        let part = if index == 0 { part } else { part.trim_start() };
        match part.split_once('-') {
            Some((first, last)) => digits(first) && digits(last),
            None => digits(part),
        }
    })
}

impl Checker {
    fn issue(&mut self, mut issue: Value, message: &str) {
        issue["path"] = self.path.clone().into();
        issue["message"] = message.into();
        self.issues.push(issue);
    }

    fn wrong_type(&mut self, expected: &str, value: Option<&Value>) -> Value {
        let message = format!(
            "Invalid input: expected {expected}, received {}",
            name_of(value)
        );
        self.issue(
            json!({ "expected": expected, "code": "invalid_type" }),
            &message,
        );
        Value::Null
    }

    fn too_small(&mut self, origin: &str, least: f64, inclusive: bool, unit: &str) {
        let sign = if inclusive { ">=" } else { ">" };
        let verb = if unit.is_empty() { "be" } else { "have" };
        let least = plain(least);
        self.issue(
            json!({ "origin": origin, "code": "too_small", "minimum": least, "inclusive": inclusive }),
            &format!("Too small: expected {origin} to {verb} {sign}{least}{unit}"),
        );
    }

    fn too_big(&mut self, origin: &str, most: f64, unit: &str) {
        let verb = if unit.is_empty() { "be" } else { "have" };
        let most = plain(most);
        self.issue(
            json!({ "origin": origin, "code": "too_big", "maximum": most, "inclusive": true }),
            &format!("Too big: expected {origin} to {verb} <={most}{unit}"),
        );
    }

    fn sized(&mut self, origin: &str, size: usize, least: usize, most: usize, unit: &str) {
        if size < least {
            self.too_small(origin, least as f64, true, unit);
        }
        if size > most {
            self.too_big(origin, most as f64, unit);
        }
    }

    fn value(&mut self, kind: &Kind, value: Option<&Value>) -> Value {
        match kind {
            Kind::Text { least, most } => {
                let Some(Value::String(text)) = value else {
                    return self.wrong_type("string", value);
                };
                // The length that JavaScript gives a text.
                let length = text.encode_utf16().count();
                self.sized("string", length, *least, *most, " characters");
                Value::String(text.clone())
            }
            Kind::Pages => {
                let Some(Value::String(text)) = value else {
                    return self.wrong_type("string", value);
                };
                self.pages(text);
                Value::String(text.clone())
            }
            Kind::Number {
                whole,
                least,
                most,
                above,
            } => {
                let Some(number) = value.and_then(Value::as_f64) else {
                    return self.wrong_type("number", value);
                };
                self.number(number, *whole, *least, *most, *above);
                value.cloned().unwrap_or_default()
            }
            Kind::Boolean => match value {
                Some(Value::Bool(value)) => (*value).into(),
                _ => self.wrong_type("boolean", value),
            },
            Kind::Choice(choices) => {
                let given = value.and_then(Value::as_str);
                if let Some(choice) = choices.iter().find(|choice| Some(**choice) == given) {
                    return (*choice).into();
                }
                let listed: Vec<String> = choices
                    .iter()
                    .map(|choice| format!("\"{choice}\""))
                    .collect();
                self.issue(
                    json!({ "code": "invalid_value", "values": choices }),
                    &format!("Invalid option: expected one of {}", listed.join("|")),
                );
                Value::Null
            }
            Kind::Numbers(numbers) => {
                let given = value.and_then(Value::as_f64);
                if let Some(number) = numbers.iter().find(|number| Some(**number as f64) == given) {
                    return (*number).into();
                }
                let errors = numbers
                    .iter()
                    .map(|number| {
                        json!([{
                            "code": "invalid_value",
                            "values": [number],
                            "path": [],
                            "message": format!("Invalid input: expected {number}"),
                        }])
                    })
                    .collect::<Vec<_>>();
                self.issue(
                    json!({ "code": "invalid_union", "errors": errors }),
                    "Invalid input",
                );
                Value::Null
            }
            Kind::List { of, least, most } => {
                let Some(Value::Array(items)) = value else {
                    return self.wrong_type("array", value);
                };
                let mut list = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    list.push(self.inside(index.into(), of, Some(item)));
                }
                self.sized("array", items.len(), *least, *most, " items");
                Value::Array(list)
            }
            Kind::Object(fields) => {
                let Some(Value::Object(object)) = value else {
                    return self.wrong_type("object", value);
                };
                self.object(fields, object).into()
            }
            Kind::Split => self.split(value),
            Kind::FormValues => self.form_values(value),
        }
    }

    fn inside(&mut self, step: Value, kind: &Kind, value: Option<&Value>) -> Value {
        self.path.push(step);
        let value = self.value(kind, value);
        self.path.pop();
        value
    }

    fn object(&mut self, fields: &[Field], object: &Map<String, Value>) -> Map<String, Value> {
        let mut checked = Map::new();
        for field in fields {
            let value = object.get(field.name);
            let value = match (&field.without, value) {
                (Without::Optional, None) => continue,
                (Without::Default(default), None) => {
                    serde_json::from_str(default).unwrap_or_default()
                }
                _ => self.inside(field.name.into(), &field.kind, value),
            };
            checked.insert(field.name.to_owned(), value);
        }
        checked
    }

    fn pages(&mut self, text: &str) {
        if text.is_empty() {
            self.too_small("string", 1.0, true, " characters");
        }
        if !has_form(text) {
            self.issue(
                json!({
                    "origin": "string",
                    "code": "invalid_format",
                    "format": "regex",
                    "pattern": r"/^(\d+(-\d+)?)(,\s*\d+(-\d+)?)*$/",
                }),
                "Use \"1-3,5,7-9\" format",
            );
        }
        if !in_order(text) {
            self.issue(
                json!({ "code": "custom" }),
                "Page numbers must be positive and ranges cannot run backwards",
            );
        }
    }

    fn number(
        &mut self,
        number: f64,
        whole: bool,
        least: Option<f64>,
        most: Option<f64>,
        above: bool,
    ) {
        if whole && number.fract() != 0.0 {
            self.issue(
                json!({ "expected": "int", "format": "safeint", "code": "invalid_type" }),
                "Invalid input: expected int, received number",
            );
            return;
        }
        if whole && number.abs() > LARGEST {
            let (code, key, limit, words) = if number > 0.0 {
                (
                    "too_big",
                    "maximum",
                    LARGEST,
                    "Too big: expected int to be <=",
                )
            } else {
                (
                    "too_small",
                    "minimum",
                    -LARGEST,
                    "Too small: expected int to be >=",
                )
            };
            let limit = plain(limit);
            self.issue(
                json!({
                    "code": code,
                    key: limit,
                    "note": "Integers must be within the safe integer range.",
                    "origin": "int",
                    "inclusive": true,
                }),
                &format!("{words}{limit}"),
            );
        }
        if let Some(least) = least
            && (number < least || above && number == least)
        {
            self.too_small("number", least, !above, "");
        }
        if let Some(most) = most
            && number > most
        {
            self.too_big("number", most, "");
        }
    }

    fn split(&mut self, value: Option<&Value>) -> Value {
        let Some(Value::Object(object)) = value else {
            let message = format!(
                "Invalid input: expected object, received {}",
                name_of(value)
            );
            self.issue(
                json!({ "code": "invalid_type", "expected": "object" }),
                &message,
            );
            return Value::Null;
        };
        match object.get("mode").and_then(Value::as_str) {
            Some("each") => json!({ "mode": "each" }),
            Some("ranges") => {
                let ranges = Kind::List {
                    of: &Kind::Pages,
                    least: 1,
                    most: ANY,
                };
                let ranges = self.inside("ranges".into(), &ranges, object.get("ranges"));
                json!({ "mode": "ranges", "ranges": ranges })
            }
            _ => {
                self.path.push("mode".into());
                self.issue(
                    json!({
                        "code": "invalid_union",
                        "errors": [],
                        "note": "No matching discriminator",
                        "discriminator": "mode",
                        "options": ["ranges", "each"],
                    }),
                    "Invalid discriminator value. Expected 'ranges' | 'each'",
                );
                self.path.pop();
                Value::Null
            }
        }
    }

    fn form_values(&mut self, value: Option<&Value>) -> Value {
        const TEXTS: Kind = Kind::List {
            of: &text(0, ANY),
            least: 0,
            most: ANY,
        };
        let Some(Value::Object(values)) = value else {
            return self.wrong_type("record", value);
        };
        for (name, value) in values {
            let kinds = [text(0, ANY), Kind::Boolean, TEXTS];
            let errors: Option<Vec<Vec<Value>>> = kinds
                .iter()
                .map(|kind| check(kind, Some(value)).err())
                .collect();
            if let Some(errors) = errors {
                self.path.push(name.as_str().into());
                self.issue(
                    json!({ "code": "invalid_union", "errors": errors }),
                    "Invalid input",
                );
                self.path.pop();
            }
        }
        Value::Object(values.clone())
    }
}

#[cfg(test)]
mod tests {
    use pdf_tools::operations::Operation;

    use super::*;

    #[test]
    fn fills_in_defaults_and_drops_what_nobody_knows() {
        let checked = check(&WATERMARK, Some(&json!({ "text": "x", "colour": "red" })));
        assert_eq!(
            checked.unwrap(),
            json!({
                "text": "x", "position": "middle-center", "fontSize": 60, "opacity": 0.25,
                "rotation": -45,
            })
        );
    }

    /// The workers read options by rules of their own, which have to be the same.
    #[test]
    fn the_workers_take_what_is_right_here() {
        let cases = [
            ("merge", &MERGE, json!({})),
            (
                "split",
                &SPLIT,
                json!({ "mode": "ranges", "ranges": ["1-2, 3"] }),
            ),
            ("rotate", &ROTATE, json!({ "angle": 90.0, "pages": "2" })),
            ("remove-pages", &PAGES, json!({ "pages": "1" })),
            ("extract-pages", &PAGES, json!({ "pages": "1" })),
            ("reorder", &REORDER, json!({ "order": [2, 1] })),
            ("crop", &CROP, json!({ "marginPoints": { "top": 0.5 } })),
            ("watermark", &WATERMARK, json!({ "text": "x" })),
            ("page-numbers", &PAGE_NUMBERS, json!({})),
            (
                "metadata",
                &METADATA,
                json!({ "title": "", "keywords": ["a"] }),
            ),
            ("images-to-pdf", &IMAGES, json!({})),
            ("extract-text", &EXTRACT_TEXT, json!({})),
            ("resize-pages", &RESIZE, json!({})),
            ("page-size-convert", &CONVERT, json!({ "targetSize": "a3" })),
            (
                "forms-fill",
                &FILL,
                json!({ "fields": { "a": "x", "b": true, "c": ["y"] } }),
            ),
        ];
        for (name, kind, options) in cases {
            let checked = check(kind, Some(&options)).unwrap();
            assert!(Operation::parse(name, &checked).unwrap().is_ok(), "{name}");
        }
    }
}
