//! The window (App.tsx and the shell's CSS layers): the title bar over the window band and the reading sheet, in the
//! theme the window's appearance asks for.

use gpui_kit::component::{TitleBar, h_flex, v_flex};
use gpui_kit::*;

use crate::theme::{self, AppTheme};

pub struct Shell {
    mode: coy_theme::Mode,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mode = theme::mode_for(window.appearance());
        theme::apply(mode, cx);
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            let mode = theme::mode_for(window.appearance());
            if mode != this.mode {
                this.mode = mode;
                theme::apply(mode, cx);
            }
        });
        Shell { mode, _subscriptions: vec![appearance] }
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        v_flex()
            .size_full()
            .bg(app.window_band)
            .text_color(app.text)
            .text_size(app.font_ui)
            .child(TitleBar::new().h(app.titlebar_height).bg(app.window_band).border_color(app.border_structure))
            .child(h_flex().flex_1().min_h_0().w_full().bg(app.sheet))
    }
}
