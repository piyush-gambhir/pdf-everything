//! Reads a finished PDF back, as a viewer would draw it, and holds it against what the document
//! says. The engine tells where it put each element. In that place there must be the text of the
//! element, all of it and nothing else, visible: with a color that stands out, not cut by a clip or
//! the page, and not covered. The same goes for images. It uses another PDF reader than the one that
//! wrote the file.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use hayro_interpret::font::Glyph;
use hayro_interpret::hayro_cmap::BfString;
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache,
    InterpreterSettings, Paint, PathDrawMode, SoftMask, interpret_page,
};
use hayro_syntax::Pdf;
use hayro_syntax::content::ops::TypedInstruction;
use kurbo::{Affine, BezPath, Point, Rect, Shape};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use super::expect::{Marker, Node, Picture, Piece};

/// How much of a letter may lie outside, in points: rounding, and edges of the smoothing.
const SLACK: f64 = 0.75;
/// A color channel, from 0 to 1, that differs by less than this can hardly be told apart.
const STANDS_OUT: f32 = 0.12;
/// Parts that let more than this through can hardly be seen, and cover nothing.
const SEEN: f32 = 0.1;
/// More comparisons of letters with what is drawn over them than this are not worth the time.
const MOST_WORK: usize = 60_000_000;

/// A letter, or letters that share their glyphs.
#[derive(Clone, Debug)]
pub struct Letter {
    pub text: String,
    page: usize,
    /// Its middle in points from the top left of the page.
    middle: Point,
    /// Its outline on the page.
    place: Rect,
    visible: bool,
}

/// An image or a filled shape.
#[derive(Clone, Copy, Debug)]
struct Area {
    page: usize,
    place: Rect,
    /// Not cut by a clip or the page.
    whole: bool,
    /// Stands out from what is under it.
    visible: bool,
}

/// A PDF as a reader sees it.
#[derive(Debug, Default)]
pub struct Seen {
    /// The width and height of each page in points.
    pub sizes: Vec<(f32, f32)>,
    pub images: usize,
    /// The text that shows, in the order of drawing.
    pub text: String,
    letters: Vec<Letter>,
    rasters: Vec<Area>,
    shapes: Vec<Area>,
}

/// The boxes of the elements by page.
struct Places(Vec<Vec<Place>>);

struct Place {
    node: usize,
    depth: usize,
    rect: Rect,
}

impl Places {
    fn of(layout: &fagus::Layout, nodes: &[Node], pages: usize) -> Self {
        let mut places: Vec<Vec<Place>> = (0..=pages).map(|_| Vec::new()).collect();
        for (node, element) in layout.elements.iter().enumerate() {
            for one in &element.boxes {
                if let Some(places) = places.get_mut(one.page) {
                    let (x, y) = (f64::from(one.x), f64::from(one.y));
                    places.push(Place {
                        node,
                        depth: nodes[node].depth,
                        rect: Rect::new(x, y, x + f64::from(one.width), y + f64::from(one.height)),
                    });
                }
            }
        }
        Self(places)
    }

    /// The innermost element at a point.
    fn within(&self, page: usize, point: Point) -> Option<usize> {
        self.0[page]
            .iter()
            .filter(|place| place.rect.contains(point))
            .max_by_key(|place| place.depth)
            .map(|place| place.node)
    }
}

/// Where a letter stands: its page, and its middle and its bottom from the top.
type Spot = (usize, f64, f64);

/// Points from the bottom of a line to the middle of a letter in the next one, at least. A comma
/// hangs lower than its line by less.
const NEXT_LINE: f64 = 4.0;

/// How many lines of a text are on each page.
fn lines(spots: &[Spot]) -> Vec<usize> {
    let mut pages: Vec<(usize, usize, f64)> = Vec::new();
    for (page, middle, bottom) in spots {
        match pages.last_mut() {
            Some((last, count, end)) if last == page => {
                if *middle > *end + NEXT_LINE {
                    *count += 1;
                    *end = *bottom;
                } else {
                    *end = end.max(*bottom);
                }
            }
            _ => pages.push((*page, 1, *bottom)),
        }
    }
    pages.into_iter().map(|(_, count, _)| count).collect()
}

