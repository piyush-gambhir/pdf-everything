//! Which resources a drawing uses, so that those of other pages can be left out.
//!
//! Many programs give all pages one list of fonts, images and forms. A page then leads to the
//! images of every other page. Here a list is cut down to the names that the drawing asks for.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::rc::Rc;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::pdf::{self, lookup, resolve};

/// The most that one drawing may unpack to.
const LARGEST: usize = 64 << 20;

/// The kinds of resources that drawings name.
const KINDS: [&[u8]; 7] = [
    b"XObject",
    b"Font",
    b"ExtGState",
    b"ColorSpace",
    b"Pattern",
    b"Shading",
    b"Properties",
];
const X_OBJECT: usize = 0;
const FONT: usize = 1;
const STATE: usize = 2;
const COLORS: usize = 3;
const PATTERN: usize = 4;
const SHADING: usize = 5;
const PROPERTIES: usize = 6;

/// It cannot be told what a drawing uses: it cannot be unpacked, or a part of it has no clear end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unknown;

#[derive(Clone, Debug, Default)]
pub struct Names([BTreeSet<Vec<u8>>; KINDS.len()]);

impl Names {
    fn add(&mut self, other: &Self) {
        for (names, more) in self.0.iter_mut().zip(&other.0) {
            names.extend(more.iter().cloned());
        }
    }

    /// Reads the instructions of a drawing.
    pub fn read(&mut self, content: &[u8]) -> Result<(), Unknown> {
        let mut reader = Reader { content, at: 0 };
        // The names since the last instruction, which are what the next one is about.
        let mut names: Vec<Vec<u8>> = Vec::new();
        let mut depth = 0_usize;
        // Where the entries of an image that is written in the drawing start.
        let mut image = None;
        while let Some(token) = reader.next()? {
            match token {
                Token::Name(name) if depth == 0 => names.push(name),
                Token::Open => depth += 1,
                Token::Close => depth = depth.saturating_sub(1),
                Token::Name(_) | Token::Other(_) => {}
                Token::Word(word) => {
                    // An instruction ends what is open: a mark was missing.
                    depth = 0;
                    let kind = match word {
                        b"Do" => Some(X_OBJECT),
                        b"Tf" => Some(FONT),
                        b"gs" => Some(STATE),
                        b"cs" | b"CS" => Some(COLORS),
                        b"scn" | b"SCN" => Some(PATTERN),
                        b"sh" => Some(SHADING),
                        // The first name is only a tag.
                        b"BDC" | b"DP" if names.len() > 1 => Some(PROPERTIES),
                        b"BI" => {
                            image = Some(reader.at);
                            None
                        }
                        b"ID" => {
                            let entries = image.take().ok_or(Unknown)?;
                            let image = Image::read(&content[entries..reader.at - 2])?;
                            self.0[COLORS].extend(image.colors.clone());
                            reader.skip_image(&image)?;
                            None
                        }
                        // Numbers and constants belong to an instruction as names do.
                        _ if is_operand(word) => continue,
                        _ => None,
                    };
                    if let (Some(kind), Some(name)) = (kind, names.pop()) {
                        self.0[kind].insert(name);
                    }
                    names.clear();
                }
            }
        }
        Ok(())
    }
}

/// What an image that is written in a drawing says about its data.
#[derive(Default)]
struct Image {
    /// How the data is packed, from the outside.
    filter: Option<Vec<u8>>,
    /// A list of colours that the resources have.
    colors: Option<Vec<u8>>,
    /// The bytes it has when it is not packed.
    length: Option<usize>,
}

