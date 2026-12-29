//! Just enough of CSS to look at the declarations of a document.

/// What the family that an `@font-face` rule declares is listed as.
pub const FONT_FACE: &str = "@font-face";

/// A declaration, its name and value in lower case and without comments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub name: String,
    pub value: String,
    /// The block it stands in, counted through the document.
    pub block: usize,
    /// Whether the selector of the block, as far as it says, is about a table.
    pub table: bool,
}

impl Declaration {
    fn read(text: &str) -> Option<Self> {
        let (name, value) = text.split_once(':')?;
        let name = name.trim().to_lowercase();
        let named = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '*'));
        named.then(|| Self {
            name,
            value: value
                .trim()
                .to_lowercase()
                .trim_end_matches("!important")
                .trim_end()
                .to_owned(),
            block: 0,
            table: false,
        })
    }
}

/// The declarations of a style sheet or a `style` attribute, those of nested rules too.
pub fn declarations(css: &str) -> Vec<Declaration> {
    let mut found = Vec::new();
    let mut part = String::new();
    let mut depth = 0usize;
    let mut in_font_face = false;
    let (mut block, mut table) = (0, false);
    let mut characters = css.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                let mut last = ' ';
                for next in characters.by_ref() {
                    if last == '*' && next == '/' {
                        break;
                    }
                    last = next;
                }
                part.push(' ');
            }
            '\\' => {
                part.push(character);
                part.extend(characters.next());
            }
            '"' | '\'' => {
                part.push(character);
                while let Some(next) = characters.next() {
                    part.push(next);
                    if next == '\\' {
                        part.extend(characters.next());
                    } else if next == character || next == '\n' {
                        break;
                    }
                }
            }
            '(' | '[' => {
                depth += 1;
                part.push(character);
            }
            ')' | ']' => {
                depth = depth.saturating_sub(1);
                part.push(character);
            }
            ';' | '}' if depth == 0 => {
                found.extend(Declaration::read(&part).map(|mut read| {
                    if in_font_face && read.name == "font-family" {
                        FONT_FACE.clone_into(&mut read.name);
                    }
                    (read.block, read.table) = (block, table);
                    read
                }));
                part.clear();
                in_font_face &= character != '}';
            }
            // What comes before a block is a selector or an at-rule.
            '{' if depth == 0 => {
                in_font_face = part.trim().eq_ignore_ascii_case(FONT_FACE);
                block += 1;
                table = part
                    .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_')))
                    .any(|word| word.eq_ignore_ascii_case("table"));
                part.clear();
            }
            _ => part.push(character),
        }
    }
    found.extend(Declaration::read(&part));
    found
}

/// Whether every current browser refuses a value: those for other browsers and old ones.
pub fn refused_by_all(value: &str) -> bool {
    let hex = value.strip_prefix('#').is_some_and(|digits| {
        !digits.bytes().all(|byte| byte.is_ascii_hexdigit())
            || ![3, 4, 6, 8].contains(&digits.len())
    });
    hex || value.is_empty()
        || value.ends_with("\\9")
        || value.ends_with("\\0")
        || ["progid:", "expression(", "-ms-", "-moz-", "-o-", "-khtml-"]
            .iter()
            .any(|part| value.contains(part))
        || value.starts_with("alpha(")
}

