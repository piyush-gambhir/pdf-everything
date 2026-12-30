//! Reads back what the look of a field shows, to compare it with what the field holds.

use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Object};

use super::{Field, Kind, chosen_labels, normal_look, value_of};
use crate::pdf::{LARGEST_PART, Pdf, lookup, resolve, text, unpack};

/// Whether a widget shows the value of its field in plain, visible text and nothing else. Says no
/// whenever it cannot tell, so that the look is made anew.
pub fn shows(pdf: &Pdf, field: &Field, widget: lopdf::ObjectId) -> bool {
    let value = if field.kind == Kind::Dropdown {
        chosen_labels(pdf, field).into_iter().next()
    } else {
        text(value_of(pdf, field.id, b"V"))
    };
    let value = value.unwrap_or_default();
    let Object::Stream(look) = normal_look(pdf, widget) else {
        return false;
    };
    let Some(content) = unpack(&pdf.doc, look) else {
        return false;
    };
    let resources = lookup(&pdf.doc, &look.dict, b"Resources").as_dict().ok();
    let shared = pdf
        .form()
        .and_then(|form| lookup(&pdf.doc, form, b"DR").as_dict().ok());
    let lists: Vec<&Dictionary> = [resources, shared].into_iter().flatten().collect();
    let numbers = numbers(match lookup(&pdf.doc, &look.dict, b"BBox") {
        Object::Array(sides) => sides,
        _ => return false,
    });
    let Some([x1, y1, x2, y2]) = numbers.and_then(|sides| <[f64; 4]>::try_from(sides).ok()) else {
        return false;
    };
    let window = Window {
        left: x1.min(x2),
        bottom: y1.min(y2),
        right: x1.max(x2),
        top: y1.max(y2),
    };
    let Some(shown) = read(&pdf.doc, &content, &lists, window) else {
        return false;
    };
    plain(&shown) == plain(&value)
}

/// Spaces do not count: a look can break lines and place each character by itself.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|char| !char.is_whitespace() && !char.is_control())
        .collect()
}

/// Whether a look has more in it than boxes, lines and text, which a new look would not have.
pub fn has_artwork(pdf: &Pdf, widget: lopdf::ObjectId) -> bool {
    let Object::Stream(look) = normal_look(pdf, widget) else {
        return false;
    };
    let content = unpack(&pdf.doc, look).and_then(|content| Content::decode(&content).ok());
    content.is_none_or(|content| {
        content.operations.iter().any(|operation| {
            matches!(
                &operation.operator[..],
                "Do" | "sh" | "BI" | "ID" | "EI" | "gs" | "c" | "v" | "y" | "scn" | "SCN"
            )
        })
    })
}

/// The part of a look in which something shows.
#[derive(Clone, Copy)]
struct Window {
    left: f64,
    bottom: f64,
    right: f64,
    top: f64,
}

/// What instructions can change and `q` keeps.
#[derive(Clone, Copy)]
struct State<'a> {
    font: Option<&'a Dictionary>,
    size: f64,
    is_white: bool,
    window: Window,
}

fn numbers(operands: &[Object]) -> Option<Vec<f64>> {
    operands
        .iter()
        .map(|operand| operand.as_float_f64().ok())
        .collect()
}

