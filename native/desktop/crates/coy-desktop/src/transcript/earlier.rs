//! The messages from before those that are here. The core gives a conversation from its last messages on, and what stood before them is read in
//! pages: when the first message that is here comes near, while something is looked for, and on the way to a message that a search has found.

use std::time::Duration;

use coy_presentation::Older;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, Size, h_flex};
use gpui_kit::*;

use super::{TranscriptEvent, TranscriptView};
use crate::strings::t;
use crate::theme::AppTheme;
use crate::working_mark::WorkingMark;

/// With fewer rows than this above the view, more are read.
const NEAR: usize = 12;
/// A page that comes sooner than this needs no word about it.
const SOON: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(super) struct Earlier {
    older: Older,
    /// The wait for the page has become long. Dropped with the wait.
    slow: Option<Task<()>>,
    is_slow: bool,
}

impl TranscriptView {
    pub(super) fn older(&self) -> Older {
        self.earlier.older
    }

    pub(super) fn set_older(&mut self, older: Older, cx: &mut Context<Self>) {
        let was = std::mem::replace(&mut self.earlier.older, older);
        if let Some(bar) = self.find_bar() {
            bar.update(cx, |bar, cx| bar.tell_earlier(older == Older::Failed, cx));
        }
        if older != Older::Reading {
            (self.earlier.slow, self.earlier.is_slow) = (None, false);
        } else if was != older {
            self.earlier.slow = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SOON).await;
                let _ = this.update(cx, |view, cx| {
                    view.earlier.is_slow = true;
                    cx.notify();
                });
            }));
        }
    }

    /// How many rows there are above the view that are not folded away, up to as many as matter.
    fn is_near_the_first(&self, cx: &App) -> bool {
        let top = self.scroller.read(cx).logical_scroll_top().item_ix;
        self.rooms().iter().take(top).flatten().take(NEAR).count() < NEAR
    }

    /// Asks for the messages before the first one, if there are any and somebody has a use for them.
    pub(super) fn read_back(&mut self, cx: &mut Context<Self>) {
        if self.earlier.older == Older::More && !self.mirror.is_empty() && (self.finding.wants_all() || self.is_near_the_first(cx)) {
            self.ask_older(cx);
        }
    }

    pub(super) fn ask_older(&mut self, cx: &mut Context<Self>) {
        // The model says the same a little later. Until then nobody is to ask twice.
        self.set_older(Older::Reading, cx);
        cx.emit(TranscriptEvent::ReadOlder);
    }

    /// Looks after each frame how near the first message has come. Drawn after the rows, so that they have been laid out.
    pub(super) fn reach_back(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let view = cx.weak_entity();
        let look = move |_: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
            cx.defer(move |cx| {
                let _ = view.update(cx, |view, cx| view.read_back(cx));
            });
        };
        (self.earlier.older == Older::More).then(|| canvas(look, |_, (), _, _| {}).absolute().size_0())
    }

    /// What is said over the first message while the ones before it are on their way for long, or did not come.
    pub(super) fn earlier_line(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let failed = self.earlier.older == Older::Failed;
        if !(failed || self.earlier.is_slow) || !self.is_near_the_first(cx) {
            return None;
        }
        let words = if failed { "Earlier messages could not be loaded" } else { "Loading earlier messages" };
        let mark = (!failed).then(|| WorkingMark::new(app.status_running).with_size(Size::XSmall));
        let again = failed.then(|| {
            let press = cx.listener(|this, _: &ClickEvent, _, cx| {
                this.ask_older(cx);
                cx.notify();
            });
            Button::new("read-older").ghost().small().label(t(cx, "Try again")).on_click(press)
        });
        let line = h_flex().occlude().gap(px(8.)).px(px(12.)).py(px(4.)).rounded(app.radius_lg).border_1().border_color(app.border).bg(app.popup_bg);
        let line = line.text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted);
        let line = line.children(mark).child(t(cx, words)).children(again);
        Some(div().absolute().top(px(6.)).left_0().right_0().flex().justify_center().child(line))
    }
}
