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
use std::sync::Arc;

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
        let han = survey
            .languages
            .iter()
            .find_map(|language| Han::of(language))
            .unwrap_or_default();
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

/// The font files. The small ones are read at once; the large ones are opened, so that they can be
/// read later without access to the file system.
pub struct Fonts {
    small: HashMap<PathBuf, Vec<u8>>,
    large: HashMap<&'static str, Arc<std::fs::File>>,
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
        let mut small = HashMap::new();
        for part in ["fallback", "freefont", "latin", "manrope", OPEN_SANS] {
            let mut files: Vec<PathBuf> = std::fs::read_dir(directory.join(part))?
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<_, _>>()?;
            files.sort();
            for file in files {
                let data = std::fs::read(&file)?;
                small.insert(
                    file.strip_prefix(directory).unwrap_or(&file).to_owned(),
                    data,
                );
            }
        }
        let mut large = HashMap::new();
        for name in SANS_CJK.into_iter().chain(SERIF_CJK).chain([EMOJI]) {
            large.insert(name, Arc::new(std::fs::File::open(directory.join(name))?));
        }
        Ok(Self {
            small,
            large,
            directory: directory.to_owned(),
        })
    }

    fn missing(&self, name: &str) -> std::io::Error {
        std::io::Error::other(format!(
            "{} is not in the font set",
            self.directory.join(name).display()
        ))
    }

    fn small(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.small
            .get(Path::new(name))
            .cloned()
            .ok_or_else(|| self.missing(name))
    }

    fn large(&self, name: &str) -> std::io::Result<Vec<u8>> {
        let mut file: &std::fs::File = self.large.get(name).ok_or_else(|| self.missing(name))?;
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
                add(first_face(self.large(name)?, choice.han.index()))?;
            }
        } else {
            for name in &LATIN[..4] {
                add(self.small(name)?)?;
            }
        }
        for name in choice.order.files() {
            add(self.small(name)?)?;
        }
        add(self.small("fallback/manrope-latin-ext-wght-normal.ttf")?)?;
        let mut named: Vec<&PathBuf> = self
            .small
            .keys()
            .filter(|path| {
                [OPEN_SANS, "freefont", "manrope"]
                    .iter()
                    .any(|part| path.starts_with(part))
            })
            .collect();
        named.sort_by_key(|path| (!path.starts_with(OPEN_SANS), path.as_path()));
        for path in named {
            add(self.small[path].clone())?;
        }
        if choice.emoji {
            add(self.large(EMOJI)?)?;
        }
        if choice.serif {
            for name in SERIF_CJK {
                add(first_face(self.large(name)?, choice.han.index()))?;
            }
        } else if choice.han == Han::default() {
            for name in &LATIN[4..] {
                add(self.small(name)?)?;
            }
        }
        add(self.small(NO_INTER)?)?;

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
/// generic family. In `<style>` they are renamed (see `prepare`).
pub const NOT_IN_CHROMIUM: [&str; 5] = [
    "-apple-system",
    "ui-monospace",
    "ui-rounded",
    "ui-sans-serif",
    "ui-serif",
];

/// Families that Chromium finds by a second name of their fonts, which the engine does not read.
const SECOND_NAMES: [&str; 7] = [
    "open sans light",
    "open sans semibold",
    "open sans extrabold",
    "open sans condensed",
    "open sans condensed light",
    "manrope extralight",
    "math",
];

/// The families of the font set that documents name.
pub const INSTALLED: [&str; 5] = ["open sans", "freesans", "freeserif", "freemono", "manrope"];

/// The name in a font list that would lead the engine to another font than Chromium. `declared`
/// are the families of the document's `@font-face` rules.
pub fn misread(list: &[&str], declared: &[&str]) -> Option<String> {
    let mut passed_over = None;
    for name in list {
        if declared.contains(name) || INSTALLED.contains(name) {
            // The font of both, unless the engine stopped before it.
            return passed_over.map(str::to_owned);
        }
        if SECOND_NAMES.contains(name) {
            return Some((*name).to_owned());
        }
        if NOT_IN_CHROMIUM.contains(name) {
            passed_over.get_or_insert(*name);
        }
        let generic = |name: &str| match name {
            "serif" | "ui-serif" => Some("serif"),
            "monospace" | "ui-monospace" => Some("monospace"),
            "sans-serif" | "system-ui" | "-apple-system" | "ui-sans-serif" | "ui-rounded" => {
                Some("sans-serif")
            }
            _ => None,
        };
        if !NOT_IN_CHROMIUM.contains(name)
            && let Some(meant) = generic(name)
        {
            return passed_over
                .filter(|earlier| generic(earlier) != Some(meant))
                .map(str::to_owned);
        }
    }
    // Nothing matched: Chromium takes its default sans-serif font.
    passed_over
        .filter(|name| ["ui-monospace", "ui-serif"].contains(name))
        .map(str::to_owned)
}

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
        let choice = Choice::of(&Survey::of("<html lang=en><p>Total ₹ 1,200 नमस्ते ✓</p>"));
        assert_eq!(choice, Choice::default());
        let choice = Choice::of(&Survey::of("<p style='font-family:serif'>中文 😀</p>"));
        assert!(choice.cjk && choice.serif && choice.emoji);
        let choice = Choice::of(&Survey::of("<html lang=ja><p>A</p>"));
        assert!(choice.cjk && !choice.serif);
        assert_eq!(choice.han, Han::Japanese);
    }

    #[test]
    fn moves_a_face_to_the_front() {
        let mut collection = b"ttcf\0\x01\0\0\0\0\0\x03".to_vec();
        collection.extend([1u32, 2, 3].iter().flat_map(|offset| offset.to_be_bytes()));
        let moved = first_face(collection, 2);
        assert_eq!(moved[12..], [0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 2]);
    }

    #[test]
    fn lists_that_end_the_same_are_fine() {
        for (list, wrong) in [
            (&["-apple-system", "segoe ui", "sans-serif"][..], false),
            (
                &["jetbrains mono", "ui-monospace", "menlo", "monospace"],
                false,
            ),
            (&["-apple-system", "open sans"], true),
            (&["ui-monospace", "freemono"], true),
            (&["open sans", "sans-serif", "ui-monospace"], false),
            (&["open sans condensed"], true),
            (&["ui-monospace"], true),
            (&["ui-serif", "georgia", "serif"], false),
            (&["brand", "ui-monospace"], false),
        ] {
            assert_eq!(misread(list, &["brand"]).is_some(), wrong, "{list:?}");
        }
    }
}
