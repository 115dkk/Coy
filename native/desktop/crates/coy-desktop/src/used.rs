//! Settings, Usage, the second tab: what was used in a period (UsageStatsSurface.tsx, UsageTrend.tsx, UsageRequestLog.tsx): how many tokens, by which
//! model and on which day, how much of the input the cache had, and what was paid for it. Money is only what an API key was charged for: what a
//! plan covers is said in words, and its worth at API prices beside it as the estimate that it is.
//!
//! A token counts here wherever it was read from. The sums, the bars and the table so have the same numbers.

use std::time::Duration;

use coy_i18n::Strings;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_view_model::display::model_display::display_model_name;
use mixdog_view_model::display::provider_display_name::provider_display_name;

use crate::account::error_text;
use crate::connection::Core;
use crate::fonts;
use crate::notices::Called;
use crate::strings::{I18n, t};
use crate::theme::AppTheme;
use crate::widgets;
use crate::working_mark::WorkingMark;

mod bars;
mod figures;
mod requests;
mod table;
mod words;

use figures::{Colors, Order, Period, Use, Used};
use requests::RequestLog;

/// An answer that is there sooner comes without a mark that somebody works on it.
const SOON: Duration = Duration::from_millis(250);

/// From here on a window has room for names and numbers beside each other.
const WIDE: Pixels = px(1040.);
/// The money and what is said of it need so much. In a narrow window they stand below the other sums.
const MONEY: Pixels = px(210.);

/// The model as it is called everywhere else in the window. One that no provider lists now has the name that its id makes.
fn model_name(id: &str, cx: &App) -> SharedString {
    let models = cx.try_global::<Called>().map(|called| called.models.clone()).unwrap_or_default();
    let mut names = models.iter().filter(|model| model.id == id).map(|model| &model.name);
    // Two servers may each have a model of this id, and the person another name for each.
    let name = names.next().filter(|name| names.all(|other| other == *name));
    display_model_name(id, name.map_or("", String::as_str)).into()
}

/// The provider as a person reads it. One of the person's own has only an id once it is removed, and that says nothing.
fn provider_name(id: &str, cx: &App) -> SharedString {
    let called = cx.try_global::<Called>();
    let name = called.and_then(|called| {
        let of_a_model = || called.models.iter().find(|model| model.provider == id).and_then(|model| model.provider_name.clone());
        called.providers.get(id).cloned().or_else(of_a_model)
    });
    match name {
        Some(name) => name.into(),
        None if id.starts_with("custom-") => t(cx, "Removed provider"),
        None => provider_display_name(id).into(),
    }
}

/// Stands where nothing is yet.
fn working(words: SharedString, app: &AppTheme) -> Div {
    h_flex().gap(px(8.)).child(WorkingMark::new(app.status_running).with_size(Size::XSmall)).child(widgets::muted(words, app))
}

pub struct UsedPanel {
    core: Option<Core>,
    period: Period,
    /// What was read last, which stays until another period is there.
    known: Option<Used>,
    colors: Colors,
    order: Order,
    /// The bar that says its numbers.
    pointed: Option<usize>,
    log: Entity<RequestLog>,
    error: Option<SharedString>,
    reading: Option<Task<()>>,
    /// It takes long enough to say so.
    works: bool,
    _names: Subscription,
}

