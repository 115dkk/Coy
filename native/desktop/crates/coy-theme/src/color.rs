//! Colours: sRGB with straight alpha, every colour form the token sheets and theme files use, CSS Color 5
//! `color-mix()` in srgb, and the colour arithmetic of Mixdog's `skin-color.ts` (blending, contrast ratio, fitting an
//! ink to a contrast target).
//!
//! The arithmetic works on 8-bit colours ([`Hex`]) in `f64`, step for step as the reference does in JavaScript, so the
//! contrast guard built on it reaches the same colours the reference reaches.

use std::fmt;
use std::sync::OnceLock;

use crate::syntax::{self, Cv};

/// An sRGB colour with straight (not premultiplied) alpha. Every channel, alpha too, runs from 0 to 1, as in GPUI's
/// own `Rgba`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const TRANSPARENT: Rgba = Rgba::new(0.0, 0.0, 0.0, 0.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Rgba {
        Rgba { r, g, b, a }
    }

    /// Reads one colour: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()` and `rgba()` (comma or space syntax), a
    /// named colour, `transparent`, or `color-mix(in srgb, …)` over any of these. `None` for anything else, and for
    /// `currentColor`, which is whatever ink the element inherits.
    pub fn parse(text: &str) -> Option<Rgba> {
        match syntax::trim(&syntax::parse(text)) {
            [one] => from_cv(one).map(Color::to_rgba),
            _ => None,
        }
    }

    /// The colour in 8 bits per channel, with an alpha byte when it is not opaque.
    pub fn to_hex(self) -> Hex {
        let byte = |channel: f32| round_byte(f64::from(channel) * 255.0);
        let alpha = (self.a < 1.0).then(|| byte(self.a));
        Hex { rgb: [byte(self.r), byte(self.g), byte(self.b)], alpha }
    }
}

/// A colour in `f64`, channels 0 to 1 with straight alpha: what the evaluator computes in before it hands out
/// [`Rgba`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Color {
    const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    /// Narrowed to f32 (GPUI's own colour type); the evaluator keeps f64 until here.
    pub fn to_rgba(self) -> Rgba {
        Rgba::new(self.r as f32, self.g as f32, self.b as f32, self.a as f32)
    }
}

/// An 8-bit sRGB colour as the reference code writes one: `#rrggbb`, or `#rrggbbaa` when it carries an alpha byte. Two
/// values are equal exactly when the reference's strings are, so `#rrggbbff` and `#rrggbb` differ here as they do
/// there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hex {
    pub rgb: [u8; 3],
    pub alpha: Option<u8>,
}

impl Hex {
    pub const WHITE: Hex = Hex::new(255, 255, 255);
    pub const BLACK: Hex = Hex::new(0, 0, 0);

    pub const fn new(r: u8, g: u8, b: u8) -> Hex {
        Hex { rgb: [r, g, b], alpha: None }
    }

    /// Reads `#rgb`, `#rrggbb` or `#rrggbbaa` in either case, and nothing else (the forms the reference's own colour
    /// strings take).
    pub fn parse(text: &str) -> Option<Hex> {
        let digits = text.strip_prefix('#')?;
        if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let pair = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
        match digits.len() {
            3 => {
                let nibble = |at: usize| u8::from_str_radix(&digits[at..=at], 16).ok().map(|value| value * 17);
                Some(Hex::new(nibble(0)?, nibble(1)?, nibble(2)?))
            }
            6 => Some(Hex::new(pair(0)?, pair(2)?, pair(4)?)),
            8 => Some(Hex { rgb: [pair(0)?, pair(2)?, pair(4)?], alpha: Some(pair(6)?) }),
            _ => None,
        }
    }

    /// The colour without its alpha byte (the reference's `hex.slice(0, 7)`).
    pub fn opaque(self) -> Hex {
        Hex { alpha: None, ..self }
    }

    pub fn to_rgba(self) -> Rgba {
        self.to_color().to_rgba()
    }

    pub(crate) fn to_color(self) -> Color {
        let [r, g, b] = self.rgb.map(|channel| f64::from(channel) / 255.0);
        let a = self.alpha.map_or(1.0, |alpha| f64::from(alpha) / 255.0);
        Color { r, g, b, a }
    }
}

