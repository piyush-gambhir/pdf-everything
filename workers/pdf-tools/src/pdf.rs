//! An open PDF and the parts of it that several operations need.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, SaveOptions, Stream};

use crate::error::{Error, Result};

/// No sensible document nests deeper; a damaged one can go round in circles.
pub const DEPTH: usize = 100;

const PRODUCER: &str = "pdf-everything";

/// The size a page has when it does not say so.
const LETTER: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 612.0,
    height: 792.0,
};

pub struct Pdf {
    pub doc: Document,
    /// The pages in their order. A page can be listed more than once.
    pub pages: Vec<ObjectId>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A whole number is written as one.
pub fn number(value: f64) -> Object {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        Object::Integer(value as i64)
    } else {
        Object::Real(value)
    }
}

pub fn numbers(values: impl IntoIterator<Item = f64>) -> Object {
    Object::Array(values.into_iter().map(number).collect())
}

/// The date of now, as PDF writes it.
fn date() -> Object {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    Object::string_literal(date_text(seconds))
}

fn date_text(seconds: u64) -> String {
    // Days to a date in the Gregorian calendar, counted from 1 March of the year 0.
    let days = seconds / 86400 + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let time = seconds % 86400;
    format!(
        "D:{year:04}{month:02}{day:02}{:02}{:02}{:02}Z",
        time / 3600,
        time / 60 % 60,
        time % 60
    )
}

pub fn deflate(data: &[u8]) -> Result<Vec<u8>> {
    use std::io::Write;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(6));
    encoder
        .write_all(data)
        .and_then(|()| encoder.finish())
        .map_err(|error| Error::Failed(error.to_string()))
}

/// A stream with deflated data.
pub fn stream(mut dict: Dictionary, data: &[u8]) -> Result<Stream> {
    dict.set("Filter", "FlateDecode");
    Ok(Stream::new(dict, deflate(data)?).with_compression(false))
}

/// What an object is, through any references; null when there is nothing.
pub fn resolve<'a>(doc: &'a Document, object: &'a Object) -> &'a Object {
    doc.dereference(object)
        .map_or(&Object::Null, |(_, object)| object)
}

pub fn lookup<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> &'a Object {
    dict.get(key)
        .map_or(&Object::Null, |object| resolve(doc, object))
}

pub fn text(object: &Object) -> Option<String> {
    let bytes = object.as_str().ok()?;
    Some(
        lopdf::decode_text_string(object)
            .unwrap_or_else(|_| bytes.iter().map(|byte| char::from(*byte)).collect()),
    )
}

fn rect(doc: &Document, object: &Object) -> Option<Rect> {
    let side: Vec<f64> = resolve(doc, object)
        .as_array()
        .ok()?
        .iter()
        .filter_map(|value| resolve(doc, value).as_float_f64().ok())
        .collect();
    let [x1, y1, x2, y2] = side[..] else {
        return None;
    };
    Some(Rect {
        x: x1.min(x2),
        y: y1.min(y2),
        width: (x2 - x1).abs(),
        height: (y2 - y1).abs(),
    })
}

/// A new document, which says when it was made.
pub fn new_document() -> Document {
    let mut doc = Document::with_version("1.7");
    let mut info = Dictionary::new();
    info.set("Producer", Object::string_literal(PRODUCER));
    info.set("Creator", Object::string_literal(PRODUCER));
    info.set("CreationDate", date());
    let info = doc.add_object(info);
    doc.trailer.set("Info", info);
    doc
}

/// Writes a document, with the time it was changed.
pub fn save(mut doc: Document) -> Result<Vec<u8>> {
    info(&mut doc).set("ModDate", date());
    // The rest describes the file as it was: its cross-references, its earlier versions.
    let mut trailer = Dictionary::new();
    for key in ["Root", "Info", "ID"] {
        if let Ok(value) = doc.trailer.get(key.as_bytes()) {
            trailer.set(key, value.clone());
        }
    }
    doc.trailer = trailer;
    let mut bytes = Vec::new();
    let options = SaveOptions {
        use_object_streams: true,
        use_xref_streams: true,
        ..SaveOptions::default()
    };
    doc.save_with_options(&mut bytes, options)
        .map_err(|error| Error::Failed(error.to_string()))?;
    Ok(bytes)
}