/// The text of a drawing. `None` unless it is made only of boxes and lines with text on them, in
/// fonts that can be read, and the text is in one piece where all of it can be seen.
fn read(doc: &Document, content: &[u8], lists: &[&Dictionary], window: Window) -> Option<String> {
    let content = Content::decode(content).ok()?;
    let mut shown = String::new();
    let mut state = State {
        font: None,
        size: 0.0,
        is_white: false,
        window,
    };
    let mut kept = Vec::new();
    // Where the line starts, and how large it is drawn.
    let (mut at, mut scale) = ((0.0, 0.0), 1.0);
    // The last rectangle, for a window made of it.
    let mut path: Vec<[f64; 4]> = Vec::new();
    let mut is_window = false;
    let mut has_lines = false;
    for Operation { operator, operands } in &content.operations {
        let given = numbers(operands);
        let given = given.as_deref();
        match (operator.as_str(), given) {
            ("q", _) => kept.push(state),
            ("Q", _) => state = kept.pop()?,
            ("BT", _) => (at, scale) = ((0.0, 0.0), 1.0),
            ("Tf", _) => {
                let [name, size] = &operands[..] else {
                    return None;
                };
                let name = name.as_name().ok()?;
                state.size = size.as_float_f64().ok()?;
                state.font = lists.iter().find_map(|list| {
                    let group = lookup(doc, list, b"Font").as_dict().ok()?;
                    resolve(doc, group.get(name).ok()?).as_dict().ok()
                });
            }
            ("Td" | "TD", Some([x, y])) => at = (at.0 + x * scale, at.1 + y * scale),
            ("Tm", Some([a, 0.0, 0.0, d, x, y])) if *a > 0.0 && a == d => {
                (at, scale) = ((*x, *y), *a);
            }
            ("Tj", _) => {
                let [Object::String(bytes, _)] = &operands[..] else {
                    return None;
                };
                let font = state.font?;
                let encoding = font.get_font_encoding_with_limit(doc, LARGEST_PART).ok()?;
                let text = Document::decode_text(&encoding, bytes).ok()?;
                if plain(&text).is_empty() {
                    continue;
                }
                let size = state.size * scale;
                let end = at.0 + width(doc, font, bytes) * size;
                let Window {
                    left,
                    bottom,
                    right,
                    top,
                } = state.window;
                // A second piece could be anywhere, also over the first.
                if !plain(&shown).is_empty()
                    || state.is_white
                    || size < 2.0
                    || at.0 < left - 0.5
                    || end > right + 0.5
                    || at.1 < bottom - size * 0.25
                    || at.1 + size * 0.7 > top + 0.5
                {
                    return None;
                }
                shown = text;
            }
            ("g", Some(parts @ [_])) | ("rg", Some(parts @ [_, _, _])) => {
                state.is_white = parts.iter().all(|part| *part > 0.85);
            }
            ("k", Some(parts @ [_, _, _, _])) => {
                state.is_white = parts.iter().all(|part| *part < 0.15);
            }
            ("re", Some([x, y, width, height])) => path.push([*x, *y, *width, *height]),
            ("m" | "l" | "h", _) => has_lines = true,
            ("W" | "W*", _) => is_window = true,
            ("n" | "f" | "F" | "f*" | "S" | "s" | "B" | "B*" | "b" | "b*", _) => {
                if is_window {
                    let ([[x, y, width, height]], false) = (&path[..], has_lines) else {
                        return None;
                    };
                    let window = &mut state.window;
                    window.left = window.left.max(x.min(x + width));
                    window.right = window.right.min(x.max(x + width));
                    window.bottom = window.bottom.max(y.min(y + height));
                    window.top = window.top.min(y.max(y + height));
                }
                // It would cover the text.
                if operator != "n" && !plain(&shown).is_empty() {
                    return None;
                }
                path.clear();
                (is_window, has_lines) = (false, false);
            }
            ("cm", Some([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]))
            | ("Tr" | "Tc" | "Tw", Some([0.0]))
            | (
                "ET" | "TL" | "G" | "RG" | "K" | "w" | "J" | "j" | "M" | "d" | "i" | "BMC" | "BDC"
                | "EMC",
                _,
            ) => {}
            // Transparency, other drawings, shapes that could be letters, hidden text and so on.
            _ => return None,
        }
    }
    Some(shown)
}

/// The width of a text at size 1, by the font. A guess that is rather wide for the fonts that
/// readers bring along, which need not say it.
fn width(doc: &Document, font: &Dictionary, text: &[u8]) -> f64 {
    let first = lookup(doc, font, b"FirstChar").as_i64().unwrap_or(0);
    let widths = lookup(doc, font, b"Widths").as_array().ok();
    text.iter()
        .map(|code| {
            let place = usize::try_from(i64::from(*code) - first).ok();
            place
                .and_then(|place| resolve(doc, widths?.get(place)?).as_float_f64().ok())
                .map_or(0.6, |width| width / 1000.0)
        })
        .sum()
}
