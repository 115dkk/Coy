//! The grid of a terminal over `alacritty_terminal`: bytes go in, and what is to be done about them besides drawing comes out.

use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use alacritty_terminal::event::{Event as Notice, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll as Shift};
use alacritty_terminal::selection::{Selection, SelectionRange, SelectionType};
use alacritty_terminal::term::cell::{Cell, Flags, LineLength};
use alacritty_terminal::term::{Config, Osc52, Term};
use alacritty_terminal::vte::ansi::{self, CursorShape, CursorStyle, Handler, Processor, StdSyncHandler};

use crate::links::Target;
use crate::{Column, Line, Mode, Palette, Point, Rgb, Side, Span, View, links};

/// Whoever waits for the lock gets it next. The one who parses gives it back between pieces, and with an ordinary lock the one who draws
/// would starve.
pub type Fair<T> = alacritty_terminal::sync::FairMutex<T>;

/// How many lines above the screen are kept.
pub const HISTORY: usize = 10_000;

/// How many cells of a line [`Screen::near`] reads before and behind the rows that it is asked for: more than any address or path has.
const NEAR: usize = 4_096;

/// The size of a grid. It has two columns and one line at least.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub columns: usize,
    pub lines: usize,
}

/// What the program did besides drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The program asked the terminal something (where the cursor is, what it can do, which colour the ground has). This goes back to it.
    Answer(String),
    /// The program named the window; `None` when it took the name back.
    Title(Option<String>),
    Bell,
    /// The program put this on the clipboard (OSC 52). It never gets to read the clipboard.
    Copy(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    /// Up into the history when positive.
    Lines(i32),
    PageUp,
    PageDown,
    Top,
    Bottom,
}

/// By what a selection grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cells,
    Words,
    Lines,
    /// A rectangle.
    Block,
}

/// A piece of the text of a terminal, whole lines as the program wrote them: a line that goes on in the next row of the grid is one line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub(crate) lines: Vec<TextLine>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TextLine {
    pub(crate) text: String,
    // Between exceptions one byte is one column. Most rows need just one entry.
    places: Vec<(usize, Point, usize)>,
}

impl TextLine {
    fn point(&self, byte: usize, last: bool) -> Point {
        let index = self.places.partition_point(|&(start, _, _)| start <= byte);
        let (start, mut point, width) = self.places[index - 1];
        point.column.0 += if width == 0 {
            byte - start
        } else if last {
            width - 1
        } else {
            0
        };
        point
    }

    pub(crate) fn points(&self, bytes: Range<usize>) -> (Point, Point) {
        (self.point(bytes.start, false), self.point(bytes.end - 1, true))
    }
}

#[derive(Clone, Default)]
struct Listener(Arc<Mutex<Vec<Notice>>>);

impl Listener {
    fn notices(&self) -> MutexGuard<'_, Vec<Notice>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Notice) {
        if !matches!(event, Notice::MouseCursorDirty | Notice::ClipboardLoad(..)) {
            self.notices().push(event);
        }
    }
}

impl Dimensions for Size {
    fn columns(&self) -> usize {
        self.columns.max(2)
    }
    fn screen_lines(&self) -> usize {
        self.lines.max(1)
    }
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
}

fn config(shape: CursorShape) -> Config {
    Config {
        scrolling_history: HISTORY,
        kitty_keyboard: true,
        osc52: Osc52::OnlyCopy,
        default_cursor_style: CursorStyle { shape, blinking: false },
        semantic_escape_chars: ",│`|:\"' ()[]{}<>\t;&".to_owned(),
        ..Config::default()
    }
}

pub struct Screen {
    term: Term<Listener>,
    parser: Processor<StdSyncHandler>,
    listener: Listener,
    palette: Palette,
    cell_size: (u16, u16),
    stamp: u64,
    blink_set: bool,
}

impl Screen {
    pub fn new(size: Size, palette: Palette) -> Screen {
        let listener = Listener::default();
        Screen {
            term: Term::new(config(CursorShape::HollowBlock), &size, listener.clone()),
            parser: Processor::new(),
            listener,
            palette,
            cell_size: (0, 0),
            stamp: 0,
            blink_set: false,
        }
    }

