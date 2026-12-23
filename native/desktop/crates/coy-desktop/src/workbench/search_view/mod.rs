//! A search in the files of the folder, in the side panel. This is the frame's stand-in, which is empty.

use gpui_kit::component::v_flex;
use gpui_kit::*;

use super::folder::Folder;
use super::side::{AnySideView, SideView, band};
use crate::connection::Core;
use crate::strings::t;
use crate::theme::AppTheme;

pub fn make(_folder: &Folder, _core: Option<Core>, _window: &mut Window, cx: &mut App) -> AnySideView {
    AnySideView::new(cx.new(|cx| SearchView { focus: cx.focus_handle() }))
}

struct SearchView {
    focus: FocusHandle,
}

impl Focusable for SearchView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SideView for SearchView {}

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        v_flex().track_focus(&self.focus).size_full().child(band(t(cx, "Search"), [], &app))
    }
}
