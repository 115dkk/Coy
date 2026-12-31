//! Finding in the conversation: every row that is loaded is looked through, drawn or not, away from the thread that draws. What was
//! found is marked where it stands; nothing moves until the person goes to a place, and a closed card that has it opens then. The same
//! way leads to a message that a search in the sessions has found.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use coy_i18n::Strings;
use gpui_kit::base::text::{RangeHighlight, RenderedText};
use mixdog_app_server_client::ProtocolClient;
use serde_json::json;

use super::*;
use crate::find_bar::{BarEvent, Count, FindBar};
use crate::found::{self, Needle};
use crate::session_search::{Message, show_passage};
use crate::shell::Shell;
use crate::strings::facts_of;
use crate::typed::Dressed;
use crate::widgets::Fact;
use crate::workbench::page;

/// How strong the wash of a found place is, and that of the one that is shown. The text keeps its ink on it, the grey of a comment in code too,
/// so neither is stronger than it takes to tell the two apart.
const WASH: f32 = 0.18;
const WASH_SHOWN: f32 = 0.4;
/// A place nearer than this to the end of the view is scrolled to as well. The bar lies over the upper part.
const ROOM: Pixels = px(80.);
/// The free room over the first row while the bar is open: nothing can be scrolled down from under it.
const UNDER_BAR: f32 = 52.;
/// Where in the view a place stands that was not seen before.
const SHOWN_AT: f32 = 0.3;
/// The rows of a running turn change all the time. They are looked through anew after this pause.
const PAUSE: Duration = Duration::from_millis(250);
/// How long the words stay marked in a message that a search in the sessions led to.
const LIT: Duration = Duration::from_secs(6);

/// The facts of a line are looked through as one text, with this between them.
const BESIDE: &str = " ";

/// What of a row can be found in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    /// The person's message, a notice: a text that is drawn as it is.
    Words,
    /// The line of a card beside the tool's name.
    Summary,
    /// The output of a tool, once its card is open.
    Body,
    /// The name of a file that was sent to a phone, by its place on the card.
    File(usize),
    /// A reply, a thought, what an agent answered. It is found in as it reads, without its signs.
    Markdown,
}

/// What the view that draws a row knows of its text.
#[derive(Clone, PartialEq)]
pub(super) enum Drawn {
    Markdown(RenderedText),
    /// A notice, or a line across the conversation, with the models in it by the names that the pickers have for them.
    Line(String),
}

/// The texts of a row, in the order in which they are read.
fn parts(row: &Row, strings: &Strings, drawn: Option<&Drawn>) -> Vec<(Part, String)> {
    let markdown = || if let Some(Drawn::Markdown(drawn)) = drawn { Some((Part::Markdown, drawn.as_str().to_owned())) } else { None };
    match row {
        Row::UserMessage { text, details, .. } => {
            vec![(Part::Words, sender::words(text, details))]
        }
        Row::AgentMessage { .. } | Row::Reasoning { .. } => markdown().into_iter().collect(),
        Row::ToolCall { card, .. } if card.run.is_some() || rows::goal_ended(card).is_some() => Vec::new(),
        Row::ToolCall { card, .. } if card.sent.is_some() => {
            let files = card.sent.iter().flat_map(|sent| &sent.files).enumerate();
            files.map(|(at, file)| (Part::File(at), file.name.clone())).collect()
        }
        Row::ToolCall { card, .. } if card.job.as_ref().is_some_and(|job| job.agent.is_some()) => {
            [(Part::Summary, facts_of(&card.summary_text).join(BESIDE))].into_iter().chain(markdown().filter(|_| rows::tool_has_body(card))).collect()
        }
        Row::ToolCall { name, card, .. } => {
            let summary = (Part::Summary, tool_words::summary(strings, name, &card.summary_text).join(BESIDE));
            let body = rows::tool_has_body(card).then(|| (Part::Body, card.displayed_result_body_text.clone()));
            [summary].into_iter().chain(body).collect()
        }
        _ => {
            if let Some(Drawn::Line(line)) = drawn {
                vec![(Part::Words, line.clone())]
            } else {
                Vec::new()
            }
        }
    }
}

/// What of a place lies in the piece of a text that begins at `from`, counted in that piece. One that goes on in the next piece lies in both.
fn within(range: &Range<usize>, from: usize, long: usize) -> Range<usize> {
    let at = |place: usize| place.clamp(from, from + long) - from;
    at(range.start)..at(range.end)
}

/// Whether a part is only seen once the row is open.
fn is_folded(row: &Row, part: Part) -> bool {
    match part {
        Part::Body => true,
        Part::Markdown => !matches!(row, Row::AgentMessage { .. }),
        Part::Words | Part::Summary | Part::File(_) => false,
    }
}

