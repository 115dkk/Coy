//! The line over the message field while the core waits for a limit to start anew, to go on then by itself with the turn that it has stopped. The steps
//! and the goal, which stand still meanwhile, have their lines above it.

use std::time::Duration;

use coy_presentation::Plan;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, h_flex};
use gpui_kit::*;

use crate::goes_on;
use crate::strings::{I18n, now_ms, t};
use crate::theme::AppTheme;

/// The person does not want it to go on by itself.
pub struct CancelWait;

#[derive(Default)]
pub struct WaitStrip {
    plan: Option<Plan>,
    enabled: bool,
    /// Draws the line anew when it names another day.
    midnight: Option<Task<()>>,
}

impl EventEmitter<CancelWait> for WaitStrip {}

impl WaitStrip {
    /// `enabled`: the core can be told now that it is not to go on.
    pub fn set(&mut self, plan: Option<Plan>, enabled: bool, cx: &mut Context<Self>) {
        if self.plan == plan && self.enabled == enabled {
            return;
        }
        (self.plan, self.enabled) = (plan, enabled);
        self.midnight = None;
        self.wait_for_midnight(cx);
        cx.notify();
    }

    fn wait_for_midnight(&mut self, cx: &mut Context<Self>) {
        let Some(left) = self.plan.and_then(|_| goes_on::until_midnight(now_ms())) else { return };
        self.midnight = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(left + 500)).await;
            let _ = this.update(cx, |strip, cx| {
                strip.wait_for_midnight(cx);
                cx.notify();
            });
        }));
    }
}

impl Render for WaitStrip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let words = self.plan.and_then(|plan| goes_on::sentence(&cx.global::<I18n>().0, plan.at, now_ms()));
        let Some(words) = words else { return div() };
        let cancel = Button::new("no-wait").ghost().h(px(24.)).px(px(8.)).disabled(!self.enabled).label(t(cx, "Cancel")).text_size(app.font_meta);
        let clock = h_flex().size(px(14.)).flex_none().justify_center().child(Icon::new(Lucide::Clock).size(px(14.)).text_color(app.icon_muted));
        h_flex()
            .w_full()
            .min_h(px(30.))
            .mb(px(6.))
            .gap(px(8.))
            .pl(px(8.))
            .text_size(app.font_meta)
            .text_color(app.text_soft)
            .child(clock)
            .child(div().min_w_0().flex_1().truncate().child(words))
            .child(cancel.on_click(cx.listener(|_, _, _, cx| cx.emit(CancelWait))))
    }
}