impl fmt::Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.rgb;
        write!(f, "#{r:02x}{g:02x}{b:02x}")?;
        if let Some(alpha) = self.alpha {
            write!(f, "{alpha:02x}")?;
        }
        Ok(())
    }
}

/// A channel value rounded to a byte as JavaScript's `Math.round` does for values in range.
pub(crate) fn round_byte(value: f64) -> u8 {
    // Clamped first, so the cast cannot truncate.
    value.round().clamp(0.0, 255.0) as u8
}

/// One colour component value, or `None` (not a colour, or `currentColor`).
pub(crate) fn from_cv(cv: &Cv) -> Option<Color> {
    match cv {
        Cv::Hash(digits) => hash(digits),
        Cv::Ident(name) if name.eq_ignore_ascii_case("transparent") => Some(Color::TRANSPARENT),
        Cv::Ident(name) => named(name),
        Cv::Function(name, args) if name == "rgb" || name == "rgba" => rgb(args),
        Cv::Function(name, args) if name == "color-mix" => mix(args),
        _ => None,
    }
}

fn hash(digits: &str) -> Option<Color> {
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let nibble = |at: usize| u8::from_str_radix(&digits[at..=at], 16).ok().map(|value| f64::from(value * 17) / 255.0);
    let pair = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok().map(|value| f64::from(value) / 255.0);
    let (r, g, b, a) = match digits.len() {
        3 => (nibble(0)?, nibble(1)?, nibble(2)?, 1.0),
        4 => (nibble(0)?, nibble(1)?, nibble(2)?, nibble(3)?),
        6 => (pair(0)?, pair(2)?, pair(4)?, 1.0),
        8 => (pair(0)?, pair(2)?, pair(4)?, pair(6)?),
        _ => return None,
    };
    Some(Color { r, g, b, a })
}

fn rgb(args: &[Cv]) -> Option<Color> {
    let args = syntax::trim(args);
    let (channels, alpha): (Vec<&Cv>, Option<&Cv>) = if args.contains(&Cv::Comma) {
        // Legacy syntax: three numbers or three percentages, and an alpha, between commas.
        let parts = syntax::split_commas(args);
        if parts.len() != 3 && parts.len() != 4 {
            return None;
        }
        fn single(part: &[Cv]) -> Option<&Cv> {
            match part {
                [one] => Some(one),
                _ => None,
            }
        }
        let channels: Vec<&Cv> = parts[..3].iter().map(|part| single(part)).collect::<Option<_>>()?;
        let same_kind = channels.iter().all(|cv| matches!(cv, Cv::Number(_))) || channels.iter().all(|cv| matches!(cv, Cv::Percentage(_)));
        if !same_kind {
            return None;
        }
        let alpha = match parts.get(3) {
            Some(part) => Some(single(part)?),
            None => None,
        };
        (channels, alpha)
    } else {
        // Space syntax: three channels, then `/ alpha`.
        let items: Vec<&Cv> = args.iter().filter(|cv| **cv != Cv::Whitespace).collect();
        match items[..] {
            [r, g, b] => (vec![r, g, b], None),
            [r, g, b, Cv::Delim('/'), a] => (vec![r, g, b], Some(a)),
            _ => return None,
        }
    };
    let channel = |cv: &Cv| match cv {
        Cv::Number(value) => Some((value / 255.0).clamp(0.0, 1.0)),
        Cv::Percentage(value) => Some((value / 100.0).clamp(0.0, 1.0)),
        Cv::Ident(name) if name.eq_ignore_ascii_case("none") => Some(0.0),
        _ => None,
    };
    let a = match alpha {
        None => 1.0,
        Some(Cv::Number(value)) => value.clamp(0.0, 1.0),
        Some(Cv::Percentage(value)) => (value / 100.0).clamp(0.0, 1.0),
        Some(Cv::Ident(name)) if name.eq_ignore_ascii_case("none") => 0.0,
        Some(_) => return None,
    };
    Some(Color { r: channel(channels[0])?, g: channel(channels[1])?, b: channel(channels[2])?, a })
}

