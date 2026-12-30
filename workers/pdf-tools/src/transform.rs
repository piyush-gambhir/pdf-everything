//! Operations on the paper: rotate, crop, resize and convert. And the document's description.

use std::collections::{HashMap, HashSet};

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use crate::error::{Error, Result};
use crate::ops::Ops;
use crate::options::{Convert, Crop, PageRange, Resize, Rotate, selected};
use crate::pdf::{self, Frame, Pdf, Rect, number, numbers};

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

/// Shows less of each page. What is cut off is hidden, not removed: any editor can show it again.
pub fn crop(file: &[u8], options: &Crop) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    for index in selected(options.pages.as_ref(), pdf.pages.len()) {
        let page = pdf.pages[index];
        let view = pdf.view(page)?;
        let (width, height) = view.size();
        // Something has to stay, and nothing may show that did not before.
        let left = options.left.min(width - 1.0).max(0.0);
        let bottom = options.bottom.min(height - 1.0).max(0.0);
        let area = view.place(Rect {
            x: left,
            y: bottom,
            width: (width - left - options.right).max(width.min(1.0)),
            height: (height - bottom - options.top).max(height.min(1.0)),
        });
        pdf.set_rect(page, "CropBox", area);
    }
    pdf.save()
}

pub fn resize(file: &[u8], options: &Resize) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let frame = Frame::new(&mut pdf.doc);
    let mut scales = HashMap::new();
    for page in pages_of(&pdf, options.pages.as_ref()) {
        let paper = pdf.media_box(page);
        let scale = Scale {
            factor: options.scale,
            x: paper.x,
            y: paper.y,
        };
        pdf.set_rect(page, "MediaBox", scale.rect(paper));
        for name in BOXES {
            if let Some(area) = pdf.rect(page, name.as_bytes()) {
                pdf.set_rect(page, name, scale.rect(area));
            }
        }
        scale.page(&mut pdf, page, &frame, None)?;
        scales.insert(page, scale);
    }
    move_destinations(&mut pdf.doc, &scales);
    pdf.save()
}

/// Puts the visible part of each page on paper of another size, at the corner where it was.
pub fn convert(file: &[u8], options: &Convert) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let frame = Frame::new(&mut pdf.doc);
    pdf.number_annotations();
    let mut scales = HashMap::new();
    for page in pages_of(&pdf, options.pages.as_ref()) {
        let view = pdf.view(page)?;
        let area = view.area;
        // The size is for the page as it is seen, so paper that is turned has it turned.
        let (width, height) = if view.is_sideways() {
            (options.size.1, options.size.0)
        } else {
            options.size
        };
        let factor = if options.scale {
            (width / area.width.max(1.0)).min(height / area.height.max(1.0))
        } else {
            1.0
        };
        let scale = Scale {
            factor,
            x: area.x,
            y: area.y,
        };
        let paper = Rect {
            width,
            height,
            ..area
        };
        pdf.set_rect(page, "MediaBox", paper);
        for name in BOXES {
            if pdf.rect(page, name.as_bytes()).is_some() {
                pdf.set_rect(page, name, paper);
            }
        }
        let shown = Rect {
            width: width / factor,
            height: height / factor,
            ..area
        };
        hide_outside(&mut pdf, page, area, shown)?;
        scale.page(&mut pdf, page, &frame, Some(area))?;
        scales.insert(page, scale);
    }
    move_destinations(&mut pdf.doc, &scales);
    pdf.save()
}

const BOXES: [&str; 4] = ["CropBox", "BleedBox", "TrimBox", "ArtBox"];

