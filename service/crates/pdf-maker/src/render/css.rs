//! CSS read with the parser of Servo, which follows CSS Syntax as Chromium does: rules, selectors
//! and declarations with their values as tokens, and where each value stands in the text. What
//! this module cannot read is an error, never a guess.

use std::ops::Range;

use cssparser::{ParseError, Parser, ParserInput, Token};

use super::names;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// In lower case.
    Ident(String),
    Text(String),
    Number(f32),
    Percent(f32),
    /// A number with its unit in lower case.
    Length(f32, String),
    /// A color or anything else after `#`, in lower case.
    Hash(String),
    Url(String),
    Function(String, Vec<Value>),
    Comma,
    Slash,
    Other(char),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// In lower case.
    pub name: String,
    pub values: Vec<Value>,
    pub important: bool,
    /// The whole declaration, and its value, in the text that was read.
    pub range: Range<usize>,
    pub value_range: Range<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attribute {
    Present,
    Equal(String),
    Other,
}

/// Selectors of one element: `td.amount:last-child`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compound {
    pub tag: Option<String>,
    pub universal: bool,
    pub ids: Vec<String>,
    pub classes: Vec<String>,
    pub attributes: Vec<(String, Attribute)>,
    pub pseudo_classes: Vec<Pseudo>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pseudo {
    FirstChild,
    LastChild,
    OnlyChild,
    Root,
    Nth(i32, i32),
    Other(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Combinator {
    #[default]
    Descendant,
    Child,
    Next,
    Later,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selector {
    /// From left to right, each with how it follows the one before it.
    pub compounds: Vec<(Combinator, Compound)>,
    /// `before`, `after` or another one.
    pub pseudo_element: Option<String>,
}

impl Selector {
    pub fn specificity(&self) -> (usize, usize, usize) {
        let mut sum = (0, 0, usize::from(self.pseudo_element.is_some()));
        for (_, compound) in &self.compounds {
            sum.0 += compound.ids.len();
            sum.1 +=
                compound.classes.len() + compound.attributes.len() + compound.pseudo_classes.len();
            sum.2 += usize::from(compound.tag.is_some());
        }
        sum
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rule {
    Style {
        selectors: Vec<Selector>,
        declarations: Vec<Declaration>,
    },
    FontFace(Vec<Declaration>),
    Page {
        /// What stands after `@page`.
        selector: String,
        declarations: Vec<Declaration>,
        boxes: Vec<(String, Vec<Declaration>)>,
    },
    /// Rules of `@media` that hold for print on paper.
    Media(Vec<Rule>),
    /// Rules that never hold in print, with where they stand.
    Screen(Range<usize>),
}

/// Why a style sheet was not read: a word for the reader of the reason.
pub type Unread = String;

type Parsed<'i, T> = Result<T, ParseError<'i, Unread>>;

fn unread<'i, T>(input: &Parser<'i, '_>, what: &str) -> Parsed<'i, T> {
    Err(input.new_custom_error(what.to_owned()))
}

/// Functions and rules in one another, deeper than any document needs.
const DEEPEST: usize = 12;

fn values<'i>(input: &mut Parser<'i, '_>, depth: usize) -> Parsed<'i, Vec<Value>> {
    if depth > DEEPEST {
        return unread(input, "nesting");
    }
    let mut found = Vec::new();
    while !input.is_exhausted() {
        let value = match input.next()?.clone() {
            Token::Ident(name) => Value::Ident(name.to_ascii_lowercase()),
            Token::QuotedString(text) => Value::Text(text.to_string()),
            Token::Number { value, .. } => Value::Number(value),
            Token::Percentage { unit_value, .. } => Value::Percent(unit_value * 100.0),
            Token::Dimension { value, unit, .. } => Value::Length(value, unit.to_ascii_lowercase()),
            Token::Hash(name) | Token::IDHash(name) => Value::Hash(name.to_ascii_lowercase()),
            Token::UnquotedUrl(url) => Value::Url(url.to_string()),
            Token::Comma => Value::Comma,
            Token::Delim('/') => Value::Slash,
            Token::Delim(other) => Value::Other(other),
            Token::Colon => Value::Other(':'),
            Token::Function(name) => {
                let inner = input.parse_nested_block(|input| values(input, depth + 1))?;
                match (name.to_ascii_lowercase().as_str(), inner.as_slice()) {
                    ("url", [Value::Text(url)]) => Value::Url(url.clone()),
                    (name, _) => Value::Function(name.to_owned(), inner),
                }
            }
            _ => return unread(input, "value"),
        };
        found.push(value);
    }
    Ok(found)
}

/// A `{}` block of declarations; `nested` reads the at-rules that may stand in it.
fn declarations<'i>(
    input: &mut Parser<'i, '_>,
    nested: &mut dyn for<'t> FnMut(&str, &mut Parser<'i, 't>) -> Parsed<'i, ()>,
) -> Parsed<'i, Vec<Declaration>> {
    let mut found = Vec::new();
    while !input.is_exhausted() {
        let start = input.position().byte_index();
        match input.next()?.clone() {
            Token::Semicolon => {}
            Token::AtKeyword(name) => {
                let name = name.to_ascii_lowercase();
                input.parse_until_before(cssparser::Delimiter::CurlyBracketBlock, |input| {
                    input.expect_exhausted().map_err(Into::into)
                })?;
                input.expect_curly_bracket_block()?;
                input.parse_nested_block(|input| nested(&name, input))?;
            }
            Token::Ident(name) => {
                input.expect_colon()?;
                let name = if name.starts_with("--") {
                    name.to_string()
                } else {
                    name.to_ascii_lowercase()
                };
                let from = input.position().byte_index();
                let (values, important) =
                    input.parse_until_before(cssparser::Delimiter::Semicolon, |input| {
                        let mut values = Vec::new();
                        let important = loop {
                            let ends = input.try_parse(|input| -> Parsed<'i, ()> {
                                cssparser::parse_important(input)?;
                                input.expect_exhausted().map_err(Into::into)
                            });
                            if ends.is_ok() {
                                break true;
                            }
                            if input.is_exhausted() {
                                break false;
                            }
                            // One token at a time, so that `!important` is seen after them.
                            values.extend(one(input)?);
                        };
                        Ok((values, important))
                    })?;
                let end = input.position().byte_index();
                found.push(Declaration {
                    name,
                    values,
                    important,
                    range: start..end,
                    value_range: from..end,
                });
            }
            _ => return unread(input, "declaration"),
        }
    }
    Ok(found)
}

/// The next value alone.
fn one<'i>(input: &mut Parser<'i, '_>) -> Parsed<'i, Vec<Value>> {
    let state = input.state();
    match input.next()?.clone() {
        Token::Function(name) => {
            let inner = input.parse_nested_block(|input| values(input, 1))?;
            Ok(vec![
                match (name.to_ascii_lowercase().as_str(), inner.as_slice()) {
                    ("url", [Value::Text(url)]) => Value::Url(url.clone()),
                    (name, _) => Value::Function(name.to_owned(), inner),
                },
            ])
        }
        Token::Delim('!') => unread(input, "value"),
        _ => {
            input.reset(&state);
            let start = input.position();
            input.next()?;
            let text = input.slice_from(start);
            let mut inner = ParserInput::new(text);
            values(&mut Parser::new(&mut inner), 1).or_else(|_| unread(input, "value"))
        }
    }
}

fn compound<'i>(input: &mut Parser<'i, '_>, element: &mut Option<String>) -> Parsed<'i, Compound> {
    let mut found = Compound::default();
    let mut empty = true;
    loop {
        let state = input.state();
        let Ok(token) = input.next_including_whitespace().cloned() else {
            break;
        };
        match token {
            Token::Ident(name) if empty => found.tag = Some(name.to_ascii_lowercase()),
            Token::Delim('*') if empty => found.universal = true,
            Token::IDHash(name) => found.ids.push(name.to_string()),
            Token::Delim('.') => found.classes.push(input.expect_ident()?.to_string()),
            Token::SquareBracketBlock => {
                let attribute = input.parse_nested_block(|input| -> Parsed<'i, _> {
                    let name = input.expect_ident()?.to_ascii_lowercase();
                    if input.is_exhausted() {
                        return Ok((name, Attribute::Present));
                    }
                    let equal = input.next()?.clone() == Token::Delim('=');
                    let value = input.expect_ident_or_string()?.to_string();
                    let exact = equal && input.is_exhausted();
                    while input.next().is_ok() {}
                    Ok((
                        name,
                        if exact {
                            Attribute::Equal(value)
                        } else {
                            Attribute::Other
                        },
                    ))
                })?;
                found.attributes.push(attribute);
            }
            Token::Colon => match input.next_including_whitespace()?.clone() {
                Token::Colon => {
                    *element = Some(input.expect_ident()?.to_ascii_lowercase());
                }
                Token::Ident(name) => match name.to_ascii_lowercase().as_str() {
                    "first-child" => found.pseudo_classes.push(Pseudo::FirstChild),
                    "last-child" => found.pseudo_classes.push(Pseudo::LastChild),
                    "only-child" => found.pseudo_classes.push(Pseudo::OnlyChild),
                    "root" => found.pseudo_classes.push(Pseudo::Root),
                    name @ ("before" | "after") => *element = Some(name.to_owned()),
                    name => found.pseudo_classes.push(Pseudo::Other(name.to_owned())),
                },
                Token::Function(name) => {
                    let name = name.to_ascii_lowercase();
                    let pseudo = input.parse_nested_block(|input| -> Parsed<'i, Pseudo> {
                        if name == "nth-child"
                            && let Ok((a, b)) = input.try_parse(cssparser::parse_nth)
                            && input.is_exhausted()
                        {
                            return Ok(Pseudo::Nth(a, b));
                        }
                        while input.next().is_ok() {}
                        Ok(Pseudo::Other(name.clone()))
                    })?;
                    found.pseudo_classes.push(pseudo);
                }
                _ => return unread(input, "selector"),
            },
            _ => {
                input.reset(&state);
                break;
            }
        }
        empty = false;
    }
    if empty {
        return unread(input, "selector");
    }
    Ok(found)
}

