//! JSON from clients. A small body can ask for a large value: four million zeros are 8 MB, but
//! would take 130 MB as values. So a value has a most number of parts, and a field of a request
//! that nobody knows is passed over and never built.

use std::cell::Cell;
use std::fmt;

use serde::de::{
    DeserializeSeed, Deserializer, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor,
};
use serde_json::{Map, Value};

const MOST_PARTS: usize = 100_000;

/// Counts the parts that are left. The names are those of the fields to build, or `None` for all;
/// they count for the outermost object only.
#[derive(Clone, Copy)]
struct Bounded<'a>(&'a Cell<usize>, Option<&'a [&'a str]>);

impl<'de> DeserializeSeed<'de> for Bounded<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        let left = self.0.get();
        if left == 0 {
            return Err(D::Error::custom("too many values"));
        }
        self.0.set(left - 1);
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Bounded<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_string<E>(self, value: String) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let mut list = Vec::new();
        while let Some(item) = items.next_element_seed(Bounded(self.0, None))? {
            list.push(item);
        }
        Ok(Value::Array(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Value, A::Error> {
        let mut map = Map::new();
        while let Some(name) = entries.next_key::<String>()? {
            if self.1.is_some_and(|known| !known.contains(&name.as_str())) {
                entries.next_value::<IgnoredAny>()?;
                continue;
            }
            map.insert(name, entries.next_value_seed(Bounded(self.0, None))?);
        }
        Ok(Value::Object(map))
    }
}

fn strict(text: &str, known: Option<&[&str]>) -> serde_json::Result<Value> {
    let mut reader = serde_json::Deserializer::from_str(text);
    let left = Cell::new(MOST_PARTS);
    let value = Bounded(&left, known).deserialize(&mut reader)?;
    reader.end()?;
    Ok(value)
}

/// JSON as JavaScript reads it: half of a surrogate pair, which `JSON.stringify` writes for a
/// text cut in the middle of an emoji, is shown as the replacement character.
pub fn parse(text: &str) -> serde_json::Result<Value> {
    read(text, None)
}

/// The same for a request, of which only these fields are built.
pub fn parse_request(text: &str, known: &[&str]) -> serde_json::Result<Value> {
    read(text, Some(known))
}

fn read(text: &str, known: Option<&[&str]>) -> serde_json::Result<Value> {
    strict(text, known).or_else(|error| match mend(text) {
        Some(mended) => strict(&mended, known),
        None => Err(error),
    })
}

/// Replaces halves of surrogate pairs. `None` when there are none.
fn mend(text: &str) -> Option<String> {
    let mut mended = String::with_capacity(text.len());
    let mut rest = text;
    let mut changed = false;
    let unit = |text: &str| {
        text.strip_prefix("\\u")
            .and_then(|digits| u16::from_str_radix(digits.get(..4)?, 16).ok())
    };
    while let Some(at) = rest.find('\\') {
        mended.push_str(&rest[..at]);
        rest = &rest[at..];
        let length = match unit(rest) {
            Some(0xD800..=0xDBFF)
                if unit(&rest[6..]).is_some_and(|low| (0xDC00..=0xDFFF).contains(&low)) =>
            {
                12
            }
            Some(0xD800..=0xDFFF) => {
                mended.push_str("\\uFFFD");
                changed = true;
                rest = &rest[6..];
                continue;
            }
            Some(_) => 6,
            None => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
        };
        mended.push_str(&rest[..length]);
        rest = &rest[length..];
    }
    mended.push_str(rest);
    changed.then_some(mended)
}

/// What is wrong with a text that is not JSON, in the words of the public API before this one.
pub fn complaint(text: &str, error: &serde_json::Error) -> String {
    let text = text.trim_start_matches('\u{FEFF}');
    if error.is_eof() {
        return "Unexpected end of JSON input".to_owned();
    }
    let line = text.split('\n').nth(error.line().saturating_sub(1));
    let before: usize = text
        .split_inclusive('\n')
        .take(error.line().saturating_sub(1))
        .map(str::len)
        .sum();
    let mut at = before + error.column().saturating_sub(1);
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    match text.get(at..).and_then(|rest| rest.chars().next()) {
        Some(token) if line.is_some() => unexpected(text, at, token),
        _ => error.to_string(),
    }
}

/// `Unexpected token '3', "3" is not valid JSON`, with ten characters on each side at most.
pub fn unexpected(text: &str, at: usize, token: char) -> String {
    let all: Vec<char> = text.chars().take(at + 32).collect();
    let at = text[..at].chars().count();
    let (from, to) = if text.chars().nth(20).is_none() {
        (0, all.len())
    } else {
        (at.saturating_sub(10), all.len().min(at + 10))
    };
    let part: String = all[from..to].iter().collect();
    let start = if from > 0 { "..." } else { "" };
    let end = if text.chars().nth(to).is_some() {
        "..."
    } else {
        ""
    };
    format!("Unexpected token '{token}', {start}\"{part}\"{end} is not valid JSON")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_json_as_javascript_does() {
        assert_eq!(
            parse(r#"{"html":"a\ud83d b\\ud83d \ud83d\ude00 \n"}"#).unwrap(),
            json!({ "html": "a\u{FFFD} b\\ud83d 😀 \n" })
        );
        assert_eq!(
            parse(r#"{"html":"\ude00"}"#).unwrap(),
            json!({ "html": "\u{FFFD}" })
        );
        for broken in ["not-json", "{\"html\":\"\\", "", "{\"a\":\"\\ud8", "1 2"] {
            assert!(parse(broken).is_err(), "{broken}");
        }
        let all = r#"{"a":[1,-2,2.5,null,true,"x",{"b":[]}],"c":18446744073709551615}"#;
        assert_eq!(parse(all).unwrap().to_string(), all);
    }

    #[test]
    fn refuses_a_small_text_that_makes_a_large_value() {
        let many = format!("[{}0]", "0,".repeat(MOST_PARTS));
        assert!(parse(&many).unwrap_err().to_string().contains("too many"));
        assert!(parse(&format!("[{}0]", "0,".repeat(50_000))).is_ok());
        // What nobody asked for is not built, however large.
        let request = format!("{{\"other\":{many},\"html\":\"x\",\"options\":{{\"other\":1}}}}");
        assert_eq!(
            parse_request(&request, &["html", "options"]).unwrap(),
            json!({ "html": "x", "options": { "other": 1 } })
        );
    }

    #[test]
    fn says_what_is_wrong() {
        let said = |text: &str| complaint(text, &parse(text).unwrap_err());
        assert_eq!(said("{\"a\":"), "Unexpected end of JSON input");
        assert_eq!(said("{x"), "Unexpected token 'x', \"{x\" is not valid JSON");
        assert_eq!(
            said("{\"abcdefghijklm\": nope, \"b\": 1}"),
            "Unexpected token 'o', ...\"hijklm\": nope, \"b\": \"... is not valid JSON"
        );
    }
}
