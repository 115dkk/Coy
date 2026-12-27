//! How the first view of the page looks: what all of it takes, of which kinds that is, and the deletion that runs or has just ended.

use coy_i18n::Arg;
use coy_presentation::settings::words as settings_words;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::storage::{StorageCleanRun, StorageCleanState, StorageKind, StorageKindUsage, StorageSummary};

use super::known::is_at_work;
use super::listing::Of;
use super::words::{can_be_tried_again, counted, ending, kind_label, list_label, name_of_failure, refusal_label};
use super::{StoragePanel, UNREAD};
use crate::extensions::{line, opener, title};
use crate::fonts;
use crate::strings::{I18n, listed, size, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::working_mark::WorkingMark;

/// Between two parts of the bar.
const GAP: Pixels = px(2.);
/// The part of the bar that is seen of what takes nearly nothing.
const LEAST: f32 = 0.006;

/// How much of the bar each kind has: nothing if it takes nothing, and else enough to be seen.
fn shares(bytes: &[u64]) -> Vec<f32> {
    let whole = bytes.iter().sum::<u64>().max(1) as f64;
    let seen: Vec<f32> = bytes.iter().map(|bytes| if *bytes > 0 { ((*bytes as f64 / whole) as f32).max(LEAST) } else { 0. }).collect();
    let sum = seen.iter().sum::<f32>().max(LEAST);
    seen.into_iter().map(|share| share / sum).collect()
}

/// The colour of a kind. There are fewer that anybody can tell apart than kinds: those that take most have one, and the others share the grey one.
fn ink(kind: StorageKind, app: &AppTheme) -> Hsla {
    match kind {
        StorageKind::Worktrees => app.parts[0],
        StorageKind::Temporary => app.parts[1],
        StorageKind::Conversations => app.parts[2],
        StorageKind::Media => app.parts[3],
        StorageKind::AgentWork | StorageKind::Attachments | StorageKind::Other => app.parts_rest,
    }
}

/// How far a run is, in percent.
fn percent(run: &StorageCleanRun) -> f64 {
    f64::from(run.done) / f64::from(run.total.max(1)) * 100.
}

impl StoragePanel {
    pub(super) fn overview(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let page = v_flex().w_full().gap(px(24.));
        if self.core.is_none() {
            return page.child(widgets::muted(t(cx, settings_words::NOT_CONNECTED), app)).into_any_element();
        }
        let unread = self.unread.clone().map(|detail| {
            let again = widgets::button("read-storage", t(cx, "Retry"), Look::Plain, true, app).role(Role::Button);
            let again = again.on_click(cx.listener(|this, _, _, cx| this.reread(cx)));
            v_flex().w_full().gap(px(12.)).items_start().child(widgets::error_notice(t(cx, UNREAD), Some(detail), app)).child(again)
        });
        let Some(summary) = &self.known.summary else {
            let loading = unread.is_none().then(|| widgets::muted(t(cx, "Loading…"), app));
            return page.children(unread).children(loading).into_any_element();
        };
        let run = self.known.shown().map(|run| if is_at_work(run) { Self::at_work(run, app, cx) } else { self.ended(run, app, cx) });
        let kinds = summary.kinds.iter().enumerate().map(|(at, usage)| Self::kind(usage, at + 1 == summary.kinds.len(), app, cx)).collect();
        let sum = v_flex().w_full().gap(px(16.)).child(self.sum(summary, app, cx)).child(Self::bar(summary, app, cx));
        page.children(unread).child(sum).children(run).child(widgets::card(kinds, app)).into_any_element()
    }

    /// What all of it takes, and the way to what can go without a loss.
    fn sum(&self, summary: &StorageSummary, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        // The one figure that the page is about, larger than the title of the page.
        let figure = div().text_size(app.font_page_title * 1.4).line_height(app.line_page_title * 1.3).font_weight(fonts::TITLE).text_color(app.text);
        let figure = figure.font_features(fonts::figures()).child(size(summary.total_bytes));
        let measuring = summary.measuring.then(|| widgets::muted(t(cx, "Measuring…"), app));
        // Before the first kind is measured there is no figure yet.
        let known = summary.total_bytes > 0 || !summary.measuring;
        let figure = h_flex().min_h(app.line_page_title * 1.3).gap(px(12.)).children(known.then_some(figure)).children(measuring);
        let whole = v_flex().flex_none().child(widgets::muted(t(cx, "Storage: Total"), app)).child(figure);
        let clean = (summary.safe_count > 0).then(|| {
            let strings = cx.global::<I18n>().0;
            let count = widgets::muted(counted(list_label(Of::Safe), summary.safe_count as usize, &strings), app).font_features(fonts::figures());
            let free = self.is_free();
            let label = t_with(cx, "Clean up {{name}}", &[("name", Arg::Str(&size(summary.safe_bytes)))]);
            let button = widgets::button("clean-up", label, Look::Primary, free, app).role(Role::Button);
            let button = button.when(free, |button| button.on_click(cx.listener(|this, _, _, cx| this.open(Of::Safe, cx))));
            h_flex().flex_none().min_h(px(32.)).gap(px(12.)).child(count).child(button)
        });
        // In a narrow window the button goes under the figure.
        h_flex().w_full().flex_wrap().items_end().justify_between().gap_x(px(24.)).gap_y(px(12.)).child(whole).children(clean)
    }

    fn bar(summary: &StorageSummary, app: &AppTheme, cx: &App) -> Div {
        let strings = cx.global::<I18n>().0;
        let bytes: Vec<u64> = summary.kinds.iter().map(|usage| usage.bytes).collect();
        let drawn: Vec<_> = summary.kinds.iter().zip(shares(&bytes)).filter(|(_, share)| *share > 0.).collect();
        let (empty, last) = (drawn.is_empty(), drawn.len().saturating_sub(1));
        let parts = drawn.into_iter().enumerate().map(|(at, (usage, share))| {
            let says = SharedString::from(listed(&strings, [strings.t(kind_label(usage.kind)).into_owned(), size(usage.bytes)]));
            let part = div().id(kind_label(usage.kind)).h_full().w(relative(share)).min_w(GAP).bg(ink(usage.kind, app));
            let part = part.when(at == 0, |part| part.rounded_l_full()).when(at == last, |part| part.rounded_r_full());
            part.tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
        });
        h_flex().w_full().h(px(10.)).gap(GAP).rounded_full().when(empty, |bar| bar.bg(app.pressed)).children(parts)
    }

    /// What one kind takes, and the way to its list when something of it can go.
    fn kind(usage: &StorageKindUsage, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let (kind, label) = (usage.kind, t(cx, kind_label(usage.kind)));
        let bytes = SharedString::from(size(usage.bytes));
        // Nothing at all is no size as long as it is being taken.
        let figure = (usage.bytes > 0 || !usage.measuring).then(|| title(bytes.clone(), app).flex_none().font_features(fonts::figures()));
        let words = h_flex()
            .w_full()
            .min_h(app.line_ui + px(4.))
            .gap(px(12.))
            .child(div().size(px(10.)).flex_none().rounded(px(2.)).bg(ink(kind, app)))
            .child(title(label.clone(), app).flex_1().min_w_0().truncate())
            .children(usage.measuring.then(|| widgets::muted(t(cx, "Measuring…"), app).flex_none()))
            .children(figure);
        // Where there is no way in, its place is kept: the sizes stand below each other.
        let mark = div().size(px(16.)).flex_none();
        if !usage.cleanable {
            return line(div().flex_1().min_w_0().py(px(7.)).child(words.child(mark)), None, last, app).into_any_element();
        }
        let mark = mark.child(Icon::new(IconName::ChevronRight).size(px(16.)).text_color(app.icon_muted));
        let opens = opener(SharedString::from(format!("open-{}", kind_label(kind))), app)
            .role(Role::Button)
            .aria_label(listed(&cx.global::<I18n>().0, [label, bytes]))
            .child(words.child(mark))
            .on_click(cx.listener(move |this, _, _, cx| this.open(Of::Kind(kind), cx)));
        line(opens, None, last, app).into_any_element()
    }

    /// The deletion that runs: how far it is, what it is at, and the way to end it.
    pub(super) fn at_work(run: &StorageCleanRun, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let goes_on = run.state == StorageCleanState::Running;
        let says = t(cx, if goes_on { "Cleaning up…" } else { "Stopping…" });
        let freed = (run.freed_bytes > 0).then(|| fact(t_with(cx, "{{size}} freed", &[("size", Arg::Str(&size(run.freed_bytes)))])));
        let current = run.current.as_deref().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let current = (!current.is_empty()).then(|| fact(current).gives_way());
        let far = widgets::facts([fact(format!("{} / {}", run.done, run.total))].into_iter().chain(freed).chain(current));
        let id = run.run_id.clone();
        let cancel = widgets::button("cancel-cleanup", t(cx, "Cancel"), Look::Plain, goes_on, app).role(Role::Button);
        let cancel = cancel.when(goes_on, |button| button.on_click(cx.listener(move |this, _, _, cx| this.cancel(id.clone(), cx))));
        let head = h_flex()
            .w_full()
            .gap(px(10.))
            .child(WorkingMark::new(app.status_running).with_size(Size::XSmall))
            .child(title(says.clone(), app).flex_none())
            .child(widgets::quiet(far, app).flex_1().min_w_0())
            .child(cancel);
        let bar = widgets::bar(percent(run), px(6.), app.accent_bg, app.pressed).id("cleanup-progress").role(Role::ProgressIndicator).aria_label(says);
        let bar = bar.aria_min_numeric_value(0.).aria_max_numeric_value(100.).aria_numeric_value(percent(run).round());
        let card = v_flex().w_full().pt(px(14.)).pb(px(18.)).gap(px(12.)).child(head).child(bar);
        widgets::card(vec![card.into_any_element()], app).flex_none().into_any_element()
    }

    /// The deletion that has ended: what it has freed, and what stayed and why.
    fn ended(&self, run: &StorageCleanRun, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let told = ending(run, self.known.left_by(run), &strings);
        let mut parts = Vec::new();
        if !told.is_empty() {
            let (sign, tint) = if run.state == StorageCleanState::Completed { (IconName::Check, app.success) } else { (IconName::Info, app.icon_muted) };
            let facts = told.into_iter().enumerate().map(|(at, words)| if at == 0 { fact(words).counts(app.text) } else { fact(words) });
            let line = widgets::facts_in_lines(facts).text_size(app.font_ui).line_height(app.line_ui).text_color(app.text_soft);
            let sign = Icon::new(sign).size(px(16.)).flex_none().text_color(tint);
            parts.push(h_flex().w_full().py(px(12.)).gap(px(10.)).child(sign).child(line).into_any_element());
        }
        if run.failed > 0 {
            parts.push(self.stayed(run, !parts.is_empty(), app, cx));
        }
        widgets::card(parts, app).id("cleanup-ended").role(Role::Status).into_any_element()
    }

    /// What `run` could not delete, with the reason for each, and another try where that can help.
    fn stayed(&self, run: &StorageCleanRun, below: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let left = title(t_with(cx, "{{count}} items left", &[("count", Arg::Int(run.failed.into()))]), app).flex_1();
        let again = run.failures.iter().any(can_be_tried_again).then(|| {
            let (free, run) = (self.is_free(), run.clone());
            let label = t(cx, if self.looking.is_some() { "Checking…" } else { "Retry" });
            let button = widgets::button("retry-cleanup", label, Look::Plain, free, app).role(Role::Button);
            button.when(free, |button| button.on_click(cx.listener(move |this, _, window, cx| this.retry(&run, window, cx))))
        });
        let rows = run.failures.iter().enumerate().map(|(at, failure)| {
            let name = div().w_full().truncate().text_color(app.text_soft).child(name_of_failure(failure, run.kind, &strings));
            // The words of whoever refused it are in their own language, and can be long.
            let message = failure.message.clone().filter(|message| !message.trim().is_empty()).map(SharedString::from);
            let said = message.clone().map(|message| div().w_full().truncate().text_color(app.text_muted).child(message));
            let why = div().flex_none().text_color(app.text_muted).child(t(cx, refusal_label(failure.reason)));
            let names = v_flex().flex_1().min_w_0().gap(px(2.)).child(name).children(said);
            let row = h_flex().id(("stayed", at)).w_full().items_start().gap(px(16.)).child(names).child(why);
            row.when_some(message, |row, message| row.tooltip(move |window, cx| Tooltip::new(message.clone()).build(window, cx)))
        });
        // The core names the first two hundred.
        let unnamed = (run.failed as usize).saturating_sub(run.failures.len());
        let unnamed =
            (unnamed > 0).then(|| div().text_color(app.text_muted).child(t_with(cx, "Storage: and {{n}} more", &[("n", Arg::Str(&unnamed.to_string()))])));
        let rows = v_flex().w_full().gap(px(6.)).text_size(app.font_meta).line_height(app.line_meta).children(rows).children(unnamed);
        let head = h_flex().w_full().min_h(px(28.)).gap(px(12.)).child(left).children(again);
        let part = v_flex().w_full().py(px(12.)).gap(px(8.)).when(below, |part| part.border_t_1().border_color(app.border_muted));
        part.child(head).child(div().id("what-stayed").w_full().max_h(px(220.)).overflow_y_scroll().child(rows)).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{LEAST, shares};

    #[test]
    fn every_kind_that_takes_something_is_seen_and_the_bar_is_full() {
        let drawn = shares(&[600, 0, 300, 100]);
        assert_eq!(drawn, [0.6, 0., 0.3, 0.1]);
        let drawn = shares(&[5_000_000_000, 1, 0]);
        assert!(drawn[1] > LEAST * 0.9 && drawn[2] == 0., "{drawn:?}");
        assert!((drawn.iter().sum::<f32>() - 1.).abs() < 1e-5);
        assert_eq!(shares(&[0, 0]), [0., 0.]);
        assert_eq!(shares(&[7]), [1.]);
    }
}
