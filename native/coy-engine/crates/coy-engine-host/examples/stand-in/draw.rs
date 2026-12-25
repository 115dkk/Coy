//! Rectangles and plain letters on BGRA pixels, in logical pixels.

pub type Color = [u8; 4];
pub const PAPER: Color = [250, 250, 250, 255];
pub const INK: Color = [40, 30, 30, 255];
pub const MARK: Color = [40, 120, 250, 255];
/// Behind selected text.
pub const CHOSEN: Color = [250, 210, 170, 255];

/// The width and height a letter takes, with the space around it.
pub const LETTER: (f32, f32) = (12., 18.);

/// Rows of five bits, the leftmost pixel first. Small letters are drawn as large ones.
const LETTERS: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-./:_?=&#%[]@+";
const SHAPES: [[u8; 7]; 50] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [14, 16, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 1, 14],
    [14, 17, 17, 31, 17, 17, 17],
    [30, 17, 17, 30, 17, 17, 30],
    [15, 16, 16, 16, 16, 16, 15],
    [30, 17, 17, 17, 17, 17, 30],
    [31, 16, 16, 30, 16, 16, 31],
    [31, 16, 16, 30, 16, 16, 16],
    [15, 16, 16, 19, 17, 17, 15],
    [17, 17, 17, 31, 17, 17, 17],
    [14, 4, 4, 4, 4, 4, 14],
    [7, 2, 2, 2, 2, 18, 12],
    [17, 18, 20, 24, 20, 18, 17],
    [16, 16, 16, 16, 16, 16, 31],
    [17, 27, 21, 21, 17, 17, 17],
    [17, 25, 21, 19, 17, 17, 17],
    [14, 17, 17, 17, 17, 17, 14],
    [30, 17, 17, 30, 16, 16, 16],
    [14, 17, 17, 17, 21, 18, 13],
    [30, 17, 17, 30, 20, 18, 17],
    [15, 16, 16, 14, 1, 1, 30],
    [31, 4, 4, 4, 4, 4, 4],
    [17, 17, 17, 17, 17, 17, 14],
    [17, 17, 17, 17, 17, 10, 4],
    [17, 17, 17, 21, 21, 27, 17],
    [17, 17, 10, 4, 10, 17, 17],
    [17, 17, 10, 4, 4, 4, 4],
    [31, 1, 2, 4, 8, 16, 31],
    [0, 0, 0, 31, 0, 0, 0],
    [0, 0, 0, 0, 0, 12, 12],
    [1, 1, 2, 4, 8, 16, 16],
    [0, 12, 12, 0, 12, 12, 0],
    [0, 0, 0, 0, 0, 0, 31],
    [14, 17, 1, 2, 4, 0, 4],
    [0, 0, 31, 0, 31, 0, 0],
    [12, 18, 20, 8, 21, 18, 13],
    [10, 10, 31, 10, 31, 10, 10],
    [24, 25, 2, 4, 8, 19, 3],
    [14, 8, 8, 8, 8, 8, 14],
    [14, 2, 2, 2, 2, 2, 14],
    [14, 17, 23, 21, 23, 16, 14],
    [0, 4, 4, 31, 4, 4, 0],
];

pub struct Canvas<'a> {
    pub pixels: &'a mut [u8],
    pub width: usize,
    pub scale: f32,
    /// What of the page is in the left upper corner.
    pub from: [f32; 2],
}

impl Canvas<'_> {
    /// Stripes that show whether the page moves and how far it is scrolled.
    pub fn stripes(&mut self, color: Color, shift: usize) {
        let light = color.map(|part| part.saturating_add(18));
        let wide = (48. * self.scale) as usize;
        for (y, row) in self.pixels.chunks_exact_mut(self.width * 4).enumerate() {
            let shift = y + (shift as f32 * self.scale) as usize;
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *pixel = if ((x + shift) / wide).is_multiple_of(2) { color } else { light };
            }
        }
    }

    pub fn rect(&mut self, [x, y, width, height]: [f32; 4], color: Color) {
        let edge = |at: f32, end: usize| ((at * self.scale).round().max(0.) as usize).min(end);
        let (x, y) = (x - self.from[0], y - self.from[1]);
        let rows = self.pixels.len() / (self.width * 4);
        let (left, right) = (edge(x, self.width), edge(x + width, self.width));
        for row in edge(y, rows)..edge(y + height, rows) {
            self.pixels[(row * self.width + left) * 4..(row * self.width + right) * 4].as_chunks_mut::<4>().0.fill(color);
        }
    }

    /// A letter without a shape here is drawn by its number: `한` is `[D55C]`.
    pub fn text(&mut self, text: &str, mut x: f32, y: f32, color: Color) {
        for letter in plain(text).chars() {
            if let Some(shape) = LETTERS.chars().position(|known| known == letter).map(|at| SHAPES[at]) {
                for (row, bits) in shape.into_iter().enumerate() {
                    for column in (0..5).filter(|column| bits & (16 >> column) != 0) {
                        self.rect([x + 2. * column as f32, y + 2. * row as f32, 2., 2.], color);
                    }
                }
            }
            x += LETTER.0;
        }
    }
}

pub fn plain(text: &str) -> String {
    let mut plain = String::new();
    for letter in text.chars() {
        match letter.to_ascii_uppercase() {
            ' ' => plain.push(' '),
            known if LETTERS.contains(known) => plain.push(known),
            _ => plain.push_str(&format!("[{:X}]", u32::from(letter))),
        }
    }
    plain
}
