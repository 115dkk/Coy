//! The small mark above Settings that is there when something is to be done about a newer version of Coy, and what the person can do from it:
//! have Coy started again, now or when nothing is in the way, and before that have the version put in where all accounts share Coy. What is
//! known of the versions is in `updates.rs`.

use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::popover::Popover;

use super::*;
use crate::updates::state::Mark;
use crate::updates::{Updates, UpdatesEvent, WaitsFor, page_of, start, words};
use crate::widgets::{self, Look};

/// How often it is looked whether the restart that the person wants can come.
const LOOKS: Duration = Duration::from_secs(2);
/// So often in a row nothing may be in the way before it comes: between two prompts that wait in a queue there is a moment without work.
const CALM: u32 = 2;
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
    /// Looks whether the restart can come, for as long as the person wants it.
    waiting: Option<Task<()>>,
    /// The version that did not start, until the person has closed the line about it.
    pub(super) fell_back: Option<SharedString>,
}

impl UpdateMark {
    pub(super) fn new(window: &Window, cx: &mut Context<Shell>) -> (Self, [Subscription; 2]) {
        let updates = Updates::of(cx);
        let subscriptions = [
            cx.observe(&updates, |shell, _, cx| {
                shell.look_at_the_mark(cx);
                cx.notify();
            }),
            cx.subscribe_in(&updates, window, |shell, _, event: &UpdatesEvent, window, cx| match event {
                UpdatesEvent::Restart => shell.restart(None, window, cx),
                UpdatesEvent::RestartLater => shell.restart(shell.writes(), window, cx),
                UpdatesEvent::Stay => shell.stay(cx),
                UpdatesEvent::FellBack(version) => {
                    shell.update.fell_back = Some(version.to_string().into());
                    cx.notify();
                }
            }),
        ];
        let fell_back = start::here().and_then(|here| here.fell_back_from.as_ref()).map(|version| version.to_string().into());
        (UpdateMark { updates, shown: None, open: false, asked: false, typed: None, waiting: None, fell_back }, subscriptions)
    }
}

impl UpdateMark {
    /// Tells how the start of this version goes.
    pub(super) fn link(&self, status: &LinkStatus, cx: &mut App) {
        self.updates.update(cx, |updates, _| updates.link(status));
    }

    pub(super) fn asks_first(&self, cx: &App) {
        self.updates.read(cx).asks_first();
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
            self.note_what_is_in_the_way(cx);
        }
    }

    /// Opens or closes what stands beside the mark. What was only an answer to the button there goes with it.
    fn open_beside_the_mark(&mut self, open: bool, cx: &mut Context<Self>) {
        (self.update.open, self.update.asked) = (open, false);
        self.look_at_the_mark(cx);
        self.note_what_is_in_the_way(cx);
        cx.notify();
    }

    /// Whether the person is in the middle of a sentence.
    fn writes(&self) -> Option<WaitsFor> {
        self.update.typed.is_some_and(|at| at.elapsed() < WRITES).then_some(WaitsFor::Keys)
    }

    /// What has to end before Coy starts again. A restart never cuts off a turn, in whichever tab or client it runs, and asks no question away.
    fn in_the_way(&self) -> Option<WaitsFor> {
        let Some(core) = self.core.as_ref().filter(|_| self.state.status == LinkStatus::Ready) else {
            // A core that has ended works on nothing. One that cannot be heard may.
            return (!self.state.status.ended()).then_some(WaitsFor::Core);
        };
        if !core.model.approvals().is_empty() {
            return Some(WaitsFor::Answer);
        }
        // Before the sessions are known, nobody can say whether one works.
        if self.listing == Listing::Reading {
            return Some(WaitsFor::Core);
        }
        if self.sessions.working() || self.tabs.iter().any(|tab| tab.first.is_some()) {
            return Some(WaitsFor::Tasks);
        }
        // The core goes on for as long as one of them runs, and with it this version.
        let commands = core.section(SectionName::HostShellJobs, None);
        if commands.is_some_and(|section| section["jobs"].as_array().is_some_and(|jobs| !jobs.is_empty())) {
            return Some(WaitsFor::Commands);
        }
        start::others_are_open().then_some(WaitsFor::Windows)
    }

    /// Tells the mark and About what a restart would wait for, if one can be asked for: into a version that is ready, or back to the one before.
    pub(super) fn note_what_is_in_the_way(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.update.shown, Some(Mark::Ready(_))) && self.update.updates.read(cx).seen().previous.is_none() {
            return;
        }
        let in_the_way = self.in_the_way();
        self.say_what_is_in_the_way(in_the_way, cx);
    }

    fn say_what_is_in_the_way(&self, in_the_way: Option<WaitsFor>, cx: &mut Context<Self>) {
        if self.update.updates.read(cx).in_the_way != in_the_way {
            self.update.updates.update(cx, |updates, cx| {
                updates.in_the_way = in_the_way;
                cx.notify();
            });
        }
    }

    fn wait(&mut self, waits: bool, cx: &mut Context<Self>) {
        self.update.updates.update(cx, |updates, cx| {
            updates.waits = waits;
            cx.notify();
        });
    }

    /// Starts Coy again, at once or as soon as nothing is in the way. `also` is something else that is.
    fn restart(&mut self, also: Option<WaitsFor>, window: &mut Window, cx: &mut Context<Self>) {
        let in_the_way = self.in_the_way().or(also);
        if in_the_way.is_none() {
            return self.start_again(window, cx);
        }
        self.say_what_is_in_the_way(in_the_way, cx);
        self.wait(true, cx);
        self.update.waiting = Some(cx.spawn_in(window, async move |this, cx| {
            let mut calm = 0;
            loop {
                cx.background_executor().timer(LOOKS).await;
                let looked = this.update_in(cx, |shell, window, cx| {
                    let in_the_way = shell.in_the_way().or(shell.writes());
                    shell.say_what_is_in_the_way(in_the_way, cx);
                    calm = if in_the_way.is_none() { calm + 1 } else { 0 };
                    if calm >= CALM {
                        shell.start_again(window, cx);
                    }
                });
                if looked.is_err() || calm >= CALM {
                    break;
                }
            }
        }));
    }

    /// The person does not want the restart any more.
    fn stay(&mut self, cx: &mut Context<Self>) {
        self.update.waiting = None;
        self.wait(false, cx);
    }

    /// Closes the window as the person would, and has Coy started once it is closed. When a file is not saved and the person thinks better of it,
    /// nothing is left of this.
    fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update.open = false;
        self.wait(false, cx);
        // This window is being drawn or changed at the moment.
        window.defer(cx, |window, cx| workbench::close_window_and(window, cx, start::start_again));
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
            Mark::Ready(_) if waits => button(cx, "Cancel", Look::Plain).on_click(cx.listener(|this, _, _, cx| this.stay(cx))),
            Mark::Ready(_) => button(cx, words::restart(in_the_way), Look::Primary).on_click(cx.listener(|this, _, window, cx| this.restart(None, window, cx))),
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