/// Where a row has what is looked for.
#[derive(Clone)]
pub(super) struct InRow {
    row: Arc<Row>,
    drawn: Option<Drawn>,
    places: Vec<(Part, Range<usize>)>,
}

impl InRow {
    fn is_of(&self, row: &Arc<Row>, drawn: Option<&Drawn>) -> bool {
        Arc::ptr_eq(&self.row, row) && self.drawn.as_ref() == drawn
    }
}

/// Looks through the rows. What was found `before`, with the same words, is good for those that have not changed since.
fn look(rows: Vec<(Arc<Row>, Option<Drawn>)>, before: &[InRow], needle: &Needle, strings: &Strings) -> Vec<InRow> {
    let before: HashMap<&str, &InRow> = before.iter().map(|found| (found.row.id(), found)).collect();
    let look = |(row, drawn): (Arc<Row>, Option<Drawn>)| {
        if let Some(found) = before.get(row.id()).filter(|found| found.is_of(&row, drawn.as_ref())) {
            return (*found).clone();
        }
        let texts = parts(&row, strings, drawn.as_ref());
        let places = texts.iter().flat_map(|(part, text)| needle.find_in(text).into_iter().map(|range| (*part, range))).collect();
        InRow { row, drawn, places }
    };
    rows.into_iter().map(look).collect()
}

/// The place that a step leads to, among places that lie in these rows. From none it is the first from the row at the top of the view on, or the
/// last one up to it; the ends lead around.
fn step(rows: &[usize], current: Option<usize>, by: isize, top: usize) -> Option<usize> {
    let last = rows.len().checked_sub(1)?;
    Some(match current {
        Some(at) => (at as isize + by).rem_euclid(rows.len() as isize) as usize,
        None if by > 0 => rows.iter().position(|row| *row >= top).unwrap_or(0),
        None => rows.iter().rposition(|row| *row <= top).unwrap_or(last),
    })
}

/// The row that shows a stored message, which may have become several of them.
fn row_of(rows: &[Arc<Row>], item: &str) -> Option<usize> {
    let part = |id: &str| id.strip_prefix(item).is_some_and(|rest| rest.starts_with([':', '#', '/', '.']));
    rows.iter().position(|row| row.id() == item).or_else(|| rows.iter().position(|row| part(row.id())))
}

/// The row of a reply that has most of the words, from the one at `at` on. A reply that was shown in parts around its tools is named by the
/// first of them.
fn part_with(rows: &[Arc<Row>], at: usize, words: &[Needle]) -> usize {
    let is_own = |row: &Row| matches!(row, Row::UserMessage { .. });
    if is_own(&rows[at]) {
        return at;
    }
    let count = |row: &Row| match row {
        Row::AgentMessage { text, .. } => words.iter().filter(|word| word.is_in(text)).count(),
        _ => 0,
    };
    let parts = rows.iter().enumerate().skip(at).take_while(|(_, row)| !is_own(row));
    let most = parts.map(|(at, row)| (count(row), at)).reduce(|best, next| if next.0 > best.0 { next } else { best });
    most.map_or(at, |(_, at)| at)
}

/// A message that a search in the sessions has found, for its conversation to go to.
#[derive(Clone)]
pub struct Goal {
    pub item: Option<String>,
    pub words: Vec<Needle>,
    /// For when the conversation does not reach back to it.
    pub message: Option<Message>,
    pub title: SharedString,
    pub window: AnyWindowHandle,
}

/// The goal in a session that is being opened, with that session. There is one at most, that of the last click: one whose session never came
/// would move the conversation when it is opened much later for something else.
#[derive(Default)]
struct Expected(Option<(String, Goal)>);

impl Global for Expected {}

/// Whether the view is put back to the `place` that the person was led to, now that the conversation has grown under it: at its end the list
/// follows what comes, and takes the place along. One beyond the end is where the list was as near to it as it could be. Past the place the
/// person has gone on.
fn is_led_away(place: ListOffset, now: ListOffset, follows: bool) -> bool {
    follows && (now.item_ix, now.offset_in_item) <= (place.item_ix, place.offset_in_item + px(1.))
}

#[derive(Default)]
pub(super) struct Finding {
    bar: Option<Entity<FindBar>>,
    shown: bool,
    needle: Option<Needle>,
    found: Arc<Vec<InRow>>,
    /// The place that is shown: the row it is in, and which of the places there it is.
    current: Option<(String, usize)>,
    looking: Option<Task<()>>,
    /// The rows have changed since they were last taken to be looked through.
    changed: bool,
    /// The rows that the frame at hand has laid out.
    pub(super) laid_out: Rc<RefCell<HashSet<usize>>>,
    goal: Option<Goal>,
    lit: Option<Task<()>>,
    /// Where the view was led, by the row at its top and how far into that; `None` once the person goes on from there.
    stays: Option<(String, Pixels)>,
}