    /// Takes output of the program.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        let before = self.selected_cells();
        let mut events = Vec::new();
        // Answer a colour query before another OSC in the same read can change the colour.
        for part in bytes.split_inclusive(|&b| b == 7 || b == b'\\') {
            self.parser.advance(&mut self.term, part);
            self.events(&mut events);
        }
        self.changed(before);
        events
    }

    /// The program draws a frame in one go (mode 2026) and has not ended it: what came is held back until then, or until this moment, when
    /// [`Screen::release`] shows it.
    pub fn held_until(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn release(&mut self) -> Vec<Event> {
        let before = self.selected_cells();
        self.parser.stop_sync(&mut self.term);
        let mut events = Vec::new();
        self.events(&mut events);
        self.changed(before);
        events
    }

    /// Begins anew with what the program had written before: an empty grid of the first size, then each part of the text at the size it was
    /// written at. `sizes` has the place in `text`, in bytes, from which on each holds; the last is the size now. Nothing is answered,
    /// rung or copied once more; the title is told.
    pub fn replay(&mut self, text: &str, sizes: &[(usize, Size)]) -> Vec<Event> {
        let first = sizes.first().map_or(self.size(), |&(_, size)| size);
        let mut fresh = Screen::new(first, self.palette.clone());
        fresh.cell_size = self.cell_size;
        let mut titles = Vec::new();
        let mut start = 0;
        for &(offset, size) in sizes {
            let end = offset.clamp(start, text.len());
            titles.extend(fresh.feed(&text.as_bytes()[start..end]).into_iter().filter(is_title));
            fresh.resize(size);
            start = end;
        }
        titles.extend(fresh.feed(&text.as_bytes()[start..]).into_iter().filter(is_title));
        if fresh.held_until().is_some() {
            titles.extend(fresh.release().into_iter().filter(is_title));
        }
        fresh.stamp = self.stamp.wrapping_add(1);
        *self = fresh;
        titles
    }

    pub fn resize(&mut self, size: Size) {
        if size.columns() != self.term.columns() || size.screen_lines() != self.term.screen_lines() {
            self.term.resize(size);
            self.stamp = self.stamp.wrapping_add(1);
        }
    }

    pub fn size(&self) -> Size {
        Size { columns: self.term.columns(), lines: self.term.screen_lines() }
    }

    /// The theme is another now.
    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// The size of a cell in pixels, for programs that ask for it.
    pub fn set_cell(&mut self, width: u16, height: u16) {
        self.cell_size = (width, height);
    }

    pub fn mode(&self) -> Mode {
        *self.term.mode()
    }

    /// Another number after anything that changed what the grid says.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// What is to be drawn: the rows that can be seen now.
    pub fn view(&self) -> View {
        self.marked(&[])
    }

    /// The same with some spans of it on another ground, each on its own: what was found. They come row by row, from the left to the right.
    pub fn marked(&self, marks: &[(Span, Rgb)]) -> View {
        let selected = self.selection_range().map(|range| self.spans(range.start, range.end, range.is_block)).unwrap_or_default();
        crate::view::build(&self.term, &self.palette, self.size(), selected, self.blink_set, marks)
    }

    // The history.

    pub fn scroll(&mut self, scroll: Scroll) {
        self.term.scroll_display(match scroll {
            Scroll::Lines(n) => Shift::Delta(n.clamp(-(HISTORY as i32), HISTORY as i32)),
            Scroll::PageUp => Shift::PageUp,
            Scroll::PageDown => Shift::PageDown,
            Scroll::Top => Shift::Top,
            Scroll::Bottom => Shift::Bottom,
        });
    }

    /// How many lines the view stands above the end.
    pub fn offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    /// How many lines there are above the screen.
    pub fn history(&self) -> usize {
        self.term.history_size()
    }

    /// Goes there; beyond the history it goes to its top.
    pub fn set_offset(&mut self, offset: usize) {
        self.scroll(Scroll::Lines(offset.min(self.history()) as i32 - self.offset() as i32));
    }

    /// Brings a line into the middle of the view, unless it can be seen already.
    pub fn reveal(&mut self, point: Point) {
        let top = -(self.offset() as i32);
        let height = self.term.screen_lines() as i32;
        if !(top..top + height).contains(&point.line.0) {
            self.set_offset((height / 2).saturating_sub(point.line.0).max(0) as usize);
        }
    }

    /// Forgets the lines above the screen.
    pub fn clear_history(&mut self) {
        self.term.clear_screen(ansi::ClearMode::Saved);
        self.stamp = self.stamp.wrapping_add(1);
    }

    /// Forgets all but the line that is being written, which goes to the top. The program is told nothing: it may be one that takes what is
    /// typed for its input. One that fills the screen keeps it, because only it could draw it anew.
    pub fn clear(&mut self) {
        if self.mode().contains(Mode::ALT_SCREEN) {
            return;
        }
        self.scroll(Scroll::Bottom);
        self.deselect();
        let mut above = self.term.grid().cursor.point.line.0;
        while above > 0 && self.wraps(above - 1) {
            above -= 1;
        }
        let whole = Line(0)..Line(self.term.screen_lines() as i32);
        let grid = self.term.grid_mut();
        grid.scroll_up(&whole, above as usize);
        grid.cursor.point.line -= above;
        grid.saved_cursor.point.line = Line((grid.saved_cursor.point.line.0 - above).max(0));
        self.clear_history();
    }

    // The selection. A cell is named by its row in the view, from 0, and its column; both are held within the grid.

    pub fn cell(&self, row: i32, column: usize) -> Point {
        Point::new(Line(row.clamp(0, self.term.bottommost_line().0) - self.offset() as i32), Column(column.min(self.term.columns() - 1)))
    }

    pub fn select(&mut self, kind: Kind, at: Point, side: Side) {
        let ty = match kind {
            Kind::Cells => SelectionType::Simple,
            Kind::Words => SelectionType::Semantic,
            Kind::Lines => SelectionType::Lines,
            Kind::Block => SelectionType::Block,
        };
        self.term.selection = Some(Selection::new(ty, self.clamp(at), side));
    }

    pub fn extend(&mut self, to: Point, side: Side) {
        let to = self.clamp(to);
        if let Some(selection) = &mut self.term.selection {
            selection.update(to, side);
        }
    }

    /// Everything, the history too.
    pub fn select_all(&mut self) {
        self.select(Kind::Cells, Point::new(self.term.topmost_line(), Column(0)), Side::Left);
        self.extend(Point::new(self.term.bottommost_line(), self.term.last_column()), Side::Right);
    }

    pub fn deselect(&mut self) {
        self.term.selection = None;
    }

    /// The text that is selected; `None` when nothing is, an empty selection counting as nothing.
    pub fn selected(&self) -> Option<String> {
        let range = self.selection_range()?;
        // In 0.26 copying through a leading spacer reads the preceding row, which might
        // not even exist. The spacer has no text. The glyph belongs to the next row.
        let mut end = range.end;
        let grid = self.term.grid();
        let text = if range.is_block {
            let mut text = String::new();
            for line in range.start.line.0..=range.end.line.0 {
                if line != range.start.line.0 {
                    text.push('\n');
                }
                let start = Point::new(Line(line), range.start.column);
                end = Point::new(Line(line), range.end.column);
                if grid[end].flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                    end.column -= 1;
                }
                if start <= end {
                    text.push_str(self.term.bounds_to_string(start, end).trim_end());
                }
            }
            text
        } else if grid[end].flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
            end.column -= 1;
            self.term.bounds_to_string(range.start, end)
        } else {
            self.term.selection_to_string()?
        };
        (!text.is_empty()).then_some(text)
    }

    // The text.

    /// The link that covers this cell and where it stands in the view, over several rows when the line goes on there.
    pub fn link(&self, at: Point) -> Option<(Target, Vec<Span>)> {
        if at != self.clamp(at) {
            return None;
        }
        let grid = self.term.grid();
        if let Some(link) = grid[at].hyperlink() {
            let target = links::target(link.uri())?;
            let mut start = at;
            let mut end = at;
            while let Some(prev) = self.neighbour(start, false) {
                if grid[prev].hyperlink().as_ref() != Some(&link) {
                    break;
                }
                start = prev;
            }
            while let Some(next) = self.neighbour(end, true) {
                if grid[next].hyperlink().as_ref() != Some(&link) {
                    break;
                }
                end = next;
            }
            return Some((target, self.spans(start, end, false)));
        }
        let page = self.near(at.line.0..at.line.0 + 1);
        let line = page.lines.first()?;
        for link in links::find(&line.text) {
            let (start, end) = line.points(link.range);
            if (start..=end).contains(&at) {
                return Some((link.target, self.spans(start, end, false)));
            }
        }
        None
    }

    /// The text of the rows from `rows.start` to before `rows.end`, whole lines: it begins and ends where a line does, so it may reach
    /// further on both sides. The second value is where the next page begins, `None` at the end of the grid. Lines above the screen are
    /// negative; the first is `-history()`.
    pub fn page(&self, rows: Range<i32>) -> (Page, Option<i32>) {
        self.read(rows, i32::MAX)
    }

    /// The text around some rows, for what is asked while the window draws or the pointer moves. It is a [`Screen::page`], but of a line
    /// that goes on and on (a program may write a megabyte without a break) it has only what is near.
    pub fn near(&self, rows: Range<i32>) -> Page {
        self.read(rows, (NEAR / self.term.columns()).max(1) as i32).0
    }

    fn read(&self, rows: Range<i32>, reach: i32) -> (Page, Option<i32>) {
        let top = self.term.topmost_line().0;
        let bottom = self.term.screen_lines() as i32;
        let mut row = rows.start.clamp(top, bottom);
        let end = rows.end.min(bottom);
        let (first, last) = (row.saturating_sub(reach), end.saturating_add(reach));
        let mut page = Page::default();
        if row < end {
            while row > top.max(first) && self.wraps(row - 1) {
                row -= 1;
            }
        }
        while row < end {
            let mut line = TextLine::default();
            loop {
                let cells = &self.term.grid()[Line(row)];
                let length = cells.line_length().0;
                line.text.reserve(length);
                let mut anchor = true;
                for (column, cell) in cells[..].iter().take(length).enumerate() {
                    if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                        continue;
                    }
                    let marks = cell.zerowidth().unwrap_or_default();
                    let special = !cell.c.is_ascii() || !marks.is_empty();
                    if anchor || special {
                        let width = if special { 1 + usize::from(cell.flags.contains(Flags::WIDE_CHAR)) } else { 0 };
                        line.places.push((line.text.len(), Point::new(Line(row), Column(column)), width));
                    }
                    anchor = special;
                    line.text.push(cell.c);
                    line.text.extend(marks);
                }
                row += 1;
                if row == bottom || row >= last || !self.wraps(row - 1) {
                    break;
                }
            }
            page.lines.push(line);
        }
        (page, (row < bottom).then_some(row))
    }
}

