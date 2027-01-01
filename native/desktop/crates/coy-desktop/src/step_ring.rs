//! A ring that fills with the steps that are done. While somebody is at them, a light goes round the part that is left, by the clock of the marks
//! of running work; it stands still when nobody is.

use std::f32::consts::TAU;

use gpui_kit::*;

use crate::working_mark;

/// The light and its tail, as a part of the ring, in pieces that grow brighter towards its head.
const LIGHT: f32 = 0.25;
const PIECES: usize = 6;
/// How much of its ink the ring has where nothing is done yet.
const GROUND: f32 = 0.2;
/// How much the light adds at its head. It never looks like what is done.
const BRIGHTEST: f32 = 0.4;

#[derive(IntoElement)]
pub struct StepRing {
    part: f32,
    ink: Hsla,
    size: Pixels,
    /// How thick it is, as a part of its size.
    weight: f32,
    moves: bool,
}

impl StepRing {
    /// `part`: how much is done, from 0 to 1.
    pub fn new(part: f32, ink: Hsla, size: Pixels) -> Self {
        StepRing { part, ink, size, weight: 0.14, moves: false }
    }

    /// One that goes round something else.
    pub fn thin(self) -> Self {
        StepRing { weight: 0.075, ..self }
    }

    /// Somebody is at it.
    pub fn moves(self, moves: bool) -> Self {
        StepRing { moves, ..self }
    }
}

/// The pieces of the light that lie on what is left of the ring, each with its brightness. `head` is where the light is on its way round.
fn light(part: f32, head: f32) -> Vec<(f32, f32, f32)> {
    let piece = LIGHT / PIECES as f32;
    let pieces = (0..PIECES).flat_map(|at| {
        let from = head - LIGHT + piece * at as f32;
        // What lies before the top of the ring is at its end.
        [from, from + 1.].map(|from| (from.max(part), (from + piece).min(1.), (at + 1) as f32 / PIECES as f32))
    });
    pieces.filter(|(from, to, _)| to > from).collect()
}

impl RenderOnce for StepRing {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let StepRing { part, ink, size, weight, moves } = self;
        let head = moves.then(|| working_mark::turned(cx));
        let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
            let width = size * weight;
            let radius = (size - width) / 2.;
            // From the top, as a clock goes.
            let spot = |at: f32| {
                let (sin, cos) = (at * TAU).sin_cos();
                bounds.center() + point(radius * sin, -radius * cos)
            };
            let mut arc = |from: f32, to: f32, ink: Hsla| {
                let mut path = PathBuilder::stroke(width);
                path.move_to(spot(from));
                let bends = ((to - from) * 48.).ceil().max(1.) as usize;
                (1..=bends).for_each(|at| path.line_to(spot(from + (to - from) * at as f32 / bends as f32)));
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
            };
            if part < 1. {
                arc(part.max(0.), 1., ink.opacity(GROUND));
            }
            for (from, to, bright) in head.map(|head| light(part, head)).unwrap_or_default() {
                arc(from, to, ink.opacity(bright * BRIGHTEST));
            }
            if part > 0. {
                arc(0., part.min(1.), ink);
            }
        };
        canvas(|_, _, _| (), paint).flex_none().size(size)
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::{LIGHT, light};

    /// How much of the ring is lit.
    fn lit(part: f32, head: f32) -> f32 {
        light(part, head).iter().map(|(from, to, _)| to - from).sum()
    }

    #[test]
    fn the_light_goes_only_over_what_is_left() {
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        assert!(near(lit(0., 0.5), LIGHT) && near(lit(0., 0.1), LIGHT), "round the whole of an empty ring, over its top as well");
        assert!(near(lit(0.5, 0.4), 0.) && near(lit(0.5, 0.6), 0.1) && near(lit(0.5, 0.9), LIGHT));
        assert!(near(lit(1., 0.7), 0.));
        assert!(light(0.25, 0.1).iter().all(|(from, to, _)| *from >= 0.25 && *to <= 1.));
        let bright: Vec<f32> = light(0., 0.5).iter().map(|(.., bright)| *bright).collect();
        assert!(bright.windows(2).all(|pair| pair[0] < pair[1]), "its head is the brightest");
    }
}
