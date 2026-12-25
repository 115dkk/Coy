//! The row of the head's edit of its own context: a line across the conversation, as for a compaction. Where something was taken out
//! the line opens, and below it stands what went and the button that puts it back. The conversation itself shows all of it as before.

use coy_presentation::reading::short_tokens;
use coy_presentation::{ContextEdit, TakenOut};
use gpui_kit::assets::IconName as Lucide;
use mixdog_protocol::ContextEditState;

use super::*;

/// The most that the list takes of the conversation. More of it scrolls.
const LIST: Pixels = px(360.);

/// What is known of an edit beside its row.
#[derive(Clone, Copy, Default)]
pub(super) struct Edited {
    /// Every part is listed.
    all: bool,
    /// The core said that a compaction has taken the place of the context that was edited.
    replaced: bool,
}

impl TranscriptView {
    /// How many parts the head took out in the edit.
    pub fn parts_taken_out(&self, edit: &str) -> usize {
        match self.mirror.rows().iter().find(|row| row.id() == edit).map(|row| &**row) {
            Some(Row::ContextEdit { edit, .. }) => edit.parts.len(),
            _ => 0,
        }
    }

    /// Nothing is left of the edit that could be put back.
    pub fn edit_is_replaced(&mut self, edit: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.mirror.rows().iter().position(|row| row.id() == edit) {
            self.rows[at].update(cx, |row, cx| {
                row.edited.replaced = true;
                cx.notify();
            });
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(at..at + 1, cx));
        }
    }
}

impl RowView {
    pub(super) fn context_edit(&self, edit: &ContextEdit, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let words = rows::divider_text(&cx.global::<I18n>().0, &self.row);
        let icon = Icon::new(Lucide::ListCollapse).size(px(16.)).flex_none().text_color(app.icon_muted);
        if edit.state != ContextEditState::Done {
            let said = rows::edit_failure(&cx.global::<I18n>().0, edit).map(|said| fact(said).ink(app.text_soft));
            let words = widgets::facts_in_lines([fact(words)].into_iter().chain(said)).justify_center();
            let why = edit.failure.as_ref().map(|failure| SharedString::from(failure.details.clone())).filter(|details| !details.is_empty());
            // A long reason goes on in a second line.
            let line = h_flex().id("context-edit").min_w_0().gap(px(8.)).child(icon).child(words.text_center());
            let line = line.when_some(why, |line, why| line.tooltip(move |window, cx| Tooltip::new(why.clone()).max_w(px(480.)).build(window, cx)));
            return between_rules(line, app).into_any_element();
        }
        let (open, ring) = (self.open, app.border_strong);
        let about = t(cx, "Estimated size of the conversation, without instructions and tools");
        let head = h_flex()
            .id("context-edit")
            .min_w_0()
            .min_h(px(24.))
            .px(px(5.))
            .gap(px(8.))
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .tab_index(0)
            .focus_visible(move |style| style.border_color(ring))
            .cursor_pointer()
            .hover(|style| style.text_color(app.text))
            .child(icon)
            .child(div().min_w_0().text_center().child(words))
            .child(fold_mark(open, app))
            .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
            .on_click(cx.listener(|this, _, _, cx| this.unfold(cx, |this| this.open = !this.open)));
        let head = between_rules(head, app);
        if !open {
            return head.into_any_element();
        }
        v_flex().w_full().gap(px(8.)).child(head).child(self.taken_out(edit, app, cx)).into_any_element()
    }

    /// What went, the largest first, and what can be done about it.
    fn taken_out(&self, edit: &ContextEdit, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let shown = rows::parts_shown(edit.parts.len(), self.edited.all);
        let more = (shown < edit.parts.len()).then(|| {
            let all = self.quiet_button("all-parts", t(cx, "Show all"), None, app);
            h_flex().child(all.on_click(cx.listener(|this, _, _, cx| this.unfold(cx, |this| this.edited.all = true))))
        });
        let parts = edit.parts[..shown].iter().map(|part| part_line(part, app, cx));
        let list = v_flex().id("taken-out").w_full().max_h(LIST).overflow_y_scroll().px(px(12.)).py(px(6.)).gap(px(2.)).children(parts).children(more);
        let stays = "All that was said and shown is still here. The head can read any of it again.";
        let (about, button) = if self.edited.replaced {
            ("The conversation was compacted after this, so there is nothing to put back.", None)
        } else {
            let locked = self.locked(cx);
            let ready = locked.is_none();
            let edit = self.row.id().to_owned();
            let button = widgets::button("put-back", t(cx, "Put everything back"), Look::Plain, ready, app)
                .when(ready, |button| button.on_click(cx.listener(move |this, _, _, cx| this.emit(TranscriptEvent::PutBack(edit.clone()), cx))))
                .when_some(locked, |button, why| button.tooltip(move |window, cx| Tooltip::new(why.clone()).build(window, cx)));
            (stays, Some(button))
        };
        let foot = h_flex()
            .w_full()
            .gap(px(16.))
            .pl(px(12.))
            .pr(px(6.))
            .py(px(6.))
            .min_h(px(40.))
            .border_t_1()
            .border_color(app.border_muted)
            .child(div().flex_1().min_w_0().child(widgets::muted(t(cx, about), app)))
            .children(button);
        v_flex().w_full().overflow_hidden().rounded(app.radius_lg).border_1().border_color(app.border_muted).child(list).child(foot)
    }
}

/// A part: what it was about, of what it was, how large, and below it what the head wrote in its place.
fn part_line(part: &TakenOut, app: &AppTheme, cx: &App) -> Div {
    let (about, kind) = rows::taken_out(&cx.global::<I18n>().0, part);
    let mut kind = div().min_w_0().truncate().text_color(app.text_muted).children(kind);
    // In a narrow window this gives way first.
    kind.style().flex_shrink = Some(100.);
    let size = short_tokens(i64::try_from(part.tokens).unwrap_or(i64::MAX));
    let line = h_flex()
        .w_full()
        .min_h(px(24.))
        .gap(px(8.))
        .text_size(app.font_code)
        .line_height(app.line_ui)
        .child(div().min_w_0().truncate().text_color(app.text_soft).child(about))
        .child(kind)
        .child(div().flex_1())
        .child(div().flex_none().text_color(app.text_muted).child(size));
    let note = part.note.as_ref().map(|note| t_with(cx, "The head noted: {{note}}", &[("note", Arg::Str(note))]));
    v_flex().w_full().child(line).children(note.map(|note| div().pb(px(4.)).child(widgets::muted(note, app))))
}