impl Finding {
    /// The person scrolls, or is done here.
    pub(super) fn let_go(&mut self) {
        self.stays = None;
    }

    /// The places, each by the row that it is in.
    fn places(&self) -> Vec<usize> {
        self.found.iter().enumerate().flat_map(|(at, found)| std::iter::repeat_n(at, found.places.len())).collect()
    }

    /// Which of all places is shown.
    fn current_place(&self) -> Option<usize> {
        let (id, nth) = self.current.as_ref()?;
        let at = self.found.iter().position(|found| found.row.id() == id).filter(|at| *nth < self.found[*at].places.len())?;
        Some(self.found[..at].iter().map(|found| found.places.len()).sum::<usize>() + nth)
    }
}

impl TranscriptView {
    /// Has the conversation of a session go to a message, now or once it is loaded.
    pub fn expect(thread: &str, goal: Goal, cx: &mut App) {
        cx.default_global::<Expected>().0 = Some((thread.to_owned(), goal));
    }

    /// Goes to the message that is expected here, if there is one.
    pub fn go_to_goal(&mut self, cx: &mut Context<Self>) {
        if let Some((_, goal)) = cx.default_global::<Expected>().0.take_if(|(thread, _)| *thread == self.thread_id) {
            self.finding.goal = Some(goal);
        }
        if self.mirror.is_empty() {
            return;
        }
        let Some(goal) = self.finding.goal.take() else { return };
        let Some(at) = goal.item.as_deref().and_then(|item| row_of(self.mirror.rows(), item)) else {
            // The core gives a conversation from its last rows on, and none before them.
            if let Some(message) = goal.message {
                cx.defer(move |cx| {
                    let _ = goal.window.update(cx, |_, window, cx| show_passage(goal.title, message, goal.words, window, cx));
                });
            }
            return;
        };
        let at = part_with(self.mirror.rows(), at, &goal.words);
        let drawn = self.rows[at].read(cx).drawn(cx);
        let texts = parts(&self.mirror.rows()[at], &cx.global::<I18n>().0, drawn.as_ref());
        let places: Vec<_> = texts.iter().flat_map(|(part, text)| found::marks(text, &goal.words).into_iter().map(|range| (*part, range))).collect();
        let first = (!places.is_empty()).then_some(0);
        self.unfold_row(at, cx);
        self.rail.update(cx, |rail, _| rail.leave_end());
        self.lead_to(ListOffset { item_ix: at, offset_in_item: px(0.) }, cx);
        self.rows[at].update(cx, |row, cx| {
            row.mark(places, None, cx);
            row.reveal(first, cx);
            row.tint(cx);
        });
        self.finding.lit = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LIT).await;
            let _ = this.update(cx, |view, cx| {
                view.finding.lit = None;
                view.show_places(cx);
            });
        }));
    }

    /// Ctrl+F in the conversation: opens the bar to find with, or gives it the keys.
    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bar = match &self.finding.bar {
            Some(bar) => bar.clone(),
            None => {
                let bar = cx.new(|cx| FindBar::new(window, cx));
                cx.subscribe_in(&bar, window, Self::bar_says).detach();
                self.finding.bar.insert(bar).clone()
            }
        };
        bar.update(cx, |bar, cx| bar.take_keys(window, cx));
        if !std::mem::replace(&mut self.finding.shown, true) {
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(0..1, cx));
            self.look_anew(cx);
            self.ask_for_earlier(bar, window, cx);
        }
        cx.notify();
    }

    fn bar_says(&mut self, bar: &Entity<FindBar>, event: &BarEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            BarEvent::Typed => {
                self.finding.needle = Needle::new(&bar.read(cx).typed(cx));
                (self.finding.current, self.finding.found) = (None, Arc::default());
                self.finding.let_go();
                self.look_anew(cx);
            }
            BarEvent::Step(by) => self.step_to(*by, cx),
            BarEvent::Close => {
                self.finding.shown = false;
                self.finding.let_go();
                self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(0..1, cx));
                (self.finding.found, self.finding.current, self.finding.looking) = (Arc::default(), None, None);
                self.show_places(cx);
                bar.update(cx, |bar, cx| bar.give_back(window, cx));
                cx.notify();
            }
        }
    }

    /// What the first row leaves free above itself.
    pub(super) fn lead(&self) -> f32 {
        if self.finding.shown { UNDER_BAR } else { 0. }
    }

    pub(super) fn find_bar(&self) -> Option<Entity<FindBar>> {
        self.finding.bar.clone().filter(|_| self.finding.shown)
    }

    /// Asks whether the core has more of the conversation than is loaded here.
    fn ask_for_earlier(&self, bar: Entity<FindBar>, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.mirror.rows().iter().find(|row| matches!(row.as_ref(), Row::UserMessage { .. } | Row::AgentMessage { .. }));
        let Some(first) = first.map(|row| row.id().to_owned()) else { return };
        let thread = self.thread_id.clone();
        // The window is busy with this.
        window.defer(cx, move |window, cx| {
            let Some(core) = Shell::of(window, cx).and_then(|shell| shell.read(cx).core()) else { return };
            let params = json!({ "threadId": thread, "cursor": { "type": "item", "itemId": first }, "limit": 1, "sortDirection": "desc" });
            let client = core.client.clone();
            let asking = core.spawn(async move { client.call_raw("thread/items/list", params, Default::default()).await });
            let bar = bar.downgrade();
            cx.spawn(async move |cx| {
                let Some(Ok(answer)) = asking.await else { return };
                let earlier = answer["data"].as_array().is_some_and(|items| !items.is_empty());
                let _ = bar.update(cx, |bar, cx| bar.tell_earlier(earlier, cx));
            })
            .detach();
        });
    }

    /// The rows are others than before.
    pub(super) fn rows_changed(&mut self, cx: &mut Context<Self>) {
        self.go_to_goal(cx);
        if self.finding.shown && self.finding.needle.is_some() {
            self.finding.changed = true;
            if self.finding.looking.is_none() {
                self.look_after(PAUSE, cx);
            }
        }
    }

    fn look_anew(&mut self, cx: &mut Context<Self>) {
        if self.finding.needle.is_none() {
            self.finding.looking = None;
            return self.show_places(cx);
        }
        self.look_after(Duration::ZERO, cx);
    }

    /// Looks through the rows as they are after a pause. What was begun before is forgotten.
    fn look_after(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.finding.looking = Some(cx.spawn(async move |this, cx| {
            if !pause.is_zero() {
                cx.background_executor().timer(pause).await;
            }
            let taken = this.update(cx, |view, cx| {
                view.finding.changed = false;
                let rows: Vec<_> = view.mirror.rows().iter().zip(&view.rows).map(|(row, view)| (row.clone(), view.read(cx).drawn(cx))).collect();
                (rows, view.finding.found.clone(), view.finding.needle.clone(), cx.global::<I18n>().0)
            });
            let Ok((rows, before, Some(needle), strings)) = taken else { return };
            let found = cx.background_spawn(async move { look(rows, &before, &needle, &strings) }).await;
            let _ = this.update(cx, |view, cx| {
                (view.finding.looking, view.finding.found) = (None, Arc::new(found));
                view.show_places(cx);
                // A long text is still being read as Markdown.
                if view.finding.changed || view.rows.iter().any(|row| row.read(cx).is_parsing(cx)) {
                    view.look_after(PAUSE, cx);
                }
            });
        }));
    }

    /// Marks what was found in the rows, and tells the bar how much it is.
    fn show_places(&mut self, cx: &mut Context<Self>) {
        let finding = &self.finding;
        for (at, (row, view)) in self.mirror.rows().iter().zip(&self.rows).enumerate() {
            // The rows may be others than those that were looked through.
            let found = finding.found.get(at).filter(|found| found.row.id() == row.id());
            let found = found.or_else(|| finding.found.iter().find(|found| found.row.id() == row.id()));
            let places = found.map(|found| found.places.clone()).unwrap_or_default();
            let current = finding.current.as_ref().filter(|(id, _)| id == row.id()).map(|(_, nth)| *nth);
            view.update(cx, |view, cx| view.mark(places, current, cx));
        }
        let looked = finding.shown && finding.needle.is_some() && !finding.found.is_empty();
        let count = looked.then(|| Count { current: finding.current_place().map(|at| at + 1), total: finding.places().len() });
        if let Some(bar) = &self.finding.bar {
            bar.update(cx, |bar, cx| bar.tell(count, cx));
        }
    }

    /// Where the list begins when what stands `y` below the top of a row has `above` over it. The rows before it are measured for that: they
    /// may never have been drawn.
    fn top_for(this: &Entity<Self>, row: &str, y: Pixels, above: Pixels, width: Pixels, window: &mut Window, cx: &mut App) -> Option<ListOffset> {
        let view = this.read(cx);
        let rows = view.mirror.rows();
        let found = rows.iter().position(|other| other.id() == row)?;
        let (rooms, drawn) = (view.rooms(), view.rows[..=found].to_vec());
        let gap = |at: usize| px(rooms[at].unwrap_or_default());
        let (mut at, mut offset) = (found, y + gap(found) - above);
        while offset < Pixels::ZERO && at > 0 {
            at -= 1;
            // Of a row that is folded away there is nothing to measure.
            if rooms[at].is_none() {
                continue;
            }
            let room = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
            offset += gap(at) + drawn[at].clone().into_any_element().layout_as_root(room, window, cx).height;
        }
        Some(ListOffset { item_ix: at, offset_in_item: offset.max(Pixels::ZERO) })
    }

    /// Scrolls the conversation, which stays there although it grows.
    fn lead_to(&mut self, top: ListOffset, cx: &mut Context<Self>) {
        self.finding.stays = self.mirror.rows().get(top.item_ix).map(|row| (row.id().to_owned(), top.offset_in_item));
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_offset(top, cx));
    }

    /// The rows have changed: the list is not to follow them away from where the view was led.
    pub(super) fn hold_place(&mut self, cx: &mut Context<Self>) {
        let Some((row, offset)) = &self.finding.stays else { return };
        let place = self.mirror.rows().iter().position(|other| other.id() == row).map(|item_ix| ListOffset { item_ix, offset_in_item: *offset });
        let (now, follows) = (self.scroller.read(cx).logical_scroll_top(), self.scroller.read(cx).is_following_tail());
        match place {
            Some(place) if is_led_away(place, now, follows) => {
                self.scroller.update(cx, |scroller, cx| scroller.scroll_to_offset(place, cx));
            }
            Some(_) if !follows => {}
            _ => self.finding.let_go(),
        }
    }

    /// Goes to the next place, or to the one before.
    fn step_to(&mut self, by: isize, cx: &mut Context<Self>) {
        let top = self.scroller.read(cx).logical_scroll_top().item_ix;
        let places = self.finding.places();
        let Some(place) = step(&places, self.finding.current_place(), by, top) else { return };
        let (found, first) = (places[place], places.iter().position(|row| *row == places[place]).unwrap_or_default());
        let (id, nth) = (self.finding.found[found].row.id().to_owned(), place - first);
        let Some(at) = self.mirror.rows().iter().position(|row| row.id() == id) else { return };
        self.finding.current = Some((id, nth));
        self.rail.update(cx, |rail, _| rail.leave_end());
        // What was folded away until now has not been seen.
        let seen = !self.unfold_row(at, cx) && self.finding.laid_out.borrow().contains(&at);
        let top = if seen { self.scroller.read(cx).logical_scroll_top() } else { ListOffset { item_ix: at, offset_in_item: px(0.) } };
        self.lead_to(top, cx);
        self.show_places(cx);
        let opened = self.rows[at].update(cx, |row, cx| row.reveal(Some(nth), cx));
        if opened {
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(at..at + 1, cx));
        }
    }
}