impl Seen {
    /// The text of each block, and where its letters are.
    fn blocks(
        &self,
        nodes: &[Node],
        layout: &fagus::Layout,
        blocks: &[usize],
    ) -> BTreeMap<usize, (String, Vec<Spot>)> {
        let places = Places::of(layout, nodes, self.sizes.len());
        let mut texts: BTreeMap<usize, (String, Vec<Spot>)> = BTreeMap::new();
        for letter in &self.letters {
            if plain(&letter.text, false).is_empty() {
                continue;
            }
            // What stands in the margin of a page has no lines to end.
            let Some(node) = places.within(letter.page, letter.middle) else {
                continue;
            };
            let first = layout.elements[node].boxes.first().map(|one| one.page);
            if nodes[node].repeats && first != Some(letter.page) {
                continue;
            }
            let (text, spots) = texts.entry(blocks[node]).or_default();
            text.push_str(&letter.text);
            let bottom = letter.middle.y + letter.place.height() / 2.0;
            spots.push((letter.page, letter.middle.y, bottom));
        }
        texts
    }

    /// Whether a page ends after the first line of a text or before its last one. Chromium keeps two
    /// together. The engine does not always (fagus 1.5.1).
    pub fn leaves_a_line_alone(
        &self,
        nodes: &[Node],
        layout: &fagus::Layout,
        blocks: &[usize],
    ) -> bool {
        self.blocks(nodes, layout, blocks)
            .iter()
            // The numbers of a list are no text of it.
            .filter(|(block, _)| !nodes[**block].is_list)
            .map(|(_, (_, spots))| lines(spots))
            .any(|lines| lines.len() > 1 && (lines[0] < 2 || lines[lines.len() - 1] < 2))
    }

    /// The blocks whose text has other lines in another PDF of the same document, each with a hash
    /// of that text and of the width it has. `None` where the two do not have the same text.
    pub fn other_lines(
        &self,
        layout: &fagus::Layout,
        other: (&Self, &fagus::Layout),
        nodes: &[Node],
        blocks: &[usize],
    ) -> Option<BTreeSet<(usize, String)>> {
        let ours = self.blocks(nodes, layout, blocks);
        let theirs = other.0.blocks(nodes, other.1, blocks);
        if ours.len() != theirs.len() {
            return None;
        }
        let mut found = BTreeSet::new();
        for (block, (text, spots)) in ours {
            let (same, others) = theirs.get(&block)?;
            if *same != text || others.len() != spots.len() {
                return None;
            }
            let down =
                |(first, next): (Spot, Spot)| (first.0 == next.0).then_some(next.1 - first.1);
            let pairs = |spots: &[Spot]| -> Vec<Option<f64>> {
                spots.windows(2).map(|two| down((two[0], two[1]))).collect()
            };
            let differs = pairs(&spots)
                .into_iter()
                .zip(pairs(others))
                .any(|pair| match pair {
                    (Some(a), Some(b)) => (a - b).abs() > 0.5,
                    // The end of a page is the end of a line too.
                    (Some(down), None) | (None, Some(down)) => down < 3.0,
                    (None, None) => false,
                });
            if differs {
                let boxes = &layout.elements[block].boxes;
                let width = boxes.first().map_or(0.0, |one| one.width);
                let sum = Sha256::digest(format!("{width:.1} {text}"));
                let hash = sum[..8].iter().map(|byte| format!("{byte:02x}")).collect();
                found.insert((block, hash));
            }
        }
        Some(found)
    }
}

/// Something painted on the page: `None` for a color that is not plain.
struct Painted {
    path: BezPath,
    bounds: Rect,
    color: Option<[f32; 3]>,
}

struct Drawn {
    page: usize,
    height: f64,
    letters: Vec<Letter>,
    /// The open marked parts: for those with text of their own, the letter they are.
    spans: Vec<Option<Option<usize>>>,
    /// The letters whose text the PDF gives beside them.
    beside: Vec<Option<usize>>,
    painted: Vec<Painted>,
    rasters: Vec<Area>,
    shapes: Vec<Area>,
    clips: Vec<Rect>,
    /// How visible the open groups are.
    groups: Vec<f32>,
    /// Something is drawn in a way that is not followed here.
    unclear: bool,
    bounds: HashMap<u128, Rect>,
    /// The last glyph and where it stands: a bold one can be the same drawn twice, side by side.
    last: Option<(u128, Point)>,
    work: usize,
}