fn mix(args: &[Cv]) -> Option<Color> {
    let parts = syntax::split_commas(args);
    let [space, first, second] = parts[..] else {
        return None;
    };
    let words: Vec<&Cv> = space.iter().filter(|cv| **cv != Cv::Whitespace).collect();
    match words[..] {
        [Cv::Ident(keyword), Cv::Ident(name)] if keyword.eq_ignore_ascii_case("in") && name.eq_ignore_ascii_case("srgb") => {}
        _ => return None,
    }
    let part = |part: &[Cv]| -> Option<(Color, Option<f64>)> {
        let items: Vec<&Cv> = part.iter().filter(|cv| **cv != Cv::Whitespace).collect();
        match items[..] {
            [color] => Some((from_cv(color)?, None)),
            [color, Cv::Percentage(weight)] | [Cv::Percentage(weight), color] if (0.0..=100.0).contains(weight) => Some((from_cv(color)?, Some(*weight))),
            _ => None,
        }
    };
    let (x, p) = part(first)?;
    let (y, q) = part(second)?;
    Some(color_mix(x, p, y, q))
}

/// CSS Color 5 `color-mix(in srgb, x p%, y q%)`: the percentages normalised (an omitted one is the rest of 100%, two
/// omitted are 50% each, two that sum to other than 100% are scaled to it and, under 100%, scale the alpha too), and
/// the colours interpolated premultiplied, so a transparent side adds no colour. Two zero percentages give the even mix
/// at no alpha, as Chromium computes it.
pub(crate) fn color_mix(x: Color, p: Option<f64>, y: Color, q: Option<f64>) -> Color {
    let (p, q) = match (p, q) {
        (None, None) => (50.0, 50.0),
        (Some(p), None) => (p, 100.0 - p),
        (None, Some(q)) => (100.0 - q, q),
        (Some(p), Some(q)) => (p, q),
    };
    let sum = p + q;
    let (wx, wy, multiplier) = if sum == 0.0 { (0.5, 0.5, 0.0) } else { (p / sum, q / sum, (sum / 100.0).min(1.0)) };
    let alpha = x.a * wx + y.a * wy;
    let channel = |a: f64, b: f64| if alpha == 0.0 { 0.0 } else { (a * x.a * wx + b * y.a * wy) / alpha };
    Color { r: channel(x.r, y.r), g: channel(x.g, y.g), b: channel(x.b, y.b), a: alpha * multiplier }
}

/// The CSS named colours (CSS Color 4), as Chromium computes them.
const NAMED: &str = concat!(
    "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 black 000000 ",
    "blanchedalmond ffebcd blue 0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 ",
    "chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b ",
    "darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki bdb76b ",
    "darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a ",
    "darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f darkslategrey 2f4f4f darkturquoise 00ced1 ",
    "darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dimgrey 696969 dodgerblue 1e90ff firebrick b22222 ",
    "floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod daa520 ",
    "gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ",
    "ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 ",
    "lightcoral f08080 lightcyan e0ffff lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 ",
    "lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 lightslategrey 778899 ",
    "lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff maroon 800000 ",
    "mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 ",
    "mediumslateblue 7b68ee mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 ",
    "mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 ",
    "olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee ",
    "palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 ",
    "purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 ",
    "sandybrown f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd ",
    "slategray 708090 slategrey 708090 snow fffafa springgreen 00ff7f steelblue 4682b4 tan d2b48c teal 008080 thistle d8bfd8 ",
    "tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 ",
    "yellowgreen 9acd32",
);

fn named(name: &str) -> Option<Color> {
    let mut words = NAMED.split_ascii_whitespace();
    while let (Some(known), Some(digits)) = (words.next(), words.next()) {
        if known.eq_ignore_ascii_case(name) {
            return hash(digits);
        }
    }
    None
}

// The arithmetic of skin-color.ts, on 8-bit colours. Like the reference, which reads a colour string's first six hex
// digits, every function here ignores an alpha byte.

/// The contrast body text needs (WCAG AA).
pub const TEXT_CONTRAST: f64 = 4.5;

/// Luminance where white and black ink contrast equally: lighter backdrops take darker ink, darker ones lighter ink.
const INK_PIVOT: f64 = 0.179;

