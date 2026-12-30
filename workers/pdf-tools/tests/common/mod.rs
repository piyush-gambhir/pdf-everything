//! Small PDFs written by hand, and a look into every byte of a result.
#![allow(dead_code, reason = "each test file uses a part")]

use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;

use lopdf::{Dictionary, Document, Object, ObjectId};
use pdf_tools::error::Result;
use pdf_tools::operations::{Operation, Output, Tools, run};
use serde_json::Value;

/// A PDF from the bodies of its objects 1, 2, 3 and so on. The first is the catalog.
pub fn build<T: AsRef<[u8]>>(objects: &[T]) -> Vec<u8> {
    with_trailer(objects, "")
}

pub fn with_trailer<T: AsRef<[u8]>>(objects: &[T], more: &str) -> Vec<u8> {
    let mut file = b"%PDF-1.7\n".to_vec();
    let mut table = String::from("0000000000 65535 f \n");
    for (index, object) in objects.iter().enumerate() {
        writeln!(table, "{:010} 00000 n ", file.len()).unwrap();
        file.extend(format!("{} 0 obj\n", index + 1).bytes());
        file.extend(object.as_ref());
        file.extend(b"\nendobj\n");
    }
    let (start, size) = (file.len(), objects.len() + 1);
    file.extend(
        format!("xref\n0 {size}\n{table}trailer\n<</Size {size}/Root 1 0 R{more}>>\nstartxref\n{start}\n%%EOF")
            .bytes(),
    );
    file
}

pub fn stream(dict: &str, content: &str) -> String {
    format!(
        "<<{dict}/Length {}>>\nstream\n{content}\nendstream",
        content.len()
    )
}

pub fn tools() -> Tools {
    Tools::for_editing(Path::new("/fonts"), 1 << 30)
}

/// Runs an operation by its public name and options.
#[allow(clippy::needless_pass_by_value)] // shorter to call with json!
pub fn call(name: &str, options: Value, files: &[&[u8]]) -> Result<Output> {
    let operation = Operation::parse(name, &options).unwrap()?;
    run(
        operation,
        files.iter().map(|file| file.to_vec()).collect(),
        &mut tools(),
    )
}

pub fn pdf(name: &str, options: Value, file: &[u8]) -> Vec<u8> {
    match call(name, options, &[file]).unwrap() {
        Output::Pdf(pdf) | Output::Filled { pdf, .. } => pdf,
        other => panic!("{other:?}"),
    }
}

pub fn pdfs(name: &str, options: Value, file: &[u8]) -> Vec<Vec<u8>> {
    match call(name, options, &[file]).unwrap() {
        Output::Pdfs(pdfs) => pdfs,
        other => panic!("{other:?}"),
    }
}

/// Everything a file holds: its bytes first, then each stream unpacked. Looks at the bytes
/// themselves for deflated data, so that it also sees what no object leads to, and at the objects
/// for data that is packed in other ways.
pub fn contents(file: &[u8]) -> Vec<Vec<u8>> {
    let mut parts = vec![file.to_vec()];
    let mut at = 0;
    while let Some(found) = find(&file[at..], b"stream") {
        let start = at + found + 6;
        at = start;
        let data = &file[start..];
        let data = data.strip_prefix(b"\r").unwrap_or(data);
        let data = data.strip_prefix(b"\n").unwrap_or(data);
        let mut plain = Vec::new();
        let _ = flate2::read::ZlibDecoder::new(data).read_to_end(&mut plain);
        parts.push(plain);
    }
    if let Ok(doc) = Document::load_mem(file) {
        for object in doc.objects.values() {
            if let Object::Stream(stream) = object {
                let mut stream = stream.clone();
                for key in ["Filter", "DecodeParms"] {
                    let value = get(&doc, &stream.dict, key).clone();
                    let value = match value {
                        Object::Array(items) => items
                            .iter()
                            .map(|item| doc.dereference(item).unwrap().1.clone())
                            .collect::<Vec<_>>()
                            .into(),
                        other => other,
                    };
                    if !value.is_null() {
                        stream.dict.set(key, value);
                    }
                }
                parts.extend(stream.decompressed_content());
            }
        }
    }
    parts
}

