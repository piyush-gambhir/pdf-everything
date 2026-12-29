//! Drawing instructions as text. The numbers and the order are those of pdf-lib, so that a form
//! looks the same whichever of the two filled it.

use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Color {
    Gray(f64),
    Rgb(f64, f64, f64),
    Cmyk(f64, f64, f64, f64),
}

impl Color {
    pub const BLACK: Self = Self::Rgb(0.0, 0.0, 0.0);

    pub fn new(parts: &[f64], scale: f64) -> Option<Self> {
        match *parts {
            [gray] => Some(Self::Gray(gray * scale)),
            [red, green, blue] => Some(Self::Rgb(red * scale, green * scale, blue * scale)),
            [cyan, magenta, yellow, black] => Some(Self::Cmyk(
                cyan * scale,
                magenta * scale,
                yellow * scale,
                black * scale,
            )),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Ops(String);

/// The control points of a quarter of a circle.
const KAPPA: f64 = 4.0 * ((std::f64::consts::SQRT_2 - 1.0) / 3.0);

impl Ops {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0.into_bytes()
    }

    /// One instruction: numbers, then its name.
    pub fn op(&mut self, numbers: &[f64], name: &str) -> &mut Self {
        for number in numbers {
            write_number(&mut self.0, *number);
            self.0.push(' ');
        }
        self.raw(name)
    }

    pub fn raw(&mut self, line: &str) -> &mut Self {
        self.0.push_str(line);
        self.0.push('\n');
        self
    }

    pub fn save(&mut self) -> &mut Self {
        self.raw("q")
    }

    pub fn restore(&mut self) -> &mut Self {
        self.raw("Q")
    }

    pub fn matrix(&mut self, matrix: [f64; 6]) -> &mut Self {
        self.op(&matrix, "cm")
    }

    pub fn translate(&mut self, x: f64, y: f64) -> &mut Self {
        self.matrix([1.0, 0.0, 0.0, 1.0, x, y])
    }

    pub fn rotate(&mut self, degrees: f64) -> &mut Self {
        let (sin, cos) = sin_cos(degrees);
        self.matrix([cos, sin, -sin, cos, 0.0, 0.0])
    }

    pub fn fill(&mut self, color: Color) -> &mut Self {
        match color {
            Color::Gray(gray) => self.op(&[gray], "g"),
            Color::Rgb(red, green, blue) => self.op(&[red, green, blue], "rg"),
            Color::Cmyk(cyan, magenta, yellow, black) => {
                self.op(&[cyan, magenta, yellow, black], "k")
            }
        }
    }

    pub fn stroke(&mut self, color: Color) -> &mut Self {
        match color {
            Color::Gray(gray) => self.op(&[gray], "G"),
            Color::Rgb(red, green, blue) => self.op(&[red, green, blue], "RG"),
            Color::Cmyk(cyan, magenta, yellow, black) => {
                self.op(&[cyan, magenta, yellow, black], "K")
            }
        }
    }

    fn begin_shape(&mut self, color: Option<Color>, border: Option<Color>, width: f64) {
        self.save();
        if let Some(color) = color {
            self.fill(color);
        }
        if let Some(border) = border {
            self.stroke(border);
        }
        self.op(&[width], "w").raw("[] 0 d");
    }

    fn end_shape(&mut self, color: Option<Color>, border: Option<Color>, width: f64) {
        self.raw(match (color, border) {
            (Some(_), _) if width != 0.0 => "B",
            (Some(_), _) => "f",
            (None, Some(_)) => "S",
            (None, None) => "h",
        })
        .restore();
    }

    pub fn rectangle(
        &mut self,
        [x, y, width, height]: [f64; 4],
        color: Option<Color>,
        border: Option<Color>,
        border_width: f64,
    ) {
        self.begin_shape(color, border, border_width);
        self.translate(x, y).rotate(0.0);
        // The slant, which is none.
        self.rotate(0.0);
        self.op(&[0.0, 0.0], "m")
            .op(&[0.0, height], "l")
            .op(&[width, height], "l")
            .op(&[width, 0.0], "l")
            .raw("h");
        self.end_shape(color, border, border_width);
    }

    pub fn circle(
        &mut self,
        (x, y): (f64, f64),
        radius: f64,
        color: Option<Color>,
        border: Option<Color>,
        border_width: f64,
    ) {
        self.begin_shape(color, border, border_width);
        let (x, y) = (x - radius, y - radius);
        let o = radius * KAPPA;
        let (xe, ye) = (x + radius * 2.0, y + radius * 2.0);
        let (xm, ym) = (x + radius, y + radius);
        self.save()
            .op(&[x, ym], "m")
            .op(&[x, ym - o, xm - o, y, xm, y], "c")
            .op(&[xm + o, y, xe, ym - o, xe, ym], "c")
            .op(&[xe, ym + o, xm + o, ye, xm, ye], "c")
            .op(&[xm - o, ye, x, ym + o, x, ym], "c")
            .restore();
        self.end_shape(color, border, border_width);
    }

    pub fn tick(&mut self, (x, y): (f64, f64), size: f64, thickness: f64, color: Color) {
        let (p2x, p2y) = (-1.0 + 0.75, -1.0 + 0.51);
        let (p3x, p3y) = (1.0 - 0.31, 1.0 - 0.525);
        let p1x = -1.0 + 0.325;
        let p1y = -((p1x - p2x) * (p3x - p2x)) / (p3y - p2y) + p2y;
        self.save()
            .stroke(color)
            .op(&[thickness], "w")
            .translate(x, y);
        self.op(&[p1x * size, p1y * size], "m")
            .op(&[p2x * size, p2y * size], "l")
            .op(&[p3x * size, p3y * size], "l")
            .raw("S")
            .restore();
    }

    /// Hides what is drawn outside of a rectangle.
    pub fn clip(&mut self, [x, y, width, height]: [f64; 4]) {
        self.op(&[x, y], "m")
            .op(&[x, y + height], "l")
            .op(&[x + width, y + height], "l")
            .op(&[x + width, y], "l")
            .raw("h")
            .raw("W")
            .raw("n");
    }
}

/// Without an exponent, which PDF does not have, and with the last digit that pdf-lib writes.
fn write_number(text: &mut String, number: f64) {
    let size = number.abs();
    // Zero has a sign that a reader need not see.
    let _ = if number == 0.0 {
        write!(text, "0")
    } else if size < 1e-6 {
        let zeros = -size.log10().floor() as usize - 1;
        let digits = (size * 10_f64.powi(zeros as i32)).to_string();
        let sign = if number < 0.0 { "-" } else { "" };
        write!(text, "{sign}0.{:0<zeros$}{}", "", &digits[2..])
    } else {
        write!(text, "{number}")
    };
}

/// Sine and cosine of an angle in degrees.
pub fn sin_cos(degrees: f64) -> (f64, f64) {
    let angle = degrees * std::f64::consts::PI / 180.0;
    (angle.sin(), angle.cos())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_numbers_without_exponents() {
        let mut ops = Ops::new();
        ops.op(&[-0.0, 1.0, 0.25, 1e-7], "x").rotate(90.0);
        let text = String::from_utf8(ops.into_bytes()).unwrap();
        assert_eq!(
            text,
            "0 1 0.25 0.00000009999999999999999 x\n0.00000000000000006123233995736767 1 -1 0.00000000000000006123233995736767 0 0 cm\n"
        );
    }
}
