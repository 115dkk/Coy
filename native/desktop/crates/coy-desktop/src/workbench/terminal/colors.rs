//! The colours of a terminal from those of the theme. Red, green and yellow are the theme's own for what failed, what went well and what
//! wants care, blue is its accent, and the two that it has no name for take the strength of their neighbours at a hue of their own. The
//! grid keeps text in them readable on whatever it stands on (`coy_terminal::palette`).

use coy_terminal::{Palette, Rgb};
use gpui_kit::{Hsla, Rgba};

use crate::theme::AppTheme;

pub fn palette(app: &AppTheme) -> Palette {
    let light = app.sheet.l > 0.5;
    let ground = app.sheet;
    let on = |ink: Hsla| over(ink, ground);
    let hue = |degrees: f32, of: Hsla| Hsla { h: degrees / 360., ..of };
    // A bright one is a step nearer to the ink of plain text.
    let bright = |ink: Hsla| Hsla { l: ink.l + (app.text.l - ink.l) * 0.28, ..ink };
    let six = [app.danger, app.success, app.warning, blue(app), hue(300., app.danger), hue(188., app.success)];
    let (black, white) = if light { (app.text, app.border) } else { (Hsla { l: 0., ..ground }, app.text_soft) };
    let mut ansi = [Rgb::default(); 16];
    for (at, ink) in [black].into_iter().chain(six).chain([white]).enumerate() {
        ansi[at] = on(ink);
    }
    for (at, ink) in [app.text_muted].into_iter().chain(six.map(bright)).chain([if light { ground } else { app.text }]).enumerate() {
        ansi[at + 8] = on(ink);
    }
    Palette { ink: on(app.text), ground: on(ground), cursor: on(app.text), ansi }
}

/// The accent, where it is blue; a theme whose accent is another colour has none, and its strength stands in.
fn blue(app: &AppTheme) -> Hsla {
    let accent = app.accent_ink;
    let is_blue = accent.s > 0.2 && (190. ..=265.).contains(&(accent.h * 360.));
    if is_blue { accent } else { Hsla { h: 214. / 360., s: app.danger.s, l: app.danger.l, a: 1. } }
}

/// The ground of a match, and a stronger one for that which was gone to. The grid chooses inks that can be read on them.
pub fn found(app: &AppTheme, current: bool) -> Rgb {
    over(app.warning.opacity(if current { 0.55 } else { 0.25 }), app.sheet)
}

/// A colour that lets the ground through, as it is seen on it.
fn over(ink: Hsla, ground: Hsla) -> Rgb {
    let Rgba { r, g, b, .. } = Rgba::from(ground.blend(ink));
    let byte = |part: f32| (part.clamp(0., 1.) * 255.).round() as u8;
    Rgb(byte(r), byte(g), byte(b))
}

pub fn ink(Rgb(r, g, b): Rgb) -> Hsla {
    let part = |byte: u8| f32::from(byte) / 255.;
    Rgba { r: part(r), g: part(g), b: part(b), a: 1. }.into()
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_terminal::palette::{READABLE, contrast, readable};
    use coy_theme::{Mode, TokenSet};

    use super::*;

    fn theme(mode: Mode) -> AppTheme {
        AppTheme::from_tokens(&TokenSet::build_with(mode, None, &[]))
    }

    #[test]
    fn text_in_the_sixteen_colours_is_readable_in_both_themes() {
        for mode in [Mode::Light, Mode::Dark] {
            let palette = palette(&theme(mode));
            for (at, ink) in palette.ansi.into_iter().chain([palette.ink]).enumerate() {
                assert!(contrast(readable(ink, palette.ground, READABLE), palette.ground) >= READABLE, "{at} in {mode:?}");
            }
            // What a program marks something with needs no help: only black and white do on their own ground.
            for at in (1..7).chain(8..15) {
                assert!(contrast(palette.ansi[at], palette.ground) >= READABLE, "{at} in {mode:?} is {:?}", palette.ansi[at]);
            }
        }
    }

    #[test]
    fn a_match_and_the_one_that_is_shown_can_be_told_apart() {
        for mode in [Mode::Light, Mode::Dark] {
            let app = theme(mode);
            let (any, current) = (found(&app, false), found(&app, true));
            assert!(contrast(any, palette(&app).ground) >= 1.3 && contrast(any, current) >= 1.4, "{mode:?}");
        }
    }

    #[test]
    fn no_two_colours_are_the_same() {
        for mode in [Mode::Light, Mode::Dark] {
            let ansi = palette(&theme(mode)).ansi;
            for (at, one) in ansi.iter().enumerate() {
                assert!(!ansi[at + 1..].contains(one), "{at} in {mode:?}: {ansi:?}");
            }
        }
    }
}
