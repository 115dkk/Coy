//! Box-drawing characters, blocks and their like as shapes: a font leaves gaps between them as soon as a cell is not as high as the font
//! thinks, and lines that a program draws must join.

/// A rectangle in a cell, in pixels of the screen from its top left corner, and how much of the ink it lays on (1 covers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub ink: f32,
}

/// Whether a character is drawn by [`pieces`].
pub fn is_drawn(sign: char) -> bool {
    matches!(sign,'\u{2500}'..='\u{259f}' | '\u{e0b0}'..='\u{e0b3}')
}

/// The pieces of a character in a cell of this size; none for one that [`is_drawn`] denies. Pieces of one character do not overlap, unless
/// both cover.
pub fn pieces(sign: char, width: u32, height: u32) -> Vec<Piece> {
    if !is_drawn(sign) || width == 0 || height == 0 {
        return Vec::new();
    }
    let light = ((height as f64 / 16.).round() as u32).max(1);
    match sign {
        '▀'..='▟' => blocks(sign, width, height),
        '╭'..='╳' | '\u{e0b0}'..='\u{e0b3}' => curves(sign, width, height, light),
        _ => lines(sign, width, height, light),
    }
}

// Left, right, up and down in Unicode order. 1 is light, 2 heavy and 3 double.
const ARMS: [&[u8; 4]; 128] = [
    b"1100", b"2200", b"0011", b"0022", b"1100", b"2200", b"0011", b"0022", // ─━│┃┄┅┆┇
    b"1100", b"2200", b"0011", b"0022", b"0101", b"0201", b"0102", b"0202", // ┈┉┊┋┌┍┎┏
    b"1001", b"2001", b"1002", b"2002", b"0110", b"0210", b"0120", b"0220", // ┐┑┒┓└┕┖┗
    b"1010", b"2010", b"1020", b"2020", b"0111", b"0211", b"0121", b"0112", // ┘┙┚┛├┝┞┟
    b"0122", b"0221", b"0212", b"0222", b"1011", b"2011", b"1021", b"1012", // ┠┡┢┣┤┥┦┧
    b"1022", b"2021", b"2012", b"2022", b"1101", b"2101", b"1201", b"2201", // ┨┩┪┫┬┭┮┯
    b"1102", b"2102", b"1202", b"2202", b"1110", b"2110", b"1210", b"2210", // ┰┱┲┳┴┵┶┷
    b"1120", b"2120", b"1220", b"2220", b"1111", b"2111", b"1211", b"2211", // ┸┹┺┻┼┽┾┿
    b"1121", b"1112", b"1122", b"2121", b"1221", b"2112", b"1212", b"2221", // ╀╁╂╃╄╅╆╇
    b"2212", b"2122", b"1222", b"2222", b"1100", b"2200", b"0011", b"0022", // ╈╉╊╋╌╍╎╏
    b"3300", b"0033", b"0301", b"0103", b"0303", b"3001", b"1003", b"3003", // ═║╒╓╔╕╖╗
    b"0310", b"0130", b"0330", b"3010", b"1030", b"3030", b"0311", b"0133", // ╘╙╚╛╜╝╞╟
    b"0333", b"3011", b"1033", b"3033", b"3301", b"1103", b"3303", b"3310", // ╠╡╢╣╤╥╦╧
    b"1130", b"3330", b"3311", b"1133", b"3333", b"0101", b"1001", b"1010", // ╨╩╪╫╬╭╮╯
    b"0110", b"0000", b"0000", b"0000", b"1000", b"0010", b"0100", b"0001", // ╰╱╲╳╴╵╶╷
    b"2000", b"0020", b"0200", b"0002", b"1200", b"0012", b"2100", b"0021", // ╸╹╺╻╼╽╾╿
];

fn rect(x: u32, y: u32, width: u32, height: u32) -> Piece {
    Piece { x, y, width, height, ink: 1. }
}

