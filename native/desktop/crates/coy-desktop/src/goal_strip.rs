//! The goal of a session, over the message field: what has to be true at the end, how it stands, and what the person can do about it. The agent
//! goes on turn after turn until it is reached, it gives up, or its time is used up (`mixdog-core-goal`). The form to set or change one stands in
//! the same place.

use coy_i18n::{Arg, Strings};
use coy_presentation::{GoalState, Pace, STANDS_STILL, SessionGoal};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Escape, InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::fonts;
use crate::strings::{I18n, elapsed, now_ms, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};
use crate::workbench::side::{reachable, small_button};
use crate::working_mark::{self, WorkingMark};

/// How long it may take, in minutes; 0 for as long as it needs. The last is the longest that the core takes but for that, 7 days.
const LIMITS: [u32; 6] = [30, 60, 3 * 60, 8 * 60, 24 * 60, 0];
/// What a new one gets: nobody has seen yet how it goes.
const FIRST_LIMIT: u32 = 60;
/// The longest that the core takes.
const LONGEST: usize = 4000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoalAct {
    /// Set, or changed when there is one. The form stays until whoever hears this closes it.
    Set {
        words: String,
        /// `None` for as long as it needs.
        minutes: Option<u32>,
    },
    Pause,
    Resume,
    /// Has the agent take its next turn: it ended one without doing anything, and the core starts no other by itself.
    GoOn,
    /// It is over, and no longer shown.
    End,
    PutAway,
}

struct Form {
    words: Entity<TextareaState>,
    minutes: u32,
    _change: Subscription,
}

#[derive(Default)]
pub struct GoalStrip {
    goal: Option<SessionGoal>,
    form: Option<Form>,
    /// Whether anybody is at the steps whose line stands below the goal's.
    steps: Option<Pace>,
    /// The agent does nothing now, and nothing that it waits for goes on.
    rests: bool,
    stands_still: Option<Task<()>>,
    is_still: bool,
    enabled: bool,
}

impl EventEmitter<GoalAct> for GoalStrip {}

/// How a goal stands, without what it is: three facts, which the line keeps apart by space and ink.
#[derive(Debug, PartialEq, Eq)]
struct Standing {
    state: String,
    turns: Option<String>,
    time: Option<String>,
}

fn standing(strings: &Strings, goal: &SessionGoal, is_still: bool, now: i64) -> Standing {
    let state = match &goal.state {
        GoalState::Active if is_still => "Stands still until you write",
        GoalState::Active => "Goal state: In progress",
        GoalState::Paused => "Paused",
        GoalState::Asks => "Waiting for your answer",
        GoalState::Blocked(_) => "Given up",
        GoalState::OutOfUsage => "Provider usage limit reached",
        GoalState::OutOfTime => "Its time is used up",
        GoalState::Reached => "Reached",
    };
    let turns = (goal.turns > 0).then(|| strings.t_with("Turns: {{turns}}", &[("turns", Arg::Int(goal.turns.into()))]));
    let worked = elapsed(strings, goal.worked_ms(now));
    let limit = goal.limit_ms.and_then(|limit| u64::try_from(limit).ok()).map(|limit| elapsed(strings, limit));
    // The limit alone would read as the time that it has taken.
    let time = Some(worked).filter(|worked| !worked.is_empty()).map(|worked| match limit {
        Some(limit) if goal.state != GoalState::Reached => format!("{worked} / {limit}"),
        _ => worked,
    });
    Standing { state: strings.t(state).into_owned(), turns, time }
}

fn limit_words(strings: &Strings, minutes: u32) -> String {
    if minutes == 0 { strings.t("No limit").into_owned() } else { elapsed(strings, u64::from(minutes) * 60_000) }
}