impl UsedPanel {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        UsedPanel {
            core,
            period: Period::default(),
            known: None,
            colors: Colors::default(),
            order: Order::default(),
            pointed: None,
            log: cx.new(|_| RequestLog::default()),
            error: None,
            reading: None,
            works: false,
            _names: cx.observe_global::<Called>(|_, cx| cx.notify()),
        }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        // Another core has other figures, and other requests.
        self.log = cx.new(|_| RequestLog::default());
        (self.core, self.known, self.pointed, self.error, self.reading, self.works) = (core, None, None, None, None, false);
        cx.notify();
    }

    /// Reads the period, on the screen or not: the last one that was wanted counts.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let (client, period) = (core.client.clone(), self.period);
        let asked = core.spawn_while_wanted(async move { Used::read(period, |options| Core::usage_stats(client.clone(), options)).await });
        (self.works, self.error) = (false, None);
        cx.notify();
        self.reading = Some(cx.spawn(async move |this, cx| {
            let late = cx.background_executor().timer(SOON);
            let marks = cx.spawn({
                let this = this.clone();
                async move |cx| {
                    late.await;
                    let _ = this.update(cx, |panel, cx| {
                        panel.works = true;
                        cx.notify();
                    });
                }
            });
            let answer = asked.await;
            drop(marks);
            let _ = this.update(cx, |panel, cx| {
                (panel.reading, panel.works) = (None, false);
                match answer {
                    Some(Ok(used)) => panel.take(used, cx),
                    Some(Err(error)) => {
                        log::warn!("reading what was used: {error}");
                        panel.error = Some(error_text(&error).into());
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    fn take(&mut self, used: Used, cx: &mut Context<Self>) {
        self.colors.give(&used.named);
        // Another period has other bars.
        if self.known.as_ref().is_none_or(|known| known.period != used.period) {
            self.pointed = None;
        }
        let (core, period) = (self.core.clone(), used.period.options(used.today));
        self.log.update(cx, |log, cx| log.show(core, period, cx));
        self.known = Some(used);
    }

    /// The choice of the period, for the end of the line with the tabs.
    pub fn periods(&mut self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let selected = Period::EACH.iter().position(|period| *period == self.period).unwrap_or_default();
        let mark = (self.works && self.known.is_some()).then(|| WorkingMark::new(app.status_running).with_size(Size::XSmall));
        let periods = TabBar::new("used-periods")
            .segmented()
            .selected_index(selected)
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                let period = Period::EACH[(*index).min(Period::EACH.len() - 1)];
                if this.period != period {
                    this.period = period;
                    this.read(cx);
                }
            }))
            .children(Period::EACH.map(|period| Tab::new().label(t(cx, period.label()))));
        h_flex().gap(px(10.)).children(mark).child(periods).into_any_element()
    }

    /// The sums of the period. What some requests lack is said below the number that is too small for it.
    fn sums(used: &Used, strings: &Strings, app: &AppTheme) -> Div {
        let sum = Use::sum(&used.lines);
        let left_out = (sum.unmeasured > 0).then(|| vec![strings.t("Some requests are not counted").into_owned()]);
        let bill = words::Bill::of(&used.lines, strings);
        let figure = |name: String, number: String, notes: Vec<Vec<String>>| {
            let number = div().text_size(app.font_page_title).line_height(app.line_page_title).font_weight(fonts::TITLE).text_color(app.text).child(number);
            let notes = notes.into_iter().map(|facts| widgets::quiet(widgets::facts_in_lines(facts.into_iter().map(widgets::fact)), app).gap_y(px(2.)));
            v_flex().min_w_0().gap(px(4.)).child(widgets::muted(name, app)).child(number).children(notes)
        };
        let t = |key: &str| strings.t(key).into_owned();
        h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .gap(px(16.))
            .py(px(16.))
            .child(figure(t("Input tokens"), words::input(&sum), left_out.into_iter().collect()).w(relative(0.2)))
            .child(figure(t("Output tokens"), words::tokens(sum.output), Vec::new()).w(relative(0.2)))
            .child(figure(t("From the cache"), words::percent(sum.cached()), Vec::new()).w(relative(0.2)))
            .child(figure(bill.name, bill.amount, bill.notes).flex_1().min_w(MONEY))
    }
}

impl Render for UsedPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let page = v_flex().w_full().gap(px(16.));
        let page = page.children(self.error.clone().map(|detail| widgets::error_notice(t(cx, "Couldn't load usage."), Some(detail), &app)));
        let Some(used) = self.known.clone() else {
            return page.children(self.works.then(|| working(t(cx, "Loading usage…"), &app)));
        };
        if used.is_empty() {
            return page.child(widgets::muted(t(cx, if used.never { "No usage recorded yet." } else { "No usage in this period." }), &app));
        }
        let strings = cx.global::<I18n>().0;
        let title =
            div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(t(cx, words::heading(used.grain)));
        // One model needs no key to its colour.
        let legend = (used.named.len() > 1).then(|| self.legend(&used, &app, cx));
        let bars = v_flex().w_full().pt(px(16.)).pb(px(12.)).gap(px(12.)).child(v_flex().w_full().gap(px(8.)).child(title).children(legend));
        let bars = bars.child(self.bars(&used, &app, cx));
        page.child(widgets::card(vec![Self::sums(&used, &strings, &app).into_any_element()], &app))
            .child(widgets::card(vec![bars.into_any_element()], &app))
            .child(widgets::card(vec![self.table(&used, window.viewport_size().width >= WIDE, &app, cx)], &app).pb(px(4.)))
            .child(div().pt(px(8.)).child(self.log.clone()))
            .when(self.works, |page| page.opacity(0.6))
    }
}
