//! The colours of a terminal, and what keeps text in them readable.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// What the theme gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub ink: Rgb,
    pub ground: Rgb,
    pub cursor: Rgb,
    /// Black, red, green, yellow, blue, magenta, cyan and white, and the same once more, bright.
    pub ansi: [Rgb; 16],
}

/// What text in the sixteen colours and in the theme's own ink has at least on its ground (WCAG, AA).
pub const READABLE: f64 = 4.5;

/// The contrast of two colours as WCAG 2 counts it, from 1 to 21.
pub fn contrast(one: Rgb, other: Rgb) -> f64 {
    let a = luminance(one) + 0.05;
    let b = luminance(other) + 0.05;
    a.max(b) / a.min(b)
}

/// `ink`, or where that is too close to `ground` the nearest to it that has at least `ratio`: its hue stays and it goes towards white or
/// black, whichever of the two is nearer to being enough.
pub fn readable(ink: Rgb, ground: Rgb, ratio: f64) -> Rgb {
    if contrast(ink, ground) >= ratio {
        return ink;
    }
    let black = Rgb(0, 0, 0);
    let white = Rgb(255, 255, 255);
    let mut best = if contrast(black, ground) > contrast(white, ground) { black } else { white };
    let mut distance = u32::MAX;
    for end in [white, black] {
        if contrast(end, ground) < ratio {
            continue;
        }
        let (mut low, mut high) = (0., 1.);
        for _ in 0..16 {
            let mid = (low + high) / 2.;
            if contrast(ink.mix(end, mid), ground) >= ratio {
                high = mid;
            } else {
                low = mid;
            }
        }
        let candidate = ink.mix(end, high);
        let square = |a: u8, b| u32::from(a.abs_diff(b)).pow(2);
        let d = square(ink.0, candidate.0) + square(ink.1, candidate.1) + square(ink.2, candidate.2);
        if d < distance {
            best = candidate;
            distance = d;
        }
    }
    best
}

fn luminance(Rgb(r, g, b): Rgb) -> f64 {
    let linear = |byte: u8| {
        let c = f64::from(byte) / 255.;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

impl Rgb {
    pub(crate) fn mix(self, other: Rgb, amount: f64) -> Rgb {
        let mix = |a: u8, b: u8| (f64::from(a) * (1. - amount) + f64::from(b) * amount).round() as u8;
        Rgb(mix(self.0, other.0), mix(self.1, other.1), mix(self.2, other.2))
    }
}

impl Palette {
    pub(crate) fn color(&self, index: usize, colors: &alacritty_terminal::term::color::Colors) -> Rgb {
        if let Some(rgb) = colors[index] {
            return Rgb(rgb.r, rgb.g, rgb.b);
        }
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let level = |n| [0, 95, 135, 175, 215, 255][n % 6];
                let n = index - 16;
                Rgb(level(n / 36), level(n / 6), level(n))
            }
            232..=255 => {
                let grey = 8 + (index - 232) as u8 * 10;
                Rgb(grey, grey, grey)
            }
            257 => self.ground,
            258 => self.cursor,
            259..=266 => self.ansi[index - 259],
            _ => self.ink,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_moves_only_as_far_as_needed() {
        let black = Rgb(0, 0, 0);
        let white = Rgb(255, 255, 255);
        assert_eq!(contrast(black, white), 21.);
        assert_eq!(readable(black, white, READABLE), black);
        assert_eq!(readable(black, black, READABLE), Rgb(117, 117, 117));
        assert_eq!(readable(white, white, READABLE), Rgb(118, 118, 118));
        for c in 0..=255 {
            let ground = Rgb(c, 255 - c, c);
            assert!(contrast(readable(ground, ground, READABLE), ground) >= READABLE);
        }
    }
}
