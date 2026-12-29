//! The look of a field: its box, and its value in the size, colour and alignment the form asks for.

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::layout::{Align, Bounds, Layout, boxes, one_line, paragraphs};
use super::{Field, Kind, choices, chosen, flags, form_default, is_sorted, on_state, value_of};
use crate::error::Result;
use crate::fonts::Pen;
use crate::ops::{Color, Ops};
use crate::pdf::{self, Pdf, Rect, lookup, number, numbers, text};

const MULTILINE: i64 = 1 << 12;
const PASSWORD: i64 = 1 << 13;
const FILE: i64 = 1 << 20;
const COMB: i64 = 1 << 24;

/// The bar behind a line of a list that is chosen.
const CHOSEN: Color = Color::Rgb(153.0 / 255.0, 193.0 / 255.0, 218.0 / 255.0);

pub struct Artist<'a> {
    pen: Pen<'a>,
}

/// What a widget says about its look.
struct Style {
    rect: Rect,
    /// As the text runs: with the sides swapped for a widget that is turned.
    width: f64,
    height: f64,
    rotation: i64,
    border_width: f64,
    border: Option<Color>,
    background: Option<Color>,
    /// The same, darker, for a button that is pressed.
    pressed: Option<Color>,
    color: Color,
    /// `None` when the size is left to us.
    size: Option<f64>,
}

impl Style {
    fn read(pdf: &Pdf, field: &Field, widget: ObjectId) -> Self {
        let rect = pdf.rect(widget, b"Rect").unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        });
        let look = pdf.entry(widget, b"MK").as_dict().ok();
        let color = |key: &[u8], scale: f64| {
            let parts: Vec<f64> = lookup(&pdf.doc, look?, key)
                .as_array()
                .ok()?
                .iter()
                .filter_map(|part| pdf.resolve(part).as_float_f64().ok())
                .collect();
            Color::new(&parts, scale)
        };
        let rotation = look
            .map(|look| lookup(&pdf.doc, look, b"R"))
            .and_then(|angle| angle.as_i64().ok())
            .map_or(0, |angle| match angle.rem_euclid(360) {
                angle @ (90 | 180 | 270) => angle,
                _ => 0,
            });
        let border_width = pdf.entry(widget, b"BS").as_dict().map_or(0.0, |border| {
            lookup(&pdf.doc, border, b"W").as_float_f64().unwrap_or(1.0)
        });
        // The nearest that says something: the widget, the field and its groups, the form.
        let sources = [
            pdf.entry(widget, b"DA"),
            value_of(pdf, field.id, b"DA"),
            form_default(pdf, b"DA"),
        ]
        .map(|source| text(source).unwrap_or_default());
        let (width, height) = if rotation == 90 || rotation == 270 {
            (rect.height, rect.width)
        } else {
            (rect.width, rect.height)
        };
        Self {
            rect,
            width,
            height,
            rotation,
            border_width,
            border: color(b"BC", 1.0),
            background: color(b"BG", 1.0),
            pressed: color(b"BG", 0.8),
            color: sources
                .iter()
                .find_map(|source| default_color(source))
                .unwrap_or(Color::BLACK),
            size: sources
                .iter()
                .find_map(|source| default_size(source))
                .filter(|size| *size > 0.0),
        }
    }

    /// The rectangle through the middle of the border.
    fn outline(&self) -> [f64; 4] {
        [
            self.border_width / 2.0,
            self.border_width / 2.0,
            self.width - self.border_width,
            self.height - self.border_width,
        ]
    }

    fn inside(&self, padding: f64) -> Bounds {
        let edge = self.border_width + padding;
        Bounds {
            x: edge,
            y: edge,
            width: self.width - edge * 2.0,
            height: self.height - edge * 2.0,
        }
    }

    /// Turns the drawing the way the widget is turned.
    fn turn(&self, ops: &mut Ops) {
        let Rect { width, height, .. } = self.rect;
        let (x, y) = match self.rotation {
            90 => (width, 0.0),
            180 => (width, height),
            270 => (0.0, height),
            _ => (0.0, 0.0),
        };
        ops.translate(x, y).rotate(self.rotation as f64);
    }
}

