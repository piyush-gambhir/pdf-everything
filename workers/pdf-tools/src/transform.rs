//! Operations on the paper: rotate, crop, resize and convert. And the document's description.

use std::collections::HashSet;

use lopdf::{Dictionary, Object, ObjectId, Stream};

use crate::error::Result;
use crate::ops::Ops;
use crate::options::{Convert, Crop, Resize, Rotate, selected};
use crate::pdf::{self, Frame, Pdf, Rect, number};

pub fn rotate(file: &[u8], options: &Rotate) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    for index in selected(options.pages.as_ref(), pdf.pages.len()) {
        let page = pdf.pages[index];
        let now = pdf
            .inherited(page, b"Rotate")
            .and_then(|angle| pdf.resolve(angle).as_float_f64().ok())
            .unwrap_or(0.0) as i64;
        pdf.dict_mut(page)
            .set("Rotate", now.saturating_add(options.angle) % 360);
    }
    pdf.save()
}

pub fn crop(file: &[u8], options: &Crop) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    for index in selected(options.pages.as_ref(), pdf.pages.len()) {
        let page = pdf.pages[index];
        let area = pdf.media_box(page);
        pdf.set_rect(
            page,
            "CropBox",
            Rect {
                x: options.left,
                y: options.bottom,
                width: (area.width - options.left - options.right).max(1.0),
                height: (area.height - options.top - options.bottom).max(1.0),
            },
        );
    }
    pdf.save()
}

pub fn resize(file: &[u8], options: &Resize) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let frame = Frame::new(&mut pdf.doc);
    for index in selected(options.pages.as_ref(), pdf.pages.len()) {
        let page = pdf.pages[index];
        let area = pdf.media_box(page);
        set_size(
            &mut pdf,
            page,
            area.width * options.scale,
            area.height * options.scale,
        );
        scale(&mut pdf, page, &frame, options.scale);
    }
    pdf.save()
}

pub fn convert(file: &[u8], options: &Convert) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let frame = Frame::new(&mut pdf.doc);
    let (width, height) = options.size;
    for index in selected(options.pages.as_ref(), pdf.pages.len()) {
        let page = pdf.pages[index];
        if options.scale {
            let area = pdf.media_box(page);
            let factor = (width / area.width.max(1.0)).min(height / area.height.max(1.0));
            scale(&mut pdf, page, &frame, factor);
        }
        set_size(&mut pdf, page, width, height);
    }
    pdf.save()
}

/// Changes the paper, and the other boxes of a page where they are the same as the paper.
fn set_size(pdf: &mut Pdf, page: ObjectId, width: f64, height: f64) {
    let old = pdf.media_box(page);
    let new = Rect {
        width,
        height,
        ..old
    };
    let same: Vec<&str> = ["CropBox", "BleedBox", "TrimBox", "ArtBox"]
        .into_iter()
        .filter(|name| pdf.rect(page, name.as_bytes()) == Some(old))
        .collect();
    pdf.set_rect(page, "MediaBox", new);
    for name in same {
        pdf.set_rect(page, name, new);
    }
}

fn scale(pdf: &mut Pdf, page: ObjectId, frame: &Frame, factor: f64) {
    let mut ops = Ops::new();
    ops.save().matrix([factor, 0.0, 0.0, factor, 0.0, 0.0]);
    let before = pdf
        .doc
        .add_object(Stream::new(Dictionary::new(), ops.into_bytes()));
    pdf.surround(page, frame, Some(before), Some(frame.restore));

    let annotations: HashSet<ObjectId> = pdf.annotations(page).into_iter().collect();
    for id in annotations {
        scale_annotation(pdf, id, factor);
    }
}

/// Scales what an annotation says about places on the page.
fn scale_annotation(pdf: &mut Pdf, id: ObjectId, factor: f64) {
    const PLACES: [&str; 7] = ["RD", "CL", "Vertices", "QuadPoints", "L", "Rect", "InkList"];
    fn scaled(pdf: &Pdf, object: &Object, factor: f64, depth: usize) -> Object {
        match pdf.resolve(object) {
            Object::Array(items) if depth < 3 => Object::Array(
                items
                    .iter()
                    .map(|item| scaled(pdf, item, factor, depth + 1))
                    .collect(),
            ),
            other => other
                .as_float_f64()
                .map_or_else(|_| other.clone(), |value| number(value * factor)),
        }
    }
    for name in PLACES {
        let place = pdf.entry(id, name.as_bytes());
        if place.as_array().is_ok() {
            let place = scaled(pdf, place, factor, 0);
            pdf.dict_mut(id).set(name, place);
        }
    }
}

pub fn metadata(file: &[u8], entries: &[(String, String)]) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let info = pdf::info(&mut pdf.doc);
    for (key, text) in entries {
        info.set(key.as_str(), lopdf::text_string(text));
    }
    pdf.save()
}
