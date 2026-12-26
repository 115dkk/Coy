//! Settings, Usage, on two tabs: how much of each limit is left now (`usage.rs`), and what was used in a period (`used.rs`). What a tab can be told
//! stands at the end of the line with the tabs.

use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::connection::Core;
use crate::model_picker::PickerEvent;
use crate::resume_setting::ResumeSetting;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::usage::UsagePanel;
use crate::used::UsedPanel;

pub struct UsagePage {
    limits: Entity<UsagePanel>,
    resume: Entity<ResumeSetting>,
    used: Entity<UsedPanel>,
    on_used: bool,
    scroll: ScrollHandle,
}

/// What the page asks of the window: the models, by whose names it calls them.
impl EventEmitter<PickerEvent> for UsagePage {}

impl UsagePage {
    /// `scroll` moves the page, which both tabs share.
    pub fn new(core: Option<Core>, scroll: ScrollHandle, cx: &mut Context<Self>) -> Self {
        let resume = cx.new(|cx| ResumeSetting::new(core.clone(), cx));
        UsagePage { limits: cx.new(UsagePanel::new), resume, used: cx.new(|cx| UsedPanel::new(core, cx)), on_used: false, scroll }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.resume.update(cx, |setting, cx| setting.set_core(core.clone(), cx));
        self.used.update(cx, |panel, cx| panel.set_core(core, cx));
        self.shown(cx);
    }

    /// The page, or its other tab, comes on the screen.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        match self.on_used {
            true => {
                cx.emit(PickerEvent::Opened);
                self.used.update(cx, |panel, cx| panel.read(cx));
            }
            false => {
                self.limits.update(cx, |panel, cx| panel.shown(cx));
                self.resume.update(cx, ResumeSetting::read);
            }
        }
    }

    fn turn_to(&mut self, on_used: bool, cx: &mut Context<Self>) {
        self.on_used = on_used;
        self.scroll.set_offset(Point::default());
        self.shown(cx);
        cx.notify();
    }

    /// Somebody comes because a limit is reached.
    pub fn show_limits(&mut self, cx: &mut Context<Self>) {
        if self.on_used {
            self.turn_to(false, cx);
        }
    }
}

impl Render for UsagePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let tabs = TabBar::new("usage")
            .segmented()
            .selected_index(self.on_used.into())
            .on_click(cx.listener(|this, index: &usize, _, cx| this.turn_to(*index == 1, cx)))
            .children([Tab::new().label(t(cx, "Remaining limits")), Tab::new().label(t(cx, "Usage history"))]);
        let (told, shown) = match self.on_used {
            true => (self.used.update(cx, |panel, cx| panel.periods(&app, cx)), self.used.clone().into_any_element()),
            false => {
                let shown = v_flex().w_full().gap(px(24.)).child(self.limits.clone()).child(self.resume.clone());
                (self.limits.update(cx, |panel, cx| panel.refresh(&app, cx)), shown.into_any_element())
            }
        };
        let line = h_flex().w_full().flex_wrap().justify_between().gap(px(12.)).child(tabs).child(told);
        v_flex().w_full().gap(px(20.)).child(line).child(shown)
    }
}
