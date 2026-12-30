//! The fonts of a document, chosen as Chromium chooses them in pdf-worker's image.
//!
//! Measured there with every character the image's fonts have: Noto Sans CJK stands for every
//! family that is missing and comes first for missing characters, in the variant of the text's
//! language; the fallback fonts follow in an order that depends on the language alone. The engine
//! searches the fonts it is given in the order it gets them, so the order here is that rule, and
//! a document prints the same wherever the font files are the same.

use std::collections::HashMap;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use super::survey::Survey;

/// The forms of Chinese characters: a language has its own font.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Han {
    Japanese,
    #[default]
    Korean,
    Simplified,
    Traditional,
}

impl Han {
    /// The variant a language asks for; `None` leaves the choice to the default.
    pub fn of(language: &str) -> Option<Self> {
        let mut parts = language.split(['-', '_']);
        Some(match parts.next()? {
            "ja" => Self::Japanese,
            "ko" => Self::Korean,
            "zh" if parts.any(|part| ["hant", "tw", "hk", "mo"].contains(&part)) => {
                Self::Traditional
            }
            "zh" => Self::Simplified,
            _ => return None,
        })
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Japanese => "JP",
            Self::Korean => "KR",
            Self::Simplified => "SC",
            Self::Traditional => "TC",
        }
    }

    /// The place of the variant in the font collections.
    fn index(self) -> usize {
        self as usize
    }
}

/// The order of the fonts behind Noto Sans CJK, by what fontconfig answers for a language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Order {
    #[default]
    SansMonoSerif,
    MonoSerifSans,
    SerifSansMono,
    SansSerifMono,
}

impl Order {
    fn of(language: &str) -> Self {
        match language.split(['-', '_']).next().unwrap_or_default() {
            "ar" | "ckb" | "fa" | "ks" | "lah" | "ota" | "sd" | "ug" | "ur" => Self::MonoSerifSans,
            "am" | "byn" | "dv" | "gez" | "got" | "gu" | "hnn" | "kr" | "or" | "si" | "sid"
            | "ta" | "tdd" | "th" | "ti" | "tig" | "wal" => Self::SerifSansMono,
            "ml" => Self::SansSerifMono,
            _ => Self::SansMonoSerif,
        }
    }

    fn files(self) -> [&'static str; 4] {
        const SANS: &str = "fallback/FreeSans.otf";
        const BOLD: &str = "fallback/FreeSansBold.otf";
        const MONO: &str = "fallback/FreeMono.otf";
        const SERIF: &str = "fallback/FreeSerif.otf";
        match self {
            Self::SansMonoSerif => [SANS, BOLD, MONO, SERIF],
            Self::MonoSerifSans => [MONO, SERIF, SANS, BOLD],
            Self::SerifSansMono => [SERIF, SANS, MONO, BOLD],
            Self::SansSerifMono => [SANS, SERIF, MONO, BOLD],
        }
    }
}

/// Which fonts a document gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Choice {
    han: Han,
    order: Order,
    /// The whole Noto Sans CJK in place of its Latin part.
    cjk: bool,
    /// The whole Noto Serif CJK.
    serif: bool,
    emoji: bool,
}

impl Choice {
    pub fn of(survey: &Survey) -> Self {
        let root = survey
            .languages
            .first()
            .map(String::as_str)
            .unwrap_or_default();
        // There is one at most: the survey refuses more.
        let han = survey.han.first().copied().unwrap_or_default();
        // The Latin parts are those of the default variant.
        let cjk = survey.cjk || han != Han::default() || survey.names_font("cjk");
        Self {
            han,
            order: Order::of(root),
            cjk,
            serif: cjk && survey.uses_serif(),
            emoji: survey.emoji || survey.names_font("emoji"),
        }
    }

    /// The same with every font, for characters that reading the document did not show.
    pub fn complete(self) -> Self {
        Self {
            cjk: true,
            serif: true,
            emoji: true,
            ..self
        }
    }
}

const OPEN_SANS: &str = "opensans";
const LATIN: [&str; 6] = [
    "latin/NotoSansCJKkr-Regular.otf",
    "latin/NotoSansCJKkr-Bold.otf",
    "latin/NotoSansMonoCJKkr-Regular.otf",
    "latin/NotoSansMonoCJKkr-Bold.otf",
    "latin/NotoSerifCJKkr-Regular.otf",
    "latin/NotoSerifCJKkr-Bold.otf",
];
const SANS_CJK: [&str; 2] = ["noto/NotoSansCJK-Regular.ttc", "noto/NotoSansCJK-Bold.ttc"];
const SERIF_CJK: [&str; 2] = [
    "noto/NotoSerifCJK-Regular.ttc",
    "noto/NotoSerifCJK-Bold.ttc",
];
const EMOJI: &str = "noto/NotoColorEmoji.ttf";
/// The font that stands where the engine's built-in Inter would answer: it has no characters.
const NO_INTER: &str = "fallback/NoInter.otf";

/// The font files, opened so that they can be read later without access to the file system. The
/// engine wants each font as a vector of its own, so a file is read only when an engine needs it,
/// straight into that vector.
pub struct Fonts {
    files: HashMap<PathBuf, std::fs::File>,
    directory: PathBuf,
}

/// Puts one face of a collection before the others; the engine numbers them in this order.
fn first_face(mut collection: Vec<u8>, face: usize) -> Vec<u8> {
    const OFFSETS: usize = 12;
    let at = OFFSETS + face * 4;
    if collection.starts_with(b"ttcf") && at + 4 <= collection.len() {
        collection[OFFSETS..at + 4].rotate_right(4);
    }
    collection
}