fn plain_color(paint: &Paint<'_>) -> (Option<[f32; 3]>, f32) {
    match paint {
        Paint::Color(color) => {
            let [red, green, blue, alpha] = color.to_rgba().components();
            (Some([red, green, blue]), alpha)
        }
        Paint::Pattern(_) => (None, 1.0),
    }
}

fn apart(one: [f32; 3], other: [f32; 3]) -> bool {
    one.iter()
        .zip(other)
        .any(|(one, other)| (one - other).abs() >= STANDS_OUT)
}

fn grown(rect: Rect) -> Rect {
    rect.inflate(SLACK, SLACK)
}

fn holds(outer: Rect, inner: Rect) -> bool {
    inner.x0 >= outer.x0 && inner.y0 >= outer.y0 && inner.x1 <= outer.x1 && inner.y1 <= outer.y1
}

impl Drawn {
    fn clip(&self) -> Rect {
        *self.clips.last().expect("the page is the first clip")
    }

    fn alpha(&self) -> f32 {
        self.groups.iter().product()
    }

    fn down_from_top(&self, point: Point) -> Point {
        Point::new(point.x, self.height - point.y)
    }

    /// The color under a point: `None` where it is not plain.
    fn ground(&mut self, point: Point) -> Option<[f32; 3]> {
        self.work = self.work.saturating_sub(self.painted.len());
        self.painted
            .iter()
            .rev()
            .find(|one| one.bounds.contains(point) && one.path.contains(point))
            .map_or(Some([1.0; 3]), |one| one.color)
    }

    /// Notes what was painted, and hides the letters under it.
    fn paint(&mut self, path: BezPath, bounds: Rect, color: Option<[f32; 3]>, alpha: f32) {
        let bounds = bounds.intersect(self.clip());
        if alpha * self.alpha() < SEEN || bounds.area() <= 0.0 {
            return;
        }
        let page = self.page;
        self.work = self.work.saturating_sub(self.letters.len());
        // What lets half of the light through still shows the letters under it.
        let covers = alpha * self.alpha() >= 0.5;
        for at in (0..self.letters.len()).filter(|_| covers) {
            let letter = &self.letters[at];
            let middle = letter.place.center();
            // A line through a letter covers little of it.
            if letter.page == page
                && path.contains(middle)
                && bounds.intersect(letter.place).area() >= 0.5 * letter.place.area()
            {
                self.letters[at].visible = false;
            }
        }
        self.painted.push(Painted {
            path,
            bounds,
            color,
        });
    }

    fn area(&self, place: Rect, visible: bool) -> Area {
        let clip = grown(self.clip());
        Area {
            page: self.page,
            place: Rect::new(
                place.x0,
                self.height - place.y1,
                place.x1,
                self.height - place.y0,
            ),
            whole: holds(clip, place),
            visible: visible && self.alpha() >= SEEN,
        }
    }
}

impl<'a> Device<'a> for Drawn {
    fn set_soft_mask(&mut self, mask: Option<SoftMask<'a>>) {
        self.unclear |= mask.is_some();
    }

    fn set_blend_mode(&mut self, mode: BlendMode) {
        self.unclear |= mode != BlendMode::Normal;
    }

    fn draw_path(
        &mut self,
        path: &BezPath,
        transform: Affine,
        paint: &Paint<'a>,
        mode: &PathDrawMode,
    ) {
        let path = transform * path.clone();
        let bounds = path.bounding_box();
        let (color, alpha) = plain_color(paint);
        let ground = self.ground(bounds.center());
        let stands_out = alpha >= SEEN
            && match (color, ground) {
                (Some(color), Some(ground)) => apart(color, ground),
                _ => true,
            };
        let shape = self.area(bounds, stands_out);
        self.shapes.push(shape);
        if matches!(mode, PathDrawMode::Fill(_)) {
            let part = alpha * self.alpha();
            let mixed = color.zip(ground).map(|(color, ground)| {
                std::array::from_fn(|at| color[at] * part + ground[at] * (1.0 - part))
            });
            self.paint(path, bounds, if part > 0.99 { color } else { mixed }, alpha);
        }
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        let inside = self.clip().intersect(clip.path.bounding_box());
        self.clips.push(inside);
    }

    fn pop_clip_path(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
    }

    fn push_transparency_group(
        &mut self,
        opacity: f32,
        mask: Option<SoftMask<'a>>,
        mode: BlendMode,
    ) {
        self.unclear |= mask.is_some() || mode != BlendMode::Normal;
        self.groups.push(opacity);
    }

