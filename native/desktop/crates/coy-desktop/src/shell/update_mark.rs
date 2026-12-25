//! The small mark above Settings that is there when something is to be done about a newer version of Coy, and what the person can do from it:
//! have Coy started again, now or when nothing is in the way, and before that have the version put in where all accounts share Coy. What is
//! known of the versions is in `updates.rs`, and how the program ends for one in `leaving.rs`.

use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;

use super::*;
use crate::leaving;
use crate::updates::state::Mark;
use crate::updates::{Updates, UpdatesEvent, WaitsFor, page_of, start, words};
use crate::widgets::{self, Look};

/// Whoever has pressed a key a moment ago is still writing.
const WRITES: Duration = Duration::from_secs(5);

pub(super) struct UpdateMark {
    updates: Entity<Updates>,
    shown: Option<Mark>,
    open: bool,
    /// The person has had the version put in from here, and hears here what came of it for as long as this is open.
    asked: bool,
    /// The last key in a message field.
    pub(super) typed: Option<Instant>,
    /// The version that did not start, until the person has closed the line about it.
    pub(super) fell_back: Option<SharedString>,
}

impl UpdateMark {
    pub(super) fn new(cx: &mut Context<Shell>) -> (Self, [Subscription; 2]) {
        let updates = Updates::of(cx);
        let subscriptions = [
            cx.observe(&updates, |shell, _, cx| {
                shell.look_at_the_mark(cx);
                cx.notify();
            }),
            cx.subscribe(&updates, |shell, _, event: &UpdatesEvent, cx| {
                if let UpdatesEvent::FellBack(version) = event {
                    shell.update.fell_back = Some(version.to_string().into());
                    cx.notify();
                }
            }),
        ];
        let fell_back = start::here().and_then(|here| here.fell_back_from.as_ref()).map(|version| version.to_string().into());
        (UpdateMark { updates, shown: None, open: false, asked: false, typed: None, fell_back }, subscriptions)
    }
}

impl Shell {
    /// Shows the mark that there is now, or takes it away.
    fn look_at_the_mark(&mut self, cx: &mut Context<Self>) {
        let mark = self.update.updates.read(cx).mark(self.update.asked);
        // How far a download is, is drawn in About alone.
        if self.update.shown != mark {
            self.update.open &= mark.is_some();
            self.update.asked &= mark.is_some();
            self.update.shown = mark;
            cx.defer(leaving::note_what_is_in_the_way);
        }
    }

    /// Opens or closes what stands beside the mark. What was only an answer to the button there goes with it.
    fn open_beside_the_mark(&mut self, open: bool, cx: &mut Context<Self>) {
        (self.update.open, self.update.asked) = (open, false);
        self.look_at_the_mark(cx);
        cx.defer(leaving::note_what_is_in_the_way);
        cx.notify();
    }

    /// Whether the person is in the middle of a sentence.
    pub fn is_written_in(&self) -> bool {
        self.update.typed.is_some_and(|at| at.elapsed() < WRITES)
    }

    /// Whether a task is on its way that the core does not know yet.
    pub fn starts_a_task(&self) -> bool {
        self.tabs.iter().any(|tab| tab.first.is_some())
    }

    pub(super) fn update_mark(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mark = self.update.shown.clone()?;
        let (waits, in_the_way) = (self.update.updates.read(cx).waits, self.update.updates.read(cx).in_the_way);
        let (icon, ink) = match mark {
            Mark::Unproven(_) => (Lucide::ShieldAlert, app.danger),
            _ if waits || self.update.updates.read(cx).seen().putting_in => (Lucide::ClockArrowUp, app.accent_ink),
            _ => (Lucide::CircleArrowUp, app.accent_ink),
        };
        let title = t(cx, words::title(&mark, &self.update.updates.read(cx).seen().running));
        let button = Button::new("rail-update").ghost().w(px(36.)).h(px(36.)).p_0().accessibility_label(title.clone());
        let button = button.child(Icon::new(icon).size(px(20.)).text_color(ink)).when(!self.update.open, |button| button.tooltip(title.clone()));
        let popover = Popover::new("update-popover").anchor(Anchor::BottomLeft).open(self.update.open).trigger(button);
        let popover = popover.on_open_change(cx.listener(|this, open: &bool, _, cx| this.open_beside_the_mark(*open, cx)));
        let popover = popover.when(self.update.open, |popover| popover.child(self.about_update(&mark, title, waits, in_the_way, app, cx)));
        Some(div().w(px(47.)).h(px(44.)).flex_none().flex().items_center().justify_center().child(popover).into_any_element())
    }