/// What is marked in a row.
#[derive(Default)]
pub(super) struct Marks {
    places: Vec<(Part, Range<usize>)>,
    /// The one that is shown.
    current: Option<usize>,
    /// It is to be scrolled to once it has its place.
    reveal: Rc<Cell<bool>>,
}

impl Marks {
    /// Whether the place that is gone to stands in this part.
    pub(super) fn shows(&self, part: Part) -> bool {
        self.current.and_then(|at| self.places.get(at)).is_some_and(|(of, _)| *of == part)
    }

    /// A text of the row with its marks.
    pub(super) fn text(&self, part: Part, text: String, app: &AppTheme) -> AnyElement {
        self.text_with(part, text, &[], app)
    }

    /// The same, with the addresses in it that a click leads to.
    pub(super) fn text_with(&self, part: Part, text: String, links: &[(Range<usize>, String)], app: &AppTheme) -> AnyElement {
        self.text_from(part, 0, text, links, None, app)
    }

    /// The same, as it is read when it is dressed.
    pub(super) fn text_dressed(&self, part: Part, text: String, dressed: &Dressed, app: &AppTheme) -> AnyElement {
        self.text_from(part, 0, text, &[], Some(dressed), app)
    }

    /// The facts of a line, each with the marks that lie in it.
    pub(super) fn facts(&self, part: Part, facts: Vec<String>, app: &AppTheme) -> Vec<Fact> {
        let mut from = 0;
        let fact = |fact: String| {
            let (letters, begins) = (fact.chars().count(), from);
            from += fact.len() + BESIDE.len();
            Fact::drawn(letters, self.text_from(part, begins, fact, &[], None, app))
        };
        facts.into_iter().map(fact).collect()
    }

