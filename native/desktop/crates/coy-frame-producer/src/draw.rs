//! Synthetic BGRA test pattern. No window system or text renderer needed.
use coy_frame_channel::InputEvent;
use std::fmt::Write;

// Five bits per row, most significant pixel on the left. 0..F, U, +.
const FONT: [[u8; 7]; 18] = [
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
    [17, 17, 17, 17, 17, 17, 14],
    [0, 4, 4, 31, 4, 4, 0],
];

type Color = [u8; 4];
const PAPER: Color = [245, 251, 255, 255];
const INK: Color = [37, 23, 16, 255];
const MARK: Color = [46, 210, 255, 255];
const GRID: Color = [188, 156, 105, 255];

#[derive(Default)]
pub struct Scene {
    pointer: Option<(f32, f32)>,
    committed: String,
    marked: bool,
}

impl Scene {
    pub fn input(&mut self, event: InputEvent) {
        use InputEvent::*;
        match event {
            PointerDown { x, y, .. } | PointerUp { x, y, .. } | PointerMove { x, y } | Scroll { x, y, .. } => self.pointer = Some((x, y)),
            ImeCommit { text } => {
                self.marked = false;
                self.committed.clear();
                for c in text.chars() {
                    write!(self.committed, "U+{:04X} ", c as u32).unwrap();
                }
            }
            ImeUpdate { .. } => self.marked = true,
            ImeDismissed => self.marked = false,
            _ => {}
        }
    }

    pub fn draw(&self, pixels: &mut [u8], width: u32, seq: u64, scale: u32) {
        let width = width as usize;
        let mut canvas = Canvas { width, height: pixels.len() / (width * 4), pixels };
        canvas.background(seq);
        let counter = seq.to_string();
        let zoom = (width / (counter.len() * 6 + 2)).min(canvas.height / 12).clamp(1, 16 * scale as usize);
        canvas.label(&counter, zoom, zoom, zoom);
        if self.marked {
            canvas.rect(zoom, 9 * zoom, 12 * zoom, zoom, MARK);
        }
        let small = 3 * scale as usize;
        let mut x = zoom;
        let mut y = 11 * zoom;
        for word in self.committed.split_ascii_whitespace() {
            let step = 6 * small * (word.len() + 1);
            if x != zoom && x + step > width {
                x = zoom;
                y += 9 * small;
            }
            if y >= canvas.height {
                break;
            }
            canvas.label(word, x, y, small);
            x += step;
        }
        if let Some((x, y)) = self.pointer {
            canvas.cursor((x * scale as f32).round() as i64, (y * scale as f32).round() as i64, 9 * i64::from(scale));
        }
    }
}

struct Canvas<'a> {
    width: usize,
    height: usize,
    pixels: &'a mut [u8],
}

impl Canvas<'_> {
    fn background(&mut self, seq: u64) {
        // Two copies of a periodic ramp let each scanline start at any
        // phase and still copy whole 64-pixel cells without a per-pixel branch.
        let mut ramp = [0u8; 512 * 4];
        for (i, pixel) in ramp.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let t = (i as u8).abs_diff(128);
            pixel.copy_from_slice(&[95 + t, 40 + t / 2, 155 - t, 255]);
        }
        for (y, row) in self.pixels.chunks_exact_mut(self.width * 4).enumerate() {
            if y % 64 == 0 {
                row.as_chunks_mut::<4>().0.fill(GRID);
                continue;
            }
            let phase = (y + (seq as u8 as usize) * 3) % 256;
            for block in row.chunks_mut(256 * 4) {
                block.copy_from_slice(&ramp[phase * 4..phase * 4 + block.len()]);
                for cell in block.chunks_mut(64 * 4) {
                    cell[..4].copy_from_slice(&GRID);
                }
            }
        }
    }

    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: Color) {
        if x >= self.width {
            return;
        }
        let len = w.min(self.width - x) * 4;
        for row in y..(y + h).min(self.height) {
            let start = (row * self.width + x) * 4;
            self.pixels[start..start + len].as_chunks_mut::<4>().0.fill(color);
        }
    }

    fn label(&mut self, text: &str, x: usize, y: usize, size: usize) {
        self.rect(x, y, 6 * size * text.len(), 8 * size, INK);
        for (i, ch) in text.bytes().enumerate() {
            let glyph = match ch {
                b'0'..=b'9' => ch - b'0',
                b'A'..=b'F' => ch - b'A' + 10,
                b'U' => 16,
                b'+' => 17,
                _ => continue,
            };
            for (row, bits) in FONT[glyph as usize].iter().enumerate() {
                for col in 0..5 {
                    if bits & (16 >> col) != 0 {
                        self.rect(x + (6 * i + col) * size + size / 2, y + row * size + size / 2, size, size, PAPER);
                    }
                }
            }
        }
    }

    fn cursor(&mut self, x: i64, y: i64, radius: i64) {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let distance = dx * dx + dy * dy;
                if distance > radius * radius {
                    continue;
                }
                let color = if distance <= (radius - 2).pow(2) { MARK } else { INK };
                let px = x.saturating_add(dx);
                let py = y.saturating_add(dy);
                if (0..self.width as i64).contains(&px) && (0..self.height as i64).contains(&py) {
                    self.rect(px as usize, py as usize, 1, 1, color);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_cursor_and_opaque_pixels() {
        let mut scene = Scene::default();
        scene.input(InputEvent::ImeCommit { text: "A한🦀".into() });
        assert_eq!(scene.committed, "U+0041 U+D55C U+1F980 ");
        scene.input(InputEvent::ImeUpdate { text: "x".into(), selection: None });
        assert!(scene.marked);
        scene.input(InputEvent::PointerMove { x: 4., y: 8. });
        let mut bytes = vec![0; 301 * 237 * 4];
        scene.draw(&mut bytes, 301, 42, 2);
        assert!(bytes.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        let at = (16 * 301 + 8) * 4;
        assert_eq!(bytes[at..at + 4], MARK);
        scene.input(InputEvent::ImeDismissed);
        assert!(!scene.marked);
        scene.draw(&mut bytes[..4], 1, 43, 1);
    }
}