/// An sRGB byte made linear, as WCAG 2's relative luminance does (with its 0.03928 threshold).
fn linear(channel: u8) -> f64 {
    static TABLE: OnceLock<[f64; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|value| {
            let c = f64::from(u8::try_from(value).unwrap_or(u8::MAX)) / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        })
    });
    table[usize::from(channel)]
}

/// WCAG 2 relative luminance.
pub fn luminance(color: Hex) -> f64 {
    let [r, g, b] = color.rgb.map(linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG 2 contrast ratio, 1 to 21.
pub fn contrast_ratio(a: Hex, b: Hex) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x >= y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

/// `top` laid over `bottom` at `alpha`, in sRGB like CSS `color-mix()`, rounded to bytes.
pub fn blend(top: Hex, bottom: Hex, alpha: f64) -> Hex {
    let channel = |at: usize| round_byte(f64::from(top.rgb[at]) * alpha + f64::from(bottom.rgb[at]) * (1.0 - alpha));
    Hex::new(channel(0), channel(1), channel(2))
}

/// Hue (degrees), saturation and lightness of channels given from 0 to 1.
pub fn rgb_to_hsl(r: f64, g: f64, b: f64) -> [f64; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if max == min {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, s, l]
}

/// The colour of a hue (degrees), saturation and lightness, rounded to bytes.
pub fn hsl_to_hex(h: f64, s: f64, l: f64) -> Hex {
    let k = |n: f64| (n + h / 30.0) % 12.0;
    let a = s * l.min(1.0 - l);
    let channel = |n: f64| round_byte(255.0 * (l - a * (-1.0_f64).max((k(n) - 3.0).min(9.0 - k(n)).min(1.0))));
    Hex::new(channel(0.0), channel(8.0), channel(4.0))
}

fn hex_to_hsl(color: Hex) -> [f64; 3] {
    let [r, g, b] = color.rgb.map(|channel| f64::from(channel) / 255.0);
    rgb_to_hsl(r, g, b)
}

/// Readable ink on a fill: whichever of white and near-black contrasts more.
pub fn ink_on(fill: Hex) -> Hex {
    const DARK_INK: Hex = Hex::new(0x1a, 0x1a, 0x1a);
    if contrast_ratio(fill, Hex::WHITE) >= contrast_ratio(fill, DARK_INK) { Hex::WHITE } else { DARK_INK }
}

/// Nudge an ink's lightness away from its backdrops (same hue and saturation) until it holds `target` against every one
/// of them; white or black, whichever holds better, when no lightness does. A passing ink comes back unchanged.
pub fn fit_ink(ink: Hex, backdrops: &[Hex], target: f64) -> Hex {
    let ok = |color: Hex| backdrops.iter().all(|&backdrop| contrast_ratio(color, backdrop) >= target);
    if ok(ink) {
        return ink;
    }
    let [h, s, l] = hex_to_hsl(ink);
    let count = f64::from(u32::try_from(backdrops.len()).unwrap_or(u32::MAX));
    let average = backdrops.iter().fold(0.0, |sum, &backdrop| sum + luminance(backdrop)) / count;
    let direction = if average > INK_PIVOT { -1.0 } else { 1.0 };
    for step in 1..=100_u8 {
        let candidate = hsl_to_hex(h, s, (l + direction * f64::from(step) * 0.01).clamp(0.0, 1.0));
        if ok(candidate) {
            return candidate;
        }
    }
    let worst = |color: Hex| backdrops.iter().map(|&backdrop| contrast_ratio(color, backdrop)).fold(f64::INFINITY, f64::min);
    if worst(Hex::WHITE) >= worst(Hex::BLACK) { Hex::WHITE } else { Hex::BLACK }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba(text: &str) -> [f32; 4] {
        let color = Rgba::parse(text).unwrap_or_else(|| panic!("{text} is a colour"));
        [color.r, color.g, color.b, color.a]
    }

    fn close(actual: [f32; 4], expected: [f32; 4]) -> bool {
        actual.iter().zip(expected).all(|(a, e)| (a - e).abs() < 1e-6)
    }

    #[test]
    fn reads_every_form_the_files_use() {
        assert_eq!(rgba("#fff"), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(rgba("#ABC"), rgba("#aabbcc"));
        assert!(close(rgba("#f008"), [1.0, 0.0, 0.0, 136.0 / 255.0]));
        assert!(close(rgba("#ffffff20"), [1.0, 1.0, 1.0, 32.0 / 255.0]));
        assert!(close(rgba("rgba(255, 255, 255, 0.035)"), [1.0, 1.0, 1.0, 0.035]));
        assert!(close(rgba("rgb(0 0 0 / 16%)"), [0.0, 0.0, 0.0, 0.16]));
        assert!(close(rgba("rgb(255 255 255)"), [1.0, 1.0, 1.0, 1.0]));
        assert!(close(rgba("rgb(50% 64 100 / 30%)"), [0.5, 64.0 / 255.0, 100.0 / 255.0, 0.3]));
        assert!(close(rgba("rgba(10%, 20%, 30%, 40%)"), [0.1, 0.2, 0.3, 0.4]));
        assert!(close(rgba("rgb(300 -5 20)"), [1.0, 0.0, 20.0 / 255.0, 1.0]));
        assert_eq!(rgba("transparent"), [0.0; 4]);
        assert_eq!(rgba("White"), [1.0; 4]);
        assert!(close(rgba("rebeccapurple"), [102.0 / 255.0, 51.0 / 255.0, 153.0 / 255.0, 1.0]));
    }

    #[test]
    fn refuses_what_is_not_a_colour() {
        for text in ["currentColor", "#ggg", "#12345", "rgb(1, 2)", "rgb(1, 2%, 3)", "rgb(1 2 3 4)", "1px solid red", "var(--x)", "none"] {
            assert_eq!(Rgba::parse(text), None, "{text}");
        }
    }

    #[test]
    fn color_mix_interpolates_premultiplied() {
        // One percentage: the other side takes the rest.
        assert!(close(rgba("color-mix(in srgb, #fff 87.5%, #000)"), [0.875, 0.875, 0.875, 1.0]));
        // None: half each. A percentage may come before its colour.
        assert!(close(rgba("color-mix(in srgb, red, blue)"), [0.5, 0.0, 0.5, 1.0]));
        assert!(close(rgba("color-mix(in srgb, 25% red, blue)"), [0.25, 0.0, 0.75, 1.0]));
        // Transparent adds no colour, only takes alpha away.
        assert!(close(rgba("color-mix(in srgb, #ffffff20 72%, transparent)"), [1.0, 1.0, 1.0, 0.72 * 32.0 / 255.0]));
        assert!(close(rgba("color-mix(in srgb, transparent, transparent)"), [0.0; 4]));
        // Translucent sides weigh by their alpha.
        let red = 0.5 * 0.3 / 0.85;
        assert!(close(rgba("color-mix(in srgb, rgb(255 0 0 / 50%) 30%, rgb(0 0 255 / 100%))"), [red, 0.0, 1.0 - red, 0.85]));
        // Percentages over 100% are scaled down; under 100% they also scale the alpha.
        assert!(close(rgba("color-mix(in srgb, red 100%, blue 50%)"), [2.0 / 3.0, 0.0, 1.0 / 3.0, 1.0]));
        assert!(close(rgba("color-mix(in srgb, red 20%, blue 30%)"), [0.4, 0.0, 0.6, 0.5]));
        // Two zeros: the even mix at no alpha (Chromium).
        assert!(close(rgba("color-mix(in srgb, red 0%, blue 0%)"), [0.5, 0.0, 0.5, 0.0]));
        // Nested, and in other colour forms.
        assert!(close(rgba("color-mix(in srgb, #808080 10%, color-mix(in srgb, #ffffff 65%, rgb(0 0 0)))"), {
            let inner = 0.65_f32;
            let outer = 0.1 * 128.0 / 255.0 + 0.9 * inner;
            [outer, outer, outer, 1.0]
        }));
    }

    #[test]
    fn color_mix_refuses_bad_arguments() {
        for text in [
            "color-mix(in oklab, red, blue)",
            "color-mix(red, blue)",
            "color-mix(in srgb, red 120%, blue)",
            "color-mix(in srgb, red -1%, blue)",
            "color-mix(in srgb, red 10% 20%, blue)",
            "color-mix(in srgb, currentColor, blue)",
        ] {
            assert_eq!(Rgba::parse(text), None, "{text}");
        }
    }

    #[test]
    fn hex_round_trips_as_the_reference_writes_it() {
        assert_eq!(Hex::parse("#ABC").map(|hex| hex.to_string()), Some("#aabbcc".into()));
        assert_eq!(Hex::parse("#ffffff20").map(|hex| hex.to_string()), Some("#ffffff20".into()));
        assert_ne!(Hex::parse("#123456ff"), Hex::parse("#123456"));
        assert_eq!(Hex::parse("#123456ff").map(Hex::opaque), Hex::parse("#123456"));
        assert_eq!(Hex::parse("#12345"), None);
        assert_eq!(Rgba::new(1.0, 0.5, 0.0, 0.5).to_hex().to_string(), "#ff800080");
    }

    #[test]
    fn contrast_and_luminance_follow_wcag() {
        assert!((contrast_ratio(Hex::WHITE, Hex::BLACK) - 21.0).abs() < 1e-12);
        assert!((contrast_ratio(Hex::BLACK, Hex::WHITE) - 21.0).abs() < 1e-12);
        assert_eq!(contrast_ratio(Hex::new(0x77, 0x77, 0x77), Hex::new(0x77, 0x77, 0x77)), 1.0);
        // #777 on white is the classic 4.48:1.
        assert!((contrast_ratio(Hex::new(0x77, 0x77, 0x77), Hex::WHITE) - 4.478).abs() < 1e-3);
        assert!((luminance(Hex::new(0, 0, 10)) - 0.0722 * 10.0 / 255.0 / 12.92).abs() < 1e-15);
    }

    #[test]
    fn blend_and_hsl_round_like_the_reference() {
        assert_eq!(blend(Hex::WHITE, Hex::BLACK, 0.5), Hex::new(128, 128, 128));
        assert_eq!(blend(Hex::new(0xff, 0x6e, 0x69), Hex::new(0x11, 0x11, 0x13), 0.16), Hex::new(0x37, 0x20, 0x21));
        let [h, s, l] = rgb_to_hsl(1.0, 0.0, 0.0);
        assert_eq!([h, s, l], [0.0, 1.0, 0.5]);
        assert_eq!(hsl_to_hex(h, s, l), Hex::new(255, 0, 0));
        assert_eq!(hsl_to_hex(210.0, 1.0, 0.5), Hex::new(0, 128, 255));
        assert_eq!(ink_on(Hex::new(0x19, 0x67, 0xd2)), Hex::WHITE);
        assert_eq!(ink_on(Hex::new(0xff, 0xd2, 0x3f)), Hex::new(0x1a, 0x1a, 0x1a));
    }

    #[test]
    fn fit_ink_moves_lightness_away_from_its_backdrops() {
        let canvas = Hex::new(0x11, 0x11, 0x13);
        // A passing ink is left alone.
        assert_eq!(fit_ink(Hex::new(0xe9, 0xe9, 0xe9), &[canvas], TEXT_CONTRAST), Hex::new(0xe9, 0xe9, 0xe9));
        // A dark blue on a dark canvas is lightened, same hue, just past the target.
        let fitted = fit_ink(Hex::new(0x26, 0x8b, 0xd2), &[Hex::new(0x00, 0x2b, 0x36)], 6.0);
        assert!(contrast_ratio(fitted, Hex::new(0x00, 0x2b, 0x36)) >= 6.0);
        assert!(luminance(fitted) > luminance(Hex::new(0x26, 0x8b, 0xd2)));
        // On a light backdrop it darkens.
        let darkened = fit_ink(Hex::new(0xeb, 0xcb, 0x8b), &[Hex::new(0xec, 0xef, 0xf4)], TEXT_CONTRAST);
        assert!(luminance(darkened) < luminance(Hex::new(0xeb, 0xcb, 0x8b)));
        assert!(contrast_ratio(darkened, Hex::new(0xec, 0xef, 0xf4)) >= TEXT_CONTRAST);
        // Out of reach (21:1 on mid grey): the better of white and black.
        assert_eq!(fit_ink(Hex::new(0x80, 0x80, 0x80), &[Hex::new(0x76, 0x76, 0x76)], 21.0), Hex::BLACK);
    }
}
