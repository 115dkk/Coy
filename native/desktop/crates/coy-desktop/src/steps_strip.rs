//! The steps of a session, over the message field: which one is in hand and how far the work is, in one line that keeps its height. A press on it
//! opens the list above it, so that the line stays under the pointer: what is left, what was dropped, what is done, and how far the agents are that
//! work at the same time (ADR 0036). With a goal, the goal's line stands above this one.

use coy_i18n::{Arg, Strings};
use coy_presentation::{AgentSteps, Pace, STANDS_STILL, Step, StepCount, StepState, Steps};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::fonts;
use crate::step_ring::StepRing;
use crate::strings::{I18n, t, t_with};
use crate::theme::AppTheme;
use crate::working_mark::WorkingMark;

/// The height of a line.
const LINE: Pixels = px(26.);
/// The marks stand one below the other: so much room is before them, and so wide is theirs. The goal's line above has the same.
const BEFORE: Pixels = px(7.);
const MARK: Pixels = px(14.);
const BETWEEN: Pixels = px(8.);
/// Of the window's height, the most that the opened list takes. More of it scrolls.
const MOST: f32 = 0.42;

/// How the opened list has the steps that are done.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DoneSteps {
    #[default]
    Folded,
    FoldedOut,
    /// Nothing was left when the list was opened, so they are what it shows.
    AsTheList,
}

#[derive(Default)]
pub struct StepsStrip {
    steps: Option<Steps>,
    /// The line says that the work has stopped.
    is_still: bool,
    stands_still: Option<Task<()>>,
    is_open: bool,
    done: DoneSteps,
}

/// When the line says that the work has stopped.
#[derive(Debug, PartialEq, Eq)]
enum Still {
    No,
    AfterAWhile,
    AtOnce,
}

/// `None` where it goes on saying what it said.
fn still(before: Option<Pace>, now: Option<Pace>) -> Option<Still> {
    match (before, now) {
        (Some(Pace::Stopped), Some(Pace::Stopped)) => None,
        // It had stopped before the session was opened.
        (None, Some(Pace::Stopped)) => Some(Still::AtOnce),
        (Some(_), Some(Pace::Stopped)) => Some(Still::AfterAWhile),
        _ => Some(Still::No),
    }
}

fn count_in_words(strings: &Strings, count: StepCount) -> String {
    strings.t_with("Steps done: {{done}} of {{all}}", &[("done", Arg::Int(count.done as i64)), ("all", Arg::Int(count.of as i64))])
}

/// What the line says: how many steps are done, as a figure, and the words behind it. The opened list begins with the step in hand, so the line
/// below it has the count in words.
fn said(strings: &Strings, steps: &Steps, is_open: bool) -> (Option<StepCount>, String) {
    let count = steps.list.count();
    match steps.list.in_hand().filter(|_| steps.pace != Pace::Finished) {
        Some(_) if is_open => (None, count_in_words(strings, count)),
        Some(step) => (Some(count), step.words.clone()),
        None => (Some(count), strings.t("All steps done").into_owned()),
    }
}

/// A count as a figure. Its digits are all equally wide: what stands beside it does not move with it.
pub fn figure(count: StepCount) -> Div {
    let mut figure = div().flex_none().child(format!("{}/{}", count.done, count.of));
    figure.style().text.font_features = Some(fonts::figures());
    figure
}

/// A line that can be pressed, by the keys as well.
fn pressed(line: Stateful<Div>, is_open: bool, app: &AppTheme) -> Stateful<Div> {
    let (ring, hover) = (app.border_strong, app.hover);
    let line = line.rounded(app.radius_md).border_1().border_color(transparent_black()).tab_index(0).focus_visible(move |style| style.border_color(ring));
    let line = line.role(Role::Button).aria_expanded(is_open).cursor_pointer().hover(move |style| style.bg(hover));
    // Whoever types goes on typing.
    line.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
}