fn selector<'i>(input: &mut Parser<'i, '_>) -> Parsed<'i, Selector> {
    let mut found = Selector::default();
    input.skip_whitespace();
    let mut combinator = Combinator::Descendant;
    loop {
        if found.pseudo_element.is_some() {
            return unread(input, "selector");
        }
        let next = compound(input, &mut found.pseudo_element)?;
        found.compounds.push((combinator, next));
        input.skip_whitespace();
        if input.is_exhausted() {
            return Ok(found);
        }
        let state = input.state();
        combinator = match input.next()? {
            Token::Delim('>') => Combinator::Child,
            Token::Delim('+') => Combinator::Next,
            Token::Delim('~') => Combinator::Later,
            _ => {
                input.reset(&state);
                Combinator::Descendant
            }
        };
        input.skip_whitespace();
    }
}

/// Whether a media query list holds in print. `None` where that depends on more than its type.
pub fn prints(query: &str) -> Option<bool> {
    let mut input = ParserInput::new(query);
    let mut input = Parser::new(&mut input);
    if input.is_exhausted() {
        return Some(true);
    }
    let each = input
        .parse_comma_separated(|input| -> Parsed<'_, Option<bool>> {
            let mut name = input.expect_ident()?.to_ascii_lowercase();
            if name == "only" {
                name = input.expect_ident()?.to_ascii_lowercase();
            }
            let alone = input.is_exhausted();
            let joined = alone
                || input
                    .try_parse(|input| input.expect_ident_matching("and"))
                    .is_ok();
            while input.next().is_ok() {}
            Ok(match name.as_str() {
                // Whatever features follow, the type does not hold.
                "screen" | "speech" if joined => Some(false),
                "print" | "all" if alone => Some(true),
                _ => None,
            })
        })
        .ok()?;
    if each.contains(&Some(true)) {
        return Some(true);
    }
    each.iter().all(|one| *one == Some(false)).then_some(false)
}

