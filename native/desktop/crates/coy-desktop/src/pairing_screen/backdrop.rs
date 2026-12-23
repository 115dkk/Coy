//! The person's own desktop behind the card. It is first drawn as it is, so that the screen does not seem to change, and then
//! gives way within the fade to a copy so soft that nobody who looks on can read what stands there. The soft copy holds nothing
//! finer than its own pixels, so it is kept small and the sharp one is let go of.

use std::sync::Arc;
use std::thread;

use gpui_kit::RenderImage;

/// Rows of BGRA, without gaps.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// How far the softness reaches, in logical pixels: the text of an ordinary window can no longer be read, its shape can be seen.
const REACH: f32 = 6.;

impl Picture {
    /// `pixels` with every one opaque: neither X nor GDI says anything in the fourth byte. `None` when they are too few.
    pub fn opaque(width: usize, height: usize, mut pixels: Vec<u8>) -> Option<Picture> {
        if width == 0 || height == 0 || pixels.len() < width * height * 4 {
            return None;
        }
        pixels.truncate(width * height * 4);
        in_bands(&mut pixels, width * 4, |_, rows| {
            for pixel in rows.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
        });
        Some(Picture { width, height, pixels })
    }

    /// The soft copy for a monitor of `scale`. It is to be stretched over the whole monitor.
    pub fn softened(&self, scale: f32) -> Picture {
        let factor = if scale < 1.5 { 3 } else { 4 };
        let mut small = self.shrunk(factor);
        // Three passes of a box in each direction come close to a Gaussian of this spread.
        let spread = REACH * scale.max(1.) / factor as f32;
        let radius = (((spread * spread * 4. + 1.).sqrt() - 1.) / 2.).round().max(1.) as usize;
        for _ in 0..6 {
            small = small.boxed_and_turned(radius);
        }
        small
    }

    /// Each pixel the mean of `factor` by `factor`. What is left over at the right and at the bottom belongs to the last ones.
    fn shrunk(&self, factor: usize) -> Picture {
        let (width, height) = (self.width.div_ceil(factor), self.height.div_ceil(factor));
        let mut pixels = vec![0; width * height * 4];
        in_bands(&mut pixels, width * 4, |first, rows| {
            let mut sums = vec![[0u32; 3]; width];
            for (row, out) in rows.chunks_exact_mut(width * 4).enumerate() {
                let top = (first + row) * factor;
                let bottom = (top + factor).min(self.height);
                sums.fill([0; 3]);
                for line in self.pixels[top * self.width * 4..bottom * self.width * 4].chunks_exact(self.width * 4) {
                    for (sum, block) in sums.iter_mut().zip(line.chunks(factor * 4)) {
                        for pixel in block.as_chunks::<4>().0 {
                            for channel in 0..3 {
                                sum[channel] += u32::from(pixel[channel]);
                            }
                        }
                    }
                }
                for (column, (sum, out)) in sums.iter().zip(out.as_chunks_mut::<4>().0).enumerate() {
                    let count = ((bottom - top) * factor.min(self.width - column * factor)) as u32;
                    out.copy_from_slice(&[(sum[0] / count) as u8, (sum[1] / count) as u8, (sum[2] / count) as u8, 255]);
                }
            }
        });
        Picture { width, height, pixels }
    }

    /// A pass of a box along the rows, with rows and columns exchanged in the result: two of them are a pass in each direction.
    fn boxed_and_turned(&self, radius: usize) -> Picture {
        let (width, height) = (self.height, self.width);
        let mut pixels = vec![0; self.pixels.len()];
        let across = 2 * radius as u32 + 1;
        // Each row of the result is a column here.
        in_bands(&mut pixels, width * 4, |first, rows| {
            let last = self.width - 1;
            let count = rows.len() / (width * 4);
            for line in 0..self.height {
                let row = &self.pixels[line * self.width * 4..(line + 1) * self.width * 4];
                let at = |column: usize| &row[column.min(last) * 4..][..3];
                let mut sum = [0u32; 3];
                for column in 0..across as usize {
                    let pixel = at((first + column).saturating_sub(radius));
                    for channel in 0..3 {
                        sum[channel] += u32::from(pixel[channel]);
                    }
                }
                for down in 0..count {
                    let out = &mut rows[(down * width + line) * 4..][..4];
                    out.copy_from_slice(&[(sum[0] / across) as u8, (sum[1] / across) as u8, (sum[2] / across) as u8, 255]);
                    let column = first + down;
                    let (gone, come) = (at(column.saturating_sub(radius)), at(column + radius + 1));
                    for channel in 0..3 {
                        sum[channel] = sum[channel] + u32::from(come[channel]) - u32::from(gone[channel]);
                    }
                }
            }
        });
        Picture { width, height, pixels }
    }

