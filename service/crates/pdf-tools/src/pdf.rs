//! An open PDF and the parts of it that several operations need.

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, SaveOptions, Stream};

use crate::error::{Error, Result};

/// No sensible form or list of names nests deeper; a damaged one can go round in circles.
pub const DEPTH: usize = 100;

/// Far more than any document has. A small file can list one page very often.
const MOST_PAGES: usize = 200_000;

/// PDF itself has fewer objects than ten million. This leaves room to add some.
const LARGEST_NUMBER: u32 = 1 << 30;

/// The most that one part of a file may unpack to while it is read.
pub const LARGEST_PART: usize = 64 << 20;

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

impl Rect {
    /// The part of it that is inside another, when there is one.
    pub fn within(self, other: Self) -> Option<Self> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let width = (self.x + self.width).min(other.x + other.width) - x;
        let height = (self.y + self.height).min(other.y + other.height) - y;
        (width > 0.0 && height > 0.0).then_some(Self {
            x,
            y,
            width,
            height,
        })
    }
}

/// How a page is turned when it is shown, clockwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    None,
    Right,
    Over,
    Left,
}

/// The visible part of a page, in the coordinates of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub area: Rect,
    pub turn: Turn,
}

impl View {
    pub fn is_sideways(self) -> bool {
        matches!(self.turn, Turn::Right | Turn::Left)
    }

