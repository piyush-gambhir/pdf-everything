//! Text in the two fonts every reader has, Helvetica and Helvetica Bold, and in fonts that are
//! brought along for what those two lack.
//!
//! Widths and heights of the standard fonts are measured as pdf-lib does. Everything else is
//! shaped, which scripts such as Devanagari and Arabic need, and embedded as a subset.

mod metrics;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use harfrust::font::Font;
use harfrust::{Buffer, Direction, Script as ShapeScript, ShapeOptions, ShaperFont, shape};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use subsetter::GlyphRemapper;
use unicode_bidi::{BidiInfo, Level};
use unicode_script::{Script, UnicodeScript};

use self::metrics::Metrics;
use crate::error::{Error, Result};
use crate::pdf;

/// The font files, by what they are for. The first is for Latin, Greek and Cyrillic, and for signs
/// that belong to no script.
const FAMILIES: [(&str, &[Script]); 13] = [
    (
        "NotoSans",
        &[Script::Latin, Script::Greek, Script::Cyrillic],
    ),
    ("NotoSansDevanagari", &[Script::Devanagari]),
    ("NotoSansArabic", &[Script::Arabic]),
    ("NotoSansHebrew", &[Script::Hebrew]),
    ("NotoSansBengali", &[Script::Bengali]),
    ("NotoSansGurmukhi", &[Script::Gurmukhi]),
    ("NotoSansGujarati", &[Script::Gujarati]),
    ("NotoSansTamil", &[Script::Tamil]),
    ("NotoSansTelugu", &[Script::Telugu]),
    ("NotoSansKannada", &[Script::Kannada]),
    ("NotoSansMalayalam", &[Script::Malayalam]),
    ("NotoSansThai", &[Script::Thai]),
    (
        "NotoSansCJK",
        &[
            Script::Han,
            Script::Hiragana,
            Script::Katakana,
            Script::Hangul,
            Script::Bopomofo,
        ],
    ),
];
const CJK: usize = 12;

/// Heights of the brought fonts in thousandths. Like those of Helvetica, with room for the signs
/// above and below that many scripts have.
const ASCENT: f64 = 900.0;
const DESCENT: f64 = -300.0;

/// Fonts on disk. The files are opened at the start, because a worker cannot open any later, and
/// read when a text needs them.
#[derive(Default)]
pub struct FontFiles {
    files: Vec<[Option<File>; 2]>,
    read: BTreeMap<(usize, bool), Option<Rc<Face>>>,
}

/// A font in memory.
struct Face {
    data: Arc<Vec<u8>>,
    font: Font,
}

impl FontFiles {
    pub fn open(directory: &Path) -> Self {
        let open = |family: &str, weight: &str| {
            ["ttf", "ttc", "otf"].iter().find_map(|extension| {
                File::open(directory.join(format!("{family}-{weight}.{extension}"))).ok()
            })
        };
        Self {
            files: FAMILIES
                .iter()
                .map(|(family, _)| [open(family, "Regular"), open(family, "Bold")])
                .collect(),
            read: BTreeMap::new(),
        }
    }

    fn bytes(&mut self, family: usize, bold: bool) -> Option<Vec<u8>> {
        // The largest family comes in one weight only.
        let [regular, heavy] = self.files.get_mut(family)?;
        let file = match heavy {
            Some(file) if bold => file,
            _ => regular.as_mut()?,
        };
        let mut data = Vec::new();
        file.seek(SeekFrom::Start(0)).ok()?;
        file.read_to_end(&mut data).ok()?;
        Some(data)
    }

    fn face(&mut self, family: usize, bold: bool) -> Option<Rc<Face>> {
        if let Some(face) = self.read.get(&(family, bold)) {
            return face.clone();
        }
        let face = self.bytes(family, bold).and_then(|data| {
            let data = Arc::new(data);
            let font = Font::new(Arc::clone(&data) as Arc<dyn AsRef<[u8]> + Send + Sync>, 0)?;
            Some(Rc::new(Face { data, font }))
        });
        self.read.insert((family, bold), face.clone());
        face
    }