    fn pop_transparency_group(&mut self) {
        self.groups.pop();
    }

    fn draw_glyph(
        &mut self,
        glyph: &Glyph<'a>,
        transform: Affine,
        glyph_transform: Affine,
        paint: &Paint<'a>,
        mode: &GlyphDrawMode,
    ) {
        let transform = transform * glyph_transform;
        // A colored glyph has no outline: a spot above the start of its base line stands for it.
        let start = transform * Point::ZERO;
        let mut place = Rect::new(start.x, start.y, start.x + 2.0, start.y + 2.0);
        let mut empty = false;
        if let Glyph::Outline(outline) = glyph {
            let key = outline.font_cache_key() ^ (u128::from(outline.glyph_id().to_u32()) << 64);
            let origin = transform * Point::ZERO;
            let again = self
                .last
                .replace((key, origin))
                .is_some_and(|(other, at)| other == key && at.distance(origin) < 1.0);
            if again {
                return;
            }
            let bounds = *self
                .bounds
                .entry(key)
                .or_insert_with(|| outline.outline().bounding_box());
            empty = bounds.area() <= 0.0;
            if !empty {
                place = transform.transform_rect_bbox(bounds);
            }
        }
        let (color, alpha) = plain_color(paint);
        let visible = empty
            || (!matches!(mode, GlyphDrawMode::Invisible)
                && alpha * self.alpha() >= SEEN
                && holds(grown(self.clip()), place)
                && match (color, self.ground(place.center())) {
                    (Some(color), Some(ground)) => apart(color, ground),
                    _ => false,
                });
        if let Some(Some(letter)) = self.spans.last_mut() {
            // One of the glyphs of the letters whose text stands beside them.
            if let Some(at) = letter {
                self.letters[*at].visible &= visible;
                return;
            }
            *letter = Some(self.letters.len());
        }
        let in_part = matches!(self.spans.last(), Some(Some(_)));
        let text = match glyph.as_unicode() {
            _ if in_part => String::new(),
            Some(BfString::Char(character)) => character.to_string(),
            Some(BfString::String(text)) => text,
            None => String::new(),
        };
        let middle = self.down_from_top(place.center());
        self.letters.push(Letter {
            text,
            page: self.page,
            middle,
            place,
            visible,
        });
    }

    fn begin_marked_content(&mut self, tag: &[u8], number: Option<i32>) {
        // Those of the structure of the document have a number.
        self.spans
            .push((tag == b"Span" && number.is_none()).then_some(None));
    }

    fn end_marked_content(&mut self) {
        if let Some(Some(letter)) = self.spans.pop() {
            self.beside.push(letter);
        }
    }

    fn draw_image(&mut self, _: Image<'a, '_>, transform: Affine) {
        let place = transform.transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0));
        let area = self.area(place, true);
        if area.visible && place.intersect(self.clip()).area() > 0.0 {
            self.rasters.push(area);
        }
        self.paint(place.to_path(0.1), place, None, 1.0);
    }
}

/// The text that a page gives beside its glyphs, in the order of its parts.
fn beside(page: &hayro_syntax::page::Page<'_>) -> Vec<String> {
    let mut found = Vec::new();
    let mut operations = page.typed_operations();
    while let Some(operation) = operations.next() {
        let TypedInstruction::BeginMarkedContentWithProperties(part) = operation else {
            continue;
        };
        let Some(given) = part.1.clone().into_dict() else {
            continue;
        };
        if part.0.as_ref() != b"Span" || given.contains_key(b"MCID".as_slice()) {
            continue;
        }
        let text = given.get::<hayro_syntax::object::String<'_>>(b"ActualText".as_slice());
        found.push(text.map_or_else(String::new, |text| {
            // UTF-16 after a byte order mark.
            let units: Vec<u16> = text
                .as_bytes()
                .as_chunks()
                .0
                .iter()
                .skip(1)
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        }));
    }
    found
}