    /// Width and height as they are seen.
    pub fn size(self) -> (f64, f64) {
        let Rect { width, height, .. } = self.area;
        if self.is_sideways() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// The matrix from places as they are seen, counted from the bottom left, to those of the page.
    pub fn matrix(self) -> [f64; 6] {
        let Rect {
            x,
            y,
            width,
            height,
        } = self.area;
        match self.turn {
            Turn::None => [1.0, 0.0, 0.0, 1.0, x, y],
            Turn::Right => [0.0, 1.0, -1.0, 0.0, x + width, y],
            Turn::Over => [-1.0, 0.0, 0.0, -1.0, x + width, y + height],
            Turn::Left => [0.0, -1.0, 1.0, 0.0, x, y + height],
        }
    }

    /// A rectangle as it is seen, in the coordinates of the page.
    pub fn place(self, seen: Rect) -> Rect {
        let [a, b, c, d, e, f] = self.matrix();
        let corner = |x: f64, y: f64| (a * x + c * y + e, b * x + d * y + f);
        let (x1, y1) = corner(seen.x, seen.y);
        let (x2, y2) = corner(seen.x + seen.width, seen.y + seen.height);
        Rect {
            x: x1.min(x2),
            y: y1.min(y2),
            width: (x2 - x1).abs(),
            height: (y2 - y1).abs(),
        }
    }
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

/// The state of a button. It should be a name; some programs write a text.
pub fn state(object: &Object) -> Option<&[u8]> {
    match object {
        Object::Name(state) | Object::String(state, _) if !state.is_empty() => Some(state),
        _ => None,
    }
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

/// What a stream holds, when that can be told for certain and is not more than a part of a file may
/// unpack to. The library reads a filter only when it stands in the stream itself, and takes the
/// data as it is otherwise.
pub fn unpack(doc: &Document, stream: &Stream) -> Option<Vec<u8>> {
    // The data would be in another file.
    if stream.dict.has(b"F") {
        return None;
    }
    let is_plain = |key: &[u8]| {
        let mut refers = false;
        if let Ok(value) = stream.dict.get(key) {
            references(value, &mut |_| refers = true);
        }
        !refers
    };
    let written_out;
    let stream = if is_plain(b"Filter") && is_plain(b"DecodeParms") {
        stream
    } else {
        let mut dict = Dictionary::new();
        let filter = lookup(doc, &stream.dict, b"Filter");
        dict.set(
            "Filter",
            one_or_each(doc, filter, |filter| {
                filter
                    .as_name()
                    .ok()
                    .map(|name| Object::Name(name.to_vec()))
            })?,
        );
        let parameters = lookup(doc, &stream.dict, b"DecodeParms");
        dict.set(
            "DecodeParms",
            one_or_each(doc, parameters, |given| {
                let mut numbers = Dictionary::new();
                for key in [
                    "Predictor",
                    "Colors",
                    "BitsPerComponent",
                    "Columns",
                    "EarlyChange",
                ] {
                    match lookup(doc, given.as_dict().ok()?, key.as_bytes()) {
                        Object::Null => {}
                        number => numbers.set(key, number.as_i64().ok()?),
                    }
                }
                Some(numbers.into())
            })?,
        );
        written_out = Stream::new(dict, stream.content.clone());
        &written_out
    };
    match stream.dict.get(b"Filter") {
        Err(_) | Ok(Object::Null) => {}
        Ok(_) => {
            stream.filters().ok()?;
        }
    }
    stream.get_plain_content_with_limit(LARGEST_PART).ok()
}

/// What a stream says about its filter, or in a list about each of a few, with what references lead
/// to in their place. `None` when one of them is not what it should be.
fn one_or_each(
    doc: &Document,
    value: &Object,
    read: impl Fn(&Object) -> Option<Object>,
) -> Option<Object> {
    let read = |value: &Object| match resolve(doc, value) {
        Object::Null => Some(Object::Null),
        value => read(value),
    };
    match value {
        Object::Array(items) if items.len() <= Stream::MAX_FILTERS => Some(Object::Array(
            items.iter().map(read).collect::<Option<_>>()?,
        )),
        Object::Array(_) => None,
        value => read(value),
    }
}

/// Leaves only what a new file needs. The rest describes the file as it was: its cross-references,
/// its earlier versions, and what programs added.
fn clean_trailer(doc: &mut Document) {
    let mut trailer = Dictionary::new();
    for key in ["Root", "Info", "ID"] {
        if let Ok(value) = doc.trailer.get(key.as_bytes()) {
            trailer.set(key, value.clone());
        }
    }
    doc.trailer = trailer;
}

/// Writes a document, with the time it was changed. It may have `largest` bytes.
pub fn save(mut doc: Document, largest: u64) -> Result<Vec<u8>> {
    info(&mut doc).set("ModDate", date());
    clean_trailer(&mut doc);
    let mut output = Limited {
        bytes: Vec::new(),
        largest,
        is_full: false,
    };
    let options = SaveOptions {
        use_object_streams: true,
        use_xref_streams: true,
        ..SaveOptions::default()
    };
    let saved = doc.save_with_options(&mut output, options);
    if output.is_full {
        return Err(Error::TooLarge(
            "The files together are larger than allowed.".to_owned(),
        ));
    }
    saved.map_err(|error| Error::Failed(error.to_string()))?;
    Ok(output.bytes)
}

/// Stops the writer at a size, before the memory is taken.
struct Limited {
    bytes: Vec<u8>,
    largest: u64,
    is_full: bool,
}

impl std::io::Write for Limited {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if (self.bytes.len() + data.len()) as u64 > self.largest {
            self.is_full = true;
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The information dictionary, made when there is none.
pub fn info(doc: &mut Document) -> &mut Dictionary {
    let id = doc.trailer.get(b"Info").and_then(Object::as_reference).ok();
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

/// The dictionary with this number, or the one that it leads to. When there is none, an empty one
/// takes its place.
pub fn dict_mut(doc: &mut Document, id: ObjectId) -> &mut Dictionary {
    let mut at = id;
    for _ in 0..DEPTH {
        match doc.objects.get(&at) {
            Some(Object::Reference(next)) => at = *next,
            _ => break,
        }
    }
    let object = doc.objects.entry(at).or_insert(Object::Null);
    if !matches!(object, Object::Dictionary(_) | Object::Stream(_)) {
        *object = Dictionary::new().into();
    }
    match object {
        Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) => dict,
        _ => unreachable!("it was made one above"),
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
        let doc = Document::load_mem_with_options(
            data,
            LoadOptions::with_max_decompressed_size(LARGEST_PART),
        )
        .map_err(|error| match error {
            lopdf::Error::InvalidPassword | lopdf::Error::Decryption(_) => encrypted(),
            error => Error::invalid(format!("The file cannot be read as a PDF: {error}")),
        })?;
        // Whoever locked it did not want it changed, also when it opens without a password.
        if doc.is_encrypted() || doc.was_encrypted() {
            return Err(encrypted());
        }
        if doc.max_id > LARGEST_NUMBER {
            return Err(Error::invalid("The PDF numbers its objects too high."));
        }
        let pages = pages(&doc)?;
        if pages.is_empty() {
            return Err(Error::invalid("The PDF has no readable pages."));
        }
        Ok(Self { doc, pages })
    }

    /// Writes the document without what nothing leads to, such as earlier values of a form.
    pub fn save(mut self) -> Result<Vec<u8>> {
        // First, or what only it leads to would stay.
        clean_trailer(&mut self.doc);
        sweep(&mut self.doc);
        save(self.doc, u64::MAX)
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
        // One that is left behind further and further back: to meet it is to go round in circles.
        let (mut left, mut until) = (id, 1_usize);
        for step in 1.. {
            let dict = self.dict(at)?;
            if let Ok(value) = dict.get(key)
                && !self.resolve(value).is_null()
            {
                return Some(value);
            }
            at = dict.get(b"Parent").ok()?.as_reference().ok()?;
            if at == left {
                return None;
            }
            if step == until {
                left = at;
                until *= 2;
            }
        }
        None
    }

    pub fn rect(&self, id: ObjectId, key: &[u8]) -> Option<Rect> {
        rect(&self.doc, self.inherited(id, key)?)
    }

    /// The paper of a page.
    pub fn media_box(&self, page: ObjectId) -> Rect {
        self.rect(page, b"MediaBox").unwrap_or(LETTER)
    }

    /// The page as people see it.
    pub fn view(&self, page: ObjectId) -> Result<View> {
        let paper = self.media_box(page);
        let area = match self.rect(page, b"CropBox") {
            // Readers do not agree on what such a page shows.
            Some(crop) => crop
                .within(paper)
                .ok_or_else(|| Error::invalid("The crop box of a page is not on its paper."))?,
            None => paper,
        };
        let angle = self
            .inherited(page, b"Rotate")
            .and_then(|angle| self.resolve(angle).as_float_f64().ok())
            .unwrap_or(0.0) as i64;
        let turn = match angle.rem_euclid(360) {
            90 => Turn::Right,
            180 => Turn::Over,
            270 => Turn::Left,
            _ => Turn::None,
        };
        Ok(View { area, turn })
    }

    pub fn set_rect(&mut self, id: ObjectId, key: &str, rect: Rect) {
        self.dict_mut(id).set(
            key,
            numbers([rect.x, rect.y, rect.x + rect.width, rect.y + rect.height]),
        );
    }

    /// The entry of the catalog that describes the form.
    pub fn form(&self) -> Option<&Dictionary> {
        lookup(&self.doc, self.doc.catalog().ok()?, b"AcroForm")
            .as_dict()
            .ok()
    }

    /// The same to change; made when there is none.
    pub fn form_mut(&mut self) -> &mut Dictionary {
        let id = self
            .doc
            .catalog()
            .and_then(|catalog| catalog.get(b"AcroForm"))
            .and_then(Object::as_reference)
            .ok();
        let id = id.unwrap_or_else(|| {
            let form = self.form().cloned().unwrap_or_default();
            let id = self.doc.add_object(form);
            if let Ok(catalog) = self.doc.catalog_mut() {
                catalog.set("AcroForm", id);
            }
            id
        });
        self.dict_mut(id)
    }

    /// Makes resources that are written in the tree of pages objects of their own. Each page below
    /// refers to them then, instead of having a copy.
    pub fn number_shared_resources(&mut self) {
        let written: Vec<ObjectId> = self
            .doc
            .objects
            .iter()
            .filter(|(_, object)| {
                object.as_dict().is_ok_and(|node| {
                    node.has(b"Kids")
                        && node
                            .get(b"Resources")
                            .is_ok_and(|own| own.as_dict().is_ok())
                })
            })
            .map(|(id, _)| *id)
            .collect();
        for id in written {
            if let Some(resources) = self.dict_mut(id).remove(b"Resources") {
                let resources = self.doc.add_object(resources);
                self.dict_mut(id).set("Resources", resources);
            }
        }
    }

    /// Makes annotations that are written in the list of their page objects of their own.
    pub fn number_annotations(&mut self) {
        for page in self.pages.clone() {
            let Ok(list) = self.entry(page, b"Annots").as_array() else {
                continue;
            };
            if !list.iter().any(|item| item.as_dict().is_ok()) {
                continue;
            }
            let mut list = list.clone();
            for item in &mut list {
                if item.as_dict().is_ok() {
                    *item = self
                        .doc
                        .add_object(std::mem::replace(item, Object::Null))
                        .into();
                }
            }
            self.dict_mut(page).set("Annots", list);
        }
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
        let mut groups: Vec<(&str, Dictionary)> = Vec::new();
        let mut counts: HashMap<(&str, &str), usize> = HashMap::new();
        for (kind, prefix, value) in entries {
            let at = groups.iter().position(|(known, _)| *known == kind);
            let at = at.unwrap_or_else(|| {
                let group = lookup(&self.doc, &resources, kind.as_bytes()).as_dict();
                groups.push((kind, group.cloned().unwrap_or_default()));
                groups.len() - 1
            });
            let group = &mut groups[at].1;
            // Goes on from the last number, or many of them would look through all before.
            let count = counts.entry((kind, prefix)).or_default();
            let name = loop {
                let name = format!("{prefix}{count}");
                *count += 1;
                if !group.has(name.as_bytes()) {
                    break name;
                }
            };
            group.set(name.as_str(), value);
            names.push(name);
        }
        for (kind, group) in groups {
            resources.set(kind, group);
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

/// A branch of the tree of pages is met twice: with the pages before it, and to see whether it has
/// as many as it says.
enum Step {
    Enter(ObjectId, Option<ObjectId>),
    Leave { before: usize, count: i64 },
}

/// The pages of a document in their order. A tree with holes or circles, or one that contradicts
/// itself, is refused: whoever asks for page 2 must not get page 3 because page 2 could not be
/// read.
fn pages(doc: &Document) -> Result<Vec<ObjectId>> {
    let damaged = || Error::invalid("The list of pages in the PDF is damaged.");
    let root = doc
        .catalog()
        .and_then(|catalog| catalog.get(b"Pages"))
        .and_then(Object::as_reference)
        .map_err(|_| damaged())?;
    let mut pages = Vec::new();
    let mut seen = HashSet::new();
    let mut open = vec![Step::Enter(root, None)];
    while let Some(step) = open.pop() {
        let (id, parent) = match step {
            Step::Enter(id, parent) => (id, parent),
            Step::Leave { before, count } if (pages.len() - before) as i64 == count => continue,
            Step::Leave { .. } => return Err(damaged()),
        };
        let node = doc.get_dictionary(id).map_err(|_| damaged())?;
        let above = node.get(b"Parent").and_then(Object::as_reference).ok();
        if parent.is_some() && above != parent {
            return Err(damaged());
        }
        match lookup(doc, node, b"Type").as_name() {
            Ok(b"Pages") if seen.insert(id) => {
                let count = lookup(doc, node, b"Count").as_i64().ok();
                open.push(Step::Leave {
                    before: pages.len(),
                    count: count.ok_or_else(damaged)?,
                });
                match lookup(doc, node, b"Kids") {
                    Object::Array(kids) => {
                        for kid in kids.iter().rev() {
                            let kid = kid.as_reference().map_err(|_| damaged())?;
                            open.push(Step::Enter(kid, Some(id)));
                        }
                    }
                    // An empty branch.
                    Object::Null => {}
                    _ => return Err(damaged()),
                }
            }
            Ok(b"Page") if parent.is_some() => pages.push(id),
            _ => return Err(damaged()),
        }
        // Each branch on the way counts for itself and for its end.
        if pages.len() + open.len() > MOST_PAGES + 2 * seen.len() {
            return Err(Error::invalid(format!(
                "The PDF has more than {MOST_PAGES} pages."
            )));
        }
    }
    Ok(pages)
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
