//! Coy's mark on its ground, as `native/install/icon/coy.svg` has it, drawn in the size that the tray asks for, so that it is sharp at every
//! scale. The ground is dark and the mark is bright: it can be told on a light taskbar and on a dark one.

const GROUND: [u8; 3] = [0x18, 0x18, 0x1b];
const MARK: [u8; 3] = [0x5b, 0xb0, 0xff];
/// The dot of somebody who waits.
const WAITS: [u8; 3] = [0xff, 0xb0, 0x20];
/// The part of the drawing that is shown, in its own units.
const LEFT_TOP: f32 = 24.;
const SIDE: f32 = 60.;
const CORNER: f32 = 13.;
const MIDDLE: f32 = 54.;
const RING: f32 = 17.;
/// Half of its width. At the size of a tray the stroke of the drawing is thin.
const STROKE: f32 = 3.4;
const SMALL_STROKE: f32 = 4.2;
const ENDS: [(f32, f32); 2] = [(65.38, 41.36), (65.38, 66.64)];
const DOT: (f32, f32) = (65.9, 54.);
/// Where the dot of somebody who waits is, how large it is, and how much is free around it.
const WAITING: (f32, f32) = (71., 37.);
const WAITING_SIZE: f32 = 13.;
const FREE: f32 = 4.;
/// Each pixel is looked at in so many places a side.
const PLACES: u32 = 8;

/// RGBA, not multiplied by the alpha, from the top left.
pub fn draw(size: u32, marked: bool) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    let at = |pixel: u32, place: u32| LEFT_TOP + (pixel as f32 + (place as f32 + 0.5) / PLACES as f32) * SIDE / size as f32;
    let stroke = if size <= 24 { SMALL_STROKE } else { STROKE };
    for row in 0..size {
        for column in 0..size {
            let (mut sum, mut seen) = ([0u32; 3], 0);
            for place in 0..PLACES * PLACES {
                if let Some(color) = color_at(at(column, place % PLACES), at(row, place / PLACES), stroke, marked) {
                    seen += 1;
                    sum.iter_mut().zip(color).for_each(|(sum, part)| *sum += u32::from(part));
                }
            }
            pixels.extend(sum.map(|part| part.checked_div(seen).unwrap_or(0) as u8));
            pixels.push((seen * 255 / (PLACES * PLACES)) as u8);
        }
    }
    pixels
}

fn color_at(x: f32, y: f32, stroke: f32, marked: bool) -> Option<[u8; 3]> {
    let near = |(cx, cy): (f32, f32), radius: f32| (x - cx).hypot(y - cy) <= radius;
    if marked && near(WAITING, WAITING_SIZE + FREE) {
        return near(WAITING, WAITING_SIZE).then_some(WAITS);
    }
    let opening = (ENDS[1].1 - MIDDLE).atan2(ENDS[1].0 - MIDDLE);
    let on_ring = ((x - MIDDLE).hypot(y - MIDDLE) - RING).abs() <= stroke && (y - MIDDLE).atan2(x - MIDDLE).abs() >= opening;
    if on_ring || ENDS.into_iter().any(|end| near(end, stroke)) || near(DOT, stroke * 1.25) {
        return Some(MARK);
    }
    let beyond = |at: f32| (LEFT_TOP + CORNER - at).max(at - (LEFT_TOP + SIDE - CORNER)).max(0.);
    (beyond(x).hypot(beyond(y)) <= CORNER).then_some(GROUND)
}

#[cfg(test)]
mod tests {
    use super::{MARK, WAITS, draw};

    #[test]
    fn the_mark_can_be_told_in_every_size() {
        for size in [16, 20, 22, 24, 32, 48, 64] {
            let (plain, marked) = (draw(size, false), draw(size, true));
            assert_eq!(plain.len(), (size * size * 4) as usize);
            let at = |picture: &[u8], x: f32, y: f32| {
                let pixel = ((y * size as f32) as u32 * size + (x * size as f32) as u32) as usize * 4;
                <[u8; 4]>::try_from(&picture[pixel..pixel + 4]).unwrap()
            };
            // Nothing in the corner, and the ring on the left.
            assert_eq!(at(&plain, 0., 0.)[3], 0, "{size}");
            assert_eq!(at(&plain, 13. / 60., 0.5), [MARK[0], MARK[1], MARK[2], 255], "{size}");
            assert_eq!(at(&marked, 47. / 60., 13. / 60.), [WAITS[0], WAITS[1], WAITS[2], 255], "{size}");
        }
    }
}