fn is_title(event: &Event) -> bool {
    matches!(event, Event::Title(_))
}

impl Screen {
    fn selection_range(&self) -> Option<SelectionRange> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        // A block dragged from the right half of one cell to the left half of
        // the same column on another row can have reversed column bounds.
        (!range.is_block || range.start.column <= range.end.column).then_some(range)
    }

    // Ordinary writes do not go through Selection. Compare only cells the program could
    // overwrite, even if the person selected the entire history. Scrolling moves the range.
    fn selected_cells(&self) -> Option<(SelectionRange, Vec<Cell>)> {
        let range = self.selection_range()?;
        if range.end.line.0 < 0 {
            return None;
        }
        let cells = self.selection_rows(range, range.start.line.0.max(0)).cloned().collect();
        Some((range, cells))
    }

    fn selection_rows(&self, range: SelectionRange, first: i32) -> impl Iterator<Item = &Cell> {
        (first..=range.end.line.0).flat_map(move |row| {
            let left = if range.is_block || row == range.start.line.0 { range.start.column.0 } else { 0 };
            let right = if range.is_block || row == range.end.line.0 { range.end.column.0 + 1 } else { self.term.columns() };
            let cells = &self.term.grid()[Line(row)][..];
            let left = if left > 0 && cells[left].flags.contains(Flags::WIDE_CHAR_SPACER) { left - 1 } else { left };
            cells[left..right].iter()
        })
    }

    fn changed(&mut self, before: Option<(SelectionRange, Vec<Cell>)>) {
        if let Some((old, cells)) = before
            && let Some(range) = self.selection_range()
        {
            let first = range.end.line.0 - (old.end.line.0 - old.start.line.0.max(0));
            if first < range.start.line.0 || self.selection_rows(range, first).ne(&cells) {
                self.deselect();
            }
        }
        self.stamp = self.stamp.wrapping_add(1);
    }

    fn events(&mut self, out: &mut Vec<Event>) {
        let mut check_style = false;
        for event in self.listener.notices().drain(..) {
            out.push(match event {
                Notice::Title(mut s) => {
                    s.retain(|c| !c.is_control());
                    Event::Title((!s.trim().is_empty()).then(|| s.trim().to_owned()))
                }
                Notice::ResetTitle => Event::Title(None),
                Notice::Bell => Event::Bell,
                Notice::ClipboardStore(_, text) => Event::Copy(text),
                Notice::PtyWrite(answer) => Event::Answer(answer),
                Notice::ColorRequest(index, format) => {
                    let Rgb(r, g, b) = self.palette.color(index, self.term.colors());
                    Event::Answer(format(ansi::Rgb { r, g, b }))
                }
                Notice::TextAreaSizeRequest(format) => {
                    let (cell_width, cell_height) = self.cell_size;
                    let num_cols = self.term.columns().min((u16::MAX / cell_width.max(1)) as usize) as u16;
                    let num_lines = self.term.screen_lines().min((u16::MAX / cell_height.max(1)) as usize) as u16;
                    Event::Answer(format(WindowSize { num_cols, num_lines, cell_width, cell_height }))
                }
                Notice::CursorBlinkingChange => {
                    check_style = true;
                    continue;
                }
                _ => continue,
            });
        }
        if check_style {
            // Neither hollow nor hidden is a DECSCUSR shape. Mode 12 copies the default into the
            // cursor, even for an explicit 'off'. Only a reset follows a change of default.
            if self.term.cursor_style().shape == CursorShape::HollowBlock {
                self.term.set_options(config(CursorShape::Hidden));
                self.blink_set = self.term.cursor_style().shape != CursorShape::Hidden;
                self.term.set_options(config(CursorShape::HollowBlock));
                // set_options repeats the current title.
                self.listener.notices().clear();
            } else {
                self.blink_set = true;
            }
        }
    }

    fn clamp(&self, at: Point) -> Point {
        Point::new(at.line.clamp(self.term.topmost_line(), self.term.bottommost_line()), at.column.min(self.term.last_column()))
    }

    fn wraps(&self, row: i32) -> bool {
        self.term.grid()[Line(row)][self.term.last_column()].flags.contains(Flags::WRAPLINE)
    }

    fn neighbour(&self, at: Point, forward: bool) -> Option<Point> {
        let last = self.term.last_column();
        let row = at.line.0;
        if forward {
            if at.column < last {
                Some(Point::new(at.line, at.column + 1))
            } else if at.line < self.term.bottommost_line() && self.wraps(row) {
                Some(Point::new(Line(row + 1), Column(0)))
            } else {
                None
            }
        } else if at.column.0 > 0 {
            Some(Point::new(at.line, at.column - 1))
        } else if at.line > self.term.topmost_line() && self.wraps(row - 1) {
            Some(Point::new(Line(row - 1), last))
        } else {
            None
        }
    }

    fn spans(&self, start: Point, end: Point, block: bool) -> Vec<Span> {
        let top = -(self.offset() as i32);
        let bottom = top + self.term.bottommost_line().0;
        let width = self.term.columns();
        let mut spans = Vec::new();
        for line in start.line.0.max(top)..=end.line.0.min(bottom) {
            let cells = &self.term.grid()[Line(line)];
            let mut left = if block || line == start.line.0 { start.column.0 } else { 0 };
            let mut right = if block || line == end.line.0 { end.column.0 + 1 } else { width };
            if left > 0 && cells[Column(left)].flags.contains(Flags::WIDE_CHAR_SPACER) {
                left -= 1;
            }
            if right < width && cells[Column(right - 1)].flags.contains(Flags::WIDE_CHAR) {
                right += 1;
            }
            spans.push(Span { row: (line - top) as usize, columns: left..right });
        }
        spans
    }
}