    /// The fonts for the text of an SVG.
    pub fn latin(&mut self) -> Vec<Vec<u8>> {
        [false, true]
            .into_iter()
            .filter_map(|bold| self.bytes(0, bold))
            .collect()
    }
}

/// How a text is drawn: with the standard font when it has all the characters, or else as a whole
/// with the fonts that are brought along, so that it looks of one piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Standard,
    Brought,
}

/// A paragraph with the place of each character, in thousandths of the font size.
pub struct Measured {
    pub kind: Kind,
    pub chars: Vec<char>,
    /// Where each character starts, and at the end where the last one ends.
    offsets: Vec<f64>,
    /// What of that is because of the character that follows.
    kerning: Vec<f64>,
}

impl Measured {
    pub fn width(&self, from: usize, to: usize, size: f64) -> f64 {
        if to <= from {
            return 0.0;
        }
        let thousandths = self.offsets[to] - self.offsets[from] - self.kerning[to - 1];
        thousandths * (size / 1000.0)
    }
}

/// Draws with one weight, and keeps what has to be embedded in the document at the end.
pub struct Pen<'a> {
    files: &'a mut FontFiles,
    bold: bool,
    metrics: &'static Metrics,
    standard: Option<ObjectId>,
    embedded: BTreeMap<usize, Embedded>,
}

struct Embedded {
    face: Rc<Face>,
    id: ObjectId,
    glyphs: GlyphRemapper,
    /// By new number: the width, and the text it stands for.
    widths: BTreeMap<u16, f64>,
    texts: BTreeMap<u16, String>,
}

struct Glyph {
    family: usize,
    id: u16,
    /// Thousandths of the font size.
    advance: f64,
    x: f64,
    y: f64,
    cluster: usize,
}

/// A line of text as instructions, and the fonts they name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub ops: String,
    pub fonts: Vec<(String, ObjectId)>,
}

/// The code of a character in the encoding of the standard fonts.
fn win_ansi(char: char) -> Option<u8> {
    let code = match char {
        ' '..='~' | '\u{A0}'..='\u{FF}' => return u8::try_from(u32::from(char)).ok(),
        'Œ' => 0x8C,
        'œ' => 0x9C,
        'Š' => 0x8A,
        'š' => 0x9A,
        'Ÿ' => 0x9F,
        'Ž' => 0x8E,
        'ž' => 0x9E,
        'ƒ' => 0x83,
        'ˆ' => 0x88,
        '˜' => 0x98,
        '–' => 0x96,
        '—' => 0x97,
        '‘' => 0x91,
        '’' => 0x92,
        '‚' => 0x82,
        '“' => 0x93,
        '”' => 0x94,
        '„' => 0x84,
        '†' => 0x86,
        '‡' => 0x87,
        '•' => 0x95,
        '…' => 0x85,
        '‰' => 0x89,
        '‹' => 0x8B,
        '›' => 0x9B,
        '€' => 0x80,
        '™' => 0x99,
        _ => return None,
    };
    Some(code)
}