/// A line of the opened list: its sign beside the first line of its words.
fn row(sign: impl IntoElement, words: Div, app: &AppTheme) -> Div {
    let sign = h_flex().w(MARK).h(app.line_ui).flex_none().justify_center().child(sign);
    let row = h_flex().w_full().items_start().gap(BETWEEN).pl(BEFORE).pr(px(10.)).py(px(3.)).child(sign).child(words.flex_1().min_w_0());
    row.text_size(app.font_meta).line_height(app.line_ui)
}

fn check(app: &AppTheme) -> Icon {
    Icon::new(IconName::Check).size(px(13.)).text_color(app.icon_muted)
}

fn heading(words: SharedString, app: &AppTheme) -> Div {
    let heading = div().w_full().px(BEFORE).pt(px(6.)).pb(px(2.)).truncate();
    heading.text_size(app.font_micro).line_height(app.line_meta).text_color(app.text_muted).child(words)
}

fn step_row(step: &Step, goes_on: bool, app: &AppTheme, cx: &App) -> Div {
    let dot = || div().size(px(8.)).rounded_full();
    let (sign, ink) = match step.state {
        StepState::InHand => (dot().bg(if goes_on { app.status_running } else { app.icon_muted }).into_any_element(), app.text),
        StepState::Open => (dot().border(px(1.5)).border_color(app.icon_muted).into_any_element(), app.text_soft),
        StepState::Done => (check(app).into_any_element(), app.text_muted),
        StepState::Dropped => (Icon::new(IconName::Minus).size(px(13.)).text_color(app.icon_muted).into_any_element(), app.text_muted),
    };
    let words = div().text_color(ink).when(step.state == StepState::InHand, |words| words.font_weight(fonts::LABEL)).child(step.words.clone());
    let note = step.note.clone().map(|note| div().line_height(app.line_meta).pb(px(2.)).text_color(app.text_muted).child(note));
    let dropped = (step.state == StepState::Dropped).then(|| div().flex_none().text_color(app.text_muted).child(t(cx, "Dropped step")));
    row(sign, v_flex().child(words).children(note), app).children(dropped)
}

fn agent_row(agent: &AgentSteps, app: &AppTheme) -> Div {
    let sign = match agent.count {
        Some(count) => StepRing::new(count.part(), app.status_running, MARK).moves(!agent.waits).into_any_element(),
        None => WorkingMark::new(app.status_running).with_size(Size::XSmall).into_any_element(),
    };
    let count = agent.count.map(|count| figure(count).font_weight(fonts::LABEL).text_color(app.text_soft));
    let name = div().flex_none().max_w(relative(0.4)).truncate().font_weight(fonts::LABEL).text_color(app.text_soft).child(agent.name.clone());
    let words = agent.in_hand.clone().map(|words| div().min_w_0().flex_1().truncate().text_color(app.text_muted).child(words));
    row(sign, h_flex().gap(BETWEEN).children(count).child(name).children(words), app)
}

