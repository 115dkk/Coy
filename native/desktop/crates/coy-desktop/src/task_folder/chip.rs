//! The folder of a task that has one of its own, beside its project over the message field: its branch, and behind it where the folder is
//! and what can be done with it.

use coy_i18n::Arg;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::rules::Own;
use crate::fonts::CodeText;
use crate::shell;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};
use crate::workbench::{self, Side};

#[derive(Default)]
pub struct FolderChip {
    /// The session, and its folder.
    task: Option<(String, Own)>,
    open: bool,
}

/// What a line or a tab says of a task with a folder of its own.
pub fn words(own: &Own, cx: &App) -> SharedString {
    match &own.branch {
        Some(branch) => t_with(cx, "In a folder of its own, branch {{branch}}", &[("branch", Arg::Str(branch))]),
        None => t(cx, "In a folder of its own"),
    }
}

/// The mark of such a task in a list and on a tab.
pub fn mark(app: &AppTheme) -> Icon {
    Icon::new(Lucide::FolderGit2).size(px(13.)).flex_none().text_color(app.icon_muted)
}

impl FolderChip {
    pub fn set(&mut self, task: Option<(String, Own)>, cx: &mut Context<Self>) {
        if self.task != task {
            self.open &= task.is_some();
            self.task = task;
            cx.notify();
        }
    }

    fn close_then(&mut self, act: impl FnOnce(String, Own, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        cx.notify();
        if let Some((thread, own)) = self.task.clone() {
            // After the popover is gone, or it would take the keys from what comes.
            window.defer(cx, move |window, cx| act(thread, own, window, cx));
        }
    }

    fn content(&self, own: &Own, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let folder = std::path::PathBuf::from(&own.folder);
        let about = t(cx, "This task works in a folder of its own. Its files, changes, search and terminals are those of that folder.");
        let from = own.from.as_ref().map(|from| widgets::muted(t_with(cx, "Branched from {{base}}", &[("base", Arg::Str(from))]), app));
        let path = div().w_full().text_size(app.font_code).line_height(app.line_meta).code_font(cx).text_color(app.text_muted).child(own.folder.clone());
        let changes = widgets::button("folder-changes", t(cx, "Show changes"), Look::Plain, true, app)
            .on_click(cx.listener(|this, _, window, cx| this.close_then(|_, _, window, cx| workbench::show_side(Side::Changes, window, cx), window, cx)));
        let open = widgets::button("folder-open", t(cx, "Open folder"), Look::Plain, true, app).on_click(move |_, _, cx| cx.open_with_system(&folder));
        let delete = widgets::button("folder-delete", t(cx, "Delete the folder…"), Look::Danger, true, app)
            .on_click(cx.listener(|this, _, window, cx| this.close_then(|thread, _, window, cx| shell::delete_task_folder(thread, window, cx), window, cx)));
        v_flex()
            .w(px(340.))
            .gap(px(10.))
            .p(px(6.))
            .child(div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text).child(about))
            .child(v_flex().w_full().gap(px(2.)).children(from).child(path))
            .child(h_flex().w_full().flex_wrap().gap(px(6.)).child(changes).child(open).child(delete))
    }
}

impl Render for FolderChip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((_, own)) = self.task.clone() else { return Empty.into_any_element() };
        let app = AppTheme::global(cx).clone();
        let label = own.branch.clone().map_or_else(|| t(cx, "In a folder of its own"), SharedString::from);
        let words = h_flex().min_w_0().gap(px(4.)).text_size(app.font_ui).text_color(app.text).child(mark(&app));
        let trigger = Button::new("task-folder").ghost().h(px(28.)).max_w(px(260.)).px(px(8.)).tooltip(self::words(&own, cx));
        let trigger = trigger.child(words.child(div().min_w_0().truncate().child(label)));
        Popover::new("task-folder-about")
            .anchor(Anchor::BottomLeft)
            .trigger_style(StyleRefinement::default().min_w_0())
            .open(self.open)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.open = *open;
                cx.notify();
            }))
            .trigger(trigger)
            .when(self.open, |popover| popover.child(self.content(&own, &app, cx)))
            .into_any_element()
    }
}
