//! The buttons under the person's message (`MessageActions`): copy it, change it, go on from it in a new task. They are seen while
//! the pointer is over the message or the focus is on one of them. The last one also stands at the end of a turn, beside the copy of its
//! reply.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::Disableable;

use super::*;

/// The message and its buttons, for the pointer.
pub(super) const GROUP: &str = "message";

/// A button of an icon alone, as large as the copy button beside it.
fn quiet(id: &'static str, icon: impl Into<Icon>, label: SharedString, app: &AppTheme) -> Button {
    Button::new(id)
        .ghost()
        .with_size(px(16. / 0.75))
        .size(copy_button::SIDE)
        .icon(icon.into().text_color(app.text_muted))
        .tooltip(label.clone())
        .accessibility_label(label)
}

impl RowView {
    /// Why nothing can be gone back on now.
    pub(super) fn locked(&self, cx: &App) -> Option<SharedString> {
        self.transcript.read_with(cx, |transcript, _| transcript.locked.clone()).ok().flatten()
    }

    /// A button that takes the conversation back, or goes on from it. While it cannot be pressed, it says why.
    fn going(
        &self,
        (id, icon, label): (&'static str, Lucide, &str),
        app: &AppTheme,
        cx: &mut Context<Self>,
        event: impl Fn(&TranscriptView, &Row) -> Option<TranscriptEvent> + 'static,
    ) -> Button {
        let locked = self.locked(cx);
        let label = locked.clone().unwrap_or_else(|| t(cx, label));
        quiet(id, icon, label, app).disabled(locked.is_some()).when(locked.is_some(), |button| button.opacity(LOCKED)).on_click(cx.listener(
            move |this, _, _, cx| {
                let _ = this.transcript.update(cx, |transcript, cx| {
                    if let Some(event) = event(transcript, &this.row) {
                        cx.emit(event);
                    }
                });
            },
        ))
    }

    /// Goes on in a new task: from the message, or from the reply of the turn that the row ends.
    pub(super) fn branch_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Button {
        let what = ("branch-off", Lucide::GitFork, "Continue in a new task from here");
        self.going(what, app, cx, |transcript, row| transcript.cut(row.id()).map(TranscriptEvent::BranchOff))
    }

    /// The line under the message `text`. It is there without buttons as well: the rows keep their distances. `focused`: one of the
    /// buttons has the focus. They are always laid out, for Tab does not find what is hidden.
    pub(super) fn message_buttons(&self, text: &str, focused: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let line = h_flex().h(px(rows::MESSAGE_FOOT)).flex_none().items_end();
        let own = matches!(self.row.as_ref(), Row::UserMessage { details, .. } if prompt_rail::is_own(details));
        if !own {
            return line;
        }
        let words = text.to_owned();
        let copy = (!words.trim().is_empty()).then(|| CopyButton::new("copy-message", t(cx, "Copy message"), move |_| Some(words.clone())).says_before());
        let goes_back = rewind::point(&self.row).is_some();
        let edit = ("edit-message", Lucide::Pencil, "Edit message");
        let edit = goes_back.then(|| self.going(edit, app, cx, |_, row| rewind::point(row).map(TranscriptEvent::GoBack)));
        let branch = goes_back.then(|| self.branch_button(app, cx));
        line.child(
            h_flex()
                .id("message-buttons")
                .track_focus(&self.buttons)
                .opacity(if focused { 1. } else { 0. })
                .group_hover(GROUP, |line| line.opacity(1.))
                .children(copy)
                .children(edit)
                .children(branch),
        )
    }
}
