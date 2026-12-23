//! What is to be drawn of a [`Screen`](crate::Screen): rows of runs that look alike, with every colour settled.

use std::collections::HashMap;
use std::ops::Range;

use alacritty_terminal::term::Term;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape};

use crate::palette::{READABLE, readable};
use crate::{Column, Line, Mode, Palette, Rgb, Size, boxes};

#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub size: Size,
    pub rows: Vec<Row>,
    /// `None` while the program hides it, or while the view stands so far up in the history that it is not in it.
    pub cursor: Option<Cursor>,
    /// The row and the column where the next character goes, also while the program hides the cursor; `None` when it is not in the view.
    pub next: Option<(usize, usize)>,
    /// What is selected of the rows that can be seen.
    pub selected: Vec<Span>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    /// Grounds that are not the terminal's own, from the left to the right. Cells side by side with one ground are one of them.
    pub fills: Vec<Fill>,
    pub runs: Vec<Run>,
    /// Characters that are drawn and not written, so that they join ([`crate::boxes`]).
    pub signs: Vec<Sign>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub column: usize,
    pub cells: usize,
    pub ink: Rgb,
}

/// Text that looks alike. Either every character in it takes one cell, or it is a single character of two cells, or a single cell with
/// marks that combine with its character: so the place of each is its column, whatever the font says. Spaces at the end of a run without a
/// line below or through it are not in it, and a run of nothing but such spaces is not there.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub column: usize,
    pub cells: usize,
    pub text: String,
    pub ink: Rgb,
    pub bold: bool,
    pub italic: bool,
    pub underline: Option<(Underline, Rgb)>,
    pub strike: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Underline {
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sign {
    pub column: usize,
    pub sign: char,
    pub ink: Rgb,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    /// In the view.
    pub row: usize,
    pub column: usize,
    /// It stands on a character of two cells.
    pub wide: bool,
    /// What the program asked for; `None` leaves it to the person's own choice.
    pub shape: Option<Shape>,
    pub blinks: Option<bool>,
    pub ink: Rgb,
    /// The character under it in the ink that is read on a cursor that fills the cell; empty for a space. It may be one of `signs`.
    pub under: String,
    pub under_ink: Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Block,
    Bar,
    Underline,
}

/// Cells side by side in one row of the view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub row: usize,
    pub columns: Range<usize>,
}

struct Paint<'a> {
    palette: &'a Palette,
    colors: &'a Colors,
    adjusted: HashMap<(Rgb, Rgb), Rgb>,
}

impl Paint<'_> {
    fn color(&self, color: Color) -> (Rgb, bool) {
        let index = match color {
            Color::Spec(c) => return (Rgb(c.r, c.g, c.b), false),
            Color::Named(c) => c as usize,
            Color::Indexed(i) => i as usize,
        };
        (self.palette.color(index, self.colors), (index < 16 || index == 256) && self.colors[index].is_none())
    }

    /// The ink and the ground of a cell. One that is marked has the ground of the mark, and an ink that can be read on it, whoever chose it.
    fn cell(&mut self, cell: &Cell, mark: Option<Rgb>) -> (Rgb, Rgb) {
        let (fg, bg) = if cell.flags.contains(Flags::INVERSE) { (cell.bg, cell.fg) } else { (cell.fg, cell.bg) };
        let (mut ink, adjust) = self.color(fg);
        let ground = self.color(bg).0;
        if adjust {
            ink = *self.adjusted.entry((ink, ground)).or_insert_with(|| readable(ink, ground, READABLE));
        }
        if cell.flags.contains(Flags::DIM) {
            ink = ink.mix(ground, 0.4);
        }
        if let Some(mark) = mark {
            return (*self.adjusted.entry((ink, mark)).or_insert_with(|| readable(ink, mark, READABLE)), mark);
        }
        (ink, ground)
    }

    /// `marks` are those of this row, from the left to the right.
    fn row(&mut self, cells: &[Cell], mut marks: &[(Span, Rgb)]) -> Row {
        let mut row = Row::default();
        let mut join = false;
        let mut previous = None;
        for (column, cell) in cells.iter().enumerate() {
            let flags = cell.flags;
            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let width = if flags.contains(Flags::WIDE_CHAR) { 2.min(cells.len() - column) } else { 1 };
            while marks.first().is_some_and(|(span, _)| span.columns.end <= column) {
                marks = &marks[1..];
            }
            let mark = marks.first().filter(|(span, _)| span.columns.contains(&column)).map(|(_, ground)| *ground);
            let key = (cell.fg, cell.bg, flags & (Flags::DIM | Flags::INVERSE), mark);
            let (ink, ground) = match previous {
                Some((last, colors)) if key == last => colors,
                _ => {
                    let colors = self.cell(cell, mark);
                    previous = Some((key, colors));
                    colors
                }
            };
            if ground != self.palette.ground {
                if let Some(fill) = row.fills.last_mut()
                    && fill.column + fill.cells == column
                    && fill.ink == ground
                {
                    fill.cells += width;
                } else {
                    row.fills.push(Fill { column, cells: width, ink: ground });
                }
            }
            if flags.intersects(Flags::HIDDEN | Flags::LEADING_WIDE_CHAR_SPACER) {
                join = false;
                continue;
            }
            if boxes::is_drawn(cell.c) {
                row.signs.push(Sign { column, sign: cell.c, ink });
                join = false;
                continue;
            }
            let marks = cell.zerowidth().unwrap_or_default();
            let simple = width == 1 && marks.is_empty();
            let c = if cell.c == '\t' { ' ' } else { cell.c };
            let bold = flags.contains(Flags::BOLD);
            let italic = flags.contains(Flags::ITALIC);
            let strike = flags.contains(Flags::STRIKEOUT);
            let underline = underline(flags).map(|kind| (kind, cell.underline_color().map_or(ink, |color| self.color(color).0)));
            let space = simple && c == ' ' && !strike && underline.is_none();
            if simple
                && join
                && let Some(run) = row.runs.last_mut()
                && (run.ink, run.bold, run.italic, run.strike, run.underline) == (ink, bold, italic, strike, underline)
            {
                // Wait for another letter before keeping the spaces after this one.
                if !space {
                    run.text.extend(std::iter::repeat_n(' ', column - run.column - run.cells));
                    run.text.push(c);
                    run.cells = column + 1 - run.column;
                }
                continue;
            }
            join = simple && !space;
            if !space {
                let mut text = String::new();
                text.push(c);
                text.extend(marks);
                row.runs.push(Run { column, cells: width, text, ink, bold, italic, underline, strike });
            }
        }
        row
    }
}