    /// The piece of a part that begins at `from` in it.
    fn text_from(&self, part: Part, from: usize, text: String, links: &[(Range<usize>, String)], dressed: Option<&Dressed>, app: &AppTheme) -> AnyElement {
        let length = text.len();
        let text = dressed.map_or(text.clone(), |dressed| dressed.without_signs(&text));
        let valid = |range: &Range<usize>| range.start < range.end && text.is_char_boundary(range.start) && text.is_char_boundary(range.end);
        let places = self
            .places
            .iter()
            .enumerate()
            .filter(|(_, (of, _))| *of == part)
            .map(|(at, (_, range))| (within(range, from, length), self.current == Some(at)))
            .map(|(range, shown)| (dressed.map_or(range.clone(), |dressed| dressed.moved(&range)), shown));
        let washes: Vec<_> = places.filter(|(range, _)| valid(range)).collect();
        if washes.is_empty() && links.is_empty() && dressed.is_none_or(|dressed| dressed.styles().next().is_none()) {
            return text.into_any_element();
        }
        let shown = washes.iter().find(|(_, shown)| *shown).map(|(range, _)| range.start);
        let highlights = washes.into_iter().map(|(range, shown)| (range, HighlightStyle { background_color: Some(wash(shown, app)), ..Default::default() }));
        let line = HighlightStyle { underline: Some(UnderlineStyle { thickness: px(1.), ..Default::default() }), ..Default::default() };
        let written = links.iter().map(|(range, _)| (range.clone(), line)).chain(dressed.into_iter().flat_map(Dressed::styles));
        let text = StyledText::new(text).with_highlights(combine_highlights(highlights, written));
        let (layout, reveal) = (text.layout().clone(), self.reveal.clone());
        let text = if links.is_empty() {
            text.into_any_element()
        } else {
            let (layout, links) = (text.layout().clone(), links.to_vec());
            // It shows the hand over a link. A click that is over before the window is drawn once more escapes it, so that is heard around it.
            let text = InteractiveText::new("words", text).on_click(links.iter().map(|(range, _)| range.clone()).collect(), |_, _, _| {});
            let text = div().id("output").child(text).on_click(move |event, window, cx| {
                let at = layout.index_for_position(event.position()).ok();
                if let Some((_, link)) = at.and_then(|at| links.iter().find(|(range, _)| range.contains(&at))) {
                    page::follow(link, event.modifiers().control, window, cx);
                }
            });
            text.into_any_element()
        };
        let scroll = move |_: Bounds<Pixels>, window: &mut Window, _: &mut App| {
            if let Some(place) = shown.filter(|_| reveal.take()).and_then(|at| layout.position_for_index(at)) {
                window.request_autoscroll(Bounds::new(place, size(px(1.), layout.line_height())));
            }
        };
        let scroll = shown.map(|_| canvas(scroll, |_, _, _, _| {}).absolute().size_full());
        div().relative().child(text).children(scroll).into_any_element()
    }
}