impl Image {
    fn read(entries: &[u8]) -> Result<Self, Unknown> {
        let mut reader = Reader {
            content: entries,
            at: 0,
        };
        let mut image = Self::default();
        let (mut width, mut height, mut bits, mut parts) = (None, None, Some(8), Some(1));
        let mut is_mask = false;
        while let Some(token) = reader.next()? {
            let Token::Name(key) = token else {
                return Err(Unknown);
            };
            // The value: one thing, or the first in a list.
            let mut value = reader.next()?.ok_or(Unknown)?;
            if matches!(value, Token::Other(b'[') | Token::Open) {
                let mut depth = 1;
                let mut first = None;
                while depth > 0 {
                    match reader.next()?.ok_or(Unknown)? {
                        Token::Other(b'[') | Token::Open => depth += 1,
                        Token::Other(b']') | Token::Close => depth -= 1,
                        token => first = first.or(Some(token)),
                    }
                }
                // An empty list says nothing.
                let Some(first) = first else { continue };
                value = first;
            }
            let number = match &value {
                Token::Word(word) => std::str::from_utf8(word)
                    .ok()
                    .and_then(|word| word.parse::<usize>().ok()),
                _ => None,
            };
            match (&key[..], value) {
                (b"W" | b"Width", _) => width = number,
                (b"H" | b"Height", _) => height = number,
                (b"BPC" | b"BitsPerComponent", _) => bits = number,
                (b"IM" | b"ImageMask", Token::Word(word)) => is_mask = word == b"true",
                (b"F" | b"Filter", Token::Name(name)) => image.filter = Some(name),
                (b"CS" | b"ColorSpace", Token::Name(name)) => {
                    parts = match &name[..] {
                        b"G" | b"DeviceGray" | b"CalGray" | b"I" | b"Indexed" => Some(1),
                        b"RGB" | b"DeviceRGB" | b"CalRGB" => Some(3),
                        b"CMYK" | b"DeviceCMYK" => Some(4),
                        _ => {
                            image.colors = Some(name);
                            None
                        }
                    };
                }
                _ => {}
            }
        }
        if is_mask {
            (bits, parts) = (Some(1), Some(1));
        }
        let row = || width?.checked_mul(bits?)?.checked_mul(parts?);
        image.length = row().and_then(|row| row.div_ceil(8).checked_mul(height?));
        Ok(image)
    }
}

fn is_operand(word: &[u8]) -> bool {
    matches!(word, b"true" | b"false" | b"null")
        || word
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.'))
}

enum Token<'a> {
    Name(Vec<u8>),
    Word(&'a [u8]),
    Open,
    Close,
    Other(u8),
}

struct Reader<'a> {
    content: &'a [u8],
    at: usize,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | b'\t' | b'\n' | 0xC | b'\r' | b' ')
}

fn is_mark(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

/// A name from after its slash, and its length as it is written.
fn name(content: &[u8]) -> (Vec<u8>, usize) {
    let length = content
        .iter()
        .position(|byte| is_space(*byte) || is_mark(*byte))
        .unwrap_or(content.len());
    let written = &content[..length];
    let mut name = Vec::with_capacity(length);
    let mut at = 0;
    while let Some(byte) = written.get(at) {
        let code = (*byte == b'#')
            .then(|| written.get(at + 1..at + 3))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        name.push(code.unwrap_or(*byte));
        at += if code.is_some() { 3 } else { 1 };
    }
    (name, length)
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Result<Option<Token<'a>>, Unknown> {
        let mut in_comment = false;
        while let Some(byte) = self.content.get(self.at)
            && (in_comment || is_space(*byte) || *byte == b'%')
        {
            in_comment = (in_comment || *byte == b'%') && !matches!(byte, b'\n' | b'\r');
            self.at += 1;
        }
        if self.at >= self.content.len() {
            return Ok(None);
        }
        let start = self.at;
        let rest = &self.content[start..];
        self.at += 1;
        Ok(Some(match rest[0] {
            b'/' => {
                let (name, length) = name(&rest[1..]);
                self.at += length;
                Token::Name(name)
            }
            b'(' => {
                let mut depth = 1;
                while depth > 0 {
                    match self.content.get(self.at) {
                        // A text that never ends. Readers differ on what comes after it.
                        None => return Err(Unknown),
                        Some(b'\\') => self.at += 1,
                        Some(b'(') => depth += 1,
                        Some(b')') => depth -= 1,
                        _ => {}
                    }
                    self.at += 1;
                }
                Token::Other(b'(')
            }
            b'<' if rest.get(1) == Some(&b'<') => {
                self.at += 1;
                Token::Open
            }
            b'>' if rest.get(1) == Some(&b'>') => {
                self.at += 1;
                Token::Close
            }
            byte if is_mark(byte) => Token::Other(byte),
            _ => {
                let length = rest
                    .iter()
                    .position(|byte| is_space(*byte) || is_mark(*byte))
                    .unwrap_or(rest.len());
                self.at = start + length;
                Token::Word(&rest[..length])
            }
        }))
    }

    /// Goes on after the data of an image and its end mark. Refuses to guess: a wrong end would hide
    /// what is drawn after it, or make data look like names.
    fn skip_image(&mut self, image: &Image) -> Result<(), Unknown> {
        // One space belongs to the start mark.
        let data = self.content.get(self.at + 1..).ok_or(Unknown)?;
        let start = self.at + 1;
        let position = |mark: &[u8]| {
            data.windows(mark.len())
                .position(|part| part == mark)
                .map(|at| at + mark.len())
        };
        let known = match image.filter.as_deref() {
            None => image.length,
            Some(b"Fl" | b"FlateDecode") => packed_length(data),
            Some(b"AHx" | b"ASCIIHexDecode") => position(b">"),
            Some(b"A85" | b"ASCII85Decode") => position(b"~>"),
            Some(b"RL" | b"RunLengthDecode") => run_length(data),
            _ => None,
        };
        let is_end = |at: usize| {
            let after = data.get(at..)?;
            let space = after.iter().take_while(|byte| is_space(**byte)).count();
            let rest = after[space..].strip_prefix(b"EI")?;
            rest.first()
                .is_none_or(|byte| is_space(*byte) || is_mark(*byte))
                .then_some(at + space + 2)
        };
        // Without a certain end there is no guess: data can look like instructions.
        self.at = start + known.and_then(is_end).ok_or(Unknown)?;
        Ok(())
    }
}