/// The words of a default appearance such as `0 g /Helv 12 Tf`.
fn words(appearance: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for part in appearance.split(|char: char| char.is_ascii_whitespace() || char == '\0') {
        // A name can follow another word without a space.
        match part.find('/') {
            Some(at) if at > 0 => words.extend([&part[..at], &part[at..]]),
            _ => words.push(part),
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

fn default_size(appearance: &str) -> Option<f64> {
    let words = words(appearance);
    let at = words.iter().rposition(|word| *word == "Tf")?;
    words.get(at.checked_sub(1)?)?.parse().ok()
}

fn default_color(appearance: &str) -> Option<Color> {
    let words = words(appearance);
    let at = words
        .iter()
        .rposition(|word| matches!(*word, "g" | "rg" | "k"))?;
    let count = match words[at] {
        "g" => 1,
        "rg" => 3,
        _ => 4,
    };
    let parts: Vec<f64> = words[at.checked_sub(count)?..at]
        .iter()
        .map(|word| word.parse().ok())
        .collect::<Option<_>>()?;
    Color::new(&parts, 1.0)
}

impl<'a> Artist<'a> {
    pub fn new(pen: Pen<'a>) -> Self {
        Self { pen }
    }

    pub fn finish(self, doc: &mut Document) -> Result<()> {
        self.pen.finish(doc)
    }

    /// Gives a widget the look of what its field holds now.
    pub fn draw(&mut self, pdf: &mut Pdf, field: &Field, widget: ObjectId) -> Result<()> {
        let style = Style::read(pdf, field, widget);
        match field.kind {
            Kind::Text => {
                let (ops, fonts) = self.text(pdf, field, &style)?;
                Self::wear(pdf, widget, &style, vec![("N", ops, fonts)])
            }
            Kind::Dropdown => {
                let value = chosen(pdf, field).into_iter().next().unwrap_or_default();
                // The value of a choice can differ from what people see.
                let value = shown_choice(pdf, field, &value).unwrap_or(value);
                let layout = one_line(
                    &mut self.pen,
                    &value,
                    Align::Left,
                    style.size,
                    style.inside(1.0),
                )?;
                let (ops, fonts) = self.boxed(pdf, &style, &layout, 1.0, &[])?;
                Self::wear(pdf, widget, &style, vec![("N", ops, fonts)])
            }
            Kind::List => {
                let (ops, fonts) = self.list(pdf, field, &style)?;
                Self::wear(pdf, widget, &style, vec![("N", ops, fonts)])
            }
            Kind::Button => {
                let looks = self.button(pdf, &style, widget)?;
                Self::wear(pdf, widget, &style, looks)
            }
            Kind::CheckBox | Kind::Radio => {
                let state = match (on_state(pdf, widget), field.kind) {
                    (Some(state), _) => state,
                    (None, Kind::CheckBox) => b"Yes".to_vec(),
                    // Nothing says which choice this button stands for.
                    _ => return Ok(()),
                };
                let mut looks = Dictionary::new();
                for (key, color) in [("N", style.background), ("D", style.pressed)] {
                    let mut states = Dictionary::new();
                    for (name, filled) in [(&state[..], true), (b"Off", false)] {
                        let ops = if field.kind == Kind::Radio {
                            radio(&style, color, filled)
                        } else {
                            check_box(&style, color, filled)
                        };
                        states.set(name, look(&mut pdf.doc, &style, ops, None)?);
                    }
                    looks.set(key, states);
                }
                pdf.dict_mut(widget).set("AP", looks);
                Ok(())
            }
            Kind::Signature => Ok(()),
        }
    }

    fn wear(
        pdf: &mut Pdf,
        widget: ObjectId,
        style: &Style,
        looks: Vec<(&str, Ops, Dictionary)>,
    ) -> Result<()> {
        let mut all = Dictionary::new();
        for (key, ops, fonts) in looks {
            all.set(key, look(&mut pdf.doc, style, ops, Some(fonts))?);
        }
        pdf.dict_mut(widget).set("AP", all);
        Ok(())
    }

    fn text(&mut self, pdf: &mut Pdf, field: &Field, style: &Style) -> Result<(Ops, Dictionary)> {
        let flags = flags(pdf, field.id);
        let mut value = text(value_of(pdf, field.id, b"V")).unwrap_or_default();
        if flags & PASSWORD != 0 {
            value = "*".repeat(value.chars().count());
        }
        let own = value_of(pdf, field.id, b"Q");
        let quadding = if own.is_null() {
            form_default(pdf, b"Q")
        } else {
            own
        };
        let align = match quadding.as_i64() {
            Ok(1) => Align::Center,
            Ok(2) => Align::Right,
            _ => Align::Left,
        };
        let length = value_of(pdf, field.id, b"MaxLen").as_i64().ok();
        let pen = &mut self.pen;
        if flags & MULTILINE != 0 {
            let layout = paragraphs(pen, &value, align, style.size, style.inside(1.0))?;
            return self.boxed(pdf, style, &layout, 1.0, &[]);
        }
        if let Some(length) = length
            && length > 0
            && flags & COMB != 0
            && flags & (PASSWORD | FILE) == 0
        {
            let count = usize::try_from(length).unwrap_or(0);
            let layout = boxes(pen, &value, count, style.size, style.inside(0.0))?;
            return self.boxed(pdf, style, &layout, 0.0, &[]);
        }
        let layout = one_line(pen, &value, align, style.size, style.inside(1.0))?;
        self.boxed(pdf, style, &layout, 1.0, &[])
    }

    fn list(&mut self, pdf: &mut Pdf, field: &Field, style: &Style) -> Result<(Ops, Dictionary)> {
        let mut options = choices(pdf, field);
        if is_sorted(pdf, field) {
            options.sort();
        }
        let chosen = chosen(pdf, field);
        let layout = paragraphs(
            &mut self.pen,
            &options.join("\n"),
            Align::Left,
            style.size,
            style.inside(1.0),
        )?;
        let height = Pen::height(layout.kind, layout.size);
        let gap = height * 0.2;
        let [_, _, width, _] = style.outline();
        let bars: Vec<[f64; 4]> = layout
            .lines
            .iter()
            .filter(|line| chosen.contains(&line.text))
            .map(|line| {
                [
                    line.x - 1.0,
                    line.y - gap / 2.0,
                    width - style.border_width,
                    height + gap / 2.0,
                ]
            })
            .collect();
        self.boxed(pdf, style, &layout, 1.0, &bars)
    }

    /// A box with text in it, and bars behind some lines.
    fn boxed(
        &mut self,
        pdf: &mut Pdf,
        style: &Style,
        layout: &Layout,
        padding: f64,
        bars: &[[f64; 4]],
    ) -> Result<(Ops, Dictionary)> {
        let mut ops = Ops::new();
        let mut fonts = Dictionary::new();
        style.turn(&mut ops);
        ops.save();
        let outline = style.outline();
        ops.rectangle(outline, style.background, style.border, style.border_width);
        for bar in bars {
            ops.rectangle(*bar, Some(CHOSEN), None, 0.0);
        }
        let edge = style.border_width / 2.0 + padding;
        let [x, y, width, height] = outline;
        ops.clip([x + edge, y + edge, width - edge * 2.0, height - edge * 2.0]);
        ops.raw("/Tx BMC").save();
        self.lines(pdf, &mut ops, &mut fonts, style.color, layout)?;
        ops.restore().raw("EMC").restore();
        Ok((ops, fonts))
    }

    fn lines(
        &mut self,
        pdf: &mut Pdf,
        ops: &mut Ops,
        fonts: &mut Dictionary,
        color: Color,
        layout: &Layout,
    ) -> Result<()> {
        let name = self.pen.name();
        fonts.set(name, self.pen.standard(&mut pdf.doc));
        ops.raw("BT")
            .fill(color)
            .raw(&format!("/{name} {} Tf", layout.size));
        for line in &layout.lines {
            let shown = self
                .pen
                .show(&mut pdf.doc, layout.kind, &line.text, layout.size)?;
            ops.op(&[1.0, 0.0, 0.0, 1.0, line.x, line.y], "Tm")
                .raw(&shown.ops);
            for (name, id) in shown.fonts {
                fonts.set(name, id);
            }
        }
        ops.raw("ET");
        Ok(())
    }

    fn button(
        &mut self,
        pdf: &mut Pdf,
        style: &Style,
        widget: ObjectId,
    ) -> Result<Vec<(&'static str, Ops, Dictionary)>> {
        let caption = |key: &[u8]| {
            let look = pdf.entry(widget, b"MK").as_dict().ok()?;
            text(lookup(&pdf.doc, look, key))
        };
        let normal = caption(b"CA").unwrap_or_default();
        let pressed = caption(b"AC").unwrap_or_else(|| normal.clone());
        let bounds = style.inside(0.0);
        let mut layouts = Vec::new();
        for caption in [&normal, &pressed] {
            layouts.push(one_line(
                &mut self.pen,
                caption,
                Align::Center,
                style.size,
                bounds,
            )?);
        }
        let mut looks = Vec::new();
        for (key, background, layout) in [
            ("N", style.background, &layouts[0]),
            ("D", style.pressed, &layouts[1]),
        ] {
            let mut ops = Ops::new();
            let mut fonts = Dictionary::new();
            style.turn(&mut ops);
            ops.save();
            ops.rectangle(
                style.outline(),
                background,
                style.border,
                style.border_width,
            );
            self.lines(pdf, &mut ops, &mut fonts, style.color, layout)?;
            ops.restore();
            looks.push((key, ops, fonts));
        }
        Ok(looks)
    }
}

/// What people see for a value that a form gives another name inside.
fn shown_choice(pdf: &Pdf, field: &Field, value: &str) -> Option<String> {
    value_of(pdf, field.id, b"Opt")
        .as_array()
        .ok()?
        .iter()
        .filter_map(|option| pdf.resolve(option).as_array().ok())
        .find(|pair| {
            pair.first()
                .and_then(|inside| text(pdf.resolve(inside)))
                .is_some_and(|inside| inside == value)
        })
        .and_then(|pair| text(pdf.resolve(pair.get(1)?)))
}

fn check_box(style: &Style, color: Option<Color>, ticked: bool) -> Ops {
    let mut ops = Ops::new();
    style.turn(&mut ops);
    let outline = style.outline();
    let border = Some(style.border.unwrap_or(Color::BLACK));
    if ticked {
        ops.save();
    }
    ops.rectangle(outline, color, border, style.border_width);
    if ticked {
        let [_, _, width, height] = outline;
        ops.tick(
            (width / 2.0, height / 2.0),
            width.min(height) / 2.0,
            1.5,
            style.color,
        );
        ops.restore();
    }
    ops
}

fn radio(style: &Style, color: Option<Color>, chosen: bool) -> Ops {
    let mut ops = Ops::new();
    style.turn(&mut ops);
    let center = (style.width / 2.0, style.height / 2.0);
    let [_, _, width, height] = style.outline();
    let radius = width.min(height) / 2.0;
    let border = Some(style.border.unwrap_or(Color::BLACK));
    if chosen {
        ops.save();
    }
    ops.circle(center, radius, color, border, style.border_width);
    if chosen {
        ops.circle(center, radius * 0.45, Some(style.color), None, 0.0);
        ops.restore();
    }
    ops
}

/// A look as an object of the document.
fn look(
    doc: &mut Document,
    style: &Style,
    ops: Ops,
    fonts: Option<Dictionary>,
) -> Result<ObjectId> {
    let mut dict = Dictionary::new();
    dict.set("Type", "XObject");
    dict.set("Subtype", "Form");
    dict.set(
        "BBox",
        vec![
            number(0.0),
            number(0.0),
            number(style.rect.width),
            number(style.rect.height),
        ],
    );
    dict.set("Matrix", numbers([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
    if let Some(fonts) = fonts {
        let mut resources = Dictionary::new();
        resources.set("Font", Object::Dictionary(fonts));
        dict.set("Resources", resources);
    }
    let stream = pdf::stream(dict, &ops.into_bytes())?;
    Ok(doc.add_object(stream))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_default_appearances() {
        assert_eq!(default_size("0 g /Helv 12 Tf"), Some(12.0));
        assert_eq!(default_size("/F1 9 Tf 0 g/Helv 0 Tf"), Some(0.0));
        assert_eq!(default_size("0 g"), None);
        assert_eq!(
            default_color("0 g /Helv 12 Tf 1 0 .5 rg"),
            Some(Color::Rgb(1.0, 0.0, 0.5))
        );
        assert_eq!(default_color("0.2 g/Helv 0 Tf"), Some(Color::Gray(0.2)));
        assert_eq!(
            default_color("0 0 0 1 k"),
            Some(Color::Cmyk(0.0, 0.0, 0.0, 1.0))
        );
        assert_eq!(default_color("rg"), None);
    }
}
