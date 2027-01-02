//! The card of what a turn changed in files (TurnChangesCard.tsx), at the turn's end: how much, which files, and the buttons that
//! take the changes back or bring them again. The core sends the end anew when the files' states change, so the card draws only
//! what the row holds. Below the files stands what could not be done, file by file.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::Disableable;
use mixdog_protocol::item::{TurnEndChangeFile, TurnEndChangeState, TurnEndChangeStatus};

use super::*;
use crate::rows::ChangeSum;
use crate::widgets;

impl RowView {
    pub(super) fn changes_card(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = self.row.clone();
        let Row::TurnEnd { changes: Some(changes), checkpoint_id, .. } = row.as_ref() else { return None };
        if changes.files.is_empty() {
            return None;
        }
        let sum = ChangeSum::of(changes);
        let undone = match sum.undone {
            0 => None,
            all if all == sum.files => Some(t(cx, "Undone")),
            some => Some(t_with(cx, "{{count}} undone", &[("count", Arg::Int(some as i64))])),
        };
        let (undo, again) = sum.offers();
        let locked = self.locked(cx);
        let change = |id, icon: Lucide, label: &str, about: &str, again: bool, checkpoint: &String| {
            let (end, checkpoint) = (row.id().to_owned(), checkpoint.clone());
            Button::new(id)
                .ghost()
                .h(px(26.))
                .px(px(8.))
                .tooltip(locked.clone().unwrap_or_else(|| t(cx, about)))
                .disabled(locked.is_some())
                .when(locked.is_some(), |button| button.opacity(LOCKED))
                .child(h_flex().gap(px(5.)).text_size(app.font_meta).text_color(app.text_muted).child(Icon::new(icon).size(px(13.))).child(t(cx, label)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let event = TranscriptEvent::ChangeTurn { end: end.clone(), checkpoint: checkpoint.clone(), again };
                    let _ = this.transcript.update(cx, |_, cx| cx.emit(event));
                }))
        };
        let undo = checkpoint_id
            .as_ref()
            .filter(|_| undo)
            .map(|checkpoint| change("undo-changes", Lucide::Undo2, "Action: Undo", "Undo the changes from this turn", false, checkpoint));
        let again = checkpoint_id
            .as_ref()
            .filter(|_| again)
            .map(|checkpoint| change("reapply-changes", Lucide::Redo2, "Reapply", "Reapply the changes from this turn", true, checkpoint));
        let header = h_flex()
            .w_full()
            .min_h(px(34.))
            .gap(px(8.))
            .pl(px(10.))
            .pr(px(4.))
            .bg(app.card_header)
            .text_size(app.font_code)
            .line_height(app.line_ui)
            .child(Icon::new(Lucide::FileDiff).size(px(14.)).text_color(app.icon_muted).flex_none())
            .child(div().min_w_0().truncate().text_color(app.text).child(t_with(cx, "{{count}} files changed", &[("count", Arg::Int(sum.files as i64))])))
            .child(counts(sum.added, sum.removed, app))
            .child(div().flex_1())
            .children(undone.map(|undone| div().flex_none().text_size(app.font_meta).text_color(app.text_muted).child(undone)))
            .child(h_flex().flex_none().children(undo).children(again));
        let (shown, more) = rows::files_shown(changes.files.len(), self.open);
        let toggle = (more > 0 || (self.open && rows::files_shown(changes.files.len(), false).1 > 0)).then(|| {
            let words = match more {
                0 => t(cx, "Collapse files"),
                more => t_with(cx, "Show {{count}} more files", &[("count", Arg::Int(more as i64))]),
            };
            Button::new("more-files")
                .ghost()
                .h(px(24.))
                .px(px(6.))
                .child(h_flex().gap(px(4.)).text_size(app.font_meta).text_color(app.text_muted).child(words).child(fold_mark(self.open, app)))
                .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)))
        });
        let files = v_flex()
            .w_full()
            .px(px(10.))
            .py(px(6.))
            .border_t_1()
            .border_color(app.border_muted)
            .children(
                changes.files[..shown]
                    .iter()
                    .enumerate()
                    .map(|(at, file)| self.file_line(at, file, changes.root.as_deref(), checkpoint_id.as_deref(), app, cx)),
            )
            // Its words stand where the files' names do.
            .children(toggle.map(|toggle| h_flex().ml(px(-6.)).child(toggle)));
        let card = v_flex().w_full().overflow_hidden().rounded(app.radius_lg).border_1().border_color(app.border_muted).child(header).child(files);
        Some(card.children(self.told.as_ref().map(|told| self.told_line(told, app, cx))).into_any_element())
    }

    /// What could not be done, with the files that are why, until the person closes it.
    fn told_line(&self, told: &Told, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let label = t(cx, "Dismiss");
        let close = Button::new("dismiss")
            .ghost()
            .with_size(px(12. / 0.75))
            .size(px(24.))
            .icon(Icon::new(IconName::Close).text_color(app.icon_muted))
            .tooltip(label.clone())
            .accessibility_label(label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.told = None;
                cx.notify();
            }));
        widgets::told(told, app).child(close).border_t_1().border_color(app.border_muted).pl(px(10.)).pr(px(5.)).py(px(5.)).into_any_element()
    }
}