fn refuse_nested<'i>(_: &str, input: &mut Parser<'i, '_>) -> Parsed<'i, ()> {
    unread(input, "nested rule")
}

fn rules<'i>(input: &mut Parser<'i, '_>, depth: usize) -> Parsed<'i, Vec<Rule>> {
    if depth > DEEPEST {
        return unread(input, "nesting");
    }
    let mut found = Vec::new();
    while !input.is_exhausted() {
        let start = input.position().byte_index();
        let state = input.state();
        match input.next()?.clone() {
            // `<!--` around a style sheet.
            Token::CDO | Token::CDC if depth == 0 => {}
            Token::AtKeyword(name) => {
                let name = name.to_ascii_lowercase();
                let prelude = {
                    let from = input.position();
                    input.parse_until_before(
                        cssparser::Delimiter::CurlyBracketBlock | cssparser::Delimiter::Semicolon,
                        |input| {
                            while input.next().is_ok() {}
                            Ok::<_, ParseError<'i, Unread>>(())
                        },
                    )?;
                    input.slice_from(from).trim()
                };
                if name == "charset" {
                    // The text is decoded already; Chromium drops the rule as well.
                    input.expect_semicolon()?;
                    continue;
                }
                if !["media", "font-face", "page"].contains(&name.as_str()) {
                    return if names::known(&name) {
                        unread(input, &format!("@{name}"))
                    } else {
                        unread(input, "unknown rule")
                    };
                }
                input.expect_curly_bracket_block()?;
                match name.as_str() {
                    "media" => match prints(prelude) {
                        Some(true) => {
                            let inner =
                                input.parse_nested_block(|input| rules(input, depth + 1))?;
                            found.push(Rule::Media(inner));
                        }
                        Some(false) => {
                            input.parse_nested_block(|input| {
                                while input.next().is_ok() {}
                                Ok::<_, ParseError<'i, Unread>>(())
                            })?;
                            found.push(Rule::Screen(start..input.position().byte_index()));
                        }
                        None => return unread(input, "@media"),
                    },
                    "font-face" => found
                        .push(Rule::FontFace(input.parse_nested_block(|input| {
                            declarations(input, &mut refuse_nested)
                        })?)),
                    _ => {
                        let mut boxes = Vec::new();
                        let declarations = input.parse_nested_block(|input| {
                            declarations(input, &mut |name, input| {
                                boxes.push((
                                    name.to_owned(),
                                    declarations(input, &mut refuse_nested)?,
                                ));
                                Ok(())
                            })
                        })?;
                        found.push(Rule::Page {
                            selector: prelude.to_ascii_lowercase(),
                            declarations,
                            boxes,
                        });
                    }
                }
            }
            _ => {
                input.reset(&state);
                let selectors = input
                    .parse_until_before(cssparser::Delimiter::CurlyBracketBlock, |input| {
                        input.parse_comma_separated(selector)
                    })?;
                input.expect_curly_bracket_block()?;
                let declarations =
                    input.parse_nested_block(|input| declarations(input, &mut refuse_nested))?;
                found.push(Rule::Style {
                    selectors,
                    declarations,
                });
            }
        }
    }
    Ok(found)
}

