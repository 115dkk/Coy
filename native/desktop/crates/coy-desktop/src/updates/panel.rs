//! Settings, About, Updates: which version runs, whether there is a newer one, what becomes of newer ones, and the way back. Everything that a
//! newer version can meet is told here alone, but for the one thing that the rail marks.

use coy_i18n::Strings;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::select::{Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use coy_release::Version;

use super::state::{Choice, Doing, Kind, Seen};
use super::words::{self, notice_of, page_of, words_of};
use super::{Updates, UpdatesEvent};
use crate::confirm::{Question, ask};
use crate::fonts;
use crate::strings::{I18n, now_ms, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

#[derive(Clone)]
struct Item {
    choice: Choice,
    label: SharedString,
}

impl SelectItem for Item {
    type Value = Choice;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.choice
    }
}

/// What this Coy can do with a newer version. One that was unpacked by hand does nothing by itself.
fn choices(kind: Kind) -> &'static [Choice] {
    if kind.downloads() { &[Choice::ByItself, Choice::Tell, Choice::Never] } else { &[Choice::Tell, Choice::Never] }
}

/// What holds of that: the choice may have been made in another Coy.
fn holds(seen: &Seen) -> Choice {
    if choices(seen.kind).contains(&seen.choice) { seen.choice } else { Choice::Tell }
}

pub struct UpdatesPanel {
    updates: Entity<Updates>,
    choices: Entity<SelectState<Vec<Item>>>,
    /// The way back is folded out.
    back: bool,
    _subscriptions: [Subscription; 2],
}

impl UpdatesPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let updates = Updates::of(cx);
        let kind = updates.read(cx).seen().kind;
        let items = choices(kind).iter().map(|choice| Item { choice: *choice, label: t(cx, words::choice(*choice, kind).0) }).collect();
        let choices = cx.new(|cx| SelectState::new(items, None, window, cx));
        let subscriptions = [
            cx.observe(&updates, |_, _, cx| cx.notify()),
            cx.subscribe(&choices, |this, _, event: &SelectEvent<Vec<Item>>, cx| {
                if let SelectEvent::Confirm(Some(choice)) = event {
                    let choice = *choice;
                    this.updates.update(cx, |updates, cx| updates.choose(choice, cx));
                }
            }),
        ];
        UpdatesPanel { updates, choices, back: false, _subscriptions: subscriptions }
    }

    /// The one button that goes with what is so.
    fn button(&self, seen: &Seen, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        type Act = fn(&mut Updates, &mut Context<Updates>);
        // Always the same one, whatever it does now: it keeps the keys.
        let act = |cx: &App, label: &str, look: Look, enabled: bool| widgets::button("update-act", t(cx, label), look, enabled, app);
        let button = |label: &str, look: Look, does: Act, cx: &mut Context<Self>| {
            let updates = self.updates.clone();
            let button = act(cx, label, look, true);
            Some(button.on_click(move |_, _, cx| updates.update(cx, does)).into_any_element())
        };
        if seen.doing.can_be_stopped() {
            // It takes a few seconds to unpack it. Without the button in that time, nobody who wants to stop the download presses "Restart".
            let loads = matches!(seen.doing, Doing::Downloading(_));
            return loads.then(|| button("Cancel", Look::Plain, Updates::stop, cx)).flatten();
        }
        if seen.ready.is_some() {
            let (waits, in_the_way) = (self.updates.read(cx).waits, self.updates.read(cx).in_the_way);
            if waits {
                return button("Cancel", Look::Plain, |_, cx| cx.emit(UpdatesEvent::Stay), cx);
            }
            return button(words::restart(in_the_way), Look::Primary, |_, cx| cx.emit(UpdatesEvent::Restart), cx);
        }
        if seen.putting_in {
            return Some(act(cx, "Installing…", Look::Primary, false).into_any_element());
        }
        if seen.can_put_in().is_some() {
            // Whoever has no administrator at hand is not called on again. The button is there for the one who comes by.
            let look = if seen.without_rights { Look::Plain } else { Look::Primary };
            return button("Install for all accounts", look, Updates::put_in, cx);
        }
        if let Some(newer) = seen.newer.as_ref().filter(|_| seen.kind == Kind::Unpacked) {
            let page = page_of(newer);
            let button = act(cx, "Open the download page", Look::Primary, true);
            return Some(button.on_click(move |_, _, cx| cx.open_url(&page)).into_any_element());
        }
        if seen.can_take().is_some() {
            return button("Download now", Look::Plain, Updates::take, cx);
        }
        if seen.kind == Kind::NoRelease || holds(seen) == Choice::Never {
            return None;
        }
        // Another window is at it, and its version appears here.
        if seen.is_busy() {
            return None;
        }
        if seen.can_look() {
            return button("Check now", Look::Plain, Updates::look, cx);
        }
        Some(act(cx, "Check now", Look::Plain, false).into_any_element())
    }

    /// The version that runs, and below it whether there is a newer one.
    fn version(&self, seen: &Seen, strings: &Strings, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let said = words_of(seen, strings, now_ms());
        let waits = self.updates.read(cx).in_the_way.filter(|_| self.updates.read(cx).waits);
        let more = waits.map(|waits| t(cx, words::waiting(waits))).or(said.more.map(SharedString::from));
        let title = SharedString::from(format!("Coy {}", seen.running));
        let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title);
        let bar = match seen.doing {
            Doing::Downloading(percent) => Some(f32::from(percent) / 100.),
            Doing::Installing => Some(1.),
            Doing::Nothing | Doing::Looking => None,
        };
        let bar = bar.map(|filled| {
            let track = div().mt(px(6.)).w_full().max_w(px(280.)).h(px(4.)).rounded_full().overflow_hidden().bg(app.border_muted);
            track.child(div().h_full().w(relative(filled)).rounded_full().bg(app.status_running))
        });
        let news = seen
            .news()
            .filter(|_| !seen.doing.can_be_stopped())
            .map(|version| h_flex().pt(px(2.)).child(widgets::link("whats-new", t(cx, "See what is new"), page_of(version), app)));
        let copy = v_flex().flex_1().min_w(px(220.)).gap(px(4.)).child(title).child(widgets::muted(said.line, app).text_color(app.text_soft));
        let copy = copy.children(more.map(|more| widgets::muted(more, app))).children(news).children(bar);
        let row = h_flex().w_full().flex_wrap().py(px(14.)).gap_x(px(24.)).gap_y(px(10.)).justify_between();
        let row = row.when(seen.kind != Kind::NoRelease, |row| row.border_b_1().border_color(app.border_muted));
        row.child(copy).children(self.button(seen, app, cx)).into_any_element()
    }

    fn choice(&self, seen: &Seen, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let title = t(cx, "New versions");
        let select = Select::new(&self.choices).id("new-versions").accessibility_label(title.clone());
        let help = match (seen.kind, holds(seen)) {
            (Kind::Unpacked, Choice::Tell) => "A mark at the lower left says that there is a new version.",
            (kind, choice) => words::choice(choice, kind).1,
        };
        widgets::setting(title, Some(t(cx, help)), div().w(px(200.)).child(select), true, app)
    }

    fn ask_to_go_back(&mut self, to: &Version, window: &mut Window, cx: &mut Context<Self>) {
        let (to, from, kind) = (to.to_string(), self.updates.read(cx).seen().running.to_string(), self.updates.read(cx).seen().kind);
        let versions = [("to", coy_i18n::Arg::Str(&to)), ("from", coy_i18n::Arg::Str(&from))];
        let restarts = t(cx, if self.updates.read(cx).in_the_way.is_some() { "Coy restarts when the work is done." } else { "Coy restarts." });
        let after = t_with(cx, words::after_going_back(kind), &versions);
        let question = Question {
            title: t_with(cx, "Go back to {{to}}?", &versions),
            about: format!("{restarts} {after}").into(),
            confirm: t(cx, "Go back to this version"),
            look: ButtonVariant::Primary,
        };
        let updates = self.updates.clone();
        ask(question, window, cx, move |_, cx| updates.update(cx, |updates, _| updates.go_back()));
    }

    /// The version before, folded away: few will ever need it.
    fn way_back(&self, seen: &Seen, app: &AppTheme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let previous = seen.previous.clone()?;
        let title = widgets::fold("version-before", t(cx, "The version before"), self.back, app).on_click(cx.listener(|this, _, _, cx| {
            this.back = !this.back;
            cx.notify();
        }));
        let kind = seen.kind;
        let card = self.back.then(|| {
            let (name, free) = (SharedString::from(format!("Coy {previous}")), seen.doing == Doing::Nothing && !seen.putting_in);
            let back = widgets::button("go-back", t(cx, "Go back to this version"), Look::Plain, free, app);
            let back = if free { back.on_click(cx.listener(move |this, _, window, cx| this.ask_to_go_back(&previous, window, cx))) } else { back };
            let help = t(cx, words::before(kind));
            widgets::card(vec![widgets::setting(name, Some(help), back, true, app)], app)
        });
        Some(v_flex().w_full().gap(px(12.)).child(h_flex().child(title)).children(card).into_any_element())
    }
}

