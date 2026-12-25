//! The bars: one for each day of the period, or for each hour of today. A bar is as high as what was used, and its parts are the models. The one that is
//! pointed at says its numbers beside it; the arrow keys go from bar to bar, too.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::figures::{Bar, Used, marks};
use super::{UsedPanel, model_name, words};
use crate::fonts;
use crate::strings::{I18n, t};
use crate::theme::AppTheme;
use crate::widgets;

const HIGH: f32 = 160.;
/// Between two parts, in the colour of the card.
const GAP: f32 = 2.;
/// A part that would be lower than this is left to the one below it.
const LEAST: f32 = 1.;
/// The part of its place that a bar takes. The rest keeps it apart from the next one.
const BROAD: f32 = 0.76;
/// Room for the scale's numbers.
const SCALE: f32 = 44.;
/// So many models are listed beside a bar.
const LISTED: usize = 8;

/// How high each part of a bar is drawn, from the lowest one, on a scale that ends at `top`. The gaps are taken from the parts, so that the bar is as
/// high as its sum.
fn heights(parts: &[u64], top: u64) -> Vec<f32> {
    let mut lowest = true;
    let high = |tokens: &u64| {
        let high = *tokens as f32 / top.max(1) as f32 * HIGH;
        if *tokens > 0 && std::mem::take(&mut lowest) {
            // Whatever was used is seen.
            return high.max(GAP);
        }
        if high - GAP >= LEAST { high - GAP } else { 0. }
    };
    parts.iter().map(high).collect()
}

/// Every how many bars one has its time below it, and the last that has room for it.
fn labelled(count: usize) -> (usize, usize) {
    let step = match count {
        0..=8 => 1,
        24 => 6,
        9..=31 => 7,
        _ => count.div_ceil(5),
    };
    // Below its own bar and to the right of it, where the time needs about a tenth of the width.
    (step, count.saturating_sub(count.div_ceil(10)))
}

impl UsedPanel {
    fn color(&self, model: &str, app: &AppTheme) -> Hsla {
        self.colors.of(model).map_or(app.parts_rest, |at| app.parts[at])
    }

    /// The small square that stands for a model wherever it is named.
    pub(super) fn swatch(&self, model: &str, app: &AppTheme) -> Div {
        div().size(px(10.)).flex_none().rounded(px(2.)).bg(self.color(model, app))
    }