fn wash(shown: bool, app: &AppTheme) -> Hsla {
    app.warning.opacity(if shown { WASH_SHOWN } else { WASH })
}

impl RowView {
    /// The Markdown of the row as it reads, by the last text that was read, or the line that it is.
    fn drawn(&self, cx: &App) -> Option<Drawn> {
        let markdown = self.markdown.as_ref().map(|markdown| Drawn::Markdown(markdown.read(cx).rendered_text()));
        markdown.or_else(|| self.says(cx).map(Drawn::Line))
    }

    fn is_parsing(&self, cx: &App) -> bool {
        self.markdown.as_ref().is_some_and(|markdown| markdown.read(cx).is_parsing())
    }

    fn mark(&mut self, places: Vec<(Part, Range<usize>)>, current: Option<usize>, cx: &mut Context<Self>) {
        if self.marks.places == places && self.marks.current == current {
            return;
        }
        self.marks = Marks { places, current, reveal: Rc::default() };
        self.mark_markdown(cx);
        cx.notify();
    }

    fn mark_markdown(&self, cx: &mut Context<Self>) {
        let Some(markdown) = &self.markdown else { return };
        let app = AppTheme::global(cx).clone();
        let places = self.marks.places.iter().enumerate().filter(|(_, (part, _))| *part == Part::Markdown);
        let highlights: Vec<_> = places.map(|(at, (_, range))| RangeHighlight::new(range.clone(), wash(self.marks.current == Some(at), &app))).collect();
        markdown.update(cx, |markdown, cx| {
            // A text that has changed since is looked through again.
            if markdown.set_range_highlights(highlights, cx).is_err() {
                markdown.clear_range_highlights(cx);
            }
        });
    }

    /// Shows a place of the row: opens what hides it, and has it scrolled to. Answers whether the row has opened for it.
    fn reveal(&mut self, place: Option<usize>, cx: &mut Context<Self>) -> bool {
        let Some((part, range)) = place.and_then(|place| self.marks.places.get(place).cloned()) else { return false };
        let opens = is_folded(&self.row, part) && !std::mem::replace(&mut self.open, true);
        self.marks.current = place;
        self.mark_markdown(cx);
        match &self.markdown {
            Some(markdown) if part == Part::Markdown => markdown.update(cx, |markdown, cx| {
                let _ = markdown.reveal_range(range, cx);
            }),
            _ => self.marks.reveal.set(true),
        }
        cx.notify();
        opens
    }

