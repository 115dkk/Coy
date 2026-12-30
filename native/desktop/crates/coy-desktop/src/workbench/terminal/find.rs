//! Finding in a terminal: the bar in its top right corner, which has the words, and the looking.
//!
//! A terminal goes on while somebody looks in it. All that it has is read on another thread, page by page, and read once more when
//! something has come since ([`TerminalDocument::look_again`]); that gives the number of matches and the way from one to the next. What is
//! marked in the rows on the screen is looked for as they are drawn, so it is always in its place.

use std::time::Duration;

use coy_terminal::find::{Finder, Match, Query};
use coy_terminal::{HISTORY, Screen, Span};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::super::side::small_button;
use super::TerminalDocument;
use crate::strings::t;
use crate::theme::AppTheme;
use crate::widgets;

/// How many matches are counted, the newest.
const MOST: usize = 10_000;
/// How many rows are read before the terminal gets a chance to draw.
const PAGE: i32 = 500;
/// How long the terminal is left alone before all of it is read again.
const RESTS: Duration = Duration::from_millis(250);

/// The looking, while the bar is open.
pub struct Search {
    pub bar: Entity<FindBar>,
    finder: Option<Finder>,
    matches: Vec<Match>,
    /// There are older ones than those.
    more: bool,
    current: Option<usize>,
    /// What the grid said when it was read.
    stamp: Option<u64>,
    reads: Option<Task<()>>,
    _hears: Subscription,
}

impl Search {
    /// Where matches stand in the rows that can be seen, and whether each is the one that was gone to.
    pub fn in_view(&self, screen: &Screen) -> Vec<(Span, bool)> {
        let Some(finder) = &self.finder else { return Vec::new() };
        let size = screen.size();
        let top = -(screen.offset() as i32);
        let page = screen.near(top..top + size.lines as i32);
        let current = self.current.and_then(|at| self.matches.get(at));
        let mut spans = Vec::new();
        for found in finder.matches(&page) {
            for line in found.start.line.0..=found.end.line.0 {
                let row = line - top;
                if !(0..size.lines as i32).contains(&row) {
                    continue;
                }
                let from = if line == found.start.line.0 { found.start.column.0 } else { 0 };
                let to = if line == found.end.line.0 { found.end.column.0 + 1 } else { size.columns };
                spans.push((Span { row: row as usize, columns: from..to }, current == Some(&found)));
            }
        }
        spans
    }
}

/// The match to begin with: the last one that begins above `end`, the first line below the view, because what is new stands at the end.
fn nearest(matches: &[Match], end: i32) -> Option<usize> {
    let above = matches.partition_point(|found| found.start.line.0 < end);
    if above > 0 { Some(above - 1) } else { (!matches.is_empty()).then_some(0) }
}

/// Adds what was found on the next page towards the end, and lets the oldest go beyond [`MOST`]: a person looks for what came last.
/// Answers whether any went.
fn newest(matches: &mut Vec<Match>, page: Vec<Match>) -> bool {
    matches.extend(page);
    let over = matches.len().saturating_sub(MOST);
    matches.drain(..over);
    over > 0
}

/// Which of `count` matches the one is that was gone to, after the grid was read once more. New ones come at the end, so its number stays
/// until the history is `full` and the oldest go; from then on its distance from the end is the better guess.
fn kept(at: usize, before: usize, count: usize, full: bool) -> Option<usize> {
    let at = if full { count.saturating_sub(before - at) } else { at };
    (count > 0).then(|| at.min(count - 1))
}

/// Whether all of it is to be read again: something has come since, and somebody looks at it. A program that prints behind another tab
/// would have it read four times a second for nobody.
fn reads_again(shown: bool, reading: bool, read: Option<u64>, now: u64) -> bool {
    shown && !reading && read != Some(now)
}

fn step(current: Option<usize>, count: usize, by: isize) -> Option<usize> {
    let current = current?;
    (count > 0).then(|| (current as isize + by).rem_euclid(count as isize) as usize)
}