fn read<T>(
    text: &str,
    parse: impl for<'i, 't> FnOnce(&mut Parser<'i, 't>) -> Parsed<'i, T>,
) -> Result<T, Unread> {
    let mut input = ParserInput::new(text);
    let mut parser = Parser::new(&mut input);
    parse(&mut parser).map_err(|error| match error.kind {
        cssparser::ParseErrorKind::Custom(what) => what,
        cssparser::ParseErrorKind::Basic(_) => "syntax".to_owned(),
    })
}

/// A style sheet, or the first thing in it that could not be read.
pub fn sheet(text: &str) -> Result<Vec<Rule>, Unread> {
    read(text, |input| rules(input, 0))
}

/// The declarations of a `style` attribute.
pub fn inline(text: &str) -> Result<Vec<Declaration>, Unread> {
    read(text, |input| declarations(input, &mut refuse_nested))
}

/// The families of a `font-family` value in lower case; `None` where it is not a list of names.
pub fn families(values: &[Value]) -> Option<Vec<String>> {
    values
        .split(|value| *value == Value::Comma)
        .map(|part| match part {
            [Value::Text(name)] => Some(name.trim().to_lowercase()),
            [] => None,
            words => words
                .iter()
                .map(|word| match word {
                    Value::Ident(word) => Some(word.as_str()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .map(|words| words.join(" ")),
        })
        .collect()
}

/// The parts of a `font` shorthand: what comes before the size, the size, the line height and
/// the families.
pub struct Font<'a> {
    pub before: &'a [Value],
    pub size: &'a Value,
    pub line_height: Option<&'a Value>,
    pub families: &'a [Value],
}

pub fn font(values: &[Value]) -> Option<Font<'_>> {
    const SIZES: [&str; 9] = [
        "xx-small", "x-small", "small", "medium", "large", "x-large", "xx-large", "larger",
        "smaller",
    ];
    let at = values.iter().position(|value| match value {
        Value::Length(..) | Value::Percent(_) => true,
        Value::Ident(name) => SIZES.contains(&name.as_str()),
        _ => false,
    })?;
    let (line_height, rest) = match values.get(at + 1..)? {
        [Value::Slash, height, rest @ ..] => (Some(height), rest),
        rest => (None, rest),
    };
    (!rest.is_empty()).then_some(Font {
        before: &values[..at],
        size: &values[at],
        line_height,
        families: rest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(text: &str) -> (Vec<Selector>, Vec<Declaration>) {
        match sheet(text).unwrap().remove(0) {
            Rule::Style {
                selectors,
                declarations,
            } => (selectors, declarations),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reads_rules_with_their_places() {
        let text =
            "td.a:last-child, #b > p::before { Color : RED ! important; margin:0 -2px 1.5em 5% }";
        let (selectors, declarations) = style(text);
        assert_eq!(
            selectors[0].compounds[0].1.pseudo_classes,
            [Pseudo::LastChild]
        );
        assert_eq!(selectors[0].specificity(), (0, 2, 1));
        assert_eq!(selectors[1].compounds[1].0, Combinator::Child);
        assert_eq!(selectors[1].pseudo_element.as_deref(), Some("before"));
        assert_eq!(declarations[0].name, "color");
        assert!(declarations[0].important);
        assert_eq!(declarations[0].values, [Value::Ident("red".into())]);
        assert_eq!(
            text[declarations[1].value_range.clone()].trim(),
            "0 -2px 1.5em 5%"
        );
        assert_eq!(declarations[1].values[1], Value::Length(-2.0, "px".into()));
    }

    #[test]
    fn strings_and_comments_are_no_rules() {
        let (_, declarations) =
            style("p::after{content:\"size: landscape; } @page{\";/* color:red */top:0}");
        assert_eq!(
            declarations[0].values,
            [Value::Text("size: landscape; } @page{".into())]
        );
        assert_eq!(declarations.len(), 2);
    }

    #[test]
    fn knows_what_prints() {
        for (query, holds) in [
            ("", Some(true)),
            ("print", Some(true)),
            ("ALL", Some(true)),
            ("screen, print", Some(true)),
            ("only screen and (max-width: 720px)", Some(false)),
            ("screen", Some(false)),
            ("not screen", None),
            ("print and (max-width:1px)", None),
            ("(min-width: 1px)", None),
            ("tv", None),
        ] {
            assert_eq!(prints(query), holds, "{query}");
        }
        let rules = sheet("@media screen{p{display:none}}@media print{p{top:0}}").unwrap();
        assert_eq!(rules[0], Rule::Screen(0..30));
        assert!(matches!(&rules[1], Rule::Media(inner) if inner.len() == 1));
    }

    #[test]
    fn says_what_it_does_not_read() {
        for (text, what) in [
            ("@supports (display:grid){p{top:0}}", "@supports"),
            ("@import url(x.css);", "@import"),
            ("@layer a{}", "@layer"),
            ("p{&:hover{top:0}}", "declaration"),
            ("p{top:0}}", "selector"),
            ("p{*zoom:1}", "declaration"),
        ] {
            assert_eq!(sheet(text).unwrap_err(), what, "{text}");
        }
    }

    #[test]
    fn takes_fonts_apart() {
        for (text, families_wanted) in [
            (
                "font:700 16px -apple-system,Manrope",
                &["-apple-system", "manrope"][..],
            ),
            (
                "font:italic 12px/1.5 'Open Sans', serif",
                &["open sans", "serif"],
            ),
            ("font:small Noto Sans CJK JP", &["noto sans cjk jp"]),
        ] {
            let declarations = inline(text).unwrap();
            let font = font(&declarations[0].values).unwrap();
            assert_eq!(families(font.families).unwrap(), families_wanted);
        }
        assert!(font(&inline("font:inherit").unwrap()[0].values).is_none());
    }
}
