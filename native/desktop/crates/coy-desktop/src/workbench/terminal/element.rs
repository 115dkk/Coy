//! How a grid is drawn. Everything stands in its cell: a cell is a whole number of the screen's pixels wide and high, each character is put
//! at its column whatever its font says of its width, and the characters that lines and boxes are made of are drawn and not written, so that
//! they join. What is drawn is settled by `coy_terminal::View`; here it only gets its place.

use coy_terminal::{Cursor, Row, Run, Shape, Size, Span, Underline, View, boxes};
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;

use super::TerminalDocument;
use super::colors::ink;
use crate::fonts;
use crate::theme::AppTheme;

/// The room around the grid.
const PAD_X: f32 = 12.;
const PAD_TOP: f32 = 4.;
const PAD_BOTTOM: f32 = 6.;

/// How high a line is for a character of 1 px (Mixdog's `lineHeight`).
const LINE: f32 = 1.35;

/// The sizes of a cell, and the fonts that stand in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cells {
    pub width: Pixels,
    pub height: Pixels,
    size: Pixels,
    /// From the top of a cell to the foot of its letters.
    foot: Pixels,
    /// What puts a letter of one cell into its middle.
    inset: Pixels,
    /// How many pixels of the screen make one of the window.
    scale: f32,
    font: Font,
}

impl Cells {
    fn new(window: &Window, cx: &App) -> Cells {
        let size = AppTheme::global(cx).font_code;
        let mut style = StyleRefinement::default();
        fonts::code_style(&mut style, cx);
        let font = Font {
            weight: style.text.font_weight.unwrap_or_default(),
            // Two signs that become one would leave their cells.
            features: fonts::as_written(),
            fallbacks: style.text.font_fallbacks,
            ..font(style.text.font_family.unwrap_or_default())
        };
        let text = window.text_system();
        let id = text.resolve_font(&font);
        let scale = window.scale_factor();
        let whole = |length: Pixels| px((f32::from(length) * scale).round().max(1.) / scale);
        let advance = text.layout_width(id, size, 'm');
        let (width, height) = (whole(advance), whole(size * LINE));
        // A font says how far its letters reach down as a negative number, or not.
        let (ascent, descent) = (text.ascent(id, size), text.descent(id, size).abs());
        let foot = whole((height - ascent - descent) / 2. + ascent);
        Cells { width, height, size, foot, inset: (width - advance) / 2., scale, font }
    }

    fn at(&self, origin: Point<Pixels>, row: usize, column: usize) -> Point<Pixels> {
        origin + point(self.width * column as f32, self.height * row as f32)
    }

    fn bounds(&self, origin: Point<Pixels>, row: usize, column: usize, cells: usize) -> Bounds<Pixels> {
        Bounds::new(self.at(origin, row, column), size(self.width * cells as f32, self.height))
    }

    /// The size of a cell in pixels of the screen.
    pub fn pixels(&self) -> (u16, u16) {
        let pixels = |length: Pixels| (f32::from(length) * self.scale).round() as u16;
        (pixels(self.width), pixels(self.height))
    }
}

/// How many cells fit.
fn fits(room: gpui_kit::Size<Pixels>, cells: &Cells) -> Size {
    let count = |room: Pixels, pad: f32, cell: Pixels| (((f32::from(room) - pad) / f32::from(cell)).floor().max(0.)) as usize;
    let (columns, lines) = (count(room.width, 2. * PAD_X, cells.width), count(room.height, PAD_TOP + PAD_BOTTOM, cells.height));
    // The core takes no more.
    Size { columns: columns.clamp(2, 500), lines: lines.clamp(2, 200) }
}

/// Where the grid was drawn last, for the pointer and the input method.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub origin: Point<Pixels>,
    pub cells: Cells,
    pub bounds: Bounds<Pixels>,
    /// Where the next character goes, in the window.
    pub caret: Option<Bounds<Pixels>>,
}