fn blocks(sign: char, w: u32, h: u32) -> Vec<Piece> {
    let eighths = |size: u32, n: u32| ((u64::from(size) * u64::from(n) + 4) / 8).max(1) as u32;
    let x = w.div_ceil(2);
    let y = h.div_ceil(2);
    let code = sign as u32;
    let piece = match sign {
        '▀' => rect(0, 0, w, y),
        '▁'..='█' => {
            let height = eighths(h, code - 0x2580);
            rect(0, h - height, w, height)
        }
        '▉'..='▏' => rect(0, 0, eighths(w, 0x2590 - code), h),
        '▐' => rect(w - x, 0, x, h),
        '░'..='▓' => Piece { ink: (code - 0x2590) as f32 / 4., ..rect(0, 0, w, h) },
        '▔' => rect(0, 0, w, eighths(h, 1)),
        '▕' => {
            let width = eighths(w, 1);
            rect(w - width, 0, width, h)
        }
        _ => {
            let mask = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][(code - 0x2596) as usize];
            let parts = [rect(0, 0, x, y), rect(x, 0, w - x, y), rect(0, y, x, h - y), rect(x, y, w - x, h - y)];
            return parts.into_iter().enumerate().filter_map(|(i, p)| (mask & (1 << i) != 0 && p.width > 0 && p.height > 0).then_some(p)).collect();
        }
    };
    vec![piece]
}

fn lines(sign: char, w: u32, h: u32, light: u32) -> Vec<Piece> {
    let arms = ARMS[sign as usize - 0x2500].map(|n| n - b'0');
    let dashes = match sign {
        '┄'..='┇' => 3,
        '┈'..='┋' => 4,
        '╌'..='╏' => 2,
        _ => 0,
    };
    let mut pieces = Vec::new();
    for (side, weight) in arms.into_iter().enumerate() {
        if weight == 0 {
            continue;
        }
        let vertical = side >= 2;
        let (length, breadth) = if vertical { (h, w) } else { (w, h) };
        let thickness = (if weight == 2 { 2 * light } else { light }).min(breadth);
        let center = (breadth - thickness) / 2;
        let mut stroke = |start: u32, end: u32, across: u32| {
            if end <= start {
                return;
            }
            pieces.push(if vertical { rect(across, start, thickness, end - start) } else { rect(start, across, end - start, thickness) });
        };
        if dashes != 0 {
            if side % 2 == 1 {
                continue;
            }
            let gap = (length / (3 * dashes)).max(1);
            let mut start = 0;
            for n in 1..dashes {
                let end = ((length * n) / (dashes)).saturating_sub(gap / 2).max(1);
                if end + gap < length && end > start {
                    stroke(start, end, center);
                    start = end + gap;
                }
            }
            stroke(start, length, center);
            continue;
        }
        let reverse = side % 2 == 0;
        let cross = if vertical { [arms[0], arms[1]] } else { [arms[2], arms[3]] };
        let double = weight == 3;
        for track in 0..=usize::from(double) {
            let across = if !double {
                center
            } else if track == 0 {
                center.saturating_sub(light)
            } else {
                (center + light).min(breadth - thickness)
            };
            // At a double corner the outer rails turn together, as do the inner rails.
            let mut reach = if cross.contains(&2) { 2 * light } else { light };
            let mut shift = 0;
            if cross.contains(&3) {
                if double && cross[track] == 3 {
                    shift = -1;
                } else if double || arms[side ^ 1] == 0 {
                    shift = 1;
                }
            }
            reach = reach.min(length);
            let mid = (length - reach) / 2;
            let distance = shift * light as i64;
            if reverse {
                stroke(0, (i64::from(mid + reach) + distance).clamp(1, length as i64) as u32, across);
            } else {
                stroke((i64::from(mid) - distance).clamp(0, length as i64 - 1) as u32, length, across);
            }
        }
    }
    pieces
}

