//! Where the text of a field goes. The rules are those of pdf-lib, whose results people know.

use crate::error::{Error, Result};
use crate::fonts::{Kind, Measured, Pen};

const SMALLEST: f64 = 4.0;
const LARGEST: f64 = 500.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    /// Which paragraph of the text it is from.
    pub paragraph: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
}

pub struct Layout {
    pub kind: Kind,
    pub lines: Vec<Line>,
    pub size: f64,
}

pub fn is_line_end(char: char) -> bool {
    matches!(char, '\n' | '\u{C}' | '\r' | '\u{B}')
}

/// Tabs and rare line separators as spaces, without other control characters.
pub fn clean(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    for char in text.chars() {
        match char {
            '\t' | '\u{85}' | '\u{2028}' | '\u{2029}' => cleaned.push_str("    "),
            '\u{B}' => {}
            char if char.is_control() && !is_line_end(char) => {}
            char => cleaned.push(char),
        }
    }
    cleaned
}

fn as_one_line(text: &str) -> String {
    clean(text).replace(is_line_end, " ")
}

/// Lays a text out in the size that is given, or in the largest smaller one in which all of it can be
/// seen: a value that is cut off reads like another one. An error when even the smallest is too
/// large.
pub fn fitted(
    size: Option<f64>,
    mut lay: impl FnMut(Option<f64>) -> Result<Layout>,
    fits: impl Fn(&Layout) -> bool,
) -> Result<Layout> {
    let layout = lay(size)?;
    if fits(&layout) {
        return Ok(layout);
    }
    let smallest = lay(Some(SMALLEST))?;
    if layout.size <= SMALLEST || !fits(&smallest) {
        return Err(Error::bad(
            "The text of a form field is too long for its place.",
        ));
    }
    let (mut best, mut most) = (smallest, layout.size);
    while most - best.size > 0.25 {
        let middle = lay(Some(f64::midpoint(best.size, most)))?;
        if fits(&middle) {
            best = middle;
        } else {
            most = middle.size;
        }
    }
    Ok(best)
}

impl Layout {
    fn is_empty(&self) -> bool {
        self.lines.iter().all(|line| line.text.trim().is_empty())
    }

    /// Whether one line, or a character in a box, is no wider and higher than its place.
    pub fn is_inside(&self, width: f64, height: f64) -> bool {
        // Capital letters and digits; what goes below the line has room in the border.
        self.is_empty()
            || (Pen::ascent(self.kind, self.size) <= height + 0.5 && self.is_within(width))
    }

    fn is_within(&self, width: f64) -> bool {
        self.lines.iter().all(|line| line.width <= width + 0.01)
    }

    /// Whether several lines have room below each other.
    pub fn is_stacked_inside(&self, width: f64, height: f64) -> bool {
        let line = Pen::height(self.kind, self.size) * 1.2;
        self.is_empty() || (line * self.lines.len() as f64 <= height + 0.5 && self.is_within(width))
    }
}

fn align(align: Align, bounds: Bounds, width: f64) -> f64 {
    match align {
        Align::Left => bounds.x,
        Align::Center => bounds.x + (bounds.width / 2.0) - (width / 2.0),
        Align::Right => bounds.x + bounds.width - width,
    }
}

/// The largest size at which the lines fit.
fn fitting_size(lines: &[Measured], bounds: Bounds, several: bool) -> f64 {
    // The words of each line with the space after them.
    let words: Vec<Vec<f64>> = lines
        .iter()
        .map(|line| {
            let mut widths = Vec::new();
            let mut start = 0;
            for (index, char) in line.chars.iter().enumerate() {
                if *char == ' ' {
                    widths.push(line.width(start, index + 1, 1000.0));
                    start = index + 1;
                }
            }
            widths.push(line.width(start, line.chars.len(), 1000.0));
            widths
        })
        .collect();
    let kind = lines.first().map_or(Kind::Standard, |line| line.kind);
    let mut size = SMALLEST;
    while size < LARGEST {
        let mut used = 0_usize;
        for words in &words {
            used += 1;
            let mut left = bounds.width;
            for word in words {
                let width = word * (size / 1000.0);
                left -= width;
                if left <= 0.0 {
                    used += 1;
                    left = bounds.width - width;
                }
            }
        }
        if !several && used > lines.len() {
            return size - 1.0;
        }
        let height = Pen::height(kind, size);
        let line_height = height + height * 0.2;
        if line_height * used as f64 > bounds.height.abs() {
            return size - 1.0;
        }
        size += 1.0;
    }
    size
}

