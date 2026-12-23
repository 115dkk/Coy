//! The code a phone reads, as modules and as rectangles of whole physical pixels. A picture of it scaled to fit would blur the
//! edges a camera looks for, most of all at 125 and 175 %.

use std::ops::Range;

use qrcodegen::{QrCode, QrCodeEcc};

/// The white margin a reader needs around the code, in modules.
const QUIET: usize = 4;

/// The least a module may measure in physical pixels, however small the screen is.
const LEAST_MODULE: u32 = 3;

pub struct Code {
    side: usize,
    dark: Vec<bool>,
}

/// Where a code is drawn, in physical pixels of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The corner of the first module, inside the white margin.
    pub left: i32,
    pub top: i32,
    pub module: u32,
}

/// Dark modules that lie side by side, drawn as one rectangle: `columns` of `row`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub row: usize,
    pub columns: Range<usize>,
}

impl Code {
    /// `None` for a text that no code can hold.
    pub fn of(text: &str) -> Option<Code> {
        // Medium correction, and more where the size allows it anyway: a finger on the glass, a reflection.
        let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
        let side = usize::try_from(code.size()).ok()?;
        let at = |index: usize| code.get_module((index % side) as i32, (index / side) as i32);
        Some(Code { side, dark: (0..side * side).map(at).collect() })
    }

    /// The modules of a side, the white margin included.
    pub fn units(&self) -> usize {
        self.side + 2 * QUIET
    }

    pub fn runs(&self) -> Vec<Run> {
        let mut runs = Vec::new();
        for (row, modules) in self.dark.chunks(self.side).enumerate() {
            let mut column = 0;
            for part in modules.chunk_by(|a, b| a == b) {
                let columns = column..column + part.len();
                column = columns.end;
                if part[0] {
                    runs.push(Run { row, columns });
                }
            }
        }
        runs
    }

    /// The largest code with modules of whole pixels in the middle of a square field: its corner and side in physical pixels.
    pub fn place(&self, left: i32, top: i32, side: u32) -> Place {
        let units = self.units() as u32;
        let module = (side / units).max(LEAST_MODULE);
        let margin = (side as i32 - (module * units) as i32).div_euclid(2) + (module * QUIET as u32) as i32;
        Place { left: left + margin, top: top + margin, module }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// As long as an invitation gets: eight addresses of IPv6.
    pub fn longest() -> String {
        format!("coy-pair:1:{}", "Zk3_x-9Q".repeat(32)).chars().take(261).collect()
    }

    /// One address of IPv4, which is the usual case.
    pub fn usual() -> String {
        longest().chars().take(86).collect()
    }

    /// What a reader makes of the drawn field: `side` pixels of white with the runs on it.
    fn read_back(code: &Code, side: u32) -> String {
        let place = code.place(0, 0, side);
        let side = side as usize;
        let mut field = vec![255u8; side * side];
        for run in code.runs() {
            let module = place.module as usize;
            let (left, top) = (place.left as usize + run.columns.start * module, place.top as usize + run.row * module);
            for y in top..top + module {
                field[y * side + left..y * side + left + run.columns.len() * module].fill(0);
            }
        }
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| field[y * side + x]);
        let grids = image.detect_grids();
        assert_eq!(grids.len(), 1, "one code in {side} pixels");
        grids[0].decode().unwrap().1
    }

    #[test]
    fn the_drawn_modules_read_back_at_every_scale() {
        for text in [usual(), longest()] {
            let code = Code::of(&text).unwrap();
            for scale in [1., 1.25, 1.5, 1.75, 2., 2.5, 3.] {
                for field in [240.0_f32, 296., 320.] {
                    let side = (field * scale) as u32;
                    assert_eq!(read_back(&code, side), text, "{field} at {scale}");
                }
            }
        }
    }

    #[test]
    fn a_code_is_centred_in_whole_pixels_with_its_margin() {
        let code = Code::of(&usual()).unwrap();
        assert_eq!(code.units(), 41 + 8, "version 6");
        let place = code.place(100, 50, 320);
        assert_eq!(place.module, 6);
        // 49 modules of 6 pixels are 294: 13 are left on each side, and four modules of white are the code's own.
        assert_eq!((place.left, place.top), (100 + 13 + 24, 50 + 13 + 24));
    }

    #[test]
    fn the_longest_invitation_fits_the_field() {
        let code = Code::of(&longest()).unwrap();
        for (side, least) in [(320, 240), (400, 300), (640, 480), (960, 720)] {
            let whole = code.place(0, 0, side).module * code.units() as u32;
            assert!((least..=side).contains(&whole), "{whole} of {side}");
        }
    }

    #[test]
    fn runs_cover_each_dark_module_once() {
        let code = Code::of(&usual()).unwrap();
        let mut seen = vec![false; code.side * code.side];
        for run in code.runs() {
            for column in run.columns {
                assert!(!std::mem::replace(&mut seen[run.row * code.side + column], true));
            }
        }
        assert!(seen == code.dark);
    }
}
