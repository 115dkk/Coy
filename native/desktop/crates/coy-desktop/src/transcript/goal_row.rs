//! The end of a goal in the conversation: the call by which the agent says that it is reached, or that it cannot go on. The line over the field
//! says the same only until the next message.

use gpui_kit::component::{Icon, IconName, h_flex};
use gpui_kit::*;

use super::between_rules;
use crate::strings::t;
use crate::theme::AppTheme;

pub(super) fn line(is_reached: bool, app: &AppTheme, cx: &App) -> Div {
    let icon = if is_reached { Icon::new(gpui_kit::assets::IconName::Goal) } else { Icon::new(IconName::TriangleAlert) };
    let icon = icon.size(px(16.)).flex_none().text_color(if is_reached { app.success } else { app.warning });
    let words = t(cx, if is_reached { "The goal is reached" } else { "The goal was given up" });
    between_rules(h_flex().min_w_0().gap(px(8.)).child(icon).child(div().text_color(app.text).child(words)), app)
}