/// How many bytes deflated data has, with its checksum.
fn packed_length(data: &[u8]) -> Option<usize> {
    let mut decoder = flate2::read::ZlibDecoder::new(data);
    let mut left = LARGEST;
    let mut buffer = [0; 8192];
    loop {
        match decoder.read(&mut buffer) {
            Ok(0) => return usize::try_from(decoder.total_in()).ok(),
            Ok(count) => left = left.checked_sub(count)?,
            Err(_) => return None,
        }
    }
}

fn run_length(data: &[u8]) -> Option<usize> {
    let mut at = 0;
    loop {
        at += match *data.get(at)? {
            count @ 0..=127 => usize::from(count) + 2,
            128 => return Some(at + 1),
            129.. => 2,
        };
    }
}

fn unpack(doc: &Document, stream: &Stream) -> Result<Vec<u8>, Unknown> {
    pdf::unpack(doc, stream).ok_or(Unknown)
}

/// The instructions of a page, which can be in several parts.
pub fn page_content(doc: &Document, page: &Dictionary) -> Result<Vec<u8>, Unknown> {
    let parts = match lookup(doc, page, b"Contents") {
        Object::Array(parts) => parts.iter().map(|part| resolve(doc, part)).collect(),
        part => vec![part],
    };
    let mut content = Vec::new();
    for part in parts {
        if let Object::Stream(stream) = part {
            content.extend(unpack(doc, stream)?);
            content.push(b'\n');
        }
        if content.len() > LARGEST {
            return Err(Unknown);
        }
    }
    Ok(content)
}

/// What the glyphs of a font draw, when they are drawings themselves.
fn glyphs(doc: &Document, font: &Dictionary) -> Result<Vec<u8>, Unknown> {
    let mut content = Vec::new();
    if let Ok(glyphs) = lookup(doc, font, b"CharProcs").as_dict() {
        for (_, glyph) in glyphs {
            if let Object::Stream(stream) = resolve(doc, glyph) {
                content.extend(unpack(doc, stream)?);
                content.push(b'\n');
            }
            if content.len() > LARGEST {
                return Err(Unknown);
            }
        }
    }
    Ok(content)
}

/// What drawings without a list of their own ask for, so that each is read once.
#[derive(Default)]
pub struct Cache(HashMap<ObjectId, Result<Rc<Names>, Unknown>>);