impl Drawn {
    /// The cell under a point as its row in the view and its column, and whether the point is in the cell's right half. Beside the grid it
    /// is the row or the column beyond.
    pub fn cell(&self, at: Point<Pixels>) -> (i32, i32, bool) {
        let (x, y) = ((at.x - self.origin.x) / self.cells.width, (at.y - self.origin.y) / self.cells.height);
        (y.floor() as i32, x.floor() as i32, x.fract() >= 0.5)
    }
}

/// The grid of a terminal.
pub struct Grid(pub Entity<TerminalDocument>);

pub struct Ready {
    view: View,
    cells: Cells,
    origin: Point<Pixels>,
    hitbox: Hitbox,
    /// The glyphs of each run of each row.
    lines: Vec<Vec<ShapedLine>>,
    found: Vec<(Span, bool)>,
    link: Vec<Span>,
    composing: Option<Composing>,
}

struct Composing {
    row: usize,
    column: usize,
    cells: usize,
    line: ShapedLine,
}

fn glyphs(text: &str, bold: bool, italic: bool, color: Hsla, cells: &Cells, window: &Window) -> ShapedLine {
    let mut font = cells.font.clone();
    if bold {
        font.weight = FontWeight::BOLD;
    }
    if italic {
        font.style = FontStyle::Italic;
    }
    let run = TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(text.to_owned().into(), cells.size, &[run], None)
}

impl Element for Grid {
    type RequestLayoutState = ();
    type PrepaintState = Ready;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = Style { size: gpui_kit::Size { width: relative(1.).into(), height: relative(1.).into() }, ..Style::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Ready {
        let cells = Cells::new(window, cx);
        let snap = |length: Pixels| px((f32::from(length) * cells.scale).round() / cells.scale);
        let origin = point(snap(bounds.origin.x + px(PAD_X)), snap(bounds.origin.y + px(PAD_TOP)));
        let fits = fits(bounds.size, &cells);
        let (view, found, link) = self.0.update(cx, |document, cx| {
            document.fit(fits, &cells, window, cx);
            let (view, found) = document.look();
            (view, found, document.link().to_vec())
        });
        let shaped = |run: &Run| glyphs(&run.text, run.bold, run.italic, ink(run.ink), &cells, window);
        let lines = view.rows.iter().map(|row| row.runs.iter().map(shaped).collect()).collect();
        let ink = AppTheme::global(cx).text;
        let composing = self.0.read(cx).composing().zip(view.next).map(|(text, (row, column))| {
            let line = glyphs(text, false, false, ink, &cells, window);
            let wide = (line.width() / cells.width - 0.25).ceil().max(1.) as usize;
            // What does not fit at the end of the line is drawn from further left on.
            Composing { row, column: column.min(view.size.columns.saturating_sub(wide)), cells: wide, line }
        });
        Ready { view, cells, origin, hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal), lines, found, link, composing }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        ready: &mut Ready,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Ready { view, cells, origin, hitbox, lines, found, link, composing } = ready;
        let origin = *origin;
        let app = AppTheme::global(cx).clone();
        let selection = cx.theme().selection;
        let caret = view.next.map(|(row, column)| match composing {
            Some(composing) => cells.bounds(origin, composing.row, composing.column + composing.cells, 0),
            None => cells.bounds(origin, row, column, 0),
        });
        let (focused, lit) = self.0.update(cx, |document, cx| {
            document.drawn(Drawn { origin, cells: cells.clone(), bounds, caret }, window);
            document.hear_the_pointer(hitbox, window, cx);
            (document.is_typed_in(window), document.is_lit())
        });
        let focus = self.0.focus_handle(cx);
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_layer(|window| {
                for (at, row) in view.rows.iter().enumerate() {
                    for part in &row.fills {
                        window.paint_quad(fill(cells.bounds(origin, at, part.column, part.cells), ink(part.ink)));
                    }
                }
            });
            window.paint_layer(|window| {
                let wash = |span: &Span, color: Hsla, window: &mut Window| {
                    window.paint_quad(fill(cells.bounds(origin, span.row, span.columns.start, span.columns.len()), color));
                };
                for (span, current) in found.iter() {
                    wash(span, app.warning.opacity(if *current { 0.55 } else { 0.25 }), window);
                }
                view.selected.iter().for_each(|span| wash(span, selection, window));
            });
            window.paint_layer(|window| {
                for (at, (row, glyphs)) in view.rows.iter().zip(lines.iter()).enumerate() {
                    paint_row(row, glyphs, cells.at(origin, at, 0), cells, window);
                }
                for span in link.iter() {
                    paint_underline(
                        Underline::Single,
                        cells.at(origin, span.row, span.columns.start),
                        cells.width * span.columns.len() as f32,
                        app.accent_ink,
                        cells,
                        window,
                    );
                }
            });
            if let Some(composing) = composing {
                window.paint_layer(|window| window.paint_quad(fill(cells.bounds(origin, composing.row, composing.column, composing.cells), app.sheet)));
                window.paint_layer(|window| {
                    let at = cells.at(origin, composing.row, composing.column);
                    paint_glyphs(&composing.line, at, false, app.text, cells, window);
                    let under = UnderlineStyle { color: Some(app.text), thickness: px(1.), wavy: false };
                    window.paint_underline(at + point(px(0.), cells.height - px(2.)), cells.width * composing.cells as f32, &under);
                });
            }
            if let Some(cursor) = view.cursor.as_ref().filter(|_| composing.is_none()) {
                paint_cursor(cursor, origin, cells, focused, lit, window);
            }
        });
    }
}