fn find(data: &[u8], part: &[u8]) -> Option<usize> {
    data.windows(part.len()).position(|window| window == part)
}

/// What the texts and names in a piece of PDF say, one after the other: with escapes and hex
/// digits read, and without the zeros of UTF-16.
fn texts(data: &[u8]) -> Vec<u8> {
    let mut texts = Vec::new();
    let mut at = 0;
    let digit = |byte: u8| char::from(byte).to_digit(16).map(|digit| digit as u8);
    while at < data.len() {
        at += 1;
        match data[at - 1] {
            b'(' => {
                let mut depth = 1;
                while depth > 0 && at < data.len() {
                    let byte = data[at];
                    at += 1;
                    match byte {
                        b'\\' => {
                            let octal = data[at..]
                                .iter()
                                .take(3)
                                .take_while(|byte| (b'0'..=b'7').contains(byte))
                                .count();
                            if octal > 0 {
                                texts.push(data[at..at + octal].iter().fold(0_u8, |sum, byte| {
                                    sum.wrapping_mul(8).wrapping_add(byte - b'0')
                                }));
                                at += octal;
                            } else if at < data.len() {
                                if !matches!(data[at], b'\n' | b'\r') {
                                    texts.push(data[at]);
                                }
                                at += 1;
                            }
                        }
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        byte => texts.push(byte),
                    }
                }
            }
            b'<' if data.get(at) != Some(&b'<') => {
                let digits: Vec<u8> = data[at..]
                    .iter()
                    .take_while(|byte| digit(**byte).is_some() || byte.is_ascii_whitespace())
                    .filter_map(|byte| digit(*byte))
                    .collect();
                texts.extend(
                    digits
                        .chunks(2)
                        .map(|pair| pair[0] << 4 | pair.get(1).unwrap_or(&0)),
                );
            }
            b'/' => {
                while at < data.len() && !b" \t\r\n/<>[](){}%".contains(&data[at]) {
                    let code = (data[at] == b'#')
                        .then(|| data.get(at + 1..at + 3))
                        .flatten()
                        .and_then(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?));
                    texts.push(code.unwrap_or(data[at]));
                    at += if code.is_some() { 3 } else { 1 };
                }
            }
            _ => {}
        }
    }
    texts.retain(|byte| *byte != 0);
    texts
}

/// Whether a file holds a word: in its bytes, in what they unpack to, or in the texts of either,
/// also when one is written in pieces. It cannot see through a font that gives letters other codes.
pub fn holds(file: &[u8], word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    contents(file).iter().any(|part| {
        let texts = texts(part);
        [&part[..], &texts]
            .iter()
            .any(|data| find(&data.to_ascii_lowercase(), word.as_bytes()).is_some())
    })
}

pub fn load(file: &[u8]) -> Document {
    Document::load_mem(file).unwrap()
}

pub fn pages(doc: &Document) -> Vec<ObjectId> {
    doc.page_iter().collect()
}

pub fn get<'a>(doc: &'a Document, dict: &'a Dictionary, key: &str) -> &'a Object {
    dict.get(key.as_bytes())
        .and_then(|value| doc.dereference(value))
        .map_or(&Object::Null, |(_, value)| value)
}

pub fn numbers(doc: &Document, object: &Object) -> Vec<f64> {
    doc.dereference(object)
        .unwrap()
        .1
        .as_array()
        .unwrap()
        .iter()
        .map(|value| (value.as_float_f64().unwrap() * 1000.0).round() / 1000.0)
        .collect()
}

pub fn content(doc: &Document, page: ObjectId) -> String {
    String::from_utf8_lossy(&doc.get_page_content(page)).into_owned()
}

/// Runs an operation that must refuse a file with a reason.
#[allow(clippy::needless_pass_by_value)] // shorter to call with json!
pub fn assert_refused(name: &str, options: Value, file: &[u8]) {
    match call(name, options, &[file]) {
        Err(error) => assert_eq!(error.code(), "INVALID_PDF", "{name}: {error}"),
        Ok(_) => panic!("{name} does not refuse it"),
    }
}