/// Annotations beside the visible part would show on larger paper.
/// `shown` is what the new paper shows, in the measure of the old.
fn hide_outside(pdf: &mut Pdf, page: ObjectId, area: Rect, shown: Rect) -> Result<()> {
    const HIDDEN: i64 = 1 << 1;
    const PRINT: i64 = 1 << 2;
    const NO_VIEW: i64 = 1 << 5;
    for id in pdf.annotations(page) {
        let flags = pdf.entry(id, b"F").as_i64().unwrap_or(0);
        let kind = pdf.entry(id, b"Subtype").as_name().unwrap_or_default();
        let is_never_seen = flags & HIDDEN != 0 || (flags & NO_VIEW != 0 && flags & PRINT == 0);
        // Readers place the window of a comment themselves.
        if is_never_seen || kind == b"Popup" {
            continue;
        }
        let Some(place) = pdf.rect(id, b"Rect") else {
            continue;
        };
        // How far it reaches over each edge. Less than this is an error of the calculation.
        let over = |edge: Rect| {
            [
                edge.x - place.x,
                edge.y - place.y,
                place.x + place.width - edge.x - edge.width,
                place.y + place.height - edge.y - edge.height,
            ]
            .map(|over| if over > 1e-6 { over } else { 0.0 })
        };
        let hidden = over(area);
        let still_hidden = over(shown);
        if hidden
            .iter()
            .zip(still_hidden)
            .all(|(before, after)| *before <= after + 1e-6)
        {
            continue;
        }
        let is_outside = hidden[0] >= place.width && hidden[0] > 0.0
            || hidden[1] >= place.height && hidden[1] > 0.0
            || hidden[2] >= place.width && hidden[2] > 0.0
            || hidden[3] >= place.height && hidden[3] > 0.0;
        if is_outside {
            pdf.dict_mut(id).set("F", flags | HIDDEN);
            continue;
        }
        // A link without a look has only its place.
        let inside = place.within(area);
        match inside {
            Some(inside) if kind == b"Link" && pdf.entry(id, b"AP").is_null() => {
                pdf.set_rect(id, "Rect", inside);
                pdf.dict_mut(id).remove(b"QuadPoints");
            }
            _ => {
                return Err(Error::invalid(
                    "A comment, stamp or form field reaches over the edge of the visible page. On other paper its hidden part would show.",
                ));
            }
        }
    }
    Ok(())
}

/// The pages an operation is for, each once: a document can list one page several times.
fn pages_of(pdf: &Pdf, pages: Option<&PageRange>) -> Vec<ObjectId> {
    let mut seen = HashSet::new();
    selected(pages, pdf.pages.len())
        .into_iter()
        .map(|index| pdf.pages[index])
        .filter(|page| seen.insert(*page))
        .collect()
}

/// Links, bookmarks and names lead to places on pages, which move with what is there. Each place
/// is a list of the page, a kind and numbers, wherever it is written.
fn move_destinations(doc: &mut Document, scales: &HashMap<ObjectId, Scale>) {
    let scales: HashMap<ObjectId, Scale> = scales
        .iter()
        .filter(|(_, scale)| scale.factor != 1.0)
        .map(|(page, scale)| (*page, *scale))
        .collect();
    if scales.is_empty() {
        return;
    }
    // A number can be an object of its own.
    let numbers: HashMap<ObjectId, f64> = doc
        .objects
        .iter()
        .filter_map(|(id, object)| Some((*id, object.as_float_f64().ok()?)))
        .collect();
    for object in doc.objects.values_mut() {
        move_places(object, &scales, &numbers);
    }
}

fn move_places(
    object: &mut Object,
    scales: &HashMap<ObjectId, Scale>,
    numbers: &HashMap<ObjectId, f64>,
) {
    let items = match object {
        Object::Array(items) => items,
        Object::Dictionary(dict) | Object::Stream(Stream { dict, .. }) => {
            for (_, value) in dict.iter_mut() {
                move_places(value, scales, numbers);
            }
            return;
        }
        _ => return,
    };
    if let [Object::Reference(page), Object::Name(kind), places @ ..] = &mut items[..]
        && let Some(scale) = scales.get(page)
    {
        // Which of the numbers are from the left, and which from the bottom.
        let across: &[bool] = match &kind[..] {
            b"XYZ" => &[true, false],
            b"FitH" | b"FitBH" => &[false],
            b"FitV" | b"FitBV" => &[true],
            b"FitR" => &[true, false, true, false],
            _ => &[],
        };
        for (place, is_across) in places.iter_mut().zip(across) {
            let given = match &*place {
                Object::Reference(id) => numbers.get(id).copied(),
                place => place.as_float_f64().ok(),
            };
            // One that is left out keeps what the reader shows.
            if let Some(given) = given {
                let (x, y) = scale.point(given, given);
                *place = number(if *is_across { x } else { y });
            }
        }
        return;
    }
    for item in items {
        move_places(item, scales, numbers);
    }
}