/// Splits at the commas outside quotes and parentheses.
pub fn list(value: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut depth, mut quote) = (0, 0usize, None);
    for (at, character) in value.char_indices() {
        match (quote, character) {
            (Some(open), _) if open == character => quote = None,
            (None, '"' | '\'') => quote = Some(character),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ',') if depth == 0 => {
                parts.push(value[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    parts.push(value[start..].trim());
    parts
}

/// A font family's name without its quotes.
pub fn unquoted(name: &str) -> &str {
    name.trim().trim_matches(['"', '\''])
}

/// The characters that escapes such as `\4e2d` stand for.
pub fn escaped(css: &str) -> impl Iterator<Item = char> + '_ {
    css.split('\\').skip(1).filter_map(|rest| {
        let digits = rest
            .bytes()
            .take(6)
            .take_while(u8::is_ascii_hexdigit)
            .count();
        u32::from_str_radix(&rest[..digits], 16)
            .ok()
            .and_then(char::from_u32)
    })
}

/// Whether Chromium prints text of this color as it is when it leaves the backgrounds out: it
/// darkens light text then. Only colors that are read for certain count as dark.
pub fn stays_dark(color: &str) -> bool {
    let color = color.trim();
    if [
        "inherit",
        "initial",
        "unset",
        "revert",
        "currentcolor",
        "black",
        "navy",
        "darkblue",
        "maroon",
        "darkred",
        "darkgreen",
        "green",
        "purple",
        "indigo",
        "teal",
        "gray",
        "grey",
        "dimgray",
        "dimgrey",
        "darkslategray",
        "darkslategrey",
        "midnightblue",
        "canvastext",
    ]
    .contains(&color)
    {
        return true;
    }
    let channels: Option<Vec<i32>> = if let Some(hex) = color.strip_prefix('#') {
        let digit = |at: usize| {
            hex.get(at..=at)
                .and_then(|d| i32::from_str_radix(d, 16).ok())
        };
        match hex.len() {
            3 => (0..3).map(|at| digit(at).map(|d| d * 17)).collect(),
            6 => (0..3)
                .map(|at| Some(digit(at * 2)? * 16 + digit(at * 2 + 1)?))
                .collect(),
            _ => None,
        }
    } else {
        color
            .strip_prefix("rgb(")
            .and_then(|rest| rest.strip_suffix(')'))
            .map(|rest| rest.split([',', ' ']).filter(|part| !part.is_empty()))
            .and_then(|parts| parts.map(|part| part.parse().ok()).collect())
    };
    // The distance from white that Blink's `TextColorForWhiteBackground` compares with.
    channels.is_some_and(|channels| {
        channels.len() == 3 && channels.iter().map(|c| (255 - c) * (255 - c)).sum::<i32>() > 65_025
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(css: &str) -> Vec<(String, String)> {
        declarations(css)
            .into_iter()
            .map(|found| (found.name, found.value))
            .collect()
    }

    #[test]
    fn finds_declarations_and_not_selectors() {
        let css = "a:hover{Color:RED !important;background:url(data:x;y)}/* b:c; */@media print{.footnote{float:none}}\
                   @page{size:A4;@top-left{content:\"a;b}\"}} .n{margin:0;&:first-child{top:1px}}";
        let found = read(css);
        let expected = [
            ("color", "red"),
            ("background", "url(data:x;y)"),
            ("float", "none"),
            ("size", "a4"),
            ("content", "\"a;b}\""),
            ("margin", "0"),
            ("top", "1px"),
        ];
        assert_eq!(
            found,
            expected.map(|(name, value)| (name.to_owned(), value.to_owned()))
        );
        assert_eq!(read("color:red"), [("color".to_owned(), "red".to_owned())]);
    }

    #[test]
    fn tells_declared_fonts_from_used_ones() {
        let found = read("@font-face { font-family: Brand; src: url(x) } p { font-family: Brand }");
        assert_eq!(found[0], (FONT_FACE.to_owned(), "brand".to_owned()));
        assert_eq!(found[2], ("font-family".to_owned(), "brand".to_owned()));
    }

    #[test]
    fn splits_lists() {
        assert_eq!(
            list("\"A, B\", var(--x, y), sans-serif"),
            ["\"A, B\"", "var(--x, y)", "sans-serif"]
        );
        assert_eq!(unquoted(" 'Open Sans' "), "Open Sans");
    }

    #[test]
    fn reads_escapes() {
        assert_eq!(
            escaped("content:'\\4e2d \\1F600' \\n").collect::<Vec<_>>(),
            ['中', '😀']
        );
    }

    #[test]
    fn knows_dark_text() {
        for color in ["#000", "#334155", "rgb(20, 30, 40)", "black", "inherit"] {
            assert!(stays_dark(color), "{color}");
        }
        for color in [
            "#fff",
            "white",
            "#ababab",
            "var(--x)",
            "rgba(0,0,0,.5)",
            "#1234",
        ] {
            assert!(!stays_dark(color), "{color}");
        }
    }
}