/// Reads a PDF; `None` where a part of it cannot be read for certain.
pub fn read(pdf: Vec<u8>) -> Option<Seen> {
    let pdf = Pdf::new(pdf).ok()?;
    let mut seen = Seen::default();
    let mut drawn = Drawn {
        page: 0,
        height: 0.0,
        letters: Vec::new(),
        spans: Vec::new(),
        beside: Vec::new(),
        painted: Vec::new(),
        rasters: Vec::new(),
        shapes: Vec::new(),
        clips: Vec::new(),
        groups: Vec::new(),
        unclear: false,
        bounds: HashMap::new(),
        last: None,
        work: MOST_WORK,
    };
    let cache = InterpreterCache::new();
    for page in pdf.pages().iter() {
        let media = page.media_box();
        seen.sizes
            .push(((media.x1 - media.x0) as f32, (media.y1 - media.y0) as f32));
        let rect = Rect::new(media.x0, media.y0, media.x1, media.y1);
        drawn.page += 1;
        drawn.height = media.y1;
        drawn.clips = vec![rect];
        drawn.groups.clear();
        drawn.spans.clear();
        drawn.last = None;
        drawn.painted.clear();
        let first = drawn.letters.len();
        let mut context = Context::new(
            Affine::IDENTITY,
            rect,
            &cache,
            pdf.xref(),
            InterpreterSettings::default(),
        );
        interpret_page(page, &mut context, &mut drawn);
        let given = beside(page);
        // Some may stand in a part that is drawn more than once or inside another one.
        if given.len() != drawn.beside.len() {
            return None;
        }
        for (text, letter) in given.into_iter().zip(drawn.beside.drain(..)) {
            match letter {
                Some(letter) => drawn.letters[letter].text = text,
                // Text beside nothing at all.
                None if text.trim().is_empty() => {}
                None => return None,
            }
        }
        for letter in &drawn.letters[first..] {
            if letter.visible {
                seen.text.push_str(&letter.text);
            }
        }
        if drawn.work == 0 {
            return None;
        }
    }
    if drawn.unclear && !drawn.letters.is_empty() {
        return None;
    }
    seen.images = drawn.rasters.len();
    seen.letters = drawn.letters;
    seen.rasters = drawn.rasters;
    seen.shapes = drawn.shapes;
    Some(seen)
}

/// Characters without a shape of their own.
fn is_silent(character: char) -> bool {
    character.is_whitespace()
        || character.is_control()
        || matches!(u32::from(character), 0xAD | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2069 | 0xFE00..=0xFE0F | 0xFEFF)
}

/// Text as both sides can be compared: without spaces, and with accents apart from their letters,
/// as some fonts draw them.
fn plain(text: &str, any_case: bool) -> String {
    let text: String = text.chars().filter(|c| !is_silent(*c)).nfkd().collect();
    if any_case { text.to_lowercase() } else { text }
}

/// Scripts whose letters a PDF gives in the order of drawing, or as shapes of several letters.
fn is_joined(character: char) -> bool {
    matches!(u32::from(character), 0x0590..=0x08FF | 0x0900..=0x0DFF | 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC)
}

/// A text in parts: the runs of letters of joined scripts, each with its letters in order of
/// their code, and everything between them as it is.
fn runs(text: &str) -> (Vec<String>, Vec<char>) {
    let mut others = vec![String::new()];
    let mut joined = Vec::new();
    for character in text.chars() {
        if is_joined(character) && !character.is_numeric() {
            joined.push(character);
            if !others.last().is_some_and(String::is_empty) {
                others.push(String::new());
            }
        } else if let Some(run) = others.last_mut() {
            run.push(character);
        }
    }
    others.retain(|run| !run.is_empty());
    others.sort();
    joined.sort_unstable();
    (others, joined)
}

/// Whether a text is the one that was expected. In Arabic, Hebrew and the scripts of India the
/// order of the letters is that of drawing, so there every letter, and every run of digits and signs
/// between them, must be there exactly once.
fn is_same(pieces: &[Piece], any_case: bool, seen: &str) -> bool {
    // Up to a number, the text must be as it is; the number itself is any digits. Those after it
    // may be of the text that follows.
    let number = pieces.iter().position(|piece| *piece == Piece::Number);
    let expected: String = pieces[..number.unwrap_or(pieces.len())]
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => plain(text, any_case),
            Piece::Number => String::new(),
        })
        .collect();
    let Some(number) = number else {
        return expected == seen
            || (expected.chars().any(is_joined) && runs(&expected) == runs(seen));
    };
    let Some(after) = seen.strip_prefix(expected.as_str()) else {
        return false;
    };
    let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    // A counter has few digits; more are not tried for every number again.
    (1..=digits.min(6)).any(|count| is_same(&pieces[number + 1..], any_case, &after[count..]))
}