fn paint_row(row: &Row, glyphs: &[ShapedLine], at: Point<Pixels>, cells: &Cells, window: &mut Window) {
    for (line, run) in glyphs.iter().zip(&row.runs) {
        let from = at + point(cells.width * run.column as f32, px(0.));
        let color = ink(run.ink);
        // One character for each cell, so its place is its number.
        let one_each = run.text.chars().count() == run.cells;
        paint_glyphs(line, from, one_each, color, cells, window);
        let width = cells.width * run.cells as f32;
        if let Some((kind, color)) = run.underline {
            paint_underline(kind, from, width, ink(color), cells, window);
        }
        if run.strike {
            let thick = px(1.);
            let y = cells.foot - cells.size * 0.3;
            window.paint_strikethrough(from + point(px(0.), y), width, &StrikethroughStyle { thickness: thick, color: Some(color) });
        }
    }
    for sign in &row.signs {
        paint_sign(sign.sign, ink(sign.ink), at + point(cells.width * sign.column as f32, px(0.)), cells, window);
    }
}

/// Paints the glyphs of a run. With `one_each` every character has a cell of its own and stands in it by its number; else they stand as they
/// were shaped, in the middle of the cells that they have.
fn paint_glyphs(line: &ShapedLine, at: Point<Pixels>, one_each: bool, color: Hsla, cells: &Cells, window: &mut Window) {
    let foot = at.y + cells.foot;
    let wide = if one_each { 0. } else { (line.width() / cells.width - 0.25).ceil().max(1.) };
    let centre = ((cells.width * wide - line.width()) / 2.).max(px(0.));
    let ascii = line.text.is_ascii();
    let mut place = line.text.char_indices().enumerate().peekable();
    for run in &line.runs {
        for glyph in run.glyphs.iter() {
            let x = if !one_each {
                glyph.position.x + centre
            } else if ascii {
                cells.width * glyph.index as f32 + cells.inset
            } else {
                while place.peek().is_some_and(|(_, (byte, _))| *byte < glyph.index) {
                    place.next();
                }
                cells.width * place.peek().map_or(0, |(number, _)| *number) as f32 + cells.inset
            };
            let spot = point(at.x + x, foot + glyph.position.y);
            let painted = if glyph.is_emoji {
                window.paint_emoji(spot, run.font_id, glyph.id, line.font_size)
            } else {
                window.paint_glyph(spot, run.font_id, glyph.id, line.font_size, color)
            };
            if let Err(error) = painted {
                log::debug!("a character was not drawn: {error:#}");
            }
        }
    }
}