impl TerminalDocument {
    /// Opens the bar, or goes back into it.
    pub(super) fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bar = match &self.search {
            Some(search) => search.bar.clone(),
            None => {
                let selected = self.screen.lock().selected().filter(|text| !text.contains('\n') && text.chars().count() <= 200);
                let query = match selected {
                    Some(text) => Query { text, pattern: false, ..self.sought.clone() },
                    None => self.sought.clone(),
                };
                let narrow = self.narrow;
                let bar = cx.new(|cx| FindBar::new(query, narrow, window, cx));
                let _hears = cx.subscribe_in(&bar, window, |this, _, wants: &Wants, window, cx| this.wanted(wants.clone(), window, cx));
                self.search =
                    Some(Search { bar: bar.clone(), finder: None, matches: Vec::new(), more: false, current: None, stamp: None, reads: None, _hears });
                let query = bar.read(cx).query().clone();
                self.wanted(Wants::Query(query), window, cx);
                bar
            }
        };
        bar.update(cx, |bar, cx| bar.focus(window, cx));
        cx.notify();
    }

    fn wanted(&mut self, wants: Wants, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else { return };
        match wants {
            Wants::Query(query) => {
                self.sought = query.clone();
                (search.finder, search.stamp, search.current, search.more) = (Finder::new(&query), None, None, false);
                search.matches.clear();
                self.read_all(Duration::ZERO, cx);
            }
            Wants::Up | Wants::Down => {
                search.current = step(search.current, search.matches.len(), if wants == Wants::Up { -1 } else { 1 });
                self.go_to_match(cx);
            }
            Wants::Close => {
                self.search = None;
                self.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    fn go_to_match(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &self.search else { return };
        if let Some(found) = search.current.and_then(|at| search.matches.get(at)) {
            self.screen.lock().reveal(found.start);
        }
        let found = Found { current: search.current, count: search.matches.len(), more: search.more };
        search.bar.update(cx, |bar, cx| bar.set_found(found, cx));
        cx.notify();
    }

    /// Something has come since it was read: it is read once more, when the terminal rests or a moment later.
    pub(super) fn look_again(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &self.search else { return };
        let stale = reads_again(self.shown, search.reads.is_some(), search.stamp, self.screen.lock().stamp());
        if stale {
            self.read_all(RESTS, cx);
        }
    }

    fn read_all(&mut self, after: Duration, cx: &mut Context<Self>) {
        let screen = self.screen.clone();
        let Some(search) = &mut self.search else { return };
        let Some(finder) = search.finder.clone() else {
            search.reads = None;
            return self.go_to_match(cx);
        };
        search.reads = Some(cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            let reading = cx.background_spawn(async move {
                let (stamp, mut from) = {
                    let screen = screen.lock();
                    (screen.stamp(), Some(-(screen.history() as i32)))
                };
                let (mut matches, mut more) = (Vec::new(), false);
                while let Some(start) = from {
                    let (page, next) = screen.lock().page(start..start + PAGE);
                    more |= newest(&mut matches, finder.matches(&page));
                    from = next;
                }
                (stamp, matches, more)
            });
            let (stamp, matches, more) = reading.await;
            let _ = this.update(cx, |this, cx| {
                let (end, full) = {
                    let screen = this.screen.lock();
                    (screen.size().lines as i32 - screen.offset() as i32, screen.history() >= HISTORY)
                };
                let Some(search) = &mut this.search else { return };
                let first = search.stamp.replace(stamp).is_none();
                search.current = match search.current.filter(|_| !first) {
                    Some(at) => kept(at, search.matches.len(), matches.len(), full || more),
                    None => nearest(&matches, end),
                };
                (search.matches, search.more, search.reads) = (matches, more, None);
                if first {
                    this.go_to_match(cx);
                } else {
                    let search = this.search.as_ref().expect("it was there a moment ago");
                    let found = Found { current: search.current, count: search.matches.len(), more: search.more };
                    search.bar.update(cx, |bar, cx| bar.set_found(found, cx));
                }
                this.look_again(cx);
                cx.notify();
            });
        }));
    }
}