impl GoalStrip {
    /// `rests`: neither a turn nor anything that it waits for goes on in the session.
    pub fn set(&mut self, goal: Option<SessionGoal>, steps: Option<Pace>, rests: bool, enabled: bool, cx: &mut Context<Self>) {
        if self.goal == goal && self.steps == steps && self.rests == rests && self.enabled == enabled {
            return;
        }
        if self.rests != rests {
            (self.is_still, self.stands_still) = (false, None);
        }
        if rests && !self.is_still && self.stands_still.is_none() {
            self.stands_still = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STANDS_STILL).await;
                let _ = this.update(cx, |strip, cx| {
                    strip.is_still = true;
                    cx.notify();
                });
            }));
        }
        (self.goal, self.steps, self.rests, self.enabled) = (goal, steps, rests, enabled);
        cx.notify();
    }

    /// Whether there is one that is not over: then it is changed, and no other is set.
    pub fn has_goal(&self) -> bool {
        self.goal.as_ref().is_some_and(|goal| goal.state != GoalState::Reached)
    }

    /// Opens the form, with `words` in it when the person has written some already.
    pub fn write(&mut self, words: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.goal.as_ref().filter(|_| self.has_goal());
        let minutes = held.map_or(FIRST_LIMIT, |goal| goal.limit_ms.and_then(|limit| u32::try_from(limit / 60_000).ok()).unwrap_or(0));
        let words = words.or_else(|| held.map(|goal| goal.words.clone())).unwrap_or_default();
        let hint = t(cx, "For example: all tests pass and the page loads in under a second.");
        let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6).placeholder(hint).default_value(words));
        field.update(cx, |field, cx| field.focus(window, cx));
        let change = cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.form = Some(Form { words: field, minutes, _change: change });
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        cx.notify();
    }

    fn done(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_ref().filter(|_| self.enabled) else { return };
        let words = form.words.read(cx).value().trim().to_owned();
        if !words.is_empty() && words.chars().count() <= LONGEST {
            let minutes = Some(form.minutes).filter(|minutes| *minutes > 0);
            cx.emit(GoalAct::Set { words, minutes });
        }
    }

    fn form(&self, form: &Form, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let strings = cx.global::<I18n>().0;
        let long = form.words.read(cx).value().trim().chars().count();
        let known = LIMITS.contains(&form.minutes);
        let limits = (!known).then_some(form.minutes).into_iter().chain(LIMITS).map(|minutes| {
            let (chosen, ring) = (minutes == form.minutes, app.border_strong);
            let chip = div().id(("limit", minutes as usize)).h(px(24.)).px(px(8.)).flex().flex_none().items_center().rounded(app.radius_md);
            let chip = chip.border_1().border_color(transparent_black()).tab_index(0).focus_visible(move |style| style.border_color(ring));
            let chip = chip.cursor_pointer().text_size(app.font_meta).child(limit_words(&strings, minutes));
            let chip = match chosen {
                true => chip.bg(app.text).text_color(app.sheet),
                false => chip.bg(app.hover).text_color(app.text_soft).hover(|style| style.bg(app.pressed)),
            };
            chip.on_click(cx.listener(move |strip, _, _, cx| {
                if let Some(form) = &mut strip.form {
                    form.minutes = minutes;
                }
                cx.notify();
            }))
        });
        let limits: Vec<_> = limits.collect();
        let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text);
        let title = title.child(t(cx, if self.has_goal() { "Edit goal" } else { "Set a goal" }));
        let about = "The agent goes on turn after turn until this is true, it gives up, or the time is used up. It uses more tokens the longer it takes.";
        let field = Textarea::new(&form.words).appearance(false).bordered(false).text_size(app.font_ui).line_height(app.line_ui);
        let field = div().w_full().px(px(10.)).py(px(6.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border).child(field);
        let ready = self.enabled && long > 0 && long <= LONGEST;
        let too_long = (long > LONGEST).then(|| {
            let words = t_with(cx, "The goal is longer than {{most}} characters.", &[("most", Arg::Int(LONGEST as i64))]);
            widgets::muted(words, app).text_color(app.danger)
        });
        let cancel = widgets::button("no-goal", t(cx, "Cancel"), Look::Plain, true, app).on_click(cx.listener(|strip, _, _, cx| strip.close(cx)));
        let start = widgets::button("goal", t(cx, if self.has_goal() { "Save" } else { "Start goal" }), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|strip, _, _, cx| strip.done(cx))));
        v_flex()
            .w_full()
            .mb(px(8.))
            .p(px(12.))
            .gap(px(8.))
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .bg(app.bg_layer_1)
            .capture_action(cx.listener(|strip, _: &Escape, _, cx| {
                // The first one gives up a syllable that is being composed.
                if strip.form.as_ref().is_some_and(|form| !form.words.read(cx).is_composing()) {
                    cx.stop_propagation();
                    strip.close(cx);
                }
            }))
            .child(v_flex().gap(px(2.)).child(title).child(widgets::muted(t(cx, about), app)))
            .child(field)
            .children(too_long)
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(widgets::muted(t(cx, "At most"), app))
                    .child(h_flex().flex_1().flex_wrap().gap(px(4.)).children(limits))
                    .child(h_flex().flex_none().gap(px(8.)).child(cancel).child(start)),
            )
    }

    fn line(&self, goal: &SessionGoal, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let strings = cx.global::<I18n>().0;
        let is_still = self.is_still && self.rests && goal.state == GoalState::Active;
        let works = goal.state == GoalState::Active && !is_still;
        let small = |icon: IconName, ink: Hsla| Icon::new(icon).size(px(13.)).flex_none().text_color(ink).into_any_element();
        // While somebody is at the steps, their ring moves below it, and one mark that moves is enough.
        let below = self.steps == Some(Pace::GoesOn);
        let mark = match &goal.state {
            GoalState::Active if works && !self.rests && !below => WorkingMark::new(app.status_running).with_size(Size::XSmall).into_any_element(),
            GoalState::Active | GoalState::Paused => Icon::new(Lucide::Goal).size(px(14.)).flex_none().text_color(app.icon_muted).into_any_element(),
            GoalState::Asks => small(IconName::TriangleAlert, app.status_needs_you),
            GoalState::Blocked(_) | GoalState::OutOfUsage | GoalState::OutOfTime => small(IconName::TriangleAlert, app.warning),
            GoalState::Reached => small(IconName::Check, app.success),
        };
        let enabled = self.enabled;
        let act = |id: &'static str, icon: Icon, label: &str, act: GoalAct, cx: &mut Context<Self>| {
            let button = small_button(id, icon, t(cx, label), enabled, app);
            button.when(enabled, |button| reachable(button, app).on_click(cx.listener(move |_, _, _, cx| cx.emit(act.clone()))))
        };
        let buttons = match &goal.state {
            GoalState::Reached => vec![act("put-away", Icon::new(IconName::Close), "Dismiss goal", GoalAct::PutAway, cx)],
            state => {
                let first = match state {
                    GoalState::Active if is_still => act("go-on", Icon::new(Lucide::Play), "Continue", GoalAct::GoOn, cx),
                    GoalState::Active => act("pause", Icon::new(Lucide::Pause), "Pause", GoalAct::Pause, cx),
                    _ => act("resume", Icon::new(Lucide::Play), "Resume", GoalAct::Resume, cx),
                };
                let edit = small_button("edit-goal", Icon::new(Lucide::Pencil), t(cx, "Edit goal"), enabled, app);
                let edit = edit.when(enabled, |button| reachable(button, app).on_click(cx.listener(|strip, _, window, cx| strip.write(None, window, cx))));
                vec![first, edit, act("end-goal", Icon::new(IconName::Close), "End goal", GoalAct::End, cx)]
            }
        };
        let why = match &goal.state {
            GoalState::Blocked(why) => Some(SharedString::from(why.clone())).filter(|why| !why.is_empty()),
            GoalState::OutOfTime => Some(t(cx, "Give it more time and it goes on.")),
            _ => None,
        };
        let full = goal.words.clone();
        let words = div().id("goal-words").min_w_0().flex_1().truncate().text_color(app.text_soft).child(goal.words.replace('\n', " "));
        let words = words.tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(full.clone()).max_w(px(420.)).build(window, cx));
        let head = h_flex().w_full().min_h(px(30.)).gap(px(8.)).pl(px(8.)).text_size(app.font_meta).text_color(app.text_muted);
        // Over the line of the steps, the marks and the words of both stand one below the other.
        let mark = if self.steps.is_some() { h_flex().size(px(14.)).flex_none().justify_center().child(mark).into_any_element() } else { mark };
        let head = head.child(mark).child(div().flex_none().child(t(cx, "Goal"))).child(words);
        // The mark's steps draw the time anew, also when it is not this mark that moves.
        if below {
            working_mark::turned(cx);
        }
        let Standing { state, turns, time } = standing(&strings, goal, is_still, now_ms());
        let facts = widgets::facts_at_end([fact(state).counts(app.text_soft)].into_iter().chain([turns, time].into_iter().flatten().map(fact)));
        let head = head.child(facts).child(h_flex().flex_none().children(buttons));
        let why = why.map(|why| {
            let line = div().id("why").w_full().pl(px(29.)).pr(px(8.)).pb(px(6.)).max_h(px(96.)).overflow_y_scroll();
            line.text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_soft).child(why)
        });
        v_flex().w_full().child(head).children(why)
    }
}

