//! A run of an automation in the conversation that has its runs (`coy_presentation::sender`).

use gpui_kit::component::{Icon, h_flex};
use gpui_kit::*;

use crate::strings::t;
use crate::theme::AppTheme;

/// What stands in the place of an answer that has nothing to tell.
pub(super) fn nothing(app: &AppTheme, cx: &App) -> Div {
    div().text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_muted).child(t(cx, "Nothing new to tell."))
}

/// Over the words of a run: that the person did not send them just then.
pub(super) fn sender(app: &AppTheme, cx: &App) -> Div {
    let icon = Icon::new(gpui_kit::assets::IconName::CalendarClock).size(px(13.)).flex_none().text_color(app.icon_muted);
    let line = h_flex().w_full().justify_end().gap(px(6.)).pb(px(6.)).text_size(app.font_meta).text_color(app.text_muted);
    line.child(icon).child(t(cx, "Sent by the automation"))
}