/// What was found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The one that is shown, from 0.
    pub current: Option<usize>,
    pub count: usize,
    /// There are more than were counted.
    pub more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wants {
    Query(Query),
    /// The next match towards the top, or towards the end.
    Up,
    Down,
    Close,
}

pub struct FindBar {
    input: Entity<InputState>,
    query: Query,
    found: Found,
    /// The terminal has no room for it in one row.
    narrow: bool,
    /// Of its two switches.
    switches: [FocusHandle; 2],
    _hears: Subscription,
}

/// What the bar takes in one row, with the longest words that it says.
pub const ROW: Pixels = px(430.);

impl EventEmitter<Wants> for FindBar {}

impl FindBar {
    pub fn new(query: Query, narrow: bool, window: &mut Window, cx: &mut Context<Self>) -> FindBar {
        let placeholder = t(cx, "Find");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(query.text.clone()));
        let _hears = cx.subscribe(&input, |this, input, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.query.text = input.read(cx).value().to_string();
                this.ask(cx);
            }
            // What is new stands at the end, so the way leads up.
            InputEvent::PressEnter { shift, .. } => cx.emit(if *shift { Wants::Down } else { Wants::Up }),
            _ => {}
        });
        FindBar { input, query, found: Found::default(), narrow, switches: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)), _hears }
    }

    pub fn query(&self) -> &Query {
        &self.query
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    }

    /// Whether the keys are in it, in the field or on a switch, and not in the terminal.
    pub fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.input.focus_handle(cx).is_focused(window) || self.switches.iter().any(|switch| switch.is_focused(window))
    }

    pub fn set_narrow(&mut self, narrow: bool, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.narrow, narrow) != narrow {
            cx.notify();
        }
    }

    pub fn set_found(&mut self, found: Found, cx: &mut Context<Self>) {
        if self.found != found {
            self.found = found;
            cx.notify();
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        cx.emit(Wants::Query(self.query.clone()));
        cx.notify();
    }

    fn says(&self, cx: &App) -> Option<(SharedString, bool)> {
        let Found { current, count, more } = self.found;
        Some(match (self.query.text.is_empty(), current) {
            (true, _) => return None,
            (false, _) if count == 0 => (t(cx, "No results"), true),
            (false, Some(at)) if !more => (format!("{}/{count}", at + 1).into(), false),
            _ => (format!("{count}+").into(), false),
        })
    }
}

