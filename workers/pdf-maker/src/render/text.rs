//! Which characters need fonts that are loaded only on demand.

use std::borrow::Cow;

/// Chinese, Japanese and Korean characters and forms: they are not in `latin/` of the font set.
/// Keep in step with `CJK` in fonts/build.py.
pub fn is_cjk(character: char) -> bool {
    matches!(u32::from(character),
        0x1100..=0x11FF
        | 0x2E80..=0xA4CF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7FF
        | 0xF900..=0xFAFF
        | 0xFE10..=0xFE1F
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFFEF
        | 0x1F100..=0x1F2FF
        | 0x20000..=0x3FFFF)
}

/// Characters that Chromium shows in color, and those that ask for it (the variation selector
/// and the keycap). Characters that only the emoji font has are found when a glyph is missing.
pub fn is_emoji(character: char) -> bool {
    matches!(u32::from(character),
        0x20E3 | 0xFE0F
        | 0x231A..=0x231B
        | 0x23E9..=0x23F3
        | 0x23F8..=0x23FA
        | 0x25FD..=0x25FE
        | 0x2614..=0x2615
        | 0x2648..=0x2653
        | 0x267F
        | 0x2693
        | 0x26A1
        | 0x26AA..=0x26AB
        | 0x26BD..=0x26BE
        | 0x26C4..=0x26EA
        | 0x26F0..=0x26FD
        | 0x2705
        | 0x270A..=0x270D
        | 0x2728
        | 0x274C..=0x274E
        | 0x2753..=0x2757
        | 0x2795..=0x2797
        | 0x27B0
        | 0x27BF
        | 0x2B1B..=0x2B1C
        | 0x2B50
        | 0x2B55
        | 0x1F000..=0x1F0FF
        | 0x1F1E6..=0x1F1FF
        | 0x1F300..=0x1FAFF)
}

/// The key of the script a character belongs to. Signs have no script, and which font has one
/// says nothing about the next: each is a key of its own.
pub fn script(character: char) -> Cow<'static, str> {
    let name = match u32::from(character) {
        0x09 | 0x0A | 0x0C | 0x0D => "text space",
        0x00..=0x1F | 0x7F..=0x9F => "text control",
        0xA0 | 0x2009 | 0x202F => "text no-break space",
        0xAD => "text soft hyphen",
        0x20..=0xFF => "text latin",
        0x100..=0x24F | 0x1E00..=0x1EFF => "text latin extended",
        0x300..=0x36F => "text combining marks",
        0x370..=0x3FF | 0x1F00..=0x1FFF => "text greek",
        0x400..=0x52F => "text cyrillic",
        0x530..=0x58F => "text armenian",
        0x590..=0x5FF => "text hebrew",
        0x600..=0x6FF => "text arabic",
        0x900..=0x97F => "text devanagari",
        0x980..=0x9FF => "text bengali",
        0xA00..=0xA7F => "text gurmukhi",
        0xA80..=0xAFF => "text gujarati",
        0xB80..=0xBFF => "text tamil",
        0xE00..=0xE7F => "text thai",
        0x10A0..=0x10FF => "text georgian",
        0x1200..=0x137F => "text ethiopic",
        0x200B..=0x200D => "text joiner",
        0x20E3 => "text emoji",
        code @ (0x2010..=0x2027 | 0x2030..=0x205E | 0x2070..=0x2BFF) => {
            return format!("text U+{code:04X}").into();
        }
        0x3000..=0x303F | 0xFF00..=0xFFEF => "text east asian forms",
        0x3040..=0x30FF => "text kana",
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => "text han",
        0x20000..=0x3FFFF => "text rare han",
        0xAC00..=0xD7A3 => "text hangul",
        0xFE0E..=0xFE0F | 0x1F1E6..=0x1F1FF | 0x1F300..=0x1FAFF => "text emoji",
        _ => "text other",
    };
    name.into()
}

/// Whether every font of the font set has a character, or it needs none.
pub fn in_every_font(character: char) -> bool {
    matches!(u32::from(character), 0..=0xFF | 0x200B..=0x200D | 0xFE0E..=0xFE0F)
}

/// Whether a character may bring a font for others in its line, or get theirs. The common
/// punctuation is in the fonts of documents.
pub fn may_mix(character: char) -> bool {
    !in_every_font(character)
        && !matches!(
            character,
            '–' | '—' | '‘' | '’' | '“' | '”' | '•' | '…' | '€' | '™'
        )
}
