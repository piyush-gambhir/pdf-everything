//! Watermarks and page numbers.

use std::collections::HashMap;

use lopdf::{Dictionary, Object, ObjectId};

use crate::error::Result;
use crate::fonts::{FontFiles, Kind, Pen, Shown, without_controls};
use crate::ops::{Color, Ops, sin_cos};
use crate::options::{Across, Down, NumberFormat, PageNumbers, Position, Watermark, selected};
use crate::pdf::{self, Frame, Pdf, View, number};

/// The distance of a watermark from the edge it is at.
const WATERMARK_MARGIN: f64 = 40.0;

pub fn watermark(file: &[u8], options: &Watermark, fonts: &mut FontFiles) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let mut pen = Pen::new(fonts, true);
    let text = without_controls(&options.text.replace(['\n', '\r', '\t'], " "));
    let measured = pen.measure(&text)?;
    let size = options.font_size;
    let width = measured.width(0, measured.chars.len(), size);
    let shown = pen.show(&mut pdf.doc, measured.kind, &text, size)?;

    let mut state = Dictionary::new();
    state.set("Type", "ExtGState");
    state.set("ca", number(options.opacity));
    let mut stamps = Stamps::new(&mut pdf);
    for index in selected(options.pages.as_ref(), pdf.pages.len()) {
        let page = pdf.pages[index];
        let view = pdf.view(page)?;
        let area = view.size();
        let (x, y) = if options.position == (Down::Middle, Across::Center) {
            // The text turns around its start, so that is where the middle has to come from.
            let (sin, cos) = sin_cos(options.rotation);
            let (right, up) = (width / 2.0, visible_height(measured.kind, size) / 2.0);
            (
                area.0 / 2.0 - (right * cos - up * sin),
                area.1 / 2.0 - (right * sin + up * cos),
            )
        } else {
            let height = Pen::height(measured.kind, size);
            anchor(options.position, area, width, height, WATERMARK_MARGIN)
        };
        stamps.put(
            &mut pdf,
            &mut pen,
            page,
            &Stamp {
                shown: &shown,
                kind: measured.kind,
                size,
                at: (x, y),
                view,
                rotation: options.rotation,
                color: Color::Rgb(0.5, 0.5, 0.5),
                state: Some(&state),
            },
        )?;
    }
    pen.finish(&mut pdf.doc)?;
    pdf.save()
}

/// The height of capital letters, which is what the eye centres.
fn visible_height(kind: Kind, size: f64) -> f64 {
    match kind {
        Kind::Standard => Pen::ascent(kind, size),
        Kind::Brought => 0.714 * size,
    }
}

pub fn page_numbers(file: &[u8], options: &PageNumbers, fonts: &mut FontFiles) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let mut pen = Pen::new(fonts, false);
    let size = options.font_size;
    let pages = selected(options.pages.as_ref(), pdf.pages.len());
    let mut stamps = Stamps::new(&mut pdf);
    for (count, index) in pages.iter().enumerate() {
        let page = pdf.pages[*index];
        let number = options.start.saturating_add(count as u64);
        let label = label(options.format, number, pages.len());
        let measured = pen.measure(&label)?;
        let width = measured.width(0, measured.chars.len(), size);
        let shown = pen.show(&mut pdf.doc, measured.kind, &label, size)?;
        let view = pdf.view(page)?;
        let height = Pen::height(measured.kind, size);
        stamps.put(
            &mut pdf,
            &mut pen,
            page,
            &Stamp {
                shown: &shown,
                kind: measured.kind,
                size,
                at: anchor(options.position, view.size(), width, height, options.margin),
                view,
                rotation: 0.0,
                color: Color::Rgb(0.2, 0.2, 0.2),
                state: None,
            },
        )?;
    }
    pdf.save()
}

fn label(format: NumberFormat, number: u64, total: usize) -> String {
    match format {
        NumberFormat::N => number.to_string(),
        NumberFormat::NOfM => format!("{number} / {total}"),
        NumberFormat::PageN => format!("Page {number}"),
        NumberFormat::PageNOfM => format!("Page {number} of {total}"),
    }
}

/// Where a text starts on the page as it is seen, counted from its bottom left.
fn anchor(
    (down, across): Position,
    (area_width, area_height): (f64, f64),
    width: f64,
    height: f64,
    margin: f64,
) -> (f64, f64) {
    let x = match across {
        Across::Left => margin,
        Across::Center => (area_width - width) / 2.0,
        Across::Right => area_width - width - margin,
    };
    let y = match down {
        Down::Bottom => margin,
        Down::Middle => (area_height - height) / 2.0,
        Down::Top => area_height - height - margin,
    };
    (x, y)
}

struct Stamp<'a> {
    shown: &'a Shown,
    kind: Kind,
    size: f64,
    at: (f64, f64),
    view: View,
    rotation: f64,
    color: Color,
    state: Option<&'a Dictionary>,
}

/// Puts text on pages. Pages of one size share the instructions for it.
struct Stamps {
    frame: Frame,
    drawn: HashMap<Vec<u8>, ObjectId>,
}

impl Stamps {
    fn new(pdf: &mut Pdf) -> Self {
        Self {
            frame: Frame::new(&mut pdf.doc),
            drawn: HashMap::new(),
        }
    }

    fn put(&mut self, pdf: &mut Pdf, pen: &mut Pen, page: ObjectId, stamp: &Stamp) -> Result<()> {
        let mut entries: Vec<(&str, &str, Object)> = Vec::new();
        match stamp.kind {
            Kind::Standard => {
                entries.push(("Font", "Stamp", pen.standard(&mut pdf.doc).into()));
            }
            Kind::Brought => entries.extend(
                stamp
                    .shown
                    .fonts
                    .iter()
                    .map(|(name, id)| ("Font", name.as_str(), Object::Reference(*id))),
            ),
        }
        let fonts = entries.len();
        entries.extend(
            stamp
                .state
                .map(|state| ("ExtGState", "Stamp", Object::from(state.clone()))),
        );
        let names = pdf.add_resources(page, entries);

        let mut ops = Ops::new();
        ops.save();
        if let Some(state) = names.get(fonts) {
            ops.raw(&format!("/{state} gs"));
        }
        let matrix = stamp.view.matrix();
        if matrix != [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
            ops.matrix(matrix);
        }
        ops.raw("BT").fill(stamp.color);
        if stamp.kind == Kind::Standard {
            ops.raw(&format!("/{} {} Tf", names[0], stamp.size));
        }
        let (sin, cos) = sin_cos(stamp.rotation);
        ops.op(&[cos, sin, -sin, cos, stamp.at.0, stamp.at.1], "Tm");
        let mut text = stamp.shown.ops.clone();
        for ((name, _), new) in stamp.shown.fonts.iter().zip(&names) {
            text = text.replace(&format!("/{name} "), &format!("/{new} "));
        }
        ops.raw(&text).raw("ET").restore();

        let ops = ops.into_bytes();
        let drawing = if let Some(id) = self.drawn.get(&ops) {
            *id
        } else {
            let stream = pdf::stream(Dictionary::new(), &ops)?;
            let id = pdf.doc.add_object(stream);
            self.drawn.insert(ops, id);
            id
        };
        pdf.surround(page, &self.frame, None, Some(drawing));
        Ok(())
    }
}