/// Makes everything larger or smaller around one point, which stays where it is.
#[derive(Clone, Copy)]
struct Scale {
    factor: f64,
    x: f64,
    y: f64,
}

impl Scale {
    fn point(self, x: f64, y: f64) -> (f64, f64) {
        (
            self.x + (x - self.x) * self.factor,
            self.y + (y - self.y) * self.factor,
        )
    }

    fn rect(self, rect: Rect) -> Rect {
        let (x, y) = self.point(rect.x, rect.y);
        Rect {
            x,
            y,
            width: rect.width * self.factor,
            height: rect.height * self.factor,
        }
    }

    /// Scales what a page shows and its annotations. `inside` hides what is drawn elsewhere.
    fn page(
        self,
        pdf: &mut Pdf,
        page: ObjectId,
        frame: &Frame,
        inside: Option<Rect>,
    ) -> Result<()> {
        let mut ops = Ops::new();
        ops.save();
        let (x, y) = self.point(0.0, 0.0);
        if self.factor != 1.0 {
            ops.matrix([self.factor, 0.0, 0.0, self.factor, x, y]);
        }
        if let Some(area) = inside {
            ops.op(&[area.x, area.y, area.width, area.height], "re")
                .raw("W")
                .raw("n");
        }
        let before = pdf
            .doc
            .add_object(Stream::new(Dictionary::new(), ops.into_bytes()));
        pdf.surround(page, frame, Some(before), Some(frame.restore));
        if self.factor != 1.0 {
            let annotations: HashSet<ObjectId> = pdf.annotations(page).into_iter().collect();
            for id in annotations {
                self.annotation(pdf, id)?;
            }
        }
        Ok(())
    }

    /// Scales what an annotation says about places on the page.
    fn annotation(self, pdf: &mut Pdf, id: ObjectId) -> Result<()> {
        const POINTS: [&str; 7] = [
            "CL",
            "Vertices",
            "QuadPoints",
            "L",
            "Rect",
            "InkList",
            "Path",
        ];
        for name in POINTS {
            let points = pdf.entry(id, name.as_bytes());
            if points.as_array().is_ok() {
                let points = self.points(pdf, points, 0, 0)?;
                pdf.dict_mut(id).set(name, points);
            }
        }
        // Distances from the edges, not places.
        if let Ok(insets) = pdf.entry(id, b"RD").as_array() {
            let insets: Vec<f64> = insets
                .iter()
                .filter_map(|inset| pdf.resolve(inset).as_float_f64().ok())
                .map(|inset| inset * self.factor)
                .collect();
            pdf.dict_mut(id).set("RD", numbers(insets));
        }
        Ok(())
    }

    /// Lists of x and y in turn, and lists of such lists.
    fn points(self, pdf: &Pdf, object: &Object, index: usize, depth: usize) -> Result<Object> {
        Ok(match pdf.resolve(object) {
            Object::Array(_) if depth > 2 => {
                return Err(Error::invalid(
                    "The points of a drawing in a comment have no end.",
                ));
            }
            Object::Array(items) => Object::Array(
                items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| self.points(pdf, item, index, depth + 1))
                    .collect::<Result<_>>()?,
            ),
            other => other.as_float_f64().map_or_else(
                |_| other.clone(),
                |value| {
                    let (x, y) = self.point(value, value);
                    number(if index.is_multiple_of(2) { x } else { y })
                },
            ),
        })
    }
}