#[cfg(test)]
pub(crate) fn sample(columns: usize, lines: usize) -> Screen {
    Screen::new(
        Size { columns, lines },
        Palette { ink: Rgb(235, 235, 235), ground: Rgb(0, 0, 0), cursor: Rgb(255, 255, 255), ansi: std::array::from_fn(|n| Rgb(n as u8, 20, 30)) },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_and_pages_can_go_to_another_thread() {
        fn send<T: Send>() {}
        send::<Screen>();
        send::<Page>();
        send::<crate::find::Finder>();
        let mut screen = sample(0, 0);
        assert_eq!(screen.size(), Size { columns: 2, lines: 1 });
        screen.resize(screen.size());
        assert_eq!(screen.stamp(), 0);
        screen.feed(b"a");
        screen.release();
        screen.resize(Size { columns: 4, lines: 2 });
        screen.clear_history();
        assert_eq!(screen.stamp(), 4);
    }

    #[test]
    fn new_output_leaves_the_reader_in_place() {
        let mut screen = sample(8, 3);
        screen.feed(b"1\r\n2\r\n3\r\n4\r\n5\r\n6");
        screen.scroll(Scroll::Top);
        let before = screen.view();
        screen.feed(b"\r\n7\r\n8");
        assert_eq!(screen.view(), before);
        assert_eq!(screen.offset(), 5);
        screen.reveal(Point::new(Line(-2), Column(0)));
        assert_eq!(screen.offset(), 3);
        screen.reveal(Point::new(Line(-1), Column(0)));
        assert_eq!(screen.offset(), 3);
        screen.set_offset(usize::MAX);
        assert_eq!(screen.offset(), 5);
        screen.clear_history();
        assert_eq!(screen.history(), 0);
        assert_eq!(screen.view().rows[0].runs[0].text, "6");
    }

    #[test]
    fn clearing_keeps_the_line_that_is_written_and_the_place_in_it() {
        let mut screen = sample(8, 4);
        screen.feed(b"1\r\n2\r\n3\r\n4\r\n5\r\n$ echo a long one\x1b[A\x1b[5C");
        screen.scroll(Scroll::Top);
        screen.select_all();
        screen.clear();
        let text = |screen: &Screen| screen.view().rows.iter().flat_map(|row| &row.runs).map(|run| run.text.clone()).collect::<Vec<_>>();
        assert_eq!((screen.history(), screen.offset(), screen.selected()), (0, 0, None));
        assert_eq!(text(&screen), ["$ echo a", "long on", "e"], "the space at the seam is no letter");
        // What the program writes next goes on where it was.
        assert_eq!(screen.view().next, Some((1, 6)));
        screen.feed(b"ONE\r\n$");
        assert_eq!(text(&screen), ["$ echo a", "long ON", "E", "$"]);

        screen.feed(b"\x1b[?1049h\x1b[Hfull\r\nscreen");
        screen.clear();
        assert_eq!(text(&screen), ["full", "screen"]);
    }

    #[test]
    fn a_line_without_end_is_read_only_near_the_rows_that_are_asked_for() {
        let mut screen = sample(80, 24);
        screen.feed("x yz ".repeat(200_000).as_bytes());
        screen.feed(b"see https://coy.dev/docs now");
        assert_eq!(screen.history(), HISTORY);
        let size = |page: Page| page.lines.iter().map(|line| line.text.len()).sum::<usize>();
        assert!(size(screen.page(0..24).0) > 800_000, "a page has whole lines");
        assert!(size(screen.near(0..24)) < 20_000);
        assert!(size(screen.near(-5_000..-4_976)) < 20_000);
        let end = screen.view().next.unwrap();
        assert_eq!(screen.link(screen.cell(end.0 as i32, end.1 - 8)).unwrap().0, Target::Web("https://coy.dev/docs".into()));
    }

    #[test]
    fn a_selection_survives_unrelated_changes_but_not_an_overwrite() {
        let mut screen = sample(24, 3);
        screen.feed(b"'/usr/lib/a-b_c.rs:4' ");
        screen.select(Kind::Words, screen.cell(0, 5), Side::Left);
        assert_eq!(screen.selected().as_deref(), Some("/usr/lib/a-b_c.rs"));
        screen.feed(b"x");
        assert!(screen.selected().is_some());
        screen.feed(b"\rXX");
        assert!(screen.selected().is_none());
        screen.select(Kind::Cells, screen.cell(0, 1), Side::Left);
        assert_eq!(screen.selected(), None);
        screen.deselect();
    }

    #[test]
    fn wide_characters_are_selected_whole_and_soft_wraps_do_not_add_breaks() {
        let mut screen = sample(6, 2);
        screen.feed("ab한cd마!".as_bytes());
        screen.select(Kind::Cells, screen.cell(0, 3), Side::Left);
        screen.extend(screen.cell(1, 0), Side::Right);
        assert_eq!(screen.view().selected, [Span { row: 0, columns: 2..6 }, Span { row: 1, columns: 0..2 }]);
        assert_eq!(screen.selected().as_deref(), Some("한cd마"));
        screen.select_all();
        assert_eq!(screen.selected().as_deref(), Some("ab한cd마!"));
        screen.select(Kind::Block, screen.cell(-1, 0), Side::Left);
        screen.extend(screen.cell(9, 1), Side::Right);
        assert_eq!(screen.selected().as_deref(), Some("ab\n마"));
    }

    #[test]
    fn a_block_with_reversed_edges_has_no_cells() {
        let mut screen = sample(6, 2);
        screen.select(Kind::Block, screen.cell(0, 5), Side::Right);
        screen.extend(screen.cell(1, 5), Side::Left);
        assert_eq!(screen.selected(), None);
        assert!(screen.view().selected.is_empty());
        screen.feed(b"test");
    }

    #[test]
    fn selecting_to_a_leading_spacer_never_reads_above_the_grid() {
        let mut screen = sample(5, 3);
        screen.feed("abcd한글".as_bytes());
        for kind in [Kind::Cells, Kind::Block] {
            screen.select(kind, screen.cell(0, 0), Side::Left);
            screen.extend(screen.cell(0, 4), Side::Right);
            assert_eq!(screen.selected().as_deref(), Some("abcd"));
        }
        screen.select(Kind::Lines, screen.cell(0, 0), Side::Left);
        assert_eq!(screen.selected().as_deref(), Some("abcd한글\n"));
        screen.feed(b"\r\nnext\r\nlast");
        assert_eq!(screen.selected().as_deref(), Some("abcd한글\n"));
        screen.feed("\x1b[H\x1b[31m한".as_bytes());
        assert_eq!(screen.selected(), None);
    }

    #[test]
    fn replay_resets_the_parser_but_keeps_the_new_theme_and_cell_size() {
        let mut screen = sample(12, 2);
        screen.set_cell(8, 19);
        screen.feed(b"old\x1b[?2004h\x1b[");
        let mut palette = screen.palette.clone();
        palette.ink = Rgb(1, 2, 3);
        screen.set_palette(palette);
        let sizes = [(0, Size { columns: 4, lines: 2 }), (5, Size { columns: 10, lines: 3 })];
        let events = screen.replay("abcde\x07\x1b]2;  foo  \x07\x1b[6n\x1b]52;c;YQ==\x07", &sizes);
        assert_eq!(events, [Event::Title(Some("foo".into()))]);
        assert_eq!(screen.size(), sizes[1].1);
        assert!(!screen.mode().contains(Mode::BRACKETED_PASTE));
        assert_eq!(screen.view().rows[0].runs[0].text, "abcde");
        assert_eq!(screen.feed(b"\x1b[14t\x1b]10;?\x07"), [Event::Answer("\x1b[4;57;80t".into()), Event::Answer("\x1b]10;rgb:0101/0202/0303\x07".into())]);
    }

    #[test]
    fn links_use_grid_columns_not_utf8_bytes() {
        let mut screen = sample(7, 3);
        screen.feed("한 https://ab.cd/a".as_bytes());
        let (target, spans) = screen.link(screen.cell(1, 4)).unwrap();
        assert_eq!(target, Target::Web("https://ab.cd/a".into()));
        assert_eq!(spans, [Span { row: 0, columns: 3..7 }, Span { row: 1, columns: 0..7 }, Span { row: 2, columns: 0..4 }]);
    }
}