    pub fn into_image(self) -> Option<Arc<RenderImage>> {
        let buffer = image::RgbaImage::from_raw(self.width as u32, self.height as u32, self.pixels)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
    }
}

/// Runs `work` over `pixels` on several threads, each with whole rows of `stride` bytes and the number of its first row.
fn in_bands(pixels: &mut [u8], stride: usize, work: impl Fn(usize, &mut [u8]) + Sync) {
    let rows = pixels.len() / stride;
    let threads = thread::available_parallelism().map_or(1, usize::from).min(8);
    let band = rows.div_ceil(threads).max(1);
    thread::scope(|scope| {
        for (at, part) in pixels.chunks_mut(band * stride).enumerate() {
            let work = &work;
            scope.spawn(move || work(at * band, part));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: usize, height: usize, pixel: impl Fn(usize, usize) -> [u8; 3]) -> Picture {
        let pixels = (0..width * height).flat_map(|at| {
            let [b, g, r] = pixel(at % width, at / width);
            [b, g, r, 0]
        });
        Picture::opaque(width, height, pixels.collect()).unwrap()
    }

    #[test]
    fn a_picture_is_opaque_or_none() {
        assert_eq!(picture(1, 1, |_, _| [1, 2, 3]).pixels, [1, 2, 3, 255]);
        assert!(Picture::opaque(2, 2, vec![0; 15]).is_none());
        assert!(Picture::opaque(0, 2, vec![]).is_none());
        assert_eq!(Picture::opaque(1, 1, vec![9; 8]).unwrap().pixels.len(), 4, "what stands beyond it goes");
    }

    #[test]
    fn a_plain_surface_stays_what_it_is() {
        for (width, height) in [(1, 1), (3, 200), (641, 357), (1366, 768)] {
            let soft = picture(width, height, |_, _| [10, 120, 250]).softened(1.);
            assert_eq!((soft.width, soft.height), (width.div_ceil(3), height.div_ceil(3)));
            assert!(soft.pixels.as_chunks().0.iter().all(|pixel| *pixel == [10, 120, 250, 255]), "{width}×{height}");
        }
    }

    #[test]
    fn lines_as_thin_as_letters_are_gone_and_a_window_is_still_there() {
        for scale in [1_usize, 2, 3] {
            // Black strokes on white every five logical pixels on the left, a dark window on the right.
            let soft = picture(800 * scale, 100 * scale, |x, _| match x / scale {
                x if x < 400 => [if x % 5 == 0 { 0 } else { 255 }; 3],
                _ => [30; 3],
            });
            let soft = soft.softened(scale as f32);
            let row = &soft.pixels[soft.height / 2 * soft.width * 4..][..soft.width * 4];
            let grey: Vec<u8> = row.as_chunks::<4>().0.iter().map(|pixel| pixel[0]).collect();
            let text = &grey[soft.width / 8..soft.width * 3 / 8];
            let (least, most) = (text.iter().min().unwrap(), text.iter().max().unwrap());
            assert!(most - least <= 8, "at {scale}: strokes from {least} to {most}");
            assert!(grey[soft.width / 4] > 180 && grey[soft.width * 3 / 4] < 40, "at {scale}: the window stands out");
        }
    }

    #[test]
    fn it_softens_in_both_directions_alike() {
        let soft = picture(300, 300, |x, y| if (135..165).contains(&x) && (135..165).contains(&y) { [255; 3] } else { [0; 3] }).softened(1.);
        let at = |x: usize, y: usize| soft.pixels[(y * soft.width + x) * 4];
        assert_eq!(at(50, 30), at(30, 50));
        assert!(at(49, 49) > at(41, 49) && at(41, 49).abs_diff(at(49, 41)) <= 1);
    }
}
