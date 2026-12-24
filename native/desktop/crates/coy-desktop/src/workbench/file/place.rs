//! Where somebody is in a text: what is selected and which line stands at the top. The Kit's editor goes to the start when its text is set, and
//! to the end of what was replaced; here both stay where they were, line by line, while the text around them changes.

use std::ops::Range;

use gpui_kit::component::input::{EditorState, Rope, RopeExt};
use gpui_kit::*;

use super::text::Step;
use crate::workbench::Spot;

/// Whether a text says this. The lengths differ most of the time, so that is looked at first.
pub fn says(rope: &Rope, text: &str) -> bool {
    let mut rest = text.as_bytes();
    rope.len() == text.len()
        && rope.chunks().all(|chunk| {
            let (start, more) = rest.split_at(chunk.len());
            rest = more;
            start == chunk.as_bytes()
        })
}

/// From this many bytes on a line is wrapped always.
const LONG: usize = 10_000;

/// Whether a line is too long to be drawn as one. Unless all of its characters have one width, which Hangul and Latin letters do not, the
/// editor lays out the whole of it, however little is in view, and for a file that a tool has put into a single line that takes minutes. Of a
/// wrapped line it lays out the rows in view.
pub fn has_long_line<'a>(chunks: impl IntoIterator<Item = &'a str>) -> bool {
    let mut length = 0;
    chunks.into_iter().any(|chunk| {
        let mut parts = chunk.split('\n').map(str::len);
        length += parts.next().unwrap_or(0);
        let mut long = length >= LONG;
        for part in parts {
            length = part;
            long |= part >= LONG;
        }
        long
    })
}

/// What stands at the top of the view: a line, how many rows of it are above when it is wrapped, and the part of a row that is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Top {
    line: usize,
    rows: usize,
    part: f64,
}

#[derive(Clone, Debug)]
pub struct Place {
    selections: Vec<(Range<usize>, bool)>,
    /// `None` before it was drawn.
    top: Option<Top>,
}

impl Place {
    pub fn of(editor: &EditorState) -> Place {
        let top = editor.line_height().map(|height| {
            let rows = -editor.scroll_y_f64() / f64::from(f32::from(height));
            let map = editor.display_map();
            let row = rows.max(0.) as usize;
            let line = map.display_row_to_buffer_line(row);
            Top { line, rows: row.saturating_sub(map.buffer_line_to_display_row(line)), part: rows.fract() }
        });
        Place { selections: editor.selections(), top }
    }

    fn restore(&self, editor: &mut EditorState, cx: &mut Context<EditorState>) {
        editor.set_selections(self.selections.clone(), cx);
        self.scroll(editor, cx);
    }

    fn scroll(&self, editor: &mut EditorState, cx: &mut Context<EditorState>) {
        if let (Some(top), Some(height)) = (self.top, editor.line_height()) {
            let map = editor.display_map();
            let rows = map.buffer_line_to_display_row_range(top.line).map_or(1, |rows| rows.len());
            let row = map.buffer_line_to_display_row(top.line) + top.rows.min(rows.saturating_sub(1));
            editor.set_scroll_y_f64(-(row as f64 + top.part) * f64::from(f32::from(height)), cx);
        }
    }

    /// The rows are other ones once it has been drawn: long lines are wrapped now, or not any more.
    pub fn restore_after_layout(self, _: &EditorState, window: &mut Window, cx: &mut Context<EditorState>) {
        cx.on_next_frame(window, move |editor, _, cx| self.scroll(editor, cx));
    }
}

/// Where a byte of the old text stands in the new one: beside a change it moves along, and in one it keeps its line and its column as far as
/// there are such.
fn moved(offset: usize, step: &Step, old: &Rope, new: &Rope) -> usize {
    if offset <= step.range.start {
        return offset;
    }
    if offset >= step.range.end {
        return offset - step.range.len() + step.with.len();
    }
    let was = old.offset_to_point(offset);
    let line = step.line(was.row).min(new.lines_len().saturating_sub(1));
    let mut to = new.line_start_offset(line) + was.column.min(new.line_len(line));
    while !new.is_char_boundary(to) {
        to -= 1;
    }
    to
}

/// Brings the editor to the text `to` by the one step that leads there. It can be undone as one, but not where the text before it or after it
/// can only be looked at: one with a line that is not shown whole would come back as something that can be saved.
pub fn go_along(editor: &mut EditorState, step: &Step, to: &str, editable: bool, window: &mut Window, cx: &mut Context<EditorState>) {
    // Otherwise it hears of that when it is drawn, which it is not while a page or a comparison stands in its place.
    if !editable {
        editor.set_readonly(true, cx);
    }
    let old = editor.text().clone();
    let place = Place::of(editor);
    editor.set_selected_range(step.range.clone(), cx);
    editor.replace(step.with.clone(), window, cx);
    if !says(editor.text(), to) {
        log::error!("a step did not lead to the text on the disk");
        editor.set_value(SharedString::from(to.to_owned()), window, cx);
    }
    let new = editor.text().clone();
    let selections = place.selections.iter().map(|(range, reversed)| {
        let (start, end) = (moved(range.start, step, &old, &new), moved(range.end, step, &old, &new));
        (start.min(end)..end.max(start), *reversed)
    });
    let top = place.top.map(|top| Top { line: step.line(top.line), ..top });
    Place { selections: selections.collect(), top }.restore(editor, cx);
    editor.set_readonly(!editable, cx);
}