fn underline(flags: Flags) -> Option<Underline> {
    match flags & Flags::ALL_UNDERLINES {
        Flags::UNDERLINE => Some(Underline::Single),
        Flags::DOUBLE_UNDERLINE => Some(Underline::Double),
        Flags::UNDERCURL => Some(Underline::Curly),
        Flags::DOTTED_UNDERLINE => Some(Underline::Dotted),
        Flags::DASHED_UNDERLINE => Some(Underline::Dashed),
        _ => None,
    }
}

pub(crate) fn build<T>(term: &Term<T>, palette: &Palette, size: Size, selected: Vec<Span>, blink_set: bool, marks: &[(Span, Rgb)]) -> View {
    let grid = term.grid();
    let offset = grid.display_offset();
    let mut paint = Paint { palette, colors: term.colors(), adjusted: HashMap::new() };
    let marks_of = |row: usize| &marks[marks.partition_point(|(span, _)| span.row < row)..marks.partition_point(|(span, _)| span.row <= row)];
    let rows = (0..size.lines).map(|row| paint.row(&grid[Line(row as i32 - offset as i32)][..], marks_of(row))).collect();
    let mut point = grid.cursor.point;
    let row = point.line.0 as usize + offset;
    let next = (row < size.lines).then_some((row, point.column.0));
    let cursor = (term.mode().contains(Mode::SHOW_CURSOR) && row < size.lines).then(|| {
        if point.column > Column(0) && grid[point].flags.contains(Flags::WIDE_CHAR_SPACER) {
            point.column -= 1;
        }
        let cell = &grid[point];
        let wide = cell.flags.contains(Flags::WIDE_CHAR);
        let ink = palette.color(258, term.colors());
        let mut under = String::new();
        if !matches!(cell.c, ' ' | '\t') && !cell.flags.contains(Flags::HIDDEN) {
            under.push(cell.c);
            under.extend(cell.zerowidth().unwrap_or_default());
        }
        let under_ink = readable(paint.cell(cell, None).1, ink, READABLE);
        let style = term.cursor_style();
        let shape = match style.shape {
            CursorShape::Block => Some(Shape::Block),
            CursorShape::Underline => Some(Shape::Underline),
            CursorShape::Beam => Some(Shape::Bar),
            CursorShape::HollowBlock | CursorShape::Hidden => None,
        };
        let blinks = blink_set.then_some(style.blinking);
        Cursor { row, column: point.column.0, wide, shape, blinks, ink, under, under_ink }
    });
    View { size, rows, cursor, next, selected }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::contrast;
    use crate::screen::sample;

    #[test]
    fn spaces_are_kept_only_between_letters_or_on_a_line() {
        let mut screen = sample(40, 1);
        screen.feed("a  b   한e\u{301}x─\x1b[4m  \x1b[0;9m  \x1b[8msecret".as_bytes());
        let row = &screen.view().rows[0];
        let runs: Vec<_> = row.runs.iter().map(|run| (run.column, run.cells, run.text.as_str())).collect();
        assert_eq!(runs, [(0, 4, "a  b"), (7, 2, "한"), (9, 1, "e\u{301}"), (10, 1, "x"), (12, 2, "  "), (14, 2, "  ")]);
        assert_eq!(row.signs[0].column, 11);
        assert!(row.runs[5].strike);
    }

    #[test]
    fn only_theme_inks_are_adjusted_on_the_actual_ground() {
        let mut screen = sample(30, 1);
        screen.feed("\x1b[31;46m한x\x1b[7my\x1b[0;38;5;16ma\x1b[38;5;231mb\x1b[38;5;232mc\x1b[38;2;1;2;3md".as_bytes());
        let row = &screen.view().rows[0];
        assert_eq!(row.fills, [Fill { column: 0, cells: 3, ink: Rgb(6, 20, 30) }, Fill { column: 3, cells: 1, ink: Rgb(1, 20, 30) }]);
        assert_eq!(row.runs[0].ink, readable(Rgb(1, 20, 30), Rgb(6, 20, 30), READABLE));
        assert_eq!(row.runs[2].ink, readable(Rgb(6, 20, 30), Rgb(1, 20, 30), READABLE));
        assert_eq!(row.runs[3..].iter().map(|r| r.ink).collect::<Vec<_>>(), [Rgb(0, 0, 0), Rgb(255, 255, 255), Rgb(8, 8, 8), Rgb(1, 2, 3)]);
    }

    #[test]
    fn program_colours_are_exact_and_faint_comes_last() {
        let mut screen = sample(20, 1);
        screen.feed(b"\x1b]4;1;#050505\x07\x1b]10;#101010\x07\x1b]11;#0a0a0a\x07X\x1b[31mY\x1b[2mZ");
        let row = &screen.view().rows[0];
        assert_eq!(row.fills, [Fill { column: 0, cells: 20, ink: Rgb(10, 10, 10) }]);
        assert_eq!(row.runs.iter().map(|r| r.ink).collect::<Vec<_>>(), [Rgb(16, 16, 16), Rgb(5, 5, 5), Rgb(7, 7, 7)]);
    }

    #[test]
    fn a_marked_match_can_be_read_in_every_colour_that_a_program_may_have_given_it() {
        let mut screen = sample(30, 2);
        screen.feed("\x1b[31mred\x1b[2mdim\x1b[0;38;2;150;110;40mown\x1b[0;44m한\x1b[0m plain\r\n\x1b[31mred".as_bytes());
        let ground = Rgb(148, 107, 34);
        let marks = [(Span { row: 0, columns: 1..11 }, ground), (Span { row: 0, columns: 13..15 }, Rgb(77, 58, 26))];
        let view = screen.marked(&marks);
        let row = &view.rows[0];
        assert_eq!(row.fills, [Fill { column: 1, cells: 10, ink: ground }, Fill { column: 13, cells: 2, ink: Rgb(77, 58, 26) }]);
        for run in row.runs.iter().filter(|run| (1..11).contains(&run.column)) {
            assert!(contrast(run.ink, ground) >= READABLE, "{} has {:.1}", run.text, contrast(run.ink, ground));
        }
        let runs: Vec<_> = row.runs.iter().map(|run| (run.column, run.text.as_str())).collect();
        assert_eq!(runs, [(0, "r"), (1, "eddim"), (6, "own"), (9, "한"), (12, "plain")], "ink that can be read there already is not changed");
        assert_eq!(view.rows[1], screen.view().rows[1]);
        assert_eq!(row.runs[0].ink, screen.view().rows[0].runs[0].ink, "what is not marked stays as it is");
    }

    #[test]
    fn the_default_cursor_is_not_an_explicit_steady_block() {
        let mut screen = sample(10, 2);
        screen.feed("한\x1b[2G".as_bytes());
        let cursor = screen.view().cursor.unwrap();
        assert_eq!((cursor.shape, cursor.blinks, cursor.wide, cursor.column, cursor.under.as_str()), (None, None, true, 0, "한"));
        for (sequence, shape, blinks) in [
            ("\x1b[?12l", None, Some(false)),
            ("\x1b[?12h", None, Some(true)),
            ("\x1b[2 q", Some(Shape::Block), Some(false)),
            ("\x1b[3 q", Some(Shape::Underline), Some(true)),
            ("\x1b[6 q", Some(Shape::Bar), Some(false)),
            ("\x1b[0 q", None, None),
        ] {
            screen.feed(sequence.as_bytes());
            let cursor = screen.view().cursor.unwrap();
            assert_eq!((cursor.shape, cursor.blinks), (shape, blinks));
        }
        screen.feed(b"\x1b[?25l");
        let view = screen.view();
        assert!(view.cursor.is_none());
        assert_eq!(view.next, Some((0, 1)), "what is composed still has its place");
    }
}