impl Render for GoalStrip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let shown = match (&self.form, &self.goal) {
            (Some(form), _) => Some(self.form(form, &app, cx)),
            (None, Some(goal)) => Some(self.line(goal, &app, cx)),
            (None, None) => None,
        };
        div().w_full().children(shown)
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use coy_presentation::{GoalState, SessionGoal};

    use super::{LIMITS, Standing, limit_words, standing};

    fn says(state: GoalState, is_still: bool) -> String {
        let goal = SessionGoal::for_test("All tests pass", state, 3, Some(3_600_000), 725_000);
        let Standing { state, turns, time } = standing(&Strings::new(Locale::Ko), &goal, is_still, 0);
        [Some(state), turns, time].into_iter().flatten().collect::<Vec<_>>().join(" | ")
    }

    #[test]
    fn a_goal_says_in_korean_how_it_stands() {
        assert_eq!(says(GoalState::Active, false), "진행 중 | 3턴 | 12분 05초 / 1시간");
        assert_eq!(says(GoalState::Active, true), "메시지를 보낼 때까지 멈춤 | 3턴 | 12분 05초 / 1시간");
        assert_eq!(says(GoalState::Paused, true), "일시 중지됨 | 3턴 | 12분 05초 / 1시간");
        assert_eq!(says(GoalState::Blocked("No key.".into()), true), "이루지 못하고 멈춤 | 3턴 | 12분 05초 / 1시간");
        assert_eq!(says(GoalState::OutOfTime, true), "제한 시간이 끝남 | 3턴 | 12분 05초 / 1시간");
        assert_eq!(says(GoalState::Reached, true), "목표를 이룸 | 3턴 | 12분 05초");
    }

    #[test]
    fn the_words_kept_apart_are_in_the_catalogs() {
        // "Pause" is the French word, too.
        let keys = ["Resume", "Continue", "Edit goal", "End goal", "Dismiss goal", "No limit", "Provider usage limit reached", "Given up"];
        assert_eq!(crate::strings::tests::untranslated(keys), Vec::<String>::new());
        assert_eq!(LIMITS.map(|limit| limit_words(&Strings::new(Locale::Ko), limit)), ["30분", "1시간", "3시간", "8시간", "1일", "제한 없음"]);
    }
}
