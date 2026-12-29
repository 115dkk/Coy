use std::path::Path;
use std::time::{Duration, Instant};

use coy_frame_channel::Frame;

use crate::pixels::swizzle;

pub const SMALL: (u32, u32) = (1280, 900);
pub const LARGE: (u32, u32) = (2560, 1800);
const CORNERS: [[u8; 4]; 4] = [[224, 35, 69, 255], [41, 184, 92, 255], [39, 82, 206, 255], [249, 173, 24, 255]];

/// The empty field of the fixture with the faint words in it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Hint {
    pub focused: bool,
    /// Pixels of the letters, and those in one of the colours that Servo gives a selection.
    pub letters: usize,
    pub selected: usize,
    pub cursor: bool,
}

#[derive(Default)]
pub struct Picture {
    pub size: (u32, u32),
    bgra: Vec<u8>,
}

impl Picture {
    pub fn copy(&mut self, frame: Frame<'_>) -> Duration {
        self.size = (frame.width, frame.height);
        self.bgra.resize(frame.bgra.len(), 0);
        let start = Instant::now();
        self.bgra.copy_from_slice(frame.bgra);
        start.elapsed()
    }

    pub fn save(&self, path: &Path) -> image::ImageResult<()> {
        let mut rgba = vec![0; self.bgra.len()];
        swizzle(&self.bgra, &mut rgba);
        image::save_buffer(path, &rgba, self.size.0, self.size.1, image::ColorType::Rgba8)
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.size.0 || y >= self.size.1 {
            return [0; 4];
        }
        let i = ((y * self.size.0 + x) * 4) as usize;
        let p = &self.bgra[i..i + 4];
        [p[2], p[1], p[0], p[3]]
    }

    pub fn samples(&self) -> [[u8; 4]; 4] {
        // Stay inside the coloured squares and clear of overlay scrollbars.
        let right = self.size.0.saturating_sub(30);
        let bottom = self.size.1.saturating_sub(30);
        [(30, 30), (right, 30), (30, bottom), (right, bottom)].map(|(x, y)| self.pixel(x, y))
    }

    pub fn corners(&self) -> bool {
        self.samples() == CORNERS
    }

    pub fn scaled(&self, milli: u32) -> bool {
        let expected = if milli >= 1250 { [168, 32, 102, 255] } else { [23, 124, 115, 255] };
        self.size == (1000, 700) && self.pixel(510, 20) == expected
    }

    pub fn marker(&self, scroll: u32) -> bool {
        self.pixel(700, 430u32.saturating_sub(scroll)) == [18, 88, 148, 255]
    }

    /// The mark that lies far to the right in the fixture, when the page shows this place in its left upper corner.
    pub fn far(&self, x: u32, y: u32) -> bool {
        self.pixel(1700u32.saturating_sub(x), 1440u32.saturating_sub(y)) == [138, 75, 8, 255]
    }

    pub fn hint(&self) -> Hint {
        let field = || (500..548).flat_map(|y| (100..400).map(move |x| (x, y)));
        let count = |is: fn([u8; 4]) -> bool| field().filter(|&(x, y)| is(self.pixel(x, y))).count();
        // The letters are lower than the cursor, which stands before the first of them.
        let dark = |x, y| self.pixel(x, y)[0] < 170;
        let run = |x| (500..548).fold((0, 0), |(now, best): (u32, u32), y| if dark(x, y) { (now + 1, best.max(now + 1)) } else { (0, best) }).1;
        Hint {
            focused: self.pixel(90, 505) == [214, 255, 240, 255],
            letters: count(|[r, ..]| r < 170),
            selected: count(|p| p == [176, 214, 255, 255] || p == [200, 200, 200, 255]),
            cursor: (97..105).any(|x| run(x) >= 18),
        }
    }

    pub fn text(&self) -> bool {
        if self.size != SMALL {
            return false;
        }
        let dark = |x, y| {
            let [r, g, b, a] = self.pixel(x, y);
            a == 255 && r.max(g).max(b) < 128
        };
        let cells = [80, 144, 208].map(|left| (80..144).flat_map(|y| (left..left + 64).map(move |x| dark(x, y))).collect::<Vec<_>>());
        let distinct = |a: usize, b: usize| cells[a].iter().zip(&cells[b]).filter(|(x, y)| x != y).count() >= 30;
        let latin = (80..144).flat_map(|y| (272..360).map(move |x| dark(x, y))).filter(|&x| x).count();
        latin > 50 && cells.iter().all(|c| c.iter().filter(|&&p| p).count() > 50) && distinct(0, 1) && distinct(1, 2) && distinct(0, 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corners_check_orientation_channels_and_alpha() {
        let mut image = Picture { size: (100, 100), bgra: vec![0; 40000] };
        for (pos, rgba) in [3030, 3070, 7030, 7070].into_iter().zip(CORNERS) {
            swizzle(&rgba, &mut image.bgra[pos * 4..pos * 4 + 4]);
        }
        assert!(image.corners());
        image.bgra.swap(3030 * 4, 7030 * 4);
        assert!(!image.corners());
        image.bgra.swap(3030 * 4, 7030 * 4);
        image.bgra[3030 * 4 + 3] = 254;
        assert!(!image.corners());
    }
    #[test]
    fn rejects_repeated_cells_and_missing_latin() {
        let mut image = Picture { size: SMALL, bgra: vec![255; (SMALL.0 * SMALL.1 * 4) as usize] };
        fn block(image: &mut Picture, x: u32) {
            for y in 90..100 {
                for dx in 0..10 {
                    let i = ((y * SMALL.0 + x + dx) * 4) as usize;
                    image.bgra[i..i + 3].fill(0);
                }
            }
        }
        for x in [80, 144, 208, 272] {
            block(&mut image, x);
        }
        assert!(!image.text());
        for x in [160, 240] {
            block(&mut image, x);
        }
        assert!(image.text());
        for y in 90..100 {
            let i = ((y * SMALL.0 + 272) * 4) as usize;
            image.bgra[i..i + 40].fill(255);
        }
        assert!(!image.text());
    }
}