/// Characters that join or steer others and need no glyph.
fn is_invisible(char: char) -> bool {
    matches!(char, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{AD}' | '\u{34F}')
}

/// Control characters have no look in any font.
pub fn without_controls(text: &str) -> String {
    text.chars().filter(|char| !char.is_control()).collect()
}

pub fn kind_of(text: &str) -> Kind {
    if text.chars().all(|char| win_ansi(char).is_some()) {
        Kind::Standard
    } else {
        Kind::Brought
    }
}

impl<'a> Pen<'a> {
    pub fn new(files: &'a mut FontFiles, bold: bool) -> Self {
        Self {
            files,
            bold,
            metrics: if bold {
                &metrics::HELVETICA_BOLD
            } else {
                &metrics::HELVETICA
            },
            standard: None,
            embedded: BTreeMap::new(),
        }
    }

    pub fn height(kind: Kind, size: f64) -> f64 {
        match kind {
            Kind::Standard => 925.0 / 1000.0 * size,
            Kind::Brought => (ASCENT - DESCENT) / 1000.0 * size,
        }
    }

    /// The height above the line that text stands on.
    pub fn ascent(kind: Kind, size: f64) -> f64 {
        match kind {
            Kind::Standard => 718.0 / 1000.0 * size,
            Kind::Brought => ASCENT / 1000.0 * size,
        }
    }

    pub fn measure(&mut self, text: &str) -> Result<Measured> {
        self.measure_as(kind_of(text), text)
    }

    pub fn measure_as(&mut self, kind: Kind, text: &str) -> Result<Measured> {
        let chars: Vec<char> = text.chars().collect();
        let mut kerning = vec![0.0; chars.len()];
        let mut widths = vec![0.0; chars.len()];
        if kind == Kind::Standard {
            let codes: Vec<u8> = chars
                .iter()
                .map(|char| win_ansi(*char).unwrap_or(b'?'))
                .collect();
            for (index, code) in codes.iter().enumerate() {
                if let Some(next) = codes.get(index + 1) {
                    let pair = (*code, *next);
                    kerning[index] = self
                        .metrics
                        .kerning
                        .binary_search_by_key(&pair, |(left, right, _)| (*left, *right))
                        .map_or(0.0, |at| f64::from(self.metrics.kerning[at].2));
                }
                widths[index] = f64::from(self.metrics.widths[usize::from(*code)]) + kerning[index];
            }
        } else {
            for glyph in self.shape(text)? {
                widths[glyph.cluster] += glyph.advance;
            }
        }
        let mut offsets = Vec::with_capacity(chars.len() + 1);
        let mut at = 0.0;
        offsets.push(at);
        for width in widths {
            at += width;
            offsets.push(at);
        }
        Ok(Measured {
            kind,
            chars,
            offsets,
            kerning,
        })
    }

    /// The instructions that show a text, from where the text cursor is.
    pub fn show(&mut self, doc: &mut Document, kind: Kind, text: &str, size: f64) -> Result<Shown> {
        let mut shown = Shown::default();
        if kind == Kind::Standard {
            shown.ops.push('<');
            for char in text.chars() {
                let _ = write!(shown.ops, "{:02X}", win_ansi(char).unwrap_or(b'?'));
            }
            shown.ops.push_str("> Tj");
            return Ok(shown);
        }

        let chars: Vec<char> = text.chars().collect();
        let glyphs = self.shape(text)?;
        // The text itself, for readers that search and copy: glyphs are not letters.
        shown.ops.push_str("/Span <</ActualText <FEFF");
        for unit in text.encode_utf16() {
            let _ = write!(shown.ops, "{unit:04X}");
        }
        shown.ops.push_str(">>> BDC\n");
        let mut ends = glyphs.iter().map(|glyph| glyph.cluster).collect::<Vec<_>>();
        ends.push(chars.len());
        ends.sort_unstable();
        let mut told = None;
        for run in glyphs.chunk_by(|one, next| one.family == next.family) {
            let family = run[0].family;
            let embedded = self.embed(doc, family)?;
            let name = format!("Noto{family}");
            let _ = write!(shown.ops, "/{name} {size} Tf\n[<");
            if !shown.fonts.iter().any(|(known, _)| *known == name) {
                shown.fonts.push((name, embedded.id));
            }
            let mut rise = 0.0;
            for glyph in run {
                let id = embedded.glyphs.remap(glyph.id);
                embedded.widths.entry(id).or_insert_with(|| {
                    let font = ShaperFont::new(&embedded.face.font);
                    thousandths(
                        &embedded.face.font,
                        font.glyph_h_advance(u32::from(glyph.id).into()),
                    )
                });
                // The first glyph of a group of characters stands for all of them.
                if told != Some(glyph.cluster) {
                    told = Some(glyph.cluster);
                    let end = ends[ends.partition_point(|end| *end <= glyph.cluster)];
                    embedded
                        .texts
                        .entry(id)
                        .or_insert_with(|| chars[glyph.cluster..end].iter().collect());
                }
                let width = embedded.widths[&id];
                if glyph.y != rise {
                    rise = glyph.y;
                    let _ = write!(shown.ops, ">] TJ\n{} Ts\n[<", glyph.y * size / 1000.0);
                }
                if glyph.x != 0.0 {
                    let _ = write!(shown.ops, "> {} <", -glyph.x);
                }
                let _ = write!(shown.ops, "{id:04X}");
                let after = width - glyph.advance + glyph.x;
                if after.abs() > 0.001 {
                    let _ = write!(shown.ops, "> {after} <");
                }
            }
            shown.ops.push_str(">] TJ\n");
            if rise != 0.0 {
                shown.ops.push_str("0 Ts\n");
            }
        }
        shown.ops.push_str("EMC");
        Ok(shown)
    }

    /// The standard font as an object of the document.
    pub fn standard(&mut self, doc: &mut Document) -> ObjectId {
        let name = self.name();
        *self.standard.get_or_insert_with(|| {
            let mut font = Dictionary::new();
            font.set("Type", "Font");
            font.set("Subtype", "Type1");
            font.set("BaseFont", name);
            font.set("Encoding", "WinAnsiEncoding");
            doc.add_object(font)
        })
    }

    pub fn name(&self) -> &'static str {
        if self.bold {
            "Helvetica-Bold"
        } else {
            "Helvetica"
        }
    }

    fn embed(&mut self, doc: &mut Document, family: usize) -> Result<&mut Embedded> {
        if !self.embedded.contains_key(&family) {
            let face = self
                .files
                .face(family, self.bold)
                .ok_or_else(|| Error::Failed("A font file is missing.".to_owned()))?;
            self.embedded.insert(
                family,
                Embedded {
                    face,
                    id: doc.new_object_id(),
                    glyphs: GlyphRemapper::new(),
                    widths: BTreeMap::new(),
                    texts: BTreeMap::new(),
                },
            );
        }
        self.embedded
            .get_mut(&family)
            .ok_or_else(|| Error::Failed("A font is missing.".to_owned()))
    }

    /// The family for each character. Signs and spaces go with the text around them.
    fn families(&mut self, chars: &[char]) -> Result<Vec<usize>> {
        let mut families = Vec::with_capacity(chars.len());
        let mut last: Option<usize> = None;
        for (index, char) in chars.iter().enumerate() {
            let own = |char: char| {
                let script = char.script();
                FAMILIES
                    .iter()
                    .position(|(_, scripts)| scripts.contains(&script))
            };
            let next = || chars[index..].iter().find_map(|char| own(*char));
            let family = if is_invisible(*char) {
                last.or_else(next).or(Some(0))
            } else {
                [own(*char), last, next(), Some(0), Some(CJK)]
                    .into_iter()
                    .flatten()
                    .find(|family| self.has(*family, *char))
            };
            let Some(family) = family else {
                return Err(Error::bad(format!(
                    "There is no font for the character \"{char}\" (U+{:04X}).",
                    u32::from(*char)
                )));
            };
            last = Some(family);
            families.push(family);
        }
        Ok(families)
    }

    fn has(&mut self, family: usize, char: char) -> bool {
        self.files
            .face(family, self.bold)
            .is_some_and(|face| face.font.charmap().map_unicode(char).is_some())
    }

    /// The glyphs of a line from left to right.
    fn shape(&mut self, text: &str) -> Result<Vec<Glyph>> {
        let chars: Vec<char> = text.chars().collect();
        let families = self.families(&chars)?;
        let bidi = BidiInfo::new(text, None);
        // Levels are given for bytes; a line is one paragraph, as line ends were taken out.
        let mut levels: Vec<Level> = text
            .char_indices()
            .map(|(byte, _)| bidi.levels[byte])
            .collect();
        levels.truncate(chars.len());

        // Pieces of one font, direction and script, in the order of the text.
        let mut pieces: Vec<(usize, usize)> = Vec::new();
        let mut script = Script::Common;
        for index in 0..chars.len() {
            let own = chars[index].script();
            let neutral = matches!(own, Script::Common | Script::Inherited | Script::Unknown);
            let same = index > 0
                && families[index] == families[index - 1]
                && levels[index] == levels[index - 1]
                && (neutral || script == Script::Common || own == script);
            if same {
                if let Some(piece) = pieces.last_mut() {
                    piece.1 = index + 1;
                }
                if !neutral {
                    script = own;
                }
            } else {
                pieces.push((index, index + 1));
                script = if neutral { Script::Common } else { own };
            }
        }
        let piece_levels: Vec<Level> = pieces.iter().map(|(from, _)| levels[*from]).collect();

        let mut glyphs = Vec::new();
        for piece in BidiInfo::reorder_visual(&piece_levels) {
            let (from, to) = pieces[piece];
            let family = families[from];
            let Some(face) = self.files.face(family, self.bold) else {
                return Err(Error::Failed("A font file is missing.".to_owned()));
            };
            let mut buffer = Buffer::new();
            for (index, char) in chars.iter().enumerate().take(to).skip(from) {
                buffer.push(u32::from(*char), index as u32);
            }
            let script = chars[from..to]
                .iter()
                .map(UnicodeScript::script)
                .find(|script| !matches!(script, Script::Common | Script::Inherited));
            buffer.set_script(
                script.and_then(|script| script.short_name().parse::<ShapeScript>().ok()),
            );
            buffer.set_direction(if piece_levels[piece].is_rtl() {
                Direction::RightToLeft
            } else {
                Direction::LeftToRight
            });
            shape(
                &ShaperFont::new(&face.font),
                &mut buffer,
                ShapeOptions::new(),
            )
            .map_err(|error| Error::Failed(format!("The text could not be shaped: {error}")))?;
            for (info, position) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
                glyphs.push(Glyph {
                    family,
                    id: info.glyph_id as u16,
                    advance: thousandths(&face.font, position.x_advance),
                    x: thousandths(&face.font, position.x_offset),
                    y: thousandths(&face.font, position.y_offset),
                    cluster: info.cluster as usize,
                });
            }
        }
        Ok(glyphs)
    }

    /// Writes the fonts that were used into the document.
    pub fn finish(self, doc: &mut Document) -> Result<()> {
        for (family, embedded) in self.embedded {
            embedded.write(doc, FAMILIES[family].0)?;
        }
        Ok(())
    }
}