/// An object with a list of resources of its own, cut down to what it uses. `None` when it has no
/// list.
pub fn trim(doc: &Document, object: &Object, cache: &mut Cache) -> Result<Option<Object>, Unknown> {
    let (dict, content) = match object {
        Object::Stream(stream) if stream.dict.has(b"Resources") => {
            (&stream.dict, unpack(doc, stream)?)
        }
        Object::Dictionary(dict) if dict.has(b"Resources") && dict.has(b"CharProcs") => {
            (dict, glyphs(doc, dict)?)
        }
        _ => return Ok(None),
    };
    let Ok(resources) = lookup(doc, dict, b"Resources").as_dict() else {
        return Ok(None);
    };
    let mut names = Names::default();
    names.read(&content)?;
    let resources = trim_resources(doc, resources, names, cache)?;
    let mut object = object.clone();
    match &mut object {
        Object::Stream(stream) => stream.dict.set("Resources", resources),
        Object::Dictionary(dict) => dict.set("Resources", resources),
        _ => {}
    }
    Ok(Some(object))
}

/// The part of a list of resources that a drawing uses, with that of the drawings inside.
pub fn trim_resources(
    doc: &Document,
    resources: &Dictionary,
    mut names: Names,
    cache: &mut Cache,
) -> Result<Dictionary, Unknown> {
    read_inside(doc, resources, &mut names, cache)?;
    // These three apply without being named.
    for name in [b"DefaultGray" as &[u8], b"DefaultRGB", b"DefaultCMYK"] {
        names.0[COLORS].insert(name.to_vec());
    }
    let mut selected = Dictionary::new();
    for (kind, names) in KINDS.into_iter().zip(&names.0) {
        let Ok(group) = lookup(doc, resources, kind).as_dict() else {
            continue;
        };
        let mut kept = Dictionary::new();
        for name in names {
            let Ok(value) = group.get(name) else { continue };
            // A font that is written in the list has no number, by which it would be met later.
            let trimmed = match value {
                Object::Dictionary(_) => trim(doc, value, cache)?,
                _ => None,
            };
            kept.set(name.clone(), trimmed.unwrap_or_else(|| value.clone()));
        }
        if !kept.is_empty() {
            selected.set(kind, kept);
        }
    }
    if let Ok(sets) = resources.get(b"ProcSet") {
        selected.set("ProcSet", sets.clone());
    }
    Ok(selected)
}

/// Forms, patterns, masks and glyphs without a list of their own use that of the drawing they are
/// in. Adds the names that they ask for.
fn read_inside(
    doc: &Document,
    resources: &Dictionary,
    names: &mut Names,
    cache: &mut Cache,
) -> Result<(), Unknown> {
    let mut seen: HashSet<(usize, Vec<u8>)> = HashSet::new();
    loop {
        let mut open: Vec<&Object> = Vec::new();
        for kind in [X_OBJECT, PATTERN, FONT, STATE] {
            let Ok(group) = lookup(doc, resources, KINDS[kind]).as_dict() else {
                continue;
            };
            for name in &names.0[kind] {
                let Ok(value) = group.get(name) else { continue };
                if !seen.insert((kind, name.clone())) {
                    continue;
                }
                if kind == STATE {
                    let Ok(state) = resolve(doc, value).as_dict() else {
                        continue;
                    };
                    let mask = lookup(doc, state, b"SMask").as_dict().ok();
                    open.extend(mask.and_then(|mask| mask.get(b"G").ok()));
                    let font = lookup(doc, state, b"Font").as_array().ok();
                    open.extend(font.and_then(|font| font.first()));
                } else {
                    open.push(value);
                }
            }
        }
        if open.is_empty() {
            return Ok(());
        }
        for value in open {
            names.add(&*asked_by(doc, value, cache)?);
        }
    }
}