fn curves(sign: char, width: u32, height: u32, light: u32) -> Vec<Piece> {
    let (w, h, t) = (width as f64, height as f64, light as f64);
    let cx = ((w - t) / 2.).floor() + t / 2.;
    let cy = ((h - t) / 2.).floor() + t / 2.;
    let radius = (cx.min(w - cx).min(cy).min(h - cy) - 1.).max(0.);
    let diagonal = t * w.hypot(h) / 2.;
    let inside = |x: f64, y: f64| match sign {
        '╭'..='╰' => {
            let dx = if matches!(sign, '╭' | '╰') { x - cx } else { cx - x };
            let dy = if matches!(sign, '╭' | '╮') { y - cy } else { cy - y };
            if dx >= radius {
                dy.abs() <= t / 2.
            } else if dy >= radius {
                dx.abs() <= t / 2.
            } else {
                ((radius - dx).hypot(radius - dy) - radius).abs() <= t / 2.
            }
        }
        '╱'..='╳' => sign != '╱' && (x * h - y * w).abs() <= diagonal || sign != '╲' && ((w - x) * h - y * w).abs() <= diagonal,
        _ => {
            let x = if sign <= '\u{e0b1}' { x } else { w - x };
            let edge = w * (1. - (2. * y / h - 1.).abs());
            if matches!(sign, '\u{e0b0}' | '\u{e0b2}') { x <= edge } else { (x - edge).abs() <= t * 0.5 * (2. * w / h).hypot(1.) }
        }
    };
    let mut pieces: Vec<Piece> = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let mut hits = 0;
            for j in 0..8 {
                for i in 0..8 {
                    hits += inside(x as f64 + (i as f64 + 0.5) / 8., y as f64 + (j as f64 + 0.5) / 8.) as u32;
                }
            }
            if hits == 0 {
                continue;
            }
            let ink = hits as f32 / 64.;
            if let Some(last) = pieces.last_mut()
                && last.y == y
                && last.x + last.width == x
                && last.ink == ink
            {
                last.width += 1;
            } else {
                pieces.push(Piece { ink, ..rect(x, y, 1, 1) });
            }
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(pieces: &[Piece], w: u32, h: u32, side: usize) -> Vec<f32> {
        (0..if side < 2 { h } else { w })
            .map(|i| {
                let (x, y) = [(0, i), (w - 1, i), (i, 0), (i, h - 1)][side];
                pieces.iter().filter(|p| (p.x..p.x + p.width).contains(&x) && (p.y..p.y + p.height).contains(&y)).map(|p| p.ink).fold(0., f32::max)
            })
            .collect()
    }

    #[test]
    fn every_arm_meets_the_line_in_the_next_cell_pixel_for_pixel() {
        for (w, h) in [(7, 15), (8, 18), (9, 20), (16, 36)] {
            for sign in '─'..='╿' {
                let drawing = pieces(sign, w, h);
                if matches!(sign, '╱'..='╳') {
                    let mirror = match sign {
                        '╱' => '╲',
                        '╲' => '╱',
                        _ => '╳',
                    };
                    for side in 0..4 {
                        assert_eq!(edge(&drawing, w, h, side), edge(&pieces(mirror, w, h), w, h, side ^ 1));
                    }
                    continue;
                }
                for (side, weight) in ARMS[sign as usize - 0x2500].iter().enumerate() {
                    let neighbours = if side < 2 { [' ', '─', '━', '═'] } else { [' ', '│', '┃', '║'] };
                    let neighbour = neighbours[(weight - b'0') as usize];
                    assert_eq!(edge(&drawing, w, h, side), edge(&pieces(neighbour, w, h), w, h, side ^ 1), "{sign} {side} {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn pieces_stay_inside_the_cell_even_at_one_pixel() {
        for c in ('─'..='▟').chain('\u{e0b0}'..='\u{e0b3}') {
            assert!(is_drawn(c));
            for (w, h) in [(1, 1), (9, 20)] {
                let drawing = pieces(c, w, h);
                if w > 1 {
                    assert!(!drawing.is_empty(), "{c}");
                }
                for p in drawing {
                    assert!(p.x + p.width <= w && p.y + p.height <= h && p.ink > 0. && p.ink <= 1.);
                }
            }
        }
        assert_eq!(pieces('▒', 8, 18), [Piece { ink: 0.5, ..rect(0, 0, 8, 18) }]);
        assert!(pieces('A', 8, 18).is_empty());
    }
}