/// Gives the last line an end, unless it has one or there is none. The cursor stays where it is, also at the end of that line.
pub fn end_last_line(editor: &mut EditorState, window: &mut Window, cx: &mut Context<EditorState>) {
    let (end, last) = (editor.text().len(), editor.text().chunks().filter(|chunk| !chunk.is_empty()).last());
    if last.is_none_or(|last| last.ends_with('\n')) {
        return;
    }
    let place = Place::of(editor);
    editor.set_selected_range(end..end, cx);
    editor.replace("\n", window, cx);
    place.restore(editor, cx);
}

/// Puts the cursor at a place, and the line into the middle of the view when it is not in it.
pub fn go_to(editor: &mut EditorState, at: &Spot, line_height: Pixels, window: &mut Window, cx: &mut Context<EditorState>) {
    let text = editor.text();
    let offset = offset_of(text, at);
    let line = text.offset_to_point(offset).row;
    editor.set_selected_range(offset..offset, cx);
    let seen = editor.visible_row_range().is_some_and(|seen| seen.start < line && line + 1 < seen.end);
    if !seen {
        center(editor, line, line_height, cx);
        // Before it was drawn nobody knows how high it is, nor how its lines are wrapped.
        cx.on_next_frame(window, move |editor, _, cx| center(editor, line, line_height, cx));
    }
}

/// The byte of a line and a column, which count from 1.
fn offset_of(text: &Rope, at: &Spot) -> usize {
    let line = at.line.saturating_sub(1).min(text.lines_len().saturating_sub(1));
    let start = text.line_start_offset(line);
    let before: usize = text.slice(start..start + text.line_len(line)).chars().take(at.column.saturating_sub(1)).map(char::len_utf8).sum();
    start + before
}

pub fn center(editor: &mut EditorState, line: usize, line_height: Pixels, cx: &mut Context<EditorState>) {
    let height = f64::from(f32::from(editor.line_height().unwrap_or(line_height)));
    let row = if editor.line_height().is_some() { editor.display_map().buffer_line_to_display_row(line) } else { line };
    let view = Some(f64::from(f32::from(editor.input_bounds().size.height))).filter(|view| *view > 0.).unwrap_or(600.);
    editor.set_scroll_y_f64(-((row as f64 + 0.5) * height - view / 2.).max(0.), cx);
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use super::*;

    #[test]
    fn a_text_is_compared_over_its_pieces() {
        let text = "가나다라 some text\n".repeat(5_000);
        let rope = Rope::from(text.as_str());
        assert!(says(&rope, &text));
        assert!(!says(&rope, &text[..text.len() - 1]));
        let mut other = text.clone();
        other.replace_range(text.len() - 2..text.len() - 1, "x");
        assert!(!says(&rope, &other));
        assert!(says(&Rope::new(), ""));
    }

    #[test]
    fn a_long_line_is_found_over_the_pieces_of_a_text() {
        let half = "x".repeat(LONG / 2);
        assert!(has_long_line([half.as_str(), half.as_str()]));
        assert!(has_long_line(["one\n", half.as_str(), half.as_str(), "\ntwo"]));
        assert!(!has_long_line([half.as_str(), "\n", half.as_str()]));
        assert!(!has_long_line(["one\ntwo\n", half.as_str(), "x\n", half.as_str()]) && !has_long_line([]));
    }

    #[test]
    fn a_place_moves_with_the_text_around_it() {
        let (old, new) = ("one\ntwo\nthree\nfour\n", "zero\none\ntwo and\nthree\nfour\n");
        let step = Step::between(old, new);
        let (was, is) = (Rope::from(old), Rope::from(new));
        for (word, offset) in [("two", 1), ("three", 2), ("four", 4)] {
            let from = old.find(word).unwrap() + offset;
            assert_eq!(moved(from, &step, &was, &is), new.find(word).unwrap() + offset, "{word}");
        }
        // The line is shorter now, and its last character has three bytes.
        let (old, new) = ("a\nlong line\nb\n", "a\n가\nb\n");
        let step = Step::between(old, new);
        assert_eq!(moved(9, &step, &Rope::from(old), &Rope::from(new)), 5);
        assert_eq!(moved(3, &step, &Rope::from(old), &Rope::from(new)), 2);
        assert_eq!(moved(4, &Step::between("a\nb\nc\n", ""), &Rope::from("a\nb\nc\n"), &Rope::from("")), 0);
    }

    #[test]
    fn a_line_and_a_column_are_a_byte() {
        let text = Rope::from("one\n가나다\n");
        let at = |line, column| offset_of(&text, &Spot { file: None, line, column });
        assert_eq!([at(1, 1), at(1, 3), at(2, 2), at(2, 99), at(99, 1), at(0, 0)], [0, 2, 7, 13, 14, 0]);
    }
}