fn thousandths(font: &Font, units: i32) -> f64 {
    f64::from(units) * 1000.0 / f64::from(font.units_per_em().max(1))
}

/// The bytes of a table of a font file.
fn table(font: &[u8], tag: [u8; 4]) -> Option<&[u8]> {
    let count = u16::from_be_bytes(font.get(4..6)?.try_into().ok()?);
    let number = |at: usize| -> Option<usize> {
        Some(u32::from_be_bytes(font.get(at..at + 4)?.try_into().ok()?) as usize)
    };
    (0..usize::from(count))
        .map(|index| 12 + index * 16)
        .find(|record| font.get(*record..record + 4) == Some(&tag))
        .and_then(|record| {
            let from = number(record + 8)?;
            font.get(from..from.checked_add(number(record + 12)?)?)
        })
}

impl Embedded {
    fn write(self, doc: &mut Document, family: &str) -> Result<()> {
        let failed = |error: &dyn std::fmt::Display| {
            Error::Failed(format!("The font could not be embedded: {error}"))
        };
        let subset =
            subsetter::subset(&self.face.data, 0, &self.glyphs).map_err(|error| failed(&error))?;
        // The usual name of a subset: six letters that differ, then the font.
        let hash = subset.iter().fold(0_u32, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(u32::from(*byte))
        });
        let tag: String = (0..6)
            .map(|place| char::from(b'A' + (hash / 26_u32.pow(place) % 26) as u8))
            .collect();
        let name = format!("{tag}+{family}");