    /// Has the conversation scrolled to the place that is to be shown. The text asks for it as if the list were to scroll, which would lay out
    /// the frame a second time, and GPUI then meets every accessible part of the row twice.
    pub(super) fn reach(&self) -> Option<impl IntoElement + use<>> {
        self.marks.current?;
        let (transcript, id) = (self.transcript.clone(), self.row.id().to_owned());
        let reach = move |row: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let (Some(place), Some(transcript)) = (window.take_autoscroll(), transcript.upgrade()) else { return };
            let view = window.content_mask().bounds;
            if place.top() >= view.top() + ROOM && place.bottom() <= view.bottom() - ROOM {
                return;
            }
            let Some(top) = TranscriptView::top_for(&transcript, &id, place.top() - row.top(), view.size.height * SHOWN_AT, row.size.width, window, cx) else {
                return;
            };
            // The list is busy with this frame.
            window.defer(cx, move |_, cx| transcript.update(cx, |view, cx| view.lead_to(top, cx)));
        };
        Some(canvas(reach, |_, _, _, _| {}).absolute().top_0().left_0().w_full().h_0())
    }
}

#[cfg(test)]
mod tests {
    use std::prelude::v1::test;

    use coy_i18n::Locale;
    use coy_presentation::{RowMeta, ToolCard};

    use super::*;

    fn meta(id: &str) -> RowMeta {
        RowMeta { id: id.into(), turn_id: None, status: None, label: None, detail: None, at: None }
    }

    fn tool(id: &str, summary: &str, body: &str) -> Arc<Row> {
        let card = ToolCard { summary_text: summary.into(), displayed_result_body_text: body.into(), ..ToolCard::default() };
        Arc::new(Row::ToolCall { meta: meta(id), name: "shell".into(), card: Box::new(card), verdict: None })
    }

    fn own(id: &str, text: &str) -> Arc<Row> {
        Arc::new(Row::UserMessage { meta: meta(id), text: text.into(), details: Box::default(), position: None, sent_as: Vec::new(), skills: Vec::new() })
    }

    #[test]
    fn a_line_across_the_conversation_is_found_in_as_it_reads() {
        let strings = Strings::new(Locale::En);
        let row = Row::read(&json!({ "type": "contextCompaction", "id": "c", "tokensBefore": 90_000, "tokensAfter": 9_000, "status": "compacted" })).unwrap();
        let line = rows::divider_text(&strings, &row);
        assert!(line.contains("90k"), "{line}");
        assert_eq!(parts(&row, &strings, Some(&Drawn::Line(line.clone()))), [(Part::Words, line)]);
        assert_eq!(parts(&row, &strings, None), []);
    }

    #[test]
    fn a_tool_is_found_in_its_line_and_in_what_it_hides() {
        let strings = Strings::new(Locale::En);
        let needle = Needle::new("cargo").unwrap();
        let found = look([tool("t", "cargo test", "running Cargo\nno\ncargo")].map(|row| (row, None)).to_vec(), &[], &needle, &strings);
        assert_eq!(found[0].places, [(Part::Summary, 0..5), (Part::Body, 8..13), (Part::Body, 17..22)]);
        let row = found[0].row.as_ref();
        assert!(is_folded(row, Part::Body) && !is_folded(row, Part::Summary));
        let (reply, thought) = (Row::AgentMessage { meta: meta("a"), text: "x".into() }, Row::Reasoning { meta: meta("r"), summary: vec![], content: vec![] });
        assert!(!is_folded(&reply, Part::Markdown) && is_folded(&thought, Part::Markdown));
    }

    #[test]
    fn a_place_is_marked_in_the_facts_that_it_lies_in() {
        let grep = |summary: &str| {
            let card = ToolCard { summary_text: summary.into(), ..ToolCard::default() };
            Arc::new(Row::ToolCall { meta: meta("g"), name: "grep".into(), card: Box::new(card), verdict: None })
        };
        let row = grep("pattern: \"parse\" \u{b7} path: src");
        let places = |words: &str| look(vec![(row.clone(), None)], &[], &Needle::new(words).unwrap(), &Strings::new(Locale::Ko))[0].places.clone();
        // `"parse"` and `src`, one after the other.
        assert_eq!((places("src"), within(&(8..11), 8, 3), within(&(8..11), 0, 7)), (vec![(Part::Summary, 8..11)], 0..3, 7..7));
        assert_eq!((places("\" s"), within(&(6..9), 0, 7), within(&(6..9), 8, 3)), (vec![(Part::Summary, 6..9)], 6..7, 0..1), "it begins in the one");
    }