impl Render for UpdatesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let strings = cx.global::<I18n>().0;
        let seen = self.updates.read(cx).seen().clone();
        let chosen = holds(&seen);
        if self.choices.read(cx).selected_value().copied() != Some(chosen) {
            self.choices.update(cx, |choices, cx| choices.set_selected_value(&chosen, window, cx));
        }
        let notice = notice_of(&seen, &strings).map(|notice| {
            let page = notice.page.as_ref().map(|version| {
                let page = page_of(version);
                let button = widgets::button("notice-page", t(cx, "Open the download page"), Look::Plain, true, &app);
                h_flex().child(button.on_click(move |_, _, cx| cx.open_url(&page))).into_any_element()
            });
            widgets::notice("update-notice", notice.weight, notice.text.into(), page, &app)
        });
        let mut rows = vec![self.version(&seen, &strings, &app, cx)];
        if seen.kind != Kind::NoRelease {
            rows.push(self.choice(&seen, &app, cx));
        }
        // Whoever is asked, and what they hear, is said where it is chosen.
        let asks = seen.kind != Kind::NoRelease && chosen != Choice::Never;
        let asks = asks.then(|| widgets::muted(t(cx, "Coy asks GitHub about every four hours. Nothing about you or this computer is sent."), &app).px(px(4.)));
        let group = v_flex()
            .w_full()
            .gap(px(12.))
            .child(widgets::group(t(cx, "Updates"), None, rows, &app))
            .children(asks)
            .children(self.way_back(&seen, &app, cx).map(|back| div().w_full().pt(px(4.)).child(back)));
        v_flex().w_full().gap(px(24.)).children(notice).child(group)
    }
}