fn paint_underline(kind: Underline, from: Point<Pixels>, width: Pixels, color: Hsla, cells: &Cells, window: &mut Window) {
    let one = px((cells.scale.round() / cells.scale).max(1. / cells.scale));
    let y = (cells.foot + px(2.)).min(cells.height - one);
    let from = from + point(px(0.), y);
    let mut line = |from: Point<Pixels>, width: Pixels| window.paint_quad(fill(Bounds::new(from, size(width, one)), color));
    match kind {
        Underline::Single => line(from, width),
        Underline::Double => {
            line(from - point(px(0.), one), width);
            line(from + point(px(0.), one), width);
        }
        Underline::Dotted | Underline::Dashed => {
            let step = if kind == Underline::Dotted { one * 2. } else { cells.width / 2. };
            let mut x = px(0.);
            while x < width {
                line(from + point(x, px(0.)), (step / 2.).max(one).min(width - x));
                x += step;
            }
        }
        Underline::Curly => window.paint_underline(from - point(px(0.), one), width, &UnderlineStyle { color: Some(color), thickness: px(1.), wavy: true }),
    }
}

fn paint_sign(sign: char, color: Hsla, at: Point<Pixels>, cells: &Cells, window: &mut Window) {
    let (width, height) = cells.pixels();
    let length = |pixels: u32| px(pixels as f32 / cells.scale);
    for piece in boxes::pieces(sign, u32::from(width), u32::from(height)) {
        let part = Bounds::new(at + point(length(piece.x), length(piece.y)), size(length(piece.width), length(piece.height)));
        window.paint_quad(fill(part, color.opacity(piece.ink)));
    }
}

fn paint_cursor(cursor: &Cursor, origin: Point<Pixels>, cells: &Cells, focused: bool, lit: bool, window: &mut Window) {
    let color = ink(cursor.ink);
    let whole = cells.bounds(origin, cursor.row, cursor.column, if cursor.wide { 2 } else { 1 });
    let shape = cursor.shape.unwrap_or(Shape::Bar);
    if !focused {
        // Where the next character would go, for one who looks and does not type.
        let hollow = |bounds: Bounds<Pixels>, window: &mut Window| window.paint_quad(outline(bounds, color.opacity(0.6), BorderStyle::Solid));
        return window.paint_layer(|window| match shape {
            Shape::Block => hollow(whole, window),
            Shape::Bar => window.paint_quad(fill(Bounds::new(whole.origin, size(px(1.), whole.size.height)), color.opacity(0.6))),
            Shape::Underline => window.paint_quad(fill(foot_of(whole, px(1.)), color.opacity(0.6))),
        });
    }
    if !lit {
        return;
    }
    let bar = px(2.);
    window.paint_layer(|window| match shape {
        Shape::Block => window.paint_quad(fill(whole, color)),
        Shape::Bar => window.paint_quad(fill(Bounds::new(whole.origin, size(bar, whole.size.height)), color)),
        Shape::Underline => window.paint_quad(fill(foot_of(whole, bar), color)),
    });
    if shape == Shape::Block && !cursor.under.is_empty() {
        let under = ink(cursor.under_ink);
        window.paint_layer(|window| {
            let sign = cursor.under.chars().next().filter(|sign| boxes::is_drawn(*sign));
            match sign {
                Some(sign) => paint_sign(sign, under, whole.origin, cells, window),
                None => paint_glyphs(&glyphs(&cursor.under, false, false, under, cells, window), whole.origin, false, under, cells, window),
            }
        });
    }
}

fn foot_of(whole: Bounds<Pixels>, thick: Pixels) -> Bounds<Pixels> {
    Bounds::new(point(whole.origin.x, whole.bottom() - thick), size(whole.size.width, thick))
}