        let mut file = Dictionary::new();
        let (program, key, kind) = match table(&subset, *b"CFF ") {
            Some(program) => {
                file.set("Subtype", "CIDFontType0C");
                (program, "FontFile3", "CIDFontType0")
            }
            None => (&subset[..], "FontFile2", "CIDFontType2"),
        };
        if key == "FontFile2" {
            file.set("Length1", program.len() as i64);
        }
        let file = pdf::stream(file, program)?;
        let file = doc.add_object(file);

        let bounds = self.face.font.metrics().bounds;
        let scale = 1000.0 / f64::from(self.face.font.units_per_em().max(1));
        let bounds = [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max]
            .map(|side| (side.to_f64() * scale).round());
        let mut descriptor = Dictionary::new();
        descriptor.set("Type", "FontDescriptor");
        descriptor.set("FontName", Object::Name(name.clone().into_bytes()));
        descriptor.set("Flags", 4);
        descriptor.set("FontBBox", pdf::numbers(bounds));
        descriptor.set("ItalicAngle", 0);
        descriptor.set("Ascent", pdf::number(bounds[3]));
        descriptor.set("Descent", pdf::number(bounds[1]));
        descriptor.set("CapHeight", 714);
        descriptor.set("StemV", 80);
        descriptor.set(key, file);
        let descriptor = doc.add_object(descriptor);