    /// Which version it is, what is new in it, and the one thing that can be done.
    fn about_update(
        &self,
        mark: &Mark,
        title: SharedString,
        waits: bool,
        in_the_way: Option<WaitsFor>,
        app: &AppTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let version = mark.version();
        let page = page_of(version);
        let updates = self.update.updates.clone();
        // Always the same one, whatever it does now: it keeps the keys. If they went to the message field when it changes, the Esc that is to close
        // this would stop a turn.
        let button = |cx: &App, label: &str, look: Look| widgets::button("update-act", t(cx, label), look, true, app);
        // Nothing can be pressed while the setup is at it, and the keys stay all the same.
        let at_it = |cx: &App, label: &str| widgets::button("update-act", t(cx, label), Look::Primary, false, app).tab_index(0);
        let seen = self.update.updates.read(cx).seen();
        let button = match mark {
            Mark::Waiting(_) if seen.putting_in => at_it(cx, "Installing…"),
            Mark::Waiting(_) if seen.is_busy() => at_it(cx, "Install for all accounts"),
            Mark::Waiting(_) => button(cx, "Install for all accounts", Look::Primary).on_click(cx.listener(|this, _, _, cx| {
                this.update.asked = true;
                this.update.updates.update(cx, |updates, cx| updates.put_in(cx));
            })),
            Mark::WithoutRights(_) | Mark::Again(_) => {
                button(cx, "Close", Look::Plain).on_click(cx.listener(|this, _, _, cx| this.open_beside_the_mark(false, cx)))
            }
            Mark::Ready(_) => {
                let (label, look, wish) = match waits {
                    true => ("Cancel", Look::Plain, UpdatesEvent::Stay),
                    false => (words::restart(in_the_way), Look::Primary, UpdatesEvent::Restart),
                };
                button(cx, label, look).on_click(cx.listener(move |this, _, _, cx| {
                    this.update.open &= wish == UpdatesEvent::Stay;
                    this.update.updates.update(cx, |_, cx| cx.emit(wish.clone()));
                }))
            }
            Mark::Offered(_) => button(cx, "Download now", Look::Primary).on_click(move |_, _, cx| updates.update(cx, |updates, cx| updates.take(cx))),
            Mark::ByHand(_) | Mark::Unproven(_) => {
                let page = page.clone();
                button(cx, "Open the download page", Look::Primary).on_click(move |_, _, cx| cx.open_url(&page))
            }
        };
        let about = in_the_way.filter(|_| waits).map_or_else(|| words::about(mark, self.update.updates.read(cx).seen()), words::waiting);
        let name = SharedString::from(format!("Coy {version}"));
        let head = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title);
        let line = h_flex().w_full().flex_wrap().gap_x(px(12.)).justify_between().text_size(app.font_meta).line_height(app.line_meta);
        let has_news = self.update.updates.read(cx).seen().news() == Some(version);
        let news = has_news.then(|| widgets::link("whats-new", t(cx, "See what is new"), page, app));
        v_flex()
            // Wide enough for the longest button, also where the person has made the letters larger.
            .w(app.font_ui * 24.6)
            .p(px(4.))
            .gap(px(10.))
            .child(v_flex().gap(px(4.)).child(head).child(line.child(div().text_color(app.text_soft).child(name)).children(news)))
            .child(widgets::muted(t(cx, about), app))
            .child(h_flex().w_full().justify_end().child(button))
    }

    /// The line about the version that did not start, in whose place this one runs.
    pub(super) fn fell_back_line(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let failed = self.update.fell_back.clone()?;
        let versions = [("failed", Arg::Str(&failed)), ("running", Arg::Str(mixdog_rt::app_version()))];
        let line = t_with(cx, "Coy {{failed}} did not start, so {{running}} is running.", &versions);
        let close = workbench::side::small_button("close-fell-back", IconName::Close, t(cx, "Close"), true, app).on_click(cx.listener(|this, _, _, cx| {
            this.update.fell_back = None;
            cx.notify();
        }));
        Some(banner_pill(app, false, line, None, Some(close.into_any_element())))
    }
}