/// What the document says that the PDF does not show, or the other way round: a word for each.
/// `margins` is the text in the margins of each page. `tell` writes the text, which may be private,
/// to the terminal of `pdf-maker try`.
pub fn differs(
    seen: &Seen,
    nodes: &[Node],
    layout: &fagus::Layout,
    margins: &dyn Fn(usize, usize) -> Vec<String>,
    tell: bool,
) -> Option<&'static str> {
    if layout.elements.len() != nodes.len()
        || layout.elements.iter().zip(nodes).any(|(a, b)| a.id != b.id)
    {
        if tell {
            let other = layout
                .elements
                .iter()
                .zip(nodes)
                .find(|(a, b)| a.id != b.id);
            eprintln!(
                "{} elements, not {}: {:?}",
                layout.elements.len(),
                nodes.len(),
                other.map(|(a, b)| (&a.id, &b.id, &b.text))
            );
        }
        return Some("elements");
    }
    let pages = seen.sizes.len();
    let places = Places::of(layout, nodes, pages);

    // What shows of each node on each page.
    let mut shown: HashMap<(usize, usize), String> = HashMap::new();
    let mut outside: Vec<String> = vec![String::new(); pages + 1];
    for letter in &seen.letters {
        let text = plain(&letter.text, false);
        if text.is_empty() {
            continue;
        }
        if !letter.visible {
            if tell {
                eprintln!("not visible: {:?} on page {}", letter.text, letter.page);
            }
            return Some("hidden text");
        }
        match places.within(letter.page, letter.middle) {
            Some(node) => shown
                .entry((node, letter.page))
                .or_default()
                .push_str(&text),
            None => {
                if tell {
                    eprintln!("beside every element: {letter:?}");
                }
                outside[letter.page].push_str(&text);
            }
        }
    }
    for (page, mut rest) in outside.into_iter().enumerate().skip(1) {
        for text in margins(page, pages) {
            let text = plain(&text, false);
            let Some(at) = rest.find(&text) else {
                return Some("page margin");
            };
            rest.replace_range(at..at + text.len(), "");
        }
        if !rest.is_empty() {
            if tell {
                eprintln!("beside every element: {rest:?}");
            }
            return Some("text elsewhere");
        }
    }

    // The markers of a list stand in the list or in its items.
    let mut markers: Vec<String> = Vec::new();
    let mut bullets: Vec<bool> = vec![false; seen.shapes.len()];
    for (at, node) in nodes.iter().enumerate() {
        let boxes = &layout.elements[at].boxes;
        let on: Vec<usize> = {
            let mut on: Vec<usize> = boxes.iter().map(|one| one.page).collect();
            on.dedup();
            on
        };
        let marker = match &node.marker {
            Marker::None => String::new(),
            Marker::Bullet => String::new(),
            Marker::Number(number) => format!("{number}."),
        };
        let mut texts: Vec<String> = on
            .iter()
            .map(|page| shown.remove(&(at, *page)).unwrap_or_default())
            .collect();
        if !node.repeats {
            texts = vec![texts.concat()];
        }
        if node.hidden && on.is_empty() {
            continue;
        }
        let expects_text = node.text.iter().any(|piece| {
            *piece == Piece::Number
                || matches!(piece, Piece::Text(text) if !plain(text, false).is_empty())
        });
        if expects_text && on.is_empty() {
            return Some("missing text");
        }
        let mut inside = false;
        for text in &texts {
            if node.is_list {
                markers.push(text.clone());
                continue;
            }
            let text = if node.any_case {
                text.to_lowercase()
            } else {
                text.clone()
            };
            let right = match &node.picture {
                Picture::Missing(other) => text.is_empty() || text == plain(other, node.any_case),
                _ if is_same(&node.text, node.any_case, &text) => true,
                _ if marker.is_empty() => false,
                _ => text.strip_prefix(marker.as_str()).is_some_and(|rest| {
                    inside = true;
                    is_same(&node.text, node.any_case, rest)
                }),
            };
            if !right {
                if tell {
                    eprintln!("node {at}: {:?} is {text:?}", node.text);
                }
                return Some("text");
            }
        }
        if !marker.is_empty() && !inside {
            markers.push(format!("\0{marker}"));
        }
        if node.marker == Marker::Bullet && !bullet(seen, boxes, &mut bullets) {
            return Some("list marker");
        }
        if let Some(wrong) = picture(seen, node, boxes) {
            return Some(wrong);
        }
    }
    let (expected, drawn): (Vec<_>, Vec<_>) =
        markers.iter().partition(|marker| marker.starts_with('\0'));
    let mut expected: Vec<char> = expected
        .iter()
        .flat_map(|marker| marker[1..].chars())
        .collect();
    let mut drawn: Vec<char> = drawn.iter().flat_map(|marker| marker.chars()).collect();
    expected.sort_unstable();
    drawn.sort_unstable();
    if expected != drawn {
        if tell {
            eprintln!("markers {expected:?}, seen {drawn:?}");
        }
        return Some("list marker");
    }
    if !shown.is_empty() {
        return Some("text elsewhere");
    }
    let expected = nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| !node.hidden && node.picture == Picture::Raster)
        .map(|(at, node)| {
            if node.repeats {
                layout.elements[at].boxes.len()
            } else {
                1
            }
        })
        .sum::<usize>();
    (seen.rasters.len() < expected).then_some("image")
}