/// How many lines came and went.
fn counts(added: u64, removed: u64, app: &AppTheme) -> Div {
    let count = |sign: &str, lines: u64, ink: Hsla| (lines > 0).then(|| div().text_color(ink).child(format!("{sign}{lines}")));
    h_flex().flex_none().gap(px(6.)).text_size(app.font_meta).children(count("+", added, app.success)).children(count("\u{2212}", removed, app.danger))
}

impl RowView {
    /// A file: its name, the folder it lies in, which gives way first, and what became of it. A click shows what the turn did to it.
    fn file_line(&self, at: usize, file: &TurnEndChangeFile, root: Option<&str>, checkpoint: Option<&str>, app: &AppTheme, cx: &App) -> impl IntoElement {
        let (name, folder) = rows::file_and_folder(&file.path);
        let undone = file.state == Some(TurnEndChangeState::Reverted);
        let ink = if undone { app.text_muted } else { app.text_soft };
        let mut folder = div().min_w_0().truncate().text_color(app.text_muted).child(folder.to_owned());
        folder.style().flex_shrink = Some(100.);
        let path = match root {
            Some(root) if !file.path.starts_with('/') => format!("{}/{}", root.trim_end_matches(['/', '\\']), file.path),
            _ => file.path.clone(),
        };
        let is_document = workbench::file::has_pages(name) && !undone && file.status != TurnEndChangeStatus::D;
        let (transcript, checkpoint) = (self.transcript.clone(), checkpoint.map(|checkpoint| SharedString::from(checkpoint.to_owned())));
        h_flex()
            .id(("changed-file", at))
            .group("changed-file")
            .w_full()
            .min_h(px(24.))
            .gap(px(8.))
            .text_size(app.font_code)
            .line_height(app.line_ui)
            .cursor_pointer()
            .on_click(move |event, window, cx| {
                let Some(here) = workbench::here(cx) else { return };
                let path = FilePath::new(&here, &path);
                let thread = transcript.read_with(cx, |transcript, _| SharedString::from(transcript.thread_id().to_owned())).ok();
                // Without a checkpoint nothing says what the turn did, and the file is what there is to be seen. So it is with a document.
                let (key, spot) = match thread.zip(checkpoint.clone()).filter(|_| !is_document) {
                    Some((thread, checkpoint)) => (DocumentKey::Diff { of: DiffOf::Turn { thread, checkpoint } }, Some(Spot::file(path))),
                    None => (DocumentKey::file(path), None),
                };
                let how = if event.click_count() > 1 { Open::keep(key) } else { Open::glance(key) };
                workbench::open(&here, how.at(spot), window, cx);
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(ink)
                    .map(|name| if undone { name.line_through() } else { name.group_hover("changed-file", |style| style.underline()) })
                    .child(name.to_owned()),
            )
            .child(folder)
            .child(div().flex_1())
            .child(counts(file.additions, file.deletions, app))
            .children(undone.then(|| div().flex_none().text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "Undone"))))
    }
}
