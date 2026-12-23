//! The buttons under the person's message (`MessageActions`): copy it, change it, go on from it in a new task. They are seen while
//! the pointer is over the message or the focus is on one of them.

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
        let locked = self.locked(cx);
        let going = |id, icon: Lucide, label: &str, event: fn(Point) -> TranscriptEvent, point: &Point| {
            let point = point.clone();
            // While it cannot be pressed, the button says why.
            let label = locked.clone().unwrap_or_else(|| t(cx, label));
            quiet(id, icon, label, app).disabled(locked.is_some()).when(locked.is_some(), |button| button.opacity(LOCKED)).on_click(cx.listener(
                move |this, _, _, cx| {
                    let _ = this.transcript.update(cx, |_, cx| cx.emit(event(point.clone())));
                },
            ))
        };
        let point = rewind::point(&self.row);
        let edit = point.as_ref().map(|point| going("edit-message", Lucide::Pencil, "Edit message", TranscriptEvent::GoBack, point));
        let branch = point.as_ref().map(|point| going("branch-off", Lucide::GitFork, "Continue in a new task from here", TranscriptEvent::BranchOff, point));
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