        let mut system = Dictionary::new();
        system.set("Registry", Object::string_literal("Adobe"));
        system.set("Ordering", Object::string_literal("Identity"));
        system.set("Supplement", 0);
        let mut widths = Vec::new();
        for (glyph, width) in &self.widths {
            widths.push(Object::Integer(i64::from(*glyph)));
            widths.push(pdf::numbers([*width]));
        }
        let mut descendant = Dictionary::new();
        descendant.set("Type", "Font");
        descendant.set("Subtype", kind);
        descendant.set("BaseFont", Object::Name(name.clone().into_bytes()));
        descendant.set("CIDSystemInfo", system);
        descendant.set("FontDescriptor", descriptor);
        descendant.set("W", widths);
        if kind == "CIDFontType2" {
            descendant.set("CIDToGIDMap", "Identity");
        }
        let descendant = doc.add_object(descendant);

        let texts: Stream = pdf::stream(Dictionary::new(), unicode_map(&self.texts).as_bytes())?;
        let texts = doc.add_object(texts);
        let mut font = Dictionary::new();
        font.set("Type", "Font");
        font.set("Subtype", "Type0");
        font.set("BaseFont", Object::Name(name.into_bytes()));
        font.set("Encoding", "Identity-H");
        font.set("DescendantFonts", vec![Object::Reference(descendant)]);
        font.set("ToUnicode", texts);
        doc.objects.insert(self.id, font.into());
        Ok(())
    }
}

fn unicode_map(texts: &BTreeMap<u16, String>) -> String {
    let mut map = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo <</Registry (Adobe) /Ordering (UCS) /Supplement 0>> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    let entries: Vec<(&u16, &String)> = texts.iter().collect();
    for part in entries.chunks(100) {
        let _ = writeln!(map, "{} beginbfchar", part.len());
        for (glyph, text) in part {
            let _ = write!(map, "<{glyph:04X}> <");
            for unit in text.encode_utf16() {
                let _ = write!(map, "{unit:04X}");
            }
            map.push_str(">\n");
        }
        map.push_str("endbfchar\n");
    }
    map.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn width(bold: bool, text: &str) -> f64 {
        let mut files = FontFiles::default();
        let mut pen = Pen::new(&mut files, bold);
        let measured = pen.measure(text).unwrap();
        measured.width(0, measured.chars.len(), 1000.0)
    }

    #[test]
    fn measures_with_kerning() {
        // A V pair is 70 closer in Helvetica.
        assert!((width(false, "AV") - (667.0 + 667.0 - 70.0)).abs() < 1e-9);
        assert!((width(false, "A") - 667.0).abs() < 1e-9);
        assert!(width(true, "CONFIDENTIAL") > width(false, "CONFIDENTIAL"));
        assert_eq!(width(false, ""), 0.0);
    }

    #[test]
    fn says_which_character_has_no_font() {
        let mut files = FontFiles::default();
        let error = Pen::new(&mut files, true).measure("é日").err().unwrap();
        assert_eq!(error.status(), 400);
        assert!(error.to_string().contains('é') || error.to_string().contains('日'));
    }
}