impl StepsStrip {
    pub fn set(&mut self, steps: Option<Steps>, cx: &mut Context<Self>) {
        if self.steps == steps {
            return;
        }
        let pace = |steps: &Option<Steps>| steps.as_ref().map(|steps| steps.pace);
        let (before, now) = (pace(&self.steps), pace(&steps));
        if let Some(still) = still(before, now) {
            self.is_still = still == Still::AtOnce;
            self.stands_still = (still == Still::AfterAWhile).then(|| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(STANDS_STILL).await;
                    let _ = this.update(cx, |strip, cx| {
                        strip.is_still = true;
                        cx.notify();
                    });
                })
            });
        }
        if before == Some(Pace::Finished) && now != before {
            self.done = DoneSteps::Folded;
        }
        self.is_open &= steps.is_some();
        self.steps = steps;
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        let is_finished = self.steps.as_ref().is_some_and(|steps| steps.pace == Pace::Finished);
        self.is_open = !self.is_open;
        self.done = if is_finished { DoneSteps::AsTheList } else { DoneSteps::Folded };
        cx.notify();
    }

    fn line(&self, steps: &Steps, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let strings = cx.global::<I18n>().0;
        let count = steps.list.count();
        let sign = match steps.pace {
            Pace::Finished => Icon::new(IconName::Check).size(MARK).flex_none().text_color(app.success).into_any_element(),
            pace => {
                let ink = if self.is_still { app.icon_muted } else { app.status_running };
                StepRing::new(count.part(), ink, MARK).moves(pace == Pace::GoesOn).into_any_element()
            }
        };
        let ink = if self.is_still || steps.pace == Pace::Finished { app.text_soft } else { app.text };
        let (shown, words) = said(&strings, steps, self.is_open);
        let about = SharedString::from(count_in_words(&strings, count));
        let label = if shown.is_some() { SharedString::from(format!("{about}: {words}")) } else { about.clone() };
        let stopped = self.is_still.then(|| div().flex_none().font_weight(fonts::LABEL).text_color(app.text_soft).child(t(cx, "Steps: Stopped")));
        let chevron = if self.is_open { IconName::ChevronDown } else { IconName::ChevronUp };
        let line = h_flex()
            .id("steps")
            .w_full()
            .h(LINE)
            .flex_none()
            .gap(BETWEEN)
            // The line and the frame round it have a border each.
            .px(BEFORE - px(1.))
            .text_size(app.font_meta)
            .text_color(ink)
            .child(sign)
            .children(shown.map(|count| figure(count).font_weight(fonts::LABEL)))
            .child(div().min_w_0().flex_1().truncate().child(words))
            .children(stopped)
            .child(Icon::new(chevron).size(px(14.)).flex_none().text_color(app.icon_muted));
        pressed(line, self.is_open, app)
            .aria_label(label)
            // Opened, the line itself has these words.
            .when(!self.is_open, |line| line.tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx)))
            .on_click(cx.listener(|strip, _, _, cx| strip.toggle(cx)))
            .on_key_down(cx.listener(|strip, event: &KeyDownEvent, _, cx| {
                // Escape would stop the turn otherwise.
                if strip.is_open && event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    strip.toggle(cx);
                }
            }))
    }

    /// The steps that are done, folded to one line with their count.
    fn done(&self, done: &[&Step], app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let steps: Vec<_> = done.iter().map(|step| step_row(step, false, app, cx)).collect();
        if self.done == DoneSteps::AsTheList {
            return v_flex().w_full().children(steps);
        }
        let is_out = self.done == DoneSteps::FoldedOut;
        let words = t_with(cx, "Steps done: {{count}}", &[("count", Arg::Int(done.len() as i64))]);
        let chevron = Icon::new(if is_out { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(13.)).text_color(app.icon_muted);
        let fold = row(check(app), h_flex().gap(px(4.)).text_color(app.text_soft).child(words).child(chevron), app);
        let fold = pressed(fold.pl(BEFORE - px(1.)).py(px(2.)).id("done"), is_out, app).on_click(cx.listener(move |strip, _, _, cx| {
            strip.done = if is_out { DoneSteps::Folded } else { DoneSteps::FoldedOut };
            cx.notify();
        }));
        v_flex().w_full().child(fold).children(is_out.then(|| v_flex().w_full().pl(MARK + BETWEEN).children(steps)))
    }

    fn list(&self, steps: &Steps, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let list = &steps.list;
        let goes_on = steps.pace == Pace::GoesOn;
        let left = list.left().into_iter().map(|(phase, open)| {
            let name = || phase.name.clone().map_or_else(|| t(cx, "Steps"), SharedString::from);
            let open: Vec<_> = open.into_iter().map(|step| step_row(step, goes_on, app, cx)).collect();
            v_flex().w_full().children(list.has_phases().then(|| heading(name(), app))).children(open)
        });
        let left: Vec<_> = left.collect();
        let dropped: Vec<_> = list.over(StepState::Dropped).into_iter().map(|step| step_row(step, false, app, cx)).collect();
        let done = Some(list.over(StepState::Done)).filter(|done| !done.is_empty()).map(|done| self.done(&done, app, cx));
        // They belong to no phase, least of all to the last one above them.
        let apart = list.has_phases() && !left.is_empty();
        let over = v_flex().w_full().when(apart, |over| over.mt(px(6.))).children(dropped).children(done);
        let agents = (!steps.agents.is_empty()).then(|| {
            let agents = v_flex().w_full().mt(px(4.)).border_t_1().border_color(app.border_muted);
            agents.child(heading(t(cx, "Agents"), app)).children(steps.agents.iter().map(|agent| agent_row(agent, app)))
        });
        let most = (window.viewport_size().height * MOST).max(px(120.));
        v_flex().id("list-of-steps").w_full().max_h(most).overflow_y_scroll().py(px(4.)).children(left).child(over).children(agents)
    }
}