pub fn metadata(file: &[u8], entries: &[(String, String)]) -> Result<Vec<u8>> {
    let mut pdf = Pdf::load(file)?;
    let info = pdf::info(&mut pdf.doc);
    let mut old = Vec::new();
    for (key, text) in entries {
        if let Some(value) = info.get(key.as_bytes()).ok().and_then(pdf::text)
            && value != *text
            && !value.trim().is_empty()
        {
            old.push(value);
        }
        info.set(key.as_str(), lopdf::text_string(text));
    }
    let packet = pdf
        .doc
        .catalog()
        .and_then(|catalog| catalog.get(b"Metadata"))
        .and_then(Object::as_reference)
        .ok();
    if let Some(id) = packet
        && let Some(Object::Stream(stream)) = pdf.doc.objects.get(&id)
        && !entries.is_empty()
    {
        let mut dict = stream.dict.clone();
        let text = pdf::unpack(&pdf.doc, stream)
            .and_then(|text| String::from_utf8(text).ok())
            .and_then(|text| without_entries(&text, entries, &old));
        match text {
            Some(text) => {
                dict.remove(b"Filter");
                dict.remove(b"DecodeParms");
                let stream = Stream::new(dict, text.into_bytes());
                pdf.doc.objects.insert(id, stream.into());
            }
            None => {
                if let Ok(catalog) = pdf.doc.catalog_mut() {
                    catalog.remove(b"Metadata");
                }
            }
        }
    }
    pdf.save()
}

/// A PDF can say the same twice: in its information dictionary and as XML. Takes the entries that
/// change out of the XML. `None` when an old value would stay in it, or could.
fn without_entries(xml: &str, entries: &[(String, String)], old: &[String]) -> Option<String> {
    const SPACES: [(&str, &str); 3] = [
        ("dc", "http://purl.org/dc/elements/1.1/"),
        ("pdf", "http://ns.adobe.com/pdf/1.3/"),
        ("xmp", "http://ns.adobe.com/xap/1.0/"),
    ];
    // Other prefixes for these are allowed, and nobody uses them.
    for (prefix, address) in SPACES {
        for (at, _) in xml.match_indices(address) {
            let named = xml[..at]
                .strip_suffix(['"', '\''])
                .and_then(|before| before.trim_end().strip_suffix('='))
                .is_some_and(|before| before.trim_end().ends_with(&format!("xmlns:{prefix}")));
            if !named {
                return None;
            }
        }
    }
    let mut xml = xml.to_owned();
    for (key, _) in entries {
        let names: &[&str] = match key.as_str() {
            "Title" => &["dc:title"],
            "Author" => &["dc:creator"],
            "Subject" => &["dc:description"],
            "Keywords" => &["pdf:Keywords", "dc:subject"],
            "Producer" => &["pdf:Producer"],
            "Creator" => &["xmp:CreatorTool"],
            _ => &[],
        };
        for name in names {
            while let Some(range) = find_entry(&xml, name).ok()? {
                xml.replace_range(range, "");
            }
        }
    }
    let plain = |text: &str| {
        text.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&")
    };
    let rest = plain(&xml);
    (!old.iter().any(|value| rest.contains(value.as_str()))).then_some(xml)
}

/// Where an entry stands in XML, as an element or as an attribute. An error when the XML cannot
/// be read.
fn find_entry(xml: &str, name: &str) -> std::result::Result<Option<std::ops::Range<usize>>, ()> {
    let ends_name =
        |rest: &str| rest.starts_with(|next: char| next.is_whitespace() || "/>=".contains(next));
    for (at, _) in xml.match_indices(name) {
        let rest = &xml[at + name.len()..];
        if !ends_name(rest) {
            continue;
        }
        if xml[..at].ends_with('<') {
            let open = rest.find('>').ok_or(())?;
            if rest[..open].ends_with('/') {
                return Ok(Some(at - 1..at + name.len() + open + 1));
            }
            let end = format!("</{name}>");
            let close = rest.find(&end).ok_or(())?;
            return Ok(Some(at - 1..at + name.len() + close + end.len()));
        }
        if xml[..at].ends_with(char::is_whitespace) {
            let value = rest.trim_start().strip_prefix('=').ok_or(())?.trim_start();
            let quote = value
                .chars()
                .next()
                .filter(|quote| "'\"".contains(*quote))
                .ok_or(())?;
            let length = value[1..].find(quote).ok_or(())? + 2;
            let start = xml.len() - value.len();
            return Ok(Some(at..start + length));
        }
    }
    Ok(None)
}