/// The information dictionary, made when there is none.
pub fn info(doc: &mut Document) -> &mut Dictionary {
    let id = doc
        .trailer
        .get(b"Info")
        .and_then(Object::as_reference)
        .ok()
        .filter(|id| doc.get_dictionary(*id).is_ok());
    let id = id.unwrap_or_else(|| {
        let direct = doc
            .trailer
            .get(b"Info")
            .and_then(Object::as_dict)
            .cloned()
            .unwrap_or_default();
        let id = doc.add_object(direct);
        doc.trailer.set("Info", id);
        id
    });
    dict_mut(doc, id)
}

/// The dictionary with this number, made when there is none.
pub fn dict_mut(doc: &mut Document, id: ObjectId) -> &mut Dictionary {
    if doc.get_dictionary(id).is_err() {
        doc.objects.insert(id, Dictionary::new().into());
    }
    match doc.objects.get_mut(&id) {
        Some(Object::Dictionary(dict)) => dict,
        Some(Object::Stream(stream)) => &mut stream.dict,
        _ => unreachable!("it was a dictionary a moment ago"),
    }
}

/// Removes every object that nothing leads to.
pub fn sweep(doc: &mut Document) {
    let mut reached = HashSet::new();
    let mut open: Vec<ObjectId> = Vec::new();
    for (_, value) in &doc.trailer {
        references(value, &mut |id| open.push(id));
    }
    while let Some(id) = open.pop() {
        if let Some(object) = doc.objects.get(&id)
            && reached.insert(id)
        {
            references(object, &mut |id| {
                if !reached.contains(&id) {
                    open.push(id);
                }
            });
        }
    }
    doc.objects.retain(|id, _| reached.contains(id));
}

/// Calls `found` with each reference in an object. The parser limits how deep one can be.
pub fn references(object: &Object, found: &mut impl FnMut(ObjectId)) {
    match object {
        Object::Reference(id) => found(*id),
        Object::Array(items) => items.iter().for_each(|item| references(item, found)),
        Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) => {
            dict.iter().for_each(|(_, value)| references(value, found));
        }
        _ => {}
    }
}

impl Pdf {
    pub fn load(data: &[u8]) -> Result<Self> {
        let doc =
            Document::load_mem_with_options(data, LoadOptions::default()).map_err(|error| {
                match error {
                    lopdf::Error::InvalidPassword | lopdf::Error::Decryption(_) => encrypted(),
                    error => Error::invalid(format!("The file cannot be read as a PDF: {error}")),
                }
            })?;
        // Whoever locked it did not want it changed, also when it opens without a password.
        if doc.is_encrypted() || doc.was_encrypted() {
            return Err(encrypted());
        }
        let pages = pages(&doc);
        if pages.is_empty() {
            return Err(Error::invalid("The PDF has no readable pages."));
        }
        Ok(Self { doc, pages })
    }

    pub fn save(self) -> Result<Vec<u8>> {
        save(self.doc)
    }

    pub fn dict(&self, id: ObjectId) -> Option<&Dictionary> {
        match self.doc.objects.get(&id)? {
            Object::Dictionary(dict) => Some(dict),
            Object::Stream(stream) => Some(&stream.dict),
            _ => None,
        }
    }

    pub fn dict_mut(&mut self, id: ObjectId) -> &mut Dictionary {
        dict_mut(&mut self.doc, id)
    }

    pub fn resolve<'a>(&'a self, object: &'a Object) -> &'a Object {
        resolve(&self.doc, object)
    }

    /// An entry of a dictionary object, through references; null when there is none.
    pub fn entry(&self, id: ObjectId, key: &[u8]) -> &Object {
        self.dict(id)
            .map_or(&Object::Null, |dict| lookup(&self.doc, dict, key))
    }

    /// An entry that a page or a field can have from what it belongs to. As written, so that it
    /// can be a reference.
    pub fn inherited(&self, id: ObjectId, key: &[u8]) -> Option<&Object> {
        let mut at = id;
        for _ in 0..DEPTH {
            let dict = self.dict(at)?;
            if let Ok(value) = dict.get(key)
                && !self.resolve(value).is_null()
            {
                return Some(value);
            }
            at = dict.get(b"Parent").ok()?.as_reference().ok()?;
        }
        None
    }

    pub fn rect(&self, id: ObjectId, key: &[u8]) -> Option<Rect> {
        rect(&self.doc, self.inherited(id, key)?)
    }

    pub fn media_box(&self, page: ObjectId) -> Rect {
        self.rect(page, b"MediaBox").unwrap_or(LETTER)
    }

    pub fn set_rect(&mut self, id: ObjectId, key: &str, rect: Rect) {
        self.dict_mut(id).set(
            key,
            numbers([rect.x, rect.y, rect.x + rect.width, rect.y + rect.height]),
        );
    }

