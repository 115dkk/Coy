//! To type the beginning of a name and be there. The tree takes text as a field does, so that Hangul arrives as it is composed: `하`
//! goes to the first name that begins with it, `한` on from there.

use super::*;
use std::ops::Range;

/// After this long without a key the next one begins anew.
const PAUSE: Duration = Duration::from_millis(1_000);

impl FilesView {
    /// Whether what was typed still counts, so that a space belongs to it.
    pub(super) fn is_typing(&self) -> bool {
        !self.typed.is_empty() && self.typed_at.is_some_and(|at| at.elapsed() < PAUSE)
    }

    fn take(&mut self, text: &str, composed: bool, cx: &mut Context<Self>) {
        if !self.is_typing() && self.composed.is_empty() {
            self.typed.clear();
        }
        if composed {
            self.composed = text.to_owned();
        } else {
            self.composed.clear();
            self.typed.push_str(text);
        }
        self.typed_at = Some(Instant::now());
        let typed = format!("{}{}", self.typed, self.composed);
        if typed.trim().is_empty() {
            return;
        }
        // A single letter goes on to the next name with it, and more of them stay at the one that they have found.
        let at = self.selected.as_ref().and_then(|path| self.tree.find(path)).unwrap_or(0);
        let from = if typed.chars().count() == 1 && !composed { at + 1 } else { at };
        if let Some(at) = self.tree.typed(&typed, from) {
            self.go_to(at, cx);
        }
    }
}

impl EntityInputHandler for FilesView {
    fn text_for_range(&mut self, _: Range<usize>, _: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        None
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let end = self.composed.encode_utf16().count();
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.composed.is_empty()).then(|| 0..self.composed.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if !self.composed.is_empty() {
            let composed = std::mem::take(&mut self.composed);
            self.take(&composed, false, cx);
        }
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        if text.chars().any(char::is_control) || text.is_empty() && self.composed.is_empty() {
            return;
        }
        self.take(text, false, cx);
    }

    fn replace_and_mark_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        self.take(text, true, cx);
    }

    fn bounds_for_range(&mut self, _: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        // The list of the input method opens at the row.
        let at = self.selected.as_ref().and_then(|path| self.tree.find(path)).unwrap_or(0);
        let y = px(at as f32 * ROW) + self.scroll.0.borrow().base_handle.offset().y;
        Some(Bounds::new(bounds.origin + point(px(24.), y.clamp(px(0.), bounds.size.height)), size(px(1.), px(ROW))))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}
