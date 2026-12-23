//! What changed in the folder, in the side panel. This is the frame's stand-in: the names of the files, and a click opens the diff.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use super::document::{DiffOf, DocumentKey, Open};
use super::folder::Folder;
use super::side::{AnySideView, SideView, band, says};
use super::watch::{self, Known};
use crate::connection::Core;
use crate::strings::t;
use crate::theme::AppTheme;

pub fn make(folder: &Folder, core: Option<Core>, _window: &mut Window, cx: &mut App) -> AnySideView {
    AnySideView::new(cx.new(|cx| ChangesView { folder: folder.clone(), connected: core.is_some(), repository: None, focus: cx.focus_handle() }))
}

struct ChangesView {
    folder: Folder,
    connected: bool,
    /// While it is shown.
    repository: Option<(Entity<watch::Repository>, Subscription)>,
    focus: FocusHandle,
}

impl Focusable for ChangesView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SideView for ChangesView {
    fn shown(&mut self, shown: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.repository = shown.then(|| {
            let repository = watch::repository(&self.folder, cx);
            let hears = cx.observe(&repository, |_, _, cx| cx.notify());
            (repository, hears)
        });
        cx.notify();
    }

    fn set_core(&mut self, core: Option<Core>, _: &mut Window, cx: &mut Context<Self>) {
        self.connected = core.is_some();
        cx.notify();
    }
}

impl Render for ChangesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let repository = self.repository.as_ref().map(|(repository, _)| repository.read(cx));
        let list = match repository.map(|repository| (repository, repository.known())) {
            _ if !self.connected => says(t(cx, "Not connected"), None, &app).into_any_element(),
            Some((_, Known::None)) => says(t(cx, "The selected project is not a Git repository."), None, &app).into_any_element(),
            Some((_, Known::Failed(trouble))) => says(trouble.words(cx), None, &app).into_any_element(),
            Some((_, Known::Status(status))) if status.files.is_empty() => says(t(cx, "No changes"), None, &app).into_any_element(),
            Some((repository, Known::Status(status))) => {
                let line = |file: &super::fs::GitFile| {
                    let (folder, path) = (self.folder.clone(), repository.path(&file.path));
                    let of = DiffOf::File { path: path.clone(), staged: file.is_staged() && !file.is_unstaged() };
                    let letter = if file.is_unstaged() { file.worktree.clone() } else { file.index.clone() };
                    h_flex()
                        .id(SharedString::from(file.path.clone()))
                        .h(px(28.))
                        .gap(px(6.))
                        .px(px(8.))
                        .rounded(app.radius_md)
                        .cursor_pointer()
                        .text_size(app.font_ui)
                        .text_color(app.row_title)
                        .hover(|style| style.bg(app.row_hover))
                        .child(div().flex_none().child(path.name().to_owned()))
                        .child(div().flex_1().min_w_0().truncate().text_color(app.text_muted).child(path.parent().to_owned()))
                        .child(div().flex_none().text_color(app.text_muted).child(letter))
                        .on_click(move |event, window, cx| {
                            let key = DocumentKey::Diff { of: of.clone() };
                            super::open(&folder, if event.click_count() > 1 { Open::keep(key) } else { Open::glance(key) }, window, cx);
                        })
                };
                v_flex().id("changes").flex_1().min_h_0().w_full().overflow_y_scroll().children(status.files.iter().map(line)).into_any_element()
            }
            _ => Empty.into_any_element(),
        };
        v_flex().track_focus(&self.focus).size_full().child(band(t(cx, "Changes"), [], &app)).child(list)
    }
}
