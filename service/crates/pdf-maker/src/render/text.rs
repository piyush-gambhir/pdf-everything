//! Which characters need fonts that are loaded only on demand.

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
