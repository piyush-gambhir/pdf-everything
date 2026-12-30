//! Puts pages of other sizes on the paper that was asked for, as Chromium does without
//! `preferCssPageSize`: the paper turns with the page, a smaller page lies in its middle, and a
//! larger one is made smaller until it fits.

use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

type Result<T> = std::result::Result<T, lopdf::Error>;

/// Where a page lies on its paper.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    paper: (f32, f32),
    page: (f32, f32),
    scale: f32,
    left: f32,
    bottom: f32,
}

/// Sizes closer than this are the same paper, which Chromium counts in whole points.
const SAME: f32 = 1.5;

impl Place {
    /// `own` is the size the document gives the page, `page` the one in the PDF, which is rounded.
    fn of(own: (f32, f32), page: (f32, f32), paper: (f32, f32)) -> Option<Self> {
        let paper = if (own.0 > own.1) == (paper.0 > paper.1) {
            paper
        } else {
            (paper.1, paper.0)
        };
        if (own.0 - paper.0).abs() < SAME && (own.1 - paper.1).abs() < SAME {
            return None;
        }
        let scale = (paper.0 / own.0).min(paper.1 / own.1).min(1.0);
        // Chromium puts the corner on a whole CSS pixel, counted from the top left.
        let whole = |points: f32| (points / 0.75).round() * 0.75;
        let top = whole((paper.1 - own.1 * scale) / 2.0);
        Some(Self {
            paper,
            page,
            scale,
            left: whole((paper.0 - own.0 * scale) / 2.0),
            bottom: paper.1 - page.1 * scale - top,
        })
    }

    fn point(self, x: f32, y: f32) -> (f32, f32) {
        (x * self.scale + self.left, y * self.scale + self.bottom)
    }

    fn move_pairs(self, values: &mut [Object]) {
        for [left, top] in values.as_chunks_mut().0 {
            if let (Ok(x), Ok(y)) = (left.as_float(), top.as_float()) {
                let (x, y) = self.point(x, y);
                *left = x.into();
                *top = y.into();
            }
        }
    }
}

fn page_size(document: &Document, page: ObjectId) -> Option<(f32, f32)> {
    let found = document.get_dictionary(page).ok()?.get(b"MediaBox").ok()?;
    let (_, found) = document.dereference(found).ok()?;
    let sides: Vec<f32> = found
        .as_array()
        .ok()?
        .iter()
        .filter_map(|side| side.as_float().ok())
        .collect();
    (sides.len() == 4).then(|| (sides[2] - sides[0], sides[3] - sides[1]))
}

fn place_contents(document: &mut Document, page: ObjectId, place: Place) -> Result<()> {
    let before = format!(
        "q {s} 0 0 {s} {x} {y} cm 0 0 {w} {h} re W n\n",
        s = place.scale,
        x = place.left,
        y = place.bottom,
        w = place.page.0,
        h = place.page.1
    );
    let start = document.add_object(Stream::new(Dictionary::new(), before.into_bytes()));
    let end = document.add_object(Stream::new(Dictionary::new(), b"\nQ".to_vec()));
    let dictionary = document.get_dictionary(page)?;
    let own = match dictionary.get(b"Contents") {
        Ok(Object::Array(parts)) => parts.clone(),
        Ok(part) => vec![part.clone()],
        Err(_) => Vec::new(),
    };
    let contents: Vec<Object> = [Object::Reference(start)]
        .into_iter()
        .chain(own)
        .chain([Object::Reference(end)])
        .collect();
    let dictionary = document.get_dictionary_mut(page)?;
    dictionary.set("Contents", contents);
    for name in ["CropBox", "BleedBox", "TrimBox", "ArtBox"] {
        dictionary.remove(name.as_bytes());
    }
    dictionary.set(
        "MediaBox",
        vec![
            0.into(),
            0.into(),
            place.paper.0.into(),
            place.paper.1.into(),
        ],
    );
    Ok(())
}

/// Moves the places that links and bookmarks lead to: `[page /XYZ left top zoom]`.
fn move_targets(object: &mut Object, places: &BTreeMap<ObjectId, Place>) {
    match object {
        Object::Array(parts) => {
            if let [Object::Reference(page), Object::Name(kind), left, top, ..] =
                parts.as_mut_slice()
                && kind == b"XYZ"
                && let Some(place) = places.get(page)
            {
                let (x, y) = place.point(
                    left.as_float().unwrap_or(0.0),
                    top.as_float().unwrap_or(0.0),
                );
                if left.as_float().is_ok() {
                    *left = x.into();
                }
                if top.as_float().is_ok() {
                    *top = y.into();
                }
                return;
            }
            for part in parts {
                move_targets(part, places);
            }
        }
        Object::Dictionary(entries) => {
            for (_, entry) in entries.iter_mut() {
                move_targets(entry, places);
            }
        }
        _ => {}
    }
}

/// The PDF with every page on `paper`; as it was where all of them have that size already. `own`
/// is the size the document gives its pages: the PDF has it rounded.
pub fn put_on(pdf: Vec<u8>, own: (f32, f32), paper: (f32, f32)) -> Result<Vec<u8>> {
    let mut document = Document::load_mem(&pdf)?;
    let places: BTreeMap<ObjectId, Place> = document
        .get_pages()
        .into_values()
        .filter_map(|page| {
            let written = page_size(&document, page)?;
            let near = (written.0 - own.0).abs() < SAME && (written.1 - own.1).abs() < SAME;
            Some((
                page,
                Place::of(if near { own } else { written }, written, paper)?,
            ))
        })
        .collect();
    if places.is_empty() {
        return Ok(pdf);
    }
    let mut annotations = Vec::new();
    for (&page, &place) in &places {
        if let Ok(listed) = document.get_dictionary(page)?.get(b"Annots") {
            let (_, listed) = document.dereference(listed)?;
            annotations.extend(
                listed
                    .as_array()?
                    .iter()
                    .filter_map(|link| Some((link.as_reference().ok()?, place))),
            );
        }
        place_contents(&mut document, page, place)?;
    }
    for (annotation, place) in annotations {
        let dictionary = document.get_dictionary_mut(annotation)?;
        for key in [b"Rect".as_slice(), b"QuadPoints"] {
            if let Ok(Object::Array(values)) = dictionary.get_mut(key) {
                place.move_pairs(values);
            }
        }
    }
    for object in document.objects.values_mut() {
        move_targets(object, &places);
    }
    let mut output = Vec::with_capacity(pdf.len() + 1024);
    document.save_to(&mut output)?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_pages_as_chromium_does() {
        // Measured with Chromium 159: A5 on A4 and on Letter, 400 by 300 mm on A4.
        let a4 = (596.0, 842.0);
        assert_eq!(Place::of((595.28, 841.89), (595.28, 841.89), a4), None);
        assert_eq!(Place::of((841.89, 595.28), (841.89, 595.28), a4), None);
        let small = Place::of((419.53, 595.28), (419.53, 595.28), a4).unwrap();
        assert_eq!(
            (small.scale, small.left.round(), small.bottom.round()),
            (1.0, 89.0, 124.0)
        );
        let large = Place::of((1133.86, 850.39), (1133.86, 850.39), a4).unwrap();
        assert_eq!(large.paper, (842.0, 596.0));
        assert!((large.scale - 0.7009).abs() < 0.001);
        assert!((large.left - 24.0).abs() < 0.5 && large.bottom.abs() < 0.5);
    }
}