    /// Goes to the next bar, or to the one before.
    fn point_on(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(count) = self.known.as_ref().map(|used| used.bars.len()).filter(|count| *count > 0) else { return };
        let at = match (event.keystroke.key.as_str(), self.pointed) {
            ("left", Some(at)) => at.saturating_sub(1),
            ("right", Some(at)) => (at + 1).min(count - 1),
            ("left" | "right", None) => count - 1,
            ("escape", Some(_)) => {
                self.pointed = None;
                cx.stop_propagation();
                return cx.notify();
            }
            _ => return,
        };
        self.pointed = Some(at);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn bars(&self, used: &Used, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let marks = marks(used.bars.iter().map(Bar::tokens).max().unwrap_or_default());
        let top = marks.last().copied().unwrap_or(1);
        let muted = |words: String| div().text_size(app.font_micro).line_height(app.line_meta).text_color(app.text_muted).whitespace_nowrap().child(words);
        let from_ground = |tokens: u64| px(tokens as f32 / top as f32 * HIGH);
        let scale = div().w(px(SCALE)).h(px(HIGH)).flex_none().relative().children(marks.iter().map(|mark| {
            let words = muted(words::tokens(*mark)).font_features(fonts::figures());
            div().absolute().right(px(8.)).bottom(from_ground(*mark) - app.line_meta / 2.).child(words)
        }));
        let lines = marks.iter().map(|mark| div().absolute().left_0().right_0().bottom(from_ground(*mark)).h(px(1.)).bg(app.border_muted));
        let bars = used.bars.iter().enumerate().map(|(at, bar)| self.bar(at, bar, used, top, app, cx)).collect::<Vec<_>>();
        let ring = app.border_strong;
        let plot = h_flex()
            .id("used-bars")
            .relative()
            .flex_1()
            .h(px(HIGH))
            .rounded_t(app.radius_sm)
            .tab_index(0)
            .focus_visible(move |style| style.bg(ring.opacity(0.12)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.point_on(event, cx)))
            .children(lines)
            .children(bars)
            .child(div().absolute().left_0().right_0().bottom_0().h(px(1.)).bg(app.border_strong))
            .children(self.pointed.and_then(|at| Some(self.card(at, used.bars.get(at)?, used, app, cx))));
        let (step, last) = labelled(used.bars.len());
        // Below the middle of a bar where there is room for that, and from its left side on among many.
        let centred = step == 1;
        let times = used.bars.iter().enumerate().map(|(at, bar)| {
            let time = (at % step == 0 && at <= last).then(|| {
                let time = div().absolute().top(px(4.)).child(muted(words::begins(&bar.span, used.grain, &strings)));
                if centred { time.left_0().right_0().flex().justify_center() } else { time.left(relative((1. - BROAD) / 2.)) }
            });
            div().flex_1().relative().h_full().children(time)
        });
        let times = h_flex().w_full().h(px(20.)).pl(px(SCALE)).children(times);
        v_flex().w_full().child(h_flex().w_full().pt(app.line_meta / 2.).child(scale).child(plot)).child(times).into_any_element()
    }

    fn bar(&self, at: usize, bar: &Bar, used: &Used, top: u64, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let (mut parts, rest) = bar.parts(&used.named);
        parts.push(rest);
        let inks = used.named.iter().map(|model| self.color(model, app)).chain([app.parts_rest]);
        let drawn: Vec<(f32, Hsla)> = heights(&parts, top).into_iter().zip(inks).filter(|(high, _)| *high > 0.).collect();
        let count = drawn.len();
        // The first model stands on the ground, so the highest one is drawn first.
        let parts =
            drawn.into_iter().enumerate().rev().map(|(part, (high, ink))| {
                div().w_full().h(px(high)).flex_none().bg(ink).when(part + 1 == count, |part| part.rounded_t(px((high / 2.).min(3.))))
            });
        // The whole place of a day can be pointed at, also over a low bar.
        div()
            .id(("used-bar", at))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_end()
            .justify_center()
            .when(self.pointed == Some(at), |place| place.bg(app.hover))
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                // The next bar may have been told first.
                if *over || this.pointed == Some(at) {
                    this.pointed = over.then_some(at);
                    cx.notify();
                }
            }))
            .child(v_flex().w(relative(BROAD)).max_w(px(24.)).gap(px(GAP)).children(parts))
            .into_any_element()
    }

    /// The numbers of a bar, at the side where there is more room.
    fn card(&self, at: usize, bar: &Bar, used: &Used, app: &AppTheme, cx: &App) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let count = used.bars.len().max(1) as f32;
        let line = |mark: Option<Div>, name: SharedString, tokens: u64| {
            let tokens = div().flex_none().text_color(app.text).font_weight(fonts::LABEL).font_features(fonts::figures()).child(words::tokens(tokens));
            let name = div().flex_1().min_w_0().truncate().text_color(app.text_soft).child(name);
            h_flex().w_full().gap(px(8.)).children(mark).child(name).child(tokens)
        };
        let shown = bar.models.iter().take(LISTED).map(|(model, tokens)| line(Some(self.swatch(model, app)), model_name(model, cx), *tokens));
        let more: u64 = bar.models.iter().skip(LISTED).map(|(_, tokens)| tokens).sum();
        let more = (more > 0).then(|| line(Some(self.swatch("", app)), t(cx, "Other"), more));
        let head = line(None, words::whole(&bar.span, used.grain, &strings).into(), bar.tokens());
        let card = v_flex()
            .absolute()
            .top_0()
            .w(px(240.))
            .gap(px(4.))
            .px(px(12.))
            .py(px(10.))
            .rounded(app.radius_lg)
            .bg(app.popup_bg)
            .border_1()
            .border_color(app.border)
            .shadow_md()
            .text_size(app.font_meta)
            .line_height(app.line_ui)
            .child(head)
            .children(shown)
            .children(more);
        let card = match (at as f32) < count / 2. {
            true => card.left(relative((at as f32 + 1.) / count)).ml(px(6.)),
            false => card.right(relative(1. - at as f32 / count)).mr(px(6.)),
        };
        deferred(card).into_any_element()
    }

    /// Which colour is which model.
    pub(super) fn legend(&self, used: &Used, app: &AppTheme, cx: &App) -> Div {
        let entry = |model: &str, name: SharedString| h_flex().gap(px(6.)).child(self.swatch(model, app)).child(name);
        let rest = used.has_rest().then(|| entry("", t(cx, "Other")));
        let named = used.named.iter().map(|model| entry(model, model_name(model, cx)));
        widgets::quiet(h_flex(), app).w_full().flex_wrap().gap_x(px(16.)).gap_y(px(4.)).text_color(app.text_soft).children(named).children(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::{GAP, HIGH, heights, labelled};

    #[test]
    fn a_bar_is_as_high_as_its_sum_and_no_use_is_lost_from_sight() {
        let drawn = heights(&[50, 0, 30, 20], 100);
        assert_eq!(drawn, [HIGH / 2., 0., HIGH * 0.3 - GAP, HIGH / 5. - GAP]);
        assert_eq!(drawn.iter().sum::<f32>() + GAP * 2., HIGH);
        assert_eq!(heights(&[1, 0, 0], 1_000_000), [GAP, 0., 0.], "a day with one small request");
        assert_eq!(heights(&[0, 1, 500], 1_000), [0., GAP, HIGH / 2. - GAP], "the lowest is the first that was used");
        assert_eq!(heights(&[500, 1], 1_000)[1], 0., "a part too low to be drawn");
        assert_eq!(heights(&[0, 0], 1_000), [0., 0.]);
    }

    #[test]
    fn the_times_below_the_bars_do_not_run_into_each_other() {
        let shown = |count: usize| {
            let (step, last) = labelled(count);
            (0..count).filter(|at| at % step == 0 && *at <= last).collect::<Vec<_>>()
        };
        assert_eq!(shown(30), [0, 7, 14, 21]);
        assert_eq!((shown(24), shown(7).len(), shown(1)), (vec![0, 6, 12, 18], 7, vec![0]));
        assert!((9..=45).all(|count| shown(count).len() <= 5), "five at most");
    }
}