impl Render for StepsStrip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let Some(steps) = self.steps.clone() else { return div() };
        let line = self.line(&steps, &app, cx);
        // The frame has its room also while it is not seen: when it opens, the line stays where it was.
        let frame = v_flex().w_full().mb(px(6.)).rounded(app.radius_lg).border_1().border_color(transparent_black());
        if !self.is_open {
            return frame.child(line);
        }
        let list = self.list(&steps, &app, window, cx);
        let rule = div().w_full().h(px(1.)).flex_none().bg(app.border_muted);
        frame.border_color(app.border_muted).bg(app.bg_layer_1).child(list).child(rule).child(line)
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_i18n::{Locale, Strings};
    use coy_presentation::{Pace, StepState, Steps};

    use super::{Still, said, still};

    fn says(steps: &[(&str, StepState)], pace: Pace, is_open: bool) -> String {
        let (count, words) = said(&Strings::new(Locale::Ko), &Steps::for_test(steps, pace), is_open);
        count.map_or(words.clone(), |count| format!("{}/{} | {words}", count.done, count.of))
    }

    #[test]
    fn the_line_says_in_korean_how_far_the_work_is() {
        use StepState::{Done, Dropped, InHand, Open};
        let some = [("설정을 읽는 곳 찾기", Done), ("낡은 값 옮기기", Dropped), ("시험 쓰기", InHand), ("설명서 고치기", Open)];
        assert_eq!(says(&some, Pace::GoesOn, false), "1/3 | 시험 쓰기");
        assert_eq!(says(&some, Pace::Stopped, false), "1/3 | 시험 쓰기");
        assert_eq!(says(&some, Pace::GoesOn, true), "단계 3개 중 1개 완료", "the list above it has the step in hand");
        let all = [("설정을 읽는 곳 찾기", Done), ("낡은 값 옮기기", Dropped)];
        assert_eq!([false, true].map(|is_open| says(&all, Pace::Finished, is_open)), ["1/1 | 모든 단계 완료", "1/1 | 모든 단계 완료"]);
    }

    #[test]
    fn work_that_was_seen_to_go_on_is_said_to_have_stopped_only_after_a_while() {
        assert_eq!(still(Some(Pace::GoesOn), Some(Pace::Stopped)), Some(Still::AfterAWhile));
        assert_eq!(still(Some(Pace::Stopped), Some(Pace::Stopped)), None, "a list that changes does not begin the while anew");
        assert_eq!(still(None, Some(Pace::Stopped)), Some(Still::AtOnce), "the session is opened");
        assert_eq!(still(Some(Pace::Stopped), Some(Pace::GoesOn)), Some(Still::No));
        assert_eq!(still(Some(Pace::Stopped), None), Some(Still::No));
    }

    #[test]
    fn the_words_kept_apart_are_in_the_catalogs() {
        let keys = ["Steps", "Steps done: {{done}} of {{all}}", "Steps done: {{count}}", "All steps done", "Dropped step"];
        assert_eq!(crate::strings::tests::untranslated(keys), Vec::<String>::new());
        assert_eq!([Locale::En, Locale::Ko].map(|locale| Strings::new(locale).t("Steps: Stopped").into_owned()), ["Stopped", "멈춤"]);
    }
}