    /// The annotations of a page, those that are objects of their own.
    pub fn annotations(&self, page: ObjectId) -> Vec<ObjectId> {
        self.entry(page, b"Annots")
            .as_array()
            .map(|annotations| {
                annotations
                    .iter()
                    .filter_map(|annotation| annotation.as_reference().ok())
                    .filter(|id| self.dict(*id).is_some())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Puts drawing instructions before and after what a page shows, and keeps the state that the
    /// page leaves behind away from what comes after.
    pub fn surround(
        &mut self,
        page: ObjectId,
        frame: &Frame,
        before: Option<ObjectId>,
        after: Option<ObjectId>,
    ) {
        let mut contents: Vec<Object> = Vec::new();
        contents.extend(before.map(Object::Reference));
        contents.push(frame.save.into());
        match self.dict(page).and_then(|dict| dict.get(b"Contents").ok()) {
            Some(Object::Array(parts)) => contents.extend(parts.iter().cloned()),
            Some(content @ Object::Reference(_)) => match self.resolve(content) {
                Object::Array(parts) => contents.extend(parts.iter().cloned()),
                Object::Stream(_) => contents.push(content.clone()),
                _ => {}
            },
            _ => {}
        }
        contents.push(frame.restore.into());
        contents.extend(after.map(Object::Reference));
        self.dict_mut(page).set("Contents", contents);
    }

    /// Gives a page resources of its own with these entries, each under a name that is not taken,
    /// and says the names. Pages can share one dictionary, which stays as it is.
    pub fn add_resources(
        &mut self,
        page: ObjectId,
        entries: Vec<(&str, &str, Object)>,
    ) -> Vec<String> {
        let mut resources = self
            .inherited(page, b"Resources")
            .and_then(|resources| self.resolve(resources).as_dict().ok())
            .cloned()
            .unwrap_or_default();
        let mut names = Vec::new();
        for (kind, prefix, value) in entries {
            let mut group = lookup(&self.doc, &resources, kind.as_bytes())
                .as_dict()
                .cloned()
                .unwrap_or_default();
            let name = (0..=group.len())
                .map(|count| format!("{prefix}{count}"))
                .find(|name| !group.has(name.as_bytes()))
                .unwrap_or_default();
            group.set(name.as_str(), value);
            resources.set(kind, group);
            names.push(name);
        }
        self.dict_mut(page).set("Resources", resources);
        names
    }
}

/// The two small streams around the content of a page, which all pages share.
pub struct Frame {
    pub save: ObjectId,
    pub restore: ObjectId,
}

impl Frame {
    pub fn new(doc: &mut Document) -> Self {
        let mut add =
            |text: &str| doc.add_object(Stream::new(Dictionary::new(), text.as_bytes().to_vec()));
        Self {
            save: add("q\n"),
            // It also ends a last word of the page that has no space after it.
            restore: add("\nQ\n"),
        }
    }
}

pub fn encrypted() -> Error {
    Error::invalid("The PDF is encrypted. Remove its protection before editing it.")
}

/// The pages of a document in their order. The tree can have holes and circles.
fn pages(doc: &Document) -> Vec<ObjectId> {
    let Some(root) = doc
        .catalog()
        .and_then(|catalog| catalog.get(b"Pages"))
        .and_then(Object::as_reference)
        .ok()
    else {
        return Vec::new();
    };
    let mut pages = Vec::new();
    let mut seen = HashSet::new();
    let mut open = vec![root];
    while let Some(id) = open.pop() {
        let Ok(node) = doc.get_dictionary(id) else {
            continue;
        };
        let is_page = node.has_type(b"Page");
        match lookup(doc, node, b"Kids").as_array() {
            Ok(kids) if !is_page => {
                if seen.insert(id) {
                    open.extend(kids.iter().rev().filter_map(|kid| kid.as_reference().ok()));
                }
            }
            _ if node.has_type(b"Pages") => {}
            _ => pages.push(id),
        }
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_dates() {
        assert_eq!(date_text(0), "D:19700101000000Z");
        assert_eq!(date_text(951_782_399), "D:20000228235959Z");
        assert_eq!(date_text(951_782_400), "D:20000229000000Z");
        assert_eq!(date_text(1_798_675_200), "D:20261231000000Z");
    }

    #[test]
    fn writes_whole_numbers_as_such() {
        assert_eq!(number(595.0), Object::Integer(595));
        assert_eq!(number(0.5), Object::Real(0.5));
    }
}