pub fn one_line(
    pen: &mut Pen,
    text: &str,
    alignment: Align,
    size: Option<f64>,
    bounds: Bounds,
) -> Result<Layout> {
    let text = as_one_line(text);
    let measured = pen.measure(&text)?;
    let kind = measured.kind;
    let size = size.unwrap_or_else(|| fitting_size(std::slice::from_ref(&measured), bounds, false));
    let width = measured.width(0, measured.chars.len(), size);
    let height = Pen::ascent(kind, size);
    Ok(Layout {
        kind,
        size,
        lines: vec![Line {
            text,
            paragraph: 0,
            x: align(alignment, bounds, width),
            width,
            y: bounds.y + (bounds.height / 2.0 - height / 2.0),
        }],
    })
}

pub fn paragraphs(
    pen: &mut Pen,
    text: &str,
    alignment: Align,
    size: Option<f64>,
    bounds: Bounds,
) -> Result<Layout> {
    let text = clean(text);
    let kind = crate::fonts::kind_of(&text.replace(is_line_end, ""));
    let lines = text
        .split(is_line_end)
        .map(|line| pen.measure_as(kind, line))
        .collect::<Result<Vec<_>>>()?;
    let size = size.unwrap_or_else(|| fitting_size(&lines, bounds, true));
    let height = Pen::height(kind, size);
    let line_height = height + height * 0.2;
    let mut y = bounds.y + bounds.height;
    let mut placed = Vec::new();
    for (paragraph, line) in lines.iter().enumerate() {
        for (from, to) in wrap(line, size, bounds.width) {
            y -= line_height;
            let width = line.width(from, to, size);
            placed.push(Line {
                text: line.chars[from..to].iter().collect(),
                paragraph,
                x: align(alignment, bounds, width),
                width,
                y,
            });
        }
    }
    Ok(Layout {
        kind,
        lines: placed,
        size,
    })
}

/// Breaks a paragraph at spaces. What has no space to break at stays on one line and is cut off.
fn wrap(line: &Measured, size: f64, width: f64) -> Vec<(usize, usize)> {
    let is_space = |index: usize| is_js_space(line.chars[index]);
    let mut parts = Vec::new();
    let mut from = 0;
    let all = line.chars.len();
    // What follows a break starts and ends without spaces.
    let mut end = all;
    loop {
        if from == end {
            parts.push((from, end));
            return parts;
        }
        let fits = |to: usize| line.width(from, to, size) < width;
        // The last space up to which it fits. From the start on, or a long text would be read
        // again for every line of it; and a little further, as two letters can be closer together.
        let mut to = from;
        for index in from + 1..=end {
            if (index == end || is_space(index)) && fits(index) {
                to = index;
            } else if line.width(from, index, size) > width + size {
                break;
            }
        }
        if to == from {
            parts.push((from, end));
            return parts;
        }
        parts.push((from, to));
        if to == end {
            return parts;
        }
        from = to;
        while end > from && is_space(end - 1) {
            end -= 1;
        }
        while from < end && is_space(from) {
            from += 1;
        }
    }
}

/// The spaces JavaScript breaks and trims at.
fn is_js_space(char: char) -> bool {
    char == '\u{FEFF}' || (char.is_whitespace() && char != '\u{85}')
}

/// One character in each of a row of boxes.
pub fn boxes(
    pen: &mut Pen,
    text: &str,
    count: usize,
    size: Option<f64>,
    bounds: Bounds,
) -> Result<Layout> {
    let text = as_one_line(text);
    let kind = crate::fonts::kind_of(&text);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() > count {
        return Err(Error::bad(format!(
            "The text of a form field is longer than its {count} boxes."
        )));
    }
    let cell = bounds.width / count.max(1) as f64;
    let widths = chars
        .iter()
        .map(|char| Ok(pen.measure_as(kind, &char.to_string())?.width(0, 1, 1000.0)))
        .collect::<Result<Vec<f64>>>()?;
    let size = size.unwrap_or_else(|| {
        let mut size = SMALLEST;
        while size < LARGEST {
            let too_wide = widths
                .iter()
                .any(|width| width * (size / 1000.0) > cell * 0.75);
            if too_wide || Pen::ascent(kind, size) > bounds.height {
                return size - 1.0;
            }
            size += 1.0;
        }
        size
    });
    let y = bounds.y + (bounds.height / 2.0 - Pen::ascent(kind, size) / 2.0);
    let lines = chars
        .iter()
        .zip(widths)
        .enumerate()
        .map(|(index, (char, width))| Line {
            text: char.to_string(),
            paragraph: 0,
            width: width * (size / 1000.0),
            x: bounds.x + (cell * index as f64 + cell / 2.0) - width * (size / 1000.0) / 2.0,
            y,
        })
        .collect();
    Ok(Layout { kind, lines, size })
}