impl Render for FindBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let says = self.says(cx);
        let [case, pattern] = &self.switches;
        let switch = |id: &'static str, focus: &FocusHandle, sign: &'static str, label: &str, on: bool, change: fn(&mut Query)| {
            let label = t(cx, label);
            div()
                .id(id)
                .h(px(24.))
                .min_w(px(26.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(app.radius_md)
                .cursor_pointer()
                .text_size(app.font_meta)
                .text_color(if on { app.text } else { app.text_muted })
                .when(on, |button| button.bg(app.pressed))
                .hover(|style| style.bg(app.hover).text_color(app.text))
                .border_1()
                .border_color(transparent_black())
                .track_focus(focus)
                .focus_visible(|style| style.border_color(app.border_strong))
                // A click leaves the keys to the field.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .child(sign)
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    change(&mut this.query);
                    this.ask(cx);
                }))
        };
        let step = |id: &'static str, icon: Icon, label: &str, wants: Wants| {
            let button = small_button(id, icon, t(cx, label), true, &app);
            button.on_click(cx.listener(move |_, _, _, cx| cx.emit(wants.clone())))
        };
        let field = widgets::typed_line(Input::new(&self.input).appearance(false).bordered(false), 28., &app);
        let words = says.map(|(words, none)| {
            let ink = if none { app.danger } else { app.text_muted };
            div().flex_none().px(px(4.)).whitespace_nowrap().text_size(app.font_meta).text_color(ink).child(words)
        });
        let ways = h_flex()
            .flex_none()
            .gap(px(2.))
            .child(switch("case", case, "Aa", "Match case", self.query.case, |query| query.case = !query.case))
            .child(switch("pattern", pattern, ".*", "Use regular expression", self.query.pattern, |query| query.pattern = !query.pattern))
            .child(step("up", Icon::new(IconName::ChevronUp), "Previous match", Wants::Up))
            .child(step("down", Icon::new(IconName::ChevronDown), "Next match", Wants::Down))
            .child(step("close", Icon::new(IconName::Close), "Close", Wants::Close));
        let bar = div()
            .id("terminal-find")
            .occlude()
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(Wants::Close)))
            .pl(px(4.))
            .pr(px(6.))
            .py(px(3.))
            .rounded(app.radius_lg)
            .bg(app.popup_bg)
            .border_1()
            .border_color(app.border)
            .shadow_md();
        if self.narrow {
            let field = h_flex().w_full().child(div().flex_1().min_w_0().child(field)).children(words);
            return bar.w_full().child(v_flex().w_full().gap(px(2.)).child(field).child(h_flex().w_full().justify_end().child(ways)));
        }
        bar.child(h_flex().gap(px(2.)).child(div().w(px(180.)).child(field)).children(words).child(ways))
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_terminal::{Column, Line, Point};

    use super::*;

    #[test]
    fn finding_begins_with_what_is_nearest_to_the_end_of_the_view() {
        let at = |line: i32| Match { start: Point::new(Line(line), Column(0)), end: Point::new(Line(line), Column(2)) };
        let matches = [at(-20), at(-3), at(4), at(30)];
        assert_eq!(nearest(&matches, 24), Some(2));
        assert_eq!(nearest(&matches, 0), Some(1));
        assert_eq!(nearest(&matches, -50), Some(0), "none is above it");
        assert_eq!(nearest(&[], 24), None);
    }

    #[test]
    fn the_match_that_was_gone_to_stays_while_more_come() {
        assert_eq!(kept(2, 9, 12, false), Some(2));
        assert_eq!(kept(2, 9, 9, true), Some(2));
        assert_eq!(kept(2, 9, 7, true), Some(0), "two have left at the top");
        assert_eq!((kept(8, 9, 3, false), kept(8, 9, 0, false)), (Some(2), None));
    }

    #[test]
    fn of_too_many_the_newest_are_kept() {
        let page =
            |from: i32| (from..from + 500).map(|line| Match { start: Point::new(Line(line), Column(0)), end: Point::new(Line(line), Column(0)) }).collect();
        let mut matches = Vec::new();
        let mut more = false;
        for at in 0..24 {
            more |= newest(&mut matches, page(at * 500));
            assert_eq!(more, at >= 20, "{at}");
        }
        assert_eq!((matches.len(), matches[0].start.line, matches[MOST - 1].start.line), (MOST, Line(2_000), Line(11_999)));
        assert_eq!(nearest(&matches, 12_000), Some(MOST - 1));
    }

    #[test]
    fn nothing_is_read_again_for_a_tab_that_nobody_sees() {
        assert!(reads_again(true, false, Some(1), 2) && reads_again(true, false, None, 2));
        assert!(!reads_again(true, true, Some(1), 2) && !reads_again(true, false, Some(2), 2));
        assert!(!reads_again(false, false, Some(1), 2));
    }

    #[test]
    fn the_way_goes_round() {
        assert_eq!((step(Some(0), 3, -1), step(Some(2), 3, 1), step(Some(1), 3, -1)), (Some(2), Some(0), Some(0)));
        assert_eq!((step(None, 0, 1), step(Some(4), 0, 1)), (None, None));
    }
}
