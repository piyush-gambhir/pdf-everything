//! The JSON body of pdf-core-worker's protocol, in which files are Base64.
//!
//! It is read by the worker process: a body can be 150 MB, and a hostile one can ask for much more
//! memory than its size.

use std::borrow::Cow;

use base64_simd::STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::{Error, Result};

/// A text that stays where it is in the body, unless it has escapes. Within a list serde does this
/// only for a type of one's own.
#[derive(Deserialize)]
struct Text<'a>(#[serde(borrow)] Cow<'a, str>);

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(borrow)]
    files: Vec<Text<'a>>,
    #[serde(default)]
    options: Value,
}

/// The files and options of a body.
pub fn unpack(body: &[u8]) -> Result<(Vec<Vec<u8>>, Value)> {
    let Envelope { files, options } = serde_json::from_slice(body).map_err(|error| {
        Error::bad(if error.is_syntax() || error.is_eof() {
            format!("Body must be valid JSON: {error}")
        } else {
            "Body must be a JSON object, and files an array of base64 strings.".to_owned()
        })
    })?;
    let files = files
        .iter()
        .map(|Text(file)| {
            STANDARD
                .decode_to_vec(file.as_bytes())
                .unwrap_or_else(|_| decode_loosely(file.as_bytes()))
        })
        .collect();
    let options = match options {
        Value::Null => json!({}),
        options => options,
    };
    Ok((files, options))
}

/// Base64 as Node reads it: of either alphabet, without what does not belong to it.
fn decode_loosely(text: &[u8]) -> Vec<u8> {
    let mut clean: Vec<u8> = text
        .iter()
        .take_while(|byte| **byte != b'=')
        .filter_map(|byte| match byte {
            b'-' => Some(b'+'),
            b'_' => Some(b'/'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' => Some(*byte),
            _ => None,
        })
        .collect();
    if clean.len() % 4 == 1 {
        clean.pop();
    }
    base64_simd::forgiving_decode_to_vec(&clean).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(body: &str) -> Result<Vec<Vec<u8>>> {
        unpack(body.as_bytes()).map(|(files, _)| files)
    }

    #[test]
    fn files_are_not_copied_before_they_are_decoded() {
        let body = br#"{"files":["YWJj","YW\/j"]}"#;
        let envelope: Envelope = serde_json::from_slice(body).unwrap();
        assert!(matches!(envelope.files[0].0, Cow::Borrowed("YWJj")));
        assert!(matches!(&envelope.files[1].0, Cow::Owned(text) if text == "YW/j"));
    }

    #[test]
    fn decodes_files_like_node() {
        let expected = [&b"abcd"[..], b"\xFB\xFF", b"ab"];
        assert_eq!(
            files(r#"{"files":["YWJjZA==","+/8=","YWI="]}"#).unwrap(),
            expected
        );
        assert_eq!(
            files(r#"{"files":["YWJj\nZA","-_8","YW I"]}"#).unwrap(),
            expected
        );
        assert_eq!(files(r#"{"files":["","!"]}"#).unwrap(), [&b""[..], b""]);
    }

    #[test]
    fn refuses_other_bodies() {
        for body in [
            "",
            "x",
            "[]",
            "{}",
            r#"{"files":"a"}"#,
            r#"{"files":[1]}"#,
            "null",
        ] {
            assert_eq!(files(body).unwrap_err().status(), 400, "{body}");
        }
        let (_, options) = unpack(br#"{"files":[],"options":null}"#).unwrap();
        assert_eq!(options, json!({}));
    }
}