/// Whether an item has a bullet of its own: a small shape before its first line.
fn bullet(seen: &Seen, boxes: &[fagus::LayoutBox], used: &mut [bool]) -> bool {
    let Some(item) = boxes.first() else {
        return false;
    };
    let (x, y) = (f64::from(item.x), f64::from(item.y));
    let before = Rect::new(x - 40.0, y, x + 20.0, y + f64::from(item.height).min(40.0));
    let found = seen.shapes.iter().enumerate().find(|(at, shape)| {
        !used[*at]
            && shape.page == item.page
            && shape.whole
            && shape.visible
            && shape.place.width().max(shape.place.height()) < 12.0
            && before.contains(shape.place.center())
    });
    if let Some((at, _)) = found {
        used[at] = true;
    }
    found.is_some()
}

/// Whether the image of an element is there, whole and in its place.
fn picture(seen: &Seen, node: &Node, boxes: &[fagus::LayoutBox]) -> Option<&'static str> {
    if node.hidden || matches!(node.picture, Picture::None | Picture::Missing(_)) {
        return None;
    }
    if boxes.is_empty() {
        return Some("image");
    }
    let right = boxes.iter().all(|one| {
        let (x, y) = (f64::from(one.x), f64::from(one.y));
        let place = grown(Rect::new(
            x,
            y,
            x + f64::from(one.width),
            y + f64::from(one.height),
        ));
        let there = |area: &&Area| area.page == one.page && holds(place, area.place);
        match node.picture {
            Picture::Raster => {
                let mut found = seen.rasters.iter().filter(there);
                found.next().is_some_and(|area| area.whole && area.visible)
                    && found.next().is_none()
            }
            _ => {
                seen.shapes
                    .iter()
                    .filter(there)
                    .any(|area| area.whole && area.visible)
                    || seen.rasters.iter().any(|area| there(&area) && area.whole)
            }
        }
    });
    (!right).then_some("image")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(expected: &str, seen: &str) -> bool {
        is_same(
            &[Piece::Text(expected.to_owned())],
            false,
            &plain(seen, false),
        )
    }

    #[test]
    fn every_letter_counts() {
        assert!(same("Total $ 120.00", "Total$120.00"));
        assert!(same("Zoë", "Zoe\u{308}"));
        assert!(!same("Total 120", "Total 12"));
        assert!(!same("Total 120", "Total 1200"));
        assert!(!same("TOTAL", "Total"));
    }

    #[test]
    fn digits_and_signs_are_exact_in_every_script() {
        assert!(same("राशि: ₹120", "राशि:₹120"));
        // The letters of one word stand in the order of drawing.
        assert!(same("राशि: ₹120", "रािश:₹120"));
        assert!(!same("राशि: ₹120", "राशि:"));
        assert!(!same("राशि: ₹120", "राशि:120"));
        assert!(!same("राशि: 1111", "राशि:111"));
        assert!(!same("المبلغ 120.50", "المبلغ 12050"));
        assert!(!same("राशि", "राश"));
    }

    #[test]
    fn a_counter_is_any_number() {
        let pieces = [
            Piece::Text("No. ".to_owned()),
            Piece::Number,
            Piece::Text(": Fee".to_owned()),
        ];
        assert!(is_same(&pieces, false, "No.12:Fee"));
        assert!(!is_same(&pieces, false, "No.:Fee"));
        assert!(!is_same(&pieces, false, "No.12:Fees"));
    }
}