    #[test]
    fn a_file_that_was_sent_is_found_by_its_name_and_not_in_the_answer_that_no_card_shows() {
        let files = json!([{ "name": "notes.pdf", "transfer": "a" }, { "name": "app.apk", "transfer": "b" }]);
        let run = json!({ "toolMeta": { "code": "send-to-phone", "missing": [], "phone": "ph1", "files": files }, "result": "Offered 2 files. app.apk" });
        let row = Row::read(&json!({ "type": "toolCall", "id": "s", "name": "send_to_phone", "input": {}, "run": run })).unwrap();
        let found = look(vec![(Arc::new(row), None)], &[], &Needle::new("APK").unwrap(), &Strings::new(Locale::En));
        assert_eq!(found[0].places, [(Part::File(1), 4..7)]);
        assert!(!is_folded(&found[0].row, Part::File(1)));
    }

    #[test]
    fn only_a_row_that_changed_is_looked_through_again() {
        let strings = Strings::new(Locale::En);
        let needle = Needle::new("one").unwrap();
        let (kept, old) = (own("a", "one"), own("b", "one"));
        let before = look(vec![(kept.clone(), None), (old, None)], &[], &needle, &strings);
        assert!(before[0].is_of(&kept, None) && !before[0].is_of(&own("a", "one"), None));
        let now = look(vec![(kept, None), (own("b", "one one"), None)], &before, &needle, &strings);
        assert_eq!(now.iter().map(|found| found.places.len()).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn a_step_begins_where_the_person_reads_and_goes_around_the_ends() {
        let rows = [2, 2, 5, 9];
        assert_eq!([step(&rows, None, 1, 0), step(&rows, None, 1, 3), step(&rows, None, 1, 20)], [Some(0), Some(2), Some(0)]);
        assert_eq!([step(&rows, None, -1, 20), step(&rows, None, -1, 5), step(&rows, None, -1, 1)], [Some(3), Some(2), Some(3)]);
        assert_eq!([step(&rows, Some(3), 1, 0), step(&rows, Some(0), -1, 0), step(&rows, Some(1), 1, 9)], [Some(0), Some(3), Some(2)]);
        assert_eq!(step(&[], None, 1, 0), None);
    }

    #[test]
    fn the_place_that_is_shown_is_counted_among_all_and_goes_with_its_row() {
        let strings = Strings::new(Locale::En);
        let needle = Needle::new("a").unwrap();
        let look = |rows: Vec<Arc<Row>>| Arc::new(look(rows.into_iter().map(|row| (row, None)).collect(), &[], &needle, &strings));
        let mut finding = Finding { found: look(vec![own("x", "a a"), own("y", "b"), own("z", "a")]), current: Some(("z".into(), 0)), ..Finding::default() };
        assert_eq!((finding.places(), finding.current_place()), (vec![0, 0, 2], Some(2)));
        finding.found = look(vec![own("z", "a")]);
        assert_eq!(finding.current_place(), Some(0));
        finding.found = look(vec![own("z", "b")]);
        assert_eq!(finding.current_place(), None, "it says something else now");
    }

    #[test]
    fn a_growing_conversation_does_not_take_the_place_along() {
        let at = |item_ix, offset| ListOffset { item_ix, offset_in_item: px(offset) };
        assert!(is_led_away(at(4, 120.), at(4, 120.4), true), "it was shown at the end, which the list follows");
        assert!(is_led_away(at(6, 0.), at(4, 120.), true), "there was not enough below it yet");
        assert!(!is_led_away(at(4, 120.), at(4, 120.), false), "nothing takes it along");
        assert!(!is_led_away(at(4, 120.), at(4, 300.), true), "the person went on to the end");
        assert!(!is_led_away(at(4, 120.), at(9, 0.), true));
    }

    #[test]
    fn the_part_of_a_reply_is_found_that_has_the_words() {
        let reply = |id: &str, text: &str| Arc::new(Row::AgentMessage { meta: meta(id), text: text.into() });
        let rows =
            [own("u", "x"), reply("a", "I look"), tool("t", "ls", "staging"), reply("b", "staging"), reply("c", "the staging cluster"), own("v", "staging")];
        let part = |at, words: &str| part_with(&rows, at, &found::words(words));
        assert_eq!([part(1, "staging cluster"), part(1, "staging"), part(1, "nobody"), part(0, "staging"), part(4, "look")], [4, 3, 1, 0, 4]);
    }

    #[test]
    fn a_stored_message_is_found_among_the_rows() {
        let rows = [own("m1", ""), own("m10", ""), own("m2:text", "")];
        assert_eq!([row_of(&rows, "m1"), row_of(&rows, "m10"), row_of(&rows, "m2"), row_of(&rows, "m3")], [Some(0), Some(1), Some(2), None]);
    }
}