impl Fonts {
    pub fn open(directory: &Path) -> std::io::Result<Self> {
        let mut files = HashMap::new();
        for part in ["fallback", "freefont", "latin", "manrope", OPEN_SANS] {
            for entry in std::fs::read_dir(directory.join(part))? {
                let entry = entry?;
                files.insert(
                    Path::new(part).join(entry.file_name()),
                    std::fs::File::open(entry.path())?,
                );
            }
        }
        for name in SANS_CJK.into_iter().chain(SERIF_CJK).chain([EMOJI]) {
            files.insert(name.into(), std::fs::File::open(directory.join(name))?);
        }
        Ok(Self {
            files,
            directory: directory.to_owned(),
        })
    }

    fn read(&self, name: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
        let name = name.as_ref();
        let mut file = self.files.get(name).ok_or_else(|| {
            std::io::Error::other(format!(
                "{} is not in the font set",
                self.directory.join(name).display()
            ))
        })?;
        file.rewind()?;
        let mut data = Vec::with_capacity(file.metadata()?.len() as usize);
        file.read_to_end(&mut data)?;
        Ok(data)
    }

    /// An engine with the fonts of a choice. What is added first is searched first.
    pub fn engine(&self, choice: Choice) -> std::io::Result<fagus::Engine> {
        let mut engine = fagus::Engine::new();
        let mut add = |data: Vec<u8>| {
            engine
                .add_font_data(data)
                .map(drop)
                .map_err(|error| std::io::Error::other(error.to_string()))
        };
        if choice.cjk {
            for name in SANS_CJK {
                add(first_face(self.read(name)?, choice.han.index()))?;
            }
        } else {
            for name in &LATIN[..4] {
                add(self.read(name)?)?;
            }
        }
        for name in choice.order.files() {
            add(self.read(name)?)?;
        }
        add(self.read("fallback/manrope-latin-ext-wght-normal.ttf")?)?;
        let mut named: Vec<&PathBuf> = self
            .files
            .keys()
            .filter(|path| {
                [OPEN_SANS, "freefont", "manrope"]
                    .iter()
                    .any(|part| path.starts_with(part))
            })
            .collect();
        named.sort_by_key(|path| (!path.starts_with(OPEN_SANS), path.as_path()));
        for path in named {
            add(self.read(path)?)?;
        }
        if choice.emoji {
            add(self.read(EMOJI)?)?;
        }
        if choice.serif {
            for name in SERIF_CJK {
                add(first_face(self.read(name)?, choice.han.index()))?;
            }
        } else if choice.han == Han::default() {
            for name in &LATIN[4..] {
                add(self.read(name)?)?;
            }
        }
        add(self.read(NO_INTER)?)?;

        // The fixed-width font has a variant for Japanese; Chinese takes the default one.
        let mono = match choice.han {
            Han::Japanese => Han::Japanese,
            _ => Han::Korean,
        };
        engine.set_generic_families(
            Some(format!("Noto Sans CJK {}", choice.han.suffix())),
            Some(format!("Noto Serif CJK {}", choice.han.suffix())),
            Some(format!("Noto Sans Mono CJK {}", mono.suffix())),
        );
        // Chromium shapes text without a language in that of its interface.
        engine.set_locale(Some("en-US".to_owned()));
        Ok(engine)
    }
}

/// Names that Chromium on Linux does not know and passes over, while the engine takes them for a
/// generic family. The survey renames them.
pub const NOT_IN_CHROMIUM: [&str; 5] = [
    "-apple-system",
    "ui-monospace",
    "ui-rounded",
    "ui-sans-serif",
    "ui-serif",
];

/// Families that Chromium finds by a second name of their fonts, which the engine does not read.
pub const SECOND_NAMES: [&str; 9] = [
    "open sans light",
    "open sans semibold",
    "open sans extrabold",
    "open sans condensed",
    "open sans condensed light",
    "manrope extralight",
    "math",
    "emoji",
    "fangsong",
];

/// Names that stand for a kind of font.
pub const GENERIC: [&str; 6] = [
    "serif",
    "sans-serif",
    "monospace",
    "system-ui",
    "cursive",
    "fantasy",
];

/// The families of the font set that documents name.
pub const INSTALLED: [&str; 5] = ["open sans", "freesans", "freeserif", "freemono", "manrope"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_choose_their_characters() {
        for (language, han) in [
            ("ja", Some(Han::Japanese)),
            ("zh", Some(Han::Simplified)),
            ("zh-hans-tw", Some(Han::Traditional)),
            ("zh-hk", Some(Han::Traditional)),
            ("ko-kr", Some(Han::Korean)),
            ("en", None),
        ] {
            assert_eq!(Han::of(language), han, "{language}");
        }
    }

    #[test]
    fn an_ordinary_document_loads_no_large_font() {
        let choice =
            |html: &str| Choice::of(&Survey::of(html, &crate::options::PageOptions::default()).0);
        assert_eq!(
            choice("<html lang=en><p>Total ₹ 1,200 नमस्ते ✓</p>"),
            Choice::default()
        );
        let all = choice("<p style='font-family:serif'>中文 😀</p>");
        assert!(all.cjk && all.serif && all.emoji);
        let japanese = choice("<html lang=ja><p>請求</p>");
        assert!(japanese.cjk && !japanese.serif);
        assert_eq!(japanese.han, Han::Japanese);
    }

    #[test]
    fn moves_a_face_to_the_front() {
        let mut collection = b"ttcf\0\x01\0\0\0\0\0\x03".to_vec();
        collection.extend([1u32, 2, 3].iter().flat_map(|offset| offset.to_be_bytes()));
        let moved = first_face(collection, 2);
        assert_eq!(moved[12..], [0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 2]);
    }
}
