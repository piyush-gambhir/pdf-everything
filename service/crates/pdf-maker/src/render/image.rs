//! What kind of image a URL holds, from its data and not from what it says.

use base64::Engine as _;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// The profile of sRGB as Chromium and Android write it into WebP images.
const SRGB: &[u8] = include_bytes!("srgb.icc");

/// The media type and the data of a `data:` URL.
fn data(url: &str) -> Option<(String, Vec<u8>)> {
    let rest = url
        .get(5..)
        .filter(|_| url[..5].eq_ignore_ascii_case("data:"))?;
    let (kind, data) = rest.split_once(',')?;
    let kind = kind.to_lowercase();
    let bytes = if kind.trim_end().ends_with(";base64") {
        let encoded: Vec<u8> = data
            .bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        LENIENT.decode(encoded).ok()?
    } else {
        let mut bytes = Vec::with_capacity(data.len());
        let mut rest = data.as_bytes();
        while let [first, after @ ..] = rest {
            let escaped = (*first == b'%')
                .then(|| std::str::from_utf8(after.get(..2)?).ok())
                .flatten()
                .and_then(|digits| u8::from_str_radix(digits, 16).ok());
            bytes.push(escaped.unwrap_or(*first));
            rest = if escaped.is_some() {
                &after[2..]
            } else {
                after
            };
        }
        bytes
    };
    Some((
        kind.split(';').next().unwrap_or_default().trim().to_owned(),
        bytes,
    ))
}

/// The chunks of a PNG by name.
fn png_has(data: &[u8], names: &[&[u8; 4]]) -> bool {
    let mut at = 8;
    while let Some(head) = data.get(at..at + 8) {
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if names.iter().any(|name| head[4..] == **name) {
            return true;
        }
        at = at.saturating_add(length).saturating_add(12);
    }
    false
}

/// What a JPEG says about itself: whether its data starts, its color channels, and whether it
/// carries a color profile or an orientation.
fn jpeg(data: &[u8]) -> &'static str {
    let mut at = 2;
    let mut plain = true;
    while let Some(&[0xFF, marker, high, low]) = data.get(at..at + 4) {
        let length = usize::from(u16::from_be_bytes([high, low]));
        let part = data.get(at + 4..at + 2 + length).unwrap_or_default();
        match marker {
            0xC0..=0xC2 => {
                return match part.get(5) {
                    Some(1 | 3) if plain => "jpeg",
                    _ => "jpeg-special",
                };
            }
            0xE1 if part.starts_with(b"Exif") => plain = false,
            0xE2 if part.starts_with(b"ICC_PROFILE") => plain = false,
            _ => {}
        }
        at += 2 + length;
    }
    "broken"
}

/// The data of a `data:` URL.
pub fn bytes(url: &str) -> Option<Vec<u8>> {
    data(url.trim()).map(|(_, bytes)| bytes)
}

pub fn kind(url: &str) -> String {
    let url = url.trim();
    if !url
        .get(..5)
        .is_some_and(|start| start.eq_ignore_ascii_case("data:"))
    {
        let start = url.get(..8).unwrap_or(url).to_lowercase();
        return if start.starts_with("https://") || start.starts_with("http://") {
            "network"
        } else {
            "relative"
        }
        .to_owned();
    }
    let Some((media, data)) = data(url) else {
        return "broken".to_owned();
    };
    let kind = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        if !data.ends_with(b"IEND\xaeB`\x82") {
            "broken"
        } else if png_has(&data, &[b"iCCP", b"gAMA", b"cHRM", b"acTL", b"eXIf"]) {
            "png-special"
        } else {
            "png"
        }
    } else if data.starts_with(b"\xFF\xD8") {
        if data.ends_with(b"\xFF\xD9") {
            jpeg(&data)
        } else {
            "broken"
        }
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        match data.get(12..16) {
            Some(b"VP8 " | b"VP8L") => "webp",
            // With transparency, or the color profile that says what holds without it.
            Some(b"VP8X") => match data.get(20).map(|flags| flags & !0x10) {
                Some(0) => "webp",
                Some(0x20) if data.get(38..38 + SRGB.len()) == Some(SRGB) => "webp-srgb",
                _ => "webp-special",
            },
            _ => "webp-special",
        }
    } else if data.starts_with(b"GIF8") {
        "gif"
    } else if data.starts_with(b"wOF2") {
        "woff2"
    } else if data.starts_with(b"wOFF") {
        "woff"
    } else if data.starts_with(b"\0\x01\0\0") || data.starts_with(b"OTTO") {
        "sfnt"
    } else if media == "image/svg+xml" {
        "svg"
    } else {
        "unknown"
    };
    kind.to_owned()
}

pub fn svg(url: &str) -> Option<String> {
    let (_, bytes) = data(url.trim())?;
    let text = String::from_utf8(bytes).ok()?;
    // An HTML parser reads the drawing; a declaration before it means nothing to it.
    let start = text.find("<svg")?;
    let before = &text[..start];
    (!before.contains("<!ENTITY") && !text.contains("<!DOCTYPE")).then(|| text[start..].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_at_the_data() {
        assert_eq!(kind("https://example.com/a.png"), "network");
        assert_eq!(kind("a.png"), "relative");
        assert_eq!(kind("data:image/png;base64,AAAA"), "unknown");
        assert_eq!(kind("data:image/png;base64,%%"), "broken");
        assert_eq!(kind("data:image/svg+xml,<svg></svg>"), "svg");
        let pixel = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
        assert_eq!(kind(pixel), "png");
        assert_eq!(kind(&pixel[..90]), "broken");
        assert_eq!(kind("DATA:image/jpeg;base64,/9j/"), "broken");
    }

    #[test]
    fn decodes_drawings() {
        assert_eq!(
            svg("data:image/svg+xml,<?xml version='1.0'?>%3Csvg%3E</svg>").as_deref(),
            Some("<svg></svg>")
        );
        assert!(svg("data:image/svg+xml,<!DOCTYPE svg [<!ENTITY a 'b'>]><svg/>").is_none());
    }
}