/// The names that a drawing without a list of its own asks for.
fn asked_by(doc: &Document, value: &Object, cache: &mut Cache) -> Result<Rc<Names>, Unknown> {
    let id = value.as_reference().ok();
    if let Some(known) = id.and_then(|id| cache.0.get(&id)) {
        return known.clone();
    }
    let read = || {
        let mut names = Names::default();
        match resolve(doc, value) {
            Object::Stream(stream)
                if !stream.dict.has(b"Resources")
                    && !lookup(doc, &stream.dict, b"Subtype")
                        .as_name()
                        .is_ok_and(|kind| kind == b"Image") =>
            {
                names.read(&unpack(doc, stream)?)?;
            }
            Object::Dictionary(font) if font.has(b"CharProcs") && !font.has(b"Resources") => {
                names.read(&glyphs(doc, font)?)?;
            }
            _ => {}
        }
        Ok(Rc::new(names))
    };
    let names = read();
    if let Some(id) = id {
        cache.0.insert(id, names.clone());
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Names {
        fn has(&self, kind: &[u8], name: &[u8]) -> bool {
            KINDS
                .iter()
                .position(|known| *known == kind)
                .is_some_and(|kind| self.0[kind].contains(name))
        }
    }

    fn read(content: &[u8]) -> Result<Names, Unknown> {
        let mut names = Names::default();
        names.read(content).map(|()| names)
    }

    #[test]
    fn finds_names_by_what_uses_them() {
        let names = read(
            b"/F1 9 Tf (/No (nested) \\) /No) Tj [(/No) -3 <2F>] TJ % /No\n\
             /A#20b Do/G gs /Cs cs 0.5 /P1 scn /S sh /P<</MCID 0/K/No>>BDC EMC /OC/L BDC EMC /Tag BMC EMC",
        )
        .unwrap();
        for (kind, name) in [
            ("Font", "F1"),
            ("XObject", "A b"),
            ("ExtGState", "G"),
            ("ColorSpace", "Cs"),
            ("Pattern", "P1"),
            ("Shading", "S"),
            ("Properties", "L"),
        ] {
            assert!(names.has(kind.as_bytes(), name.as_bytes()), "{kind} {name}");
            assert!(!names.has(b"Font", b"No"));
        }
        assert!(!names.has(b"XObject", b"F1"));
        assert!(!names.has(b"Properties", b"P"));
        assert!(!names.has(b"Properties", b"Tag"));
        assert_eq!(read(b"(never closed /B Do").err(), Some(Unknown));
    }

    #[test]
    fn finds_the_end_of_an_image() {
        use std::io::Write;
        let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
        packer.write_all(b" EI /No Do ").unwrap();
        let packed = packer.finish().unwrap();
        for (entries, data, is_certain) in [
            // Data that looks like an end mark.
            ("/W 11 /H 1 /BPC 8 /CS /G", &b" EI /No Do "[..], true),
            (
                "/W 2/H 2/BPC 8/CS[/I/RGB 1<000000ffffff>]",
                b"\0(\xFF<",
                true,
            ),
            ("/W 9/H 2/IM true/D[1 0]", b"\0(\xFF<", true),
            ("/W 9/H 9/F[/Fl]/DP[<</Columns 9>>]", &packed, true),
            ("/W 9/H 9/F/AHx", b"4549 20 >", true),
            ("/W 9/H 9/F/RL", b"\x02 EI\x80", true),
            ("/W 9/H 9/F/AHx/CS/C1", b"4549 20 >", true),
            // Its length cannot be told, or it is not as long as it says.
            ("/W 9/H 9/BPC 8/CS/C1", b"\0\x01\xFF", false),
            ("/W 9/H 9/BPC 8/CS/G", b"\0\x01\xFF", false),
            ("/W 9/H 9/F/CCF", b"\0 EI \xFF\0", false),
        ] {
            let content = [
                b"BI ",
                entries.as_bytes(),
                b" ID ",
                data,
                b"\nEI /B Do % /No",
            ]
            .concat();
            let names = read(&content);
            if is_certain {
                let names = names.unwrap();
                assert!(names.has(b"XObject", b"B"), "{entries}");
                assert!(!names.has(b"XObject", b"No"), "{entries}");
                assert_eq!(names.has(b"ColorSpace", b"C1"), entries.contains("C1"));
            } else {
                assert_eq!(names.err(), Some(Unknown), "{entries}");
            }
        }
    }
}
