//! The transcript (Conversation.tsx, 12-transcript.css, 13-tool-cards.css, 22-markdown.css): the open session's rows
//! in GPUI Kit's message scroller (measured rows, tail-follow at the bottom, a jump-to-latest control above it). Each
//! row is an entity of its own, so a streamed delta re-renders that row alone. The message rail (`prompt_rail.rs`) lies over
//! its left edge.

use std::cell::Cell;
use std::collections::HashSet;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use coy_i18n::Arg;
use coy_presentation::mirror::{Mirror, RowOp, ThreadDelta};
use coy_presentation::sender::{self, Sender};
use coy_presentation::steps::Steps;
use coy_presentation::{FileAct, PresentationModel, Remedy, Row, Tone, ToolCard, ToolFile, WayOn, skill_names};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_protocol::ItemStatus;
use mixdog_protocol::item::{AttachmentKind, MessageAttachment};

use crate::attachments::{self, Thumbnails};
use crate::composer;
use crate::conversation_width::{self, column};
use crate::copy_button::{self, CopyButton};
use crate::fonts::{self, CodeText};
use crate::network;
use crate::notices;
use crate::prompt_rail::{self, PromptRail, RailEvent};
use crate::rewind::{self, Cut, Point, Told};
use crate::rows::{self, Shape, ToolState, TurnFoot};
use crate::strings::{self, I18n, elapsed, now_ms, t, t_with};
use crate::theme::AppTheme;
use crate::tool_words;
use crate::typed;
use crate::widgets::{self, Look, action, fact};
use crate::workbench::{self, DiffOf, DocumentKey, FilePath, Open, Spot, links, page};
use crate::working_mark::WorkingMark;

mod agent_card;
mod automation_row;
mod changes_card;
mod context_card;
mod earlier;
mod find;
mod goal_row;
mod message_buttons;
mod other_session;
mod run_card;
mod sent_card;
mod steps_line;
mod ways_on;

pub use find::Goal;
use find::Part;
pub use run_card::stop_button;
pub use ways_on::WaysOn;

/// The inset rows and the composer's typed text share.
pub const TEXT_INSET: f32 = 24.0 + 16.0;
/// The key context of everything in the transcript.
pub const KEY_CONTEXT: &str = "Conversation";
/// How much is left of a button that cannot be pressed now.
const LOCKED: f32 = 0.5;
/// How long a message that was jumped to stays tinted, and how much at first (`prompt-nav-landing`).
const TINT: Duration = Duration::from_millis(1200);
const TINT_SHARE: f32 = 0.12;

pub struct TranscriptView {
    thread_id: String,
    mirror: Mirror,
    rows: Vec<Entity<RowView>>,
    scroller: Entity<MessageScrollerState>,
    rail: Entity<PromptRail>,
    /// The width and the size of the text that the rows were last laid out for.
    laid_out: Rc<Cell<Option<(Pixels, Pixels)>>>,
    /// The Daybreak program that the session's model has and does not ask for.
    daybreak: Option<&'static str>,
    /// Why nothing in the conversation can be gone back on now.
    locked: Option<SharedString>,
    /// The runs of ultracode that were told to stop.
    stopping: HashSet<String>,
    /// The core answers.
    reached: bool,
    /// The run whose card is to be shown once it is loaded.
    wanted_run: Option<String>,
    finding: find::Finding,
    folds: steps_line::Folds,
    ways: Option<WaysOn>,
    compacting: Option<Compacting>,
    earlier: earlier::Earlier,
}

/// A summary is being written for the conversation while no turn runs. The core makes the row of it at its end, which until then a line
/// below the conversation stands for.
struct Compacting {
    /// The last such row that was there before.
    before: Option<String>,
}

impl TranscriptView {
    pub fn new(thread_id: String, model: &PresentationModel, cx: &mut Context<Self>) -> Self {
        let mut mirror = Mirror::default();
        mirror.reorder(model.rows(&thread_id));
        let transcript = cx.weak_entity();
        let rows: Vec<_> = mirror.rows().iter().map(|row| cx.new(|cx| RowView::new(row.clone(), transcript.clone(), cx))).collect();
        let count = rows.len();
        let scroller = cx.new(|cx| MessageScrollerState::new(count, cx));
        let prompts = prompt_rail::of(mirror.rows(), cx);
        let rail = cx.new(|cx| PromptRail::new(scroller.clone(), prompts, cx));
        cx.subscribe(&rail, |view, _, RailEvent::Landed(row), cx| {
            view.finding.let_go();
            if let Some(row) = view.rows.get(*row) {
                row.update(cx, |row, cx| row.tint(cx));
            }
        })
        .detach();
        let (laid_out, stopping, finding) = (Rc::default(), HashSet::new(), find::Finding::default());
        let mut view = TranscriptView {
            thread_id,
            mirror,
            rows,
            scroller,
            rail,
            laid_out,
            daybreak: None,
            locked: None,
            stopping,
            reached: true,
            wanted_run: None,
            finding,
            folds: steps_line::Folds::default(),
            ways: None,
            compacting: None,
            earlier: earlier::Earlier::default(),
        };
        view.set_older(model.older(&view.thread_id), cx);
        view.fold_rows(&[RowOp::Splice { at: 0, remove: 0, insert: count }], cx);
        view.settle_ends(0..count, cx);
        // What was loaded before is here at once.
        cx.spawn(async move |this, cx| this.update(cx, |view: &mut TranscriptView, cx| view.go_to_goal(cx))).detach();
        view
    }

    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    /// `program`: what a request that was taken for an attack may be asked with instead.
    pub fn set_daybreak(&mut self, program: Option<&'static str>, cx: &mut Context<Self>) {
        if self.daybreak != program {
            self.daybreak = program;
            self.settle_ends(0..self.rows.len(), cx);
            self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(0..self.rows.len(), cx));
            cx.notify();
        }
    }

    /// `why`: what keeps the person from going back in the conversation and from changing what its turns did.
    pub fn set_locked(&mut self, why: Option<SharedString>, cx: &mut Context<Self>) {
        if self.locked != why {
            self.locked = why;
            for (row, view) in self.mirror.rows().iter().zip(&self.rows) {
                if matches!(row.as_ref(), Row::UserMessage { .. } | Row::TurnEnd { .. } | Row::ContextEdit { .. }) {
                    view.update(cx, |_, cx| cx.notify());
                }
            }
        }
    }

    pub fn set_compacting(&mut self, compacting: bool, cx: &mut Context<Self>) {
        if self.compacting.is_some() != compacting {
            self.compacting = compacting.then(|| Compacting { before: self.last_compaction() });
            cx.notify();
        }
    }

    fn last_compaction(&self) -> Option<String> {
        self.mirror.rows().iter().rev().find(|row| matches!(row.as_ref(), Row::ContextCompaction { .. })).map(|row| row.id().to_owned())
    }

    /// The line that says so, until the core's own row is there.
    fn compacting_line(&self, app: &AppTheme, cx: &App) -> Option<Div> {
        self.compacting.as_ref().filter(|compacting| compacting.before == self.last_compaction())?;
        let mark = WorkingMark::new(app.status_running).with_size(Size::XSmall);
        let line = h_flex().min_w_0().gap(px(8.)).child(mark).child(div().min_w_0().text_center().child(t(cx, "Compacting conversation")));
        let line = div().w_full().max_w(column(cx)).px(px(TEXT_INSET)).pb(px(12.)).child(between_rules(line, app));
        Some(div().w_full().flex_none().flex().justify_center().child(line))
    }

    /// Says at the end of a turn what came of changing what it did; `None` takes what was said away. Answers whether that end is
    /// still here.
    pub fn tell(&mut self, end: &str, told: Option<Told>, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.mirror.rows().iter().position(|row| row.id() == end) else { return false };
        self.rows[at].update(cx, |row, cx| {
            row.told = told;
            cx.notify();
        });
        self.scroller.update(cx, |scroller, cx| scroller.remeasure_items(at..at + 1, cx));
        true
    }

    pub fn is_empty(&self) -> bool {
        self.mirror.is_empty()
    }

    /// One batch's worth of this thread's changes: splices for rows that came or went, an update for each row that
    /// changed in place.
    pub fn apply(&mut self, model: &PresentationModel, delta: &ThreadDelta, cx: &mut Context<Self>) {
        self.set_older(model.older(&self.thread_id), cx);
        // Whether the person has scrolled is to be known before the rows move.
        self.rail.update(cx, |rail, cx| rail.hold(cx));
        let ops = self.mirror.apply(model, &self.thread_id, delta);
        let transcript = cx.weak_entity();
        for op in &ops {
            match *op {
                RowOp::Splice { at, remove, insert } => {
                    let fresh: Vec<_> =
                        self.mirror.rows()[at..at + insert].iter().map(|row| cx.new(|cx| RowView::new(row.clone(), transcript.clone(), cx))).collect();
                    self.rows.splice(at..at + remove, fresh);
                    self.scroller.update(cx, |scroller, cx| {
                        if !scroller.splice(at..at + remove, insert, cx) {
                            scroller.reset(self.rows.len(), cx);
                        }
                    });
                }
                RowOp::Update(at) => {
                    let row = self.mirror.rows()[at].clone();
                    self.rows[at].update(cx, |view, cx| view.set_row(row, cx));
                    self.scroller.update(cx, |scroller, cx| {
                        scroller.remeasure_items(at..at + 1, cx);
                    });
                }
            }
        }
        self.fold_rows(&ops, cx);
        // A streamed reply changes no message of the person's, and moves none.
        let own = |at: usize| matches!(self.mirror.rows()[at].as_ref(), Row::UserMessage { .. });
        if ops.iter().any(|op| matches!(op, RowOp::Splice { .. }) || matches!(op, RowOp::Update(at) if own(*at))) {
            let prompts = prompt_rail::of(self.mirror.rows(), cx);
            self.rail.update(cx, |rail, cx| {
                rail.set_prompts(prompts, cx);
                rail.rested(cx);
            });
        }
        for op in ops {
            self.settle_ends(
                match op {
                    RowOp::Splice { at, insert, .. } => at..at + insert,
                    RowOp::Update(at) => at..at + 1,
                },
                cx,
            );
        }
        self.hold_place(cx);
        self.show_wanted_run(cx);
        self.rows_changed(cx);
        cx.notify();
    }

    /// Gives the turn ends that a change of rows reaches what their turn did: those among the changed rows, and the end of
    /// the turn the last of them is part of.
    fn settle_ends(&self, changed: Range<usize>, cx: &mut Context<Self>) {
        let rows = self.mirror.rows();
        let foot = |at| Some((at, rows::turn_foot(rows, at)?));
        let after = (changed.end..rows.len()).find_map(foot);
        for (at, foot) in changed.filter_map(foot).chain(after) {
            self.rows[at].update(cx, |view, cx| view.set_foot(foot, self.daybreak, cx));
        }
    }

    /// Keeps the place that is read where it is when the rows are about to get other heights, from another width or another
    /// size of the text: the share of the top row that has gone by stays the same. The list by itself keeps the pixels, which
    /// are another passage then. Drawn before the rows, so that it runs before they are laid out; at the end of the
    /// conversation the list stays there anyway, and a message that was jumped to is held.
    fn keep_place(&self, cx: &App) -> impl IntoElement {
        let (laid_out, scroller, text, widest) = (self.laid_out.clone(), self.scroller.clone(), AppTheme::global(cx).font_reply, column(cx));
        let rail = self.rail.clone();
        let measure = move |bounds: Bounds<Pixels>, _: &mut Window, cx: &mut App| {
            let now = (bounds.size.width.min(widest), text);
            if laid_out.replace(Some(now)).is_some_and(|before| before != now) {
                scroller.update(cx, |scroller, cx| scroller.remeasure(cx));
            }
            rail.update(cx, |rail, cx| rail.hold(cx));
        };
        canvas(measure, |_, _, _, _| {}).absolute().size_full()
    }

    /// The reply of the turn that the row `end` ends.
    fn reply(&self, end: &str) -> Option<String> {
        let rows = self.mirror.rows();
        Some(rows::turn_reply(rows, rows.iter().position(|row| row.id() == end)?))
    }

    /// Where a new task goes on from the row `id`.
    fn cut(&self, id: &str) -> Option<Cut> {
        let rows = self.mirror.rows();
        rewind::cut(rows, rows.iter().position(|row| row.id() == id)?)
    }
}

pub enum TranscriptEvent {
    /// The messages before the first one that is here are wanted.
    ReadOlder,
    /// An attachment of a message was clicked: its id.
    OpenAttachment(String),
    /// The session of a sub-agent is asked for: its id.
    OpenSession(String),
    /// How much of the account's limits is used is asked for, where a turn failed because one is spent.
    ShowUsage,
    /// The turn that the conversation ends with is to go on, by the core's name for it.
    GoOn { turn: String, way: WayOn },
    /// Nothing could be reached, and a proxy may be missing.
    ShowProxy,
    /// Daybreak is asked for, where a request was taken for an attack.
    Daybreak,
    /// A message is to be changed: the conversation goes back to before it.
    GoBack(Point),
    /// A new task is to go on from a message or a reply; this conversation stays.
    BranchOff(Cut),
    /// What the turn that ends with this row did to files is taken back, or brought `again`.
    ChangeTurn { end: String, checkpoint: String, again: bool },
    /// What the head took out of its context goes back into it: the id of the edit's row.
    PutBack(String),
    /// The card of a run of ultracode is asked for, by the run's id.
    ShowRun(String),
    /// That run is to stop.
    StopRun(String),
    /// Its script is asked for.
    ReadRun(String),
    /// A file on its way to a phone is to pause, to go on or to be given up: the id of its transfer.
    FileAct { transfer: String, act: FileAct },
    /// The settings of the phones are asked for, where one of them keeps files from being sent.
    ShowPhones,
    /// The rule of the person's list is asked for that has blocked a command.
    ShowCommandRule(String),
}

impl EventEmitter<TranscriptEvent> for TranscriptView {}

impl Render for TranscriptView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let rows = self.rows.clone();
        let rooms = self.rooms();
        let is_own: Vec<bool> = self.mirror.rows().iter().map(|row| rows::shape(row) == Shape::User).collect();
        let drawn = self.rail.read(cx).drawn();
        let laid_out = self.finding.laid_out.clone();
        let widest = column(cx);
        laid_out.borrow_mut().clear();
        let list = MessageScroller::new(SharedString::from(format!("transcript-{}", self.thread_id)), self.scroller.clone(), move |index, _, _| {
            // A long stretch that is closed has hundreds of these in the view.
            let Some(room) = rooms[index] else { return Empty.into_any_element() };
            laid_out.borrow_mut().insert(index);
            let row = div().w_full().max_w(widest).px(px(TEXT_INSET)).child(rows[index].clone());
            let row = div().w_full().flex().justify_center().pt(px(room)).child(row);
            if !is_own[index] {
                return row.into_any_element();
            }
            let drawn = drawn.clone();
            row.on_children_prepainted(move |parts, _, _| parts.iter().for_each(|part| drawn.note(index, part.top()))).into_any_element()
        })
        .with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.)))
        .with_list_style(StyleRefinement::default().pt(px(0.)).pb(px(24.)))
        .with_jump_button_label(t(cx, "Jump to latest"))
        .with_bottom_fade(app.sheet)
        .size_full();
        let conversation = div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .key_context(KEY_CONTEXT)
            // At the end of the conversation the wheel may move nothing, and still says that the person goes on from there.
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if event.delta.pixel_delta(px(1.)).y != px(0.) {
                    this.rail.update(cx, |rail, _| rail.scrolled());
                    this.finding.let_go();
                }
            }))
            .child(self.keep_place(cx))
            .child(list)
            .children(self.reach_back(cx))
            .child(self.rail.clone())
            .children(self.earlier_line(&app, cx))
            .children(self.find_bar().map(|bar| div().absolute().top(px(6.)).right(px(14.)).max_w(relative(0.95)).child(bar)));
        v_flex().size_full().child(conversation).children(self.compacting_line(&app, cx))
    }
}

/// One transcript row.
pub struct RowView {
    row: Arc<Row>,
    transcript: WeakEntity<TranscriptView>,
    open: bool,
    markdown: Option<Entity<TextViewState>>,
    tool_tick: Option<Task<()>>,
    foot: TurnFoot,
    daybreak: Option<&'static str>,
    /// Runs while the message is tinted, with the number of times it was, which tells one tint from the next.
    tinted: Option<Task<()>>,
    tints: usize,
    /// The buttons under the person's message, which are seen while one of them has the focus.
    buttons: FocusHandle,
    /// What came of taking the turn's changes back.
    told: Option<Told>,
    /// The focus of the button that pauses each file of a card, or has it go on.
    file_keys: Vec<FocusHandle>,
    /// What is opened in the card of a run.
    opened: Box<run_card::Opened>,
    /// The same of an edit of the context, and what is known of it beside its row.
    edited: context_card::Edited,
    marks: find::Marks,
    /// The addresses of this computer in the output of a tool.
    addresses: Vec<(Range<usize>, String)>,
    /// What the stretch of work that the row is in leaves of it, and the line of that stretch when it begins here.
    place: steps_line::Place,
    told_steps: Option<steps_line::Told>,
}

/// The addresses that a click on the output of a tool leads to, where Coy can show them.
fn addresses_of(row: &Row, cx: &App) -> Vec<(Range<usize>, String)> {
    match row {
        Row::ToolCall { card, .. } if page::is_offered(cx) => page::in_output(&card.displayed_result_body_text),
        _ => Vec::new(),
    }
}

/// The Markdown a row shows, now or once it is opened.
fn markdown_of(row: &Row, cx: &App) -> Option<String> {
    match row {
        // An answer that still comes stays as it is, so that what is added to it need not be read from the start.
        Row::AgentMessage { meta, text, .. } => {
            Some(if meta.status == Some(ItemStatus::InProgress) { text.clone() } else { links::linked(text, page::is_offered(cx)).into_owned() })
        }
        Row::Reasoning { .. } => Some(rows::reasoning_text(row)),
        // What a sub-agent answered.
        Row::ToolCall { card, .. } if card.job.as_ref().is_some_and(|job| job.report && job.agent.is_some()) => Some(card.displayed_result_body_text.clone()),
        _ => None,
    }
}

impl RowView {
    pub fn new(row: Arc<Row>, transcript: WeakEntity<TranscriptView>, cx: &mut Context<Self>) -> Self {
        let markdown = markdown_of(&row, cx).map(|text| cx.new(|cx| TextViewState::markdown(&text, cx)));
        let open = rows::starts_open(&row);
        RowView {
            addresses: addresses_of(&row, cx),
            row,
            transcript,
            open,
            markdown,
            tool_tick: None,
            foot: TurnFoot::default(),
            daybreak: None,
            tinted: None,
            tints: 0,
            buttons: cx.focus_handle(),
            told: None,
            file_keys: Vec::new(),
            opened: Box::default(),
            edited: context_card::Edited::default(),
            marks: find::Marks::default(),
            place: steps_line::Place::default(),
            told_steps: None,
        }
    }

    fn set_foot(&mut self, foot: TurnFoot, daybreak: Option<&'static str>, cx: &mut Context<Self>) {
        if self.foot != foot || self.daybreak != daybreak {
            (self.foot, self.daybreak) = (foot, daybreak);
            cx.notify();
        }
    }

    /// Tints the message for a moment, for whoever just jumped to it.
    fn tint(&mut self, cx: &mut Context<Self>) {
        self.tints += 1;
        self.tinted = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TINT).await;
            let _ = this.update(cx, |view, cx| {
                view.tinted = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// A newer value of the same row: Markdown that extends the last text is appended, not parsed again.
    pub fn set_row(&mut self, row: Arc<Row>, cx: &mut Context<Self>) {
        if let (Some(markdown), Some(text)) = (&self.markdown, markdown_of(&row, cx)) {
            markdown.update(cx, |state, cx| state.set_text(&text, cx));
        }
        self.tool_tick = None;
        self.addresses = addresses_of(&row, cx);
        self.row = row;
        cx.notify();
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        let _ = self.transcript.update(cx, |transcript, _| transcript.keep_row(self.row.id()));
        cx.notify();
    }

    /// Has the row drawn again in a second.
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.tool_tick.get_or_insert_with(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = this.update(cx, |view, cx| {
                    view.tool_tick = None;
                    cx.notify();
                });
            })
        });
    }

    /// The person's message: what was attached, then the text, if there is any.
    /// `skills`: those that it called.
    fn user(&self, app: &AppTheme, text: &str, attached: &[MessageAttachment], skills: &[String], focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let buttons = self.message_buttons(text, focused, app, cx);
        let names = if skills.is_empty() { Vec::new() } else { skill_names::calls(text, |name| skills.iter().any(|skill| skill == name)) };
        let dressed = typed::dress(text, names, None, app);
        let tiles: Vec<_> = attached
            .iter()
            .enumerate()
            .map(|(at, it)| {
                let picture = (it.kind == AttachmentKind::Image).then(|| Thumbnails::get(&it.attachment_ref, cx)).flatten();
                let id = it.id.clone();
                let name = attachments::label(&it.name, &cx.global::<I18n>().0);
                let hint = t(cx, "Open");
                div()
                    .id(("attachment", at))
                    .cursor_pointer()
                    .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let _ = this.transcript.update(cx, |_, cx| cx.emit(TranscriptEvent::OpenAttachment(id.clone())));
                    }))
                    .child(composer::tile(&name, picture.map(ImageSource::from), px(96.), app))
            })
            .collect();
        let message = v_flex()
            .w_full()
            .items_end()
            .gap(px(8.))
            .when(!tiles.is_empty(), |message| message.child(h_flex().max_w(relative(0.82)).flex_wrap().items_end().justify_end().gap(px(8.)).children(tiles)))
            .when(!text.trim().is_empty(), |message| {
                let bubble = div()
                    .max_w(relative(0.82))
                    .px(px(16.))
                    .py(px(9.))
                    .rounded(app.radius_sheet)
                    .bg(app.user_bubble)
                    .text_color(app.text)
                    .text_size(app.font_reply)
                    .line_height(app.line_prose)
                    .child(self.marks.text_dressed(Part::Words, text.to_owned(), &dressed, app));
                message.child(self.landed(bubble, app, cx))
            });
        v_flex().group(message_buttons::GROUP).w_full().items_end().child(message).child(buttons).into_any_element()
    }

    /// The bubble with the tint of a message that was just jumped to, which fades. Without motion it goes at once at the end.
    fn landed(&self, bubble: Div, app: &AppTheme, cx: &App) -> AnyElement {
        let (plain, accent) = (app.user_bubble, app.accent_ink);
        let tint = move |share: f32| plain.blend(accent.opacity(TINT_SHARE * share));
        match self.tinted {
            None => bubble.into_any_element(),
            Some(_) if cx.reduce_motion() => bubble.bg(tint(1.)).into_any_element(),
            Some(_) => bubble
                .with_animation(("landed", self.tints), Animation::new(TINT), move |bubble, past| bubble.bg(tint(quadratic(1. - past))))
                .into_any_element(),
        }
    }

    fn agent(&self, app: &AppTheme, cx: &App) -> AnyElement {
        let Some(markdown) = &self.markdown else { return div().into_any_element() };
        div().w_full().text_color(app.text).text_size(app.font_reply).line_height(app.line_prose).child(said(markdown, cx)).into_any_element()
    }

    fn reasoning(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let title = rows::reasoning_title(&strings, &self.row);
        let summary = rows::reasoning_summary(&self.row);
        let open = self.open;
        v_flex()
            .w_full()
            .gap(px(6.))
            .child(
                h_flex()
                    .id("reasoning-toggle")
                    .gap(px(6.))
                    .min_h(px(24.))
                    .cursor_pointer()
                    .text_size(app.font_ui)
                    .text_color(app.text_muted)
                    .hover(|style| style.text_color(app.text))
                    .child(div().flex_none().font_weight(fonts::LABEL).child(title))
                    .when_some(summary.filter(|_| !open), |line, summary| line.child(div().min_w_0().truncate().text_color(app.text_muted).child(summary)))
                    .child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(14.)).flex_none())
                    .on_click(cx.listener(|this, _, _, cx| this.toggle(cx))),
            )
            .when(open, |column| {
                column.child(
                    div()
                        .w_full()
                        .pl(px(12.))
                        .border_l_1()
                        .border_color(app.border_muted)
                        .text_size(app.font_ui)
                        .line_height(app.line_body)
                        .text_color(app.text_muted)
                        .children(self.markdown.as_ref().map(|markdown| said(markdown, cx))),
                )
            })
            .into_any_element()
    }

    fn tool(&mut self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let row = self.row.clone();
        let Row::ToolCall { name, card, verdict, .. } = row.as_ref() else { return div().into_any_element() };
        if card.job.as_ref().is_some_and(|job| job.agent.is_some()) {
            return self.agent_card(app, cx);
        }
        if card.run.is_some() {
            return self.run_card(app, cx);
        }
        if card.sent.is_some() {
            return self.sent_card(app, cx);
        }
        if let Some(is_reached) = rows::goal_ended(card) {
            return goal_row::line(is_reached, app, cx).into_any_element();
        }
        let strings = cx.global::<I18n>().0;
        let state = rows::tool_state(card);
        let outcome = if let Some(job) = &card.job {
            self.keep_time(job, cx);
            rows::job_outcome(&strings, job, now_ms())
        } else if card.running_since.is_some() {
            // Only a rendered running row schedules its next refresh. Replacing the row drops the task.
            self.tick(cx);
            card.running_elapsed(now_ms()).map(|text| tool_words::outcome(&strings, name, &text))
        } else if verdict.is_some() || card.forbidden.is_some() {
            // The band under the header says the rest; the text of the denial is the agent's.
            Some(vec![strings.t("Blocked").into_owned()])
        } else {
            rows::tool_outcome(card).filter(|_| state != ToolState::Running).map(|text| tool_words::outcome(&strings, name, text))
        };
        let has_body = rows::tool_has_body(card);
        let open = self.open && has_body;
        let tool_words::Header { work, of } = tool_words::header(&strings, name, &card.label_text);
        let of = of.or_else(|| card.agent_tag.clone().filter(|tag| !tag.is_empty()));
        let summary = tool_words::summary(&strings, name, &card.summary_text);
        let whole = self.marks.shows(Part::Summary);
        // A file, a pattern: what the card is about. Where it was looked for stands back.
        let about = self.marks.facts(Part::Summary, summary, app).into_iter().enumerate();
        let about = about.map(|(at, fact)| if at > 0 && !tool_words::does_several(name) { fact.ink(app.text_muted) } else { fact });
        let about = if whole { widgets::facts_in_lines(about) } else { widgets::facts(about) };
        let header = h_flex()
            .id("tool-header")
            .w_full()
            .min_h(px(34.))
            .when(whole, |line| line.py(px(6.)))
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(6.))
            .bg(app.card_header)
            .text_size(app.font_code)
            .line_height(app.line_ui)
            .child(tool_icon(name, card).size(px(14.)).text_color(app.icon_muted).flex_none())
            .child(div().flex_none().text_color(app.text_muted).child(work))
            .children(of.map(|of| div().flex_none().max_w(relative(0.4)).truncate().font_weight(fonts::LABEL).text_color(app.text).child(of)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_color(app.text_soft)
                    .map(|line| if card.summary_is_prose || tool_words::does_several(name) { line } else { line.code_font(cx) })
                    // What was found in it may stand where the line is cut off.
                    .child(opens(card.file.as_ref(), about)),
            )
            .children(outcome.map(|outcome| outcome_line(outcome, state, app)))
            .children(state_mark(state, app).map(|mark| div().flex_none().child(mark)))
            .children(card.job.as_ref().and_then(|job| workbench::terminal::output_button(job, &card.summary_text, app, cx)))
            .when(has_body, |line| line.cursor_pointer().child(fold_mark(open, app)).on_click(cx.listener(|this, _, _, cx| this.toggle(cx))));
        v_flex()
            .w_full()
            .overflow_hidden()
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .child(header)
            .when(open, |frame| {
                frame.child(
                    div()
                        .w_full()
                        .px(px(12.))
                        .py(px(8.))
                        .border_t_1()
                        .border_color(app.border_muted)
                        .bg(app.code_surface)
                        .text_color(app.code_ink)
                        .text_size(app.font_code)
                        .line_height(app.line_ui)
                        .code_font(cx)
                        .child(self.marks.text_with(Part::Body, card.displayed_result_body_text.clone(), &self.addresses, app)),
                )
            })
            .children(verdict.as_ref().map(|verdict| crate::verdict::band(verdict, app, cx)))
            .children(card.forbidden.as_ref().map(|hit| {
                let rule = hit.rule.clone();
                let show = crate::widgets::button("show-rule", t(cx, "Show rule"), Look::Plain, true, app)
                    .on_click(cx.listener(move |this, _, _, cx| this.emit(TranscriptEvent::ShowCommandRule(rule.clone()), cx)));
                crate::verdict::rule_band(hit, show, app, cx)
            }))
            .into_any_element()
    }

    /// The turn's status, when it ended, the copy of its reply (`.response-footer`) and the way on from it in a new task.
    fn turn_end(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Row::TurnEnd { meta, status, elapsed_ms, failure, .. } = self.row.as_ref() else { return div().into_any_element() };
        let strings = cx.global::<I18n>().0;
        let words = rows::turn_end_text(&strings, *status, *elapsed_ms, self.foot.worked);
        let ended = meta.at.and_then(|at| strings::local_time(&strings, at)).map(|ended| {
            let time = div().id("ended").text_size(app.font_micro).text_color(app.text_time).child(ended.time);
            time.tooltip(move |window, cx| Tooltip::new(ended.full.clone()).build(window, cx))
        });
        let copy = self.foot.replied.then(|| {
            let (transcript, end) = (self.transcript.clone(), self.row.clone());
            CopyButton::new("copy-response", t(cx, "Copy response"), move |cx| {
                transcript.read_with(cx, |transcript, _| transcript.reply(end.id())).ok().flatten()
            })
            .says_nothing()
        });
        let branch = self.foot.branches.then(|| self.branch_button(app, cx));
        let foot = h_flex()
            .min_h(copy_button::SIDE)
            .gap(px(6.))
            .text_size(app.font_meta)
            .text_color(app.text_muted)
            .when(rows::turn_end_stopped(*status), |line| line.child(Icon::new(IconName::Close).size(px(14.)).text_color(app.text_muted)))
            .child(h_flex().gap(widgets::BETWEEN).children(words).children(ended))
            .child(h_flex().children(copy).children(branch));
        let foot = match self.changes_card(app, cx) {
            Some(card) => v_flex().w_full().gap(px(8.)).child(card).child(foot),
            None => foot,
        };
        let Some(failure) = failure else { return foot.into_any_element() };
        let (said, details) = match (&failure.stop, cx.try_global::<notices::Called>()) {
            (Some(stop), called) => notices::stopped(&strings, failure, stop, called, now_ms()),
            (None, _) => (notices::failure(&strings, failure), Some(failure.details.trim().to_owned()).filter(|details| !details.is_empty())),
        };
        let ways = self.ways_on(failure, app, cx);
        let remedy: Option<(SharedString, fn() -> TranscriptEvent)> = match (failure.remedy, self.daybreak) {
            (Some(Remedy::Usage), _) => Some((t(cx, "Open usage"), || TranscriptEvent::ShowUsage)),
            (Some(Remedy::Daybreak), Some(program)) => Some((t_with(cx, "Turn on {{name}}", &[("name", Arg::Str(program))]), || TranscriptEvent::Daybreak)),
            (None, _) if network::unreached(&failure.summary) || network::unreached(&failure.details) => {
                Some((t(cx, "Proxy settings"), || TranscriptEvent::ShowProxy))
            }
            _ => None,
        };
        let remedy = remedy.map(|(words, event)| {
            action("remedy", words, Look::Plain, true, app).on_click(cx.listener(move |this, _, _, cx| {
                let _ = this.transcript.update(cx, |_, cx| cx.emit(event()));
            }))
        });
        v_flex()
            .w_full()
            .gap(px(4.))
            .child(
                h_flex()
                    .w_full()
                    .items_start()
                    .gap(px(8.))
                    .text_size(app.font_ui)
                    .line_height(app.line_ui)
                    .child(div().h(app.line_ui).flex().items_center().flex_none().child(Icon::new(IconName::CircleX).size(px(14.)).text_color(app.danger)))
                    .child(v_flex().min_w_0().flex_1().gap(px(2.)).child(div().text_color(app.text).child(said)).children(details.map(|details| {
                        let shown = details.chars().take(600).collect::<String>();
                        div().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(shown)
                    })))
                    .children(remedy),
            )
            .children(ways)
            .child(foot)
            .into_any_element()
    }

    /// What a notice or a line across the conversation says, with the models in it by the names that the pickers have for them.
    fn says(&self, cx: &App) -> Option<String> {
        let strings = &cx.global::<I18n>().0;
        match (self.row.as_ref(), cx.try_global::<notices::Called>()) {
            (Row::Notice { notice, .. }, Some(called)) => Some(notices::text(strings, &called.in_notice(notice))),
            (Row::Notice { notice, .. }, None) => Some(notices::text(strings, notice)),
            (row, _) => (rows::shape(row) == Shape::Divider).then(|| rows::divider_text(strings, row)),
        }
    }

    fn divider(&self, app: &AppTheme, cx: &App) -> AnyElement {
        let icon = match self.row.as_ref() {
            Row::ContextCompaction { .. } => gpui_kit::assets::IconName::FoldVertical,
            _ => gpui_kit::assets::IconName::ArrowLeftRight,
        };
        let words = self.marks.text(Part::Words, self.says(cx).unwrap_or_default(), app);
        let icon = Icon::new(icon).size(px(16.)).flex_none().text_color(app.icon_muted);
        // Names can be long: the line goes on in a second one.
        let line = h_flex().min_w_0().gap(px(8.)).child(icon).child(div().min_w_0().text_center().child(words));
        between_rules(line, app).into_any_element()
    }

    fn notice(&self, app: &AppTheme, cx: &App) -> AnyElement {
        let Row::Notice { meta, notice } = self.row.as_ref() else { return div().into_any_element() };
        let text = self.says(cx).unwrap_or_default();
        let (icon, ink) = match notice.tone {
            Tone::Error => (IconName::CircleX, app.danger),
            Tone::Warning => (IconName::TriangleAlert, app.warning),
            Tone::Info => (IconName::Info, app.icon_muted),
        };
        let detail = meta.detail.clone().filter(|detail| !detail.trim().is_empty() && *detail != text);
        h_flex()
            .w_full()
            .items_start()
            .gap(px(8.))
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .child(div().h(app.line_ui).flex().items_center().flex_none().child(Icon::new(icon).size(px(14.)).text_color(ink)))
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(div().text_color(if notice.tone == Tone::Info { app.text_muted } else { app.text_soft }).child(self.marks.text(
                        Part::Words,
                        text,
                        app,
                    )))
                    .when_some(detail, |copy, detail| copy.child(div().text_size(app.font_meta).text_color(app.text_muted).child(detail))),
            )
            .into_any_element()
    }

    fn line(&self, app: &AppTheme) -> AnyElement {
        h_flex()
            .w_full()
            .min_h(px(24.))
            .gap(px(6.))
            .text_size(app.font_meta)
            .text_color(app.text_muted)
            .child(widgets::facts(rows::line_facts(&self.row).into_iter().map(fact)))
            .into_any_element()
    }
}

/// `words` in the middle of a line across the column.
fn between_rules(words: impl IntoElement, app: &AppTheme) -> Div {
    let rule = || div().h(px(1.)).flex_1().min_w(px(12.)).bg(app.border_muted);
    h_flex().w_full().min_h(px(24.)).gap(px(8.)).text_size(app.font_ui).text_color(app.text_muted).child(rule()).child(words).child(rule())
}

/// The picture of a tool's card, by what the call does. A call of ultracode that has started no run has that of the runs, and one that has sent
/// no file yet that of the files' card.
fn tool_icon(tool: &str, card: &ToolCard) -> Icon {
    if tool_words::is_ultracode(tool) {
        Icon::new(gpui_kit::assets::IconName::Network)
    } else if tool_words::sends_to_phone(tool) {
        Icon::new(gpui_kit::assets::IconName::Smartphone)
    } else {
        // Only what came of work beside the turn has none, and that is most often a command's.
        card.deeds.first().map_or_else(|| Icon::new(IconName::SquareTerminal), steps_line::work_icon)
    }
}

/// What a call was about, and with a click the file that it names, at the line that was read. The rest of the header opens the card.
fn opens(file: Option<&ToolFile>, words: Div) -> AnyElement {
    let Some(file) = file.cloned() else { return words.into_any_element() };
    let words = words.id("open-file").max_w_full().cursor_pointer().hover(|style| style.underline()).on_click(move |event, window, cx| {
        cx.stop_propagation();
        let Some(folder) = workbench::here(cx) else { return };
        let key = DocumentKey::file(FilePath::new(&folder, &file.path));
        let how = if event.click_count() > 1 { Open::keep(key) } else { Open::glance(key) };
        workbench::open(&folder, how.at(file.line.map(Spot::line)), window, cx);
    });
    h_flex().w_full().child(words).into_any_element()
}

/// What a card says at the end of its header. A failure's reason is the part that gives way (up to 60% of the row), so the command stays
/// readable.
fn outcome_line(outcome: Vec<String>, state: ToolState, app: &AppTheme) -> Div {
    let has_failed = state == ToolState::Failed;
    let why = outcome.len() > 1;
    let outcome = outcome.into_iter().enumerate().map(|(at, words)| if at == 0 && has_failed && why { fact(words).counts(app.danger) } else { fact(words) });
    let line = widgets::facts_at_end(outcome).max_w(relative(0.6)).text_size(app.font_meta);
    if has_failed { line.text_color(app.danger) } else { line.flex_none().text_color(app.text_muted) }
}

/// The mark of how a card's work stands; none for work that nobody can tell of any more.
fn state_mark(state: ToolState, app: &AppTheme) -> Option<AnyElement> {
    let icon = |icon: IconName, ink: Hsla| Some(Icon::new(icon).size(px(14.)).text_color(ink).into_any_element());
    match state {
        ToolState::Running => Some(WorkingMark::new(app.status_running).into_any_element()),
        ToolState::Failed => icon(IconName::CircleX, app.danger),
        ToolState::Warned => icon(IconName::TriangleAlert, app.warning),
        ToolState::Done => icon(IconName::Check, app.text_muted),
        ToolState::Unknown => None,
    }
}

fn fold_mark(open: bool, app: &AppTheme) -> Icon {
    Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size(px(14.)).text_color(app.icon_muted).flex_none()
}

/// What an agent wrote. The files that it names open beside the conversation.
fn said(markdown: &Entity<TextViewState>, cx: &App) -> TextView {
    markdown_text(markdown, cx).on_link_click(|url, event, window, cx| links::follow(url, event, window, cx))
}

/// The Markdown of a reply, or of another text that is read, its code in the code font. A code block has a line above the code for its language and its copy button.
pub fn markdown_text(markdown: &Entity<TextViewState>, cx: &App) -> TextView {
    markdown_in(TextViewStyle::default(), markdown, cx)
}

/// The same in another style, for a text that stands among other things.
pub fn markdown_in(style: TextViewStyle, markdown: &Entity<TextViewState>, cx: &App) -> TextView {
    let mut code = StyleRefinement::default();
    fonts::code_style(&mut code, cx);
    let block = code.clone().pt(copy_button::SIDE + px(8.));
    TextView::new(markdown).selectable(true).inline_code_style(code).style(style.code_block(block)).code_block_actions(|block, _, cx| {
        let app = AppTheme::global(cx);
        let language = block.lang().filter(|language| !language.is_empty());
        let code = block.code();
        // Within the block everything is in the code font.
        h_flex()
            .font_family(cx.global::<fonts::Fonts>().interface.clone())
            .gap(px(6.))
            .children(language.map(|language| div().text_size(app.font_meta).text_color(app.text_muted).child(language)))
            .child(CopyButton::new("copy-code", t(cx, "Copy code"), move |_| Some(code.to_string())).says_before())
    })
}

impl Render for RowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let line = self.steps_line(window, &app, cx);
        if self.place.hidden {
            return div().w_full().children(line).into_any_element();
        }
        let row = self.row.clone();
        let shown = match rows::shape(&row) {
            Shape::User => match row.as_ref() {
                Row::UserMessage { text, details, skills, .. } => {
                    let focused = self.buttons.contains_focused(window, cx);
                    let message = self.user(&app, &sender::words(text, details), &details.attachments, skills, focused, cx);
                    let sender = sender::sender(details).map(|sender| match sender {
                        Sender::Automation => automation_row::sender(&app, cx),
                        Sender::Session { id, title } => self.other_session(id, title, &app, cx),
                    });
                    v_flex().w_full().children(sender).child(message).into_any_element()
                }
                _ => div().into_any_element(),
            },
            Shape::Agent => match row.as_ref() {
                Row::AgentMessage { text, .. } if sender::says_nothing(text) => automation_row::nothing(&app, cx).into_any_element(),
                _ => self.agent(&app, cx),
            },
            Shape::Reasoning if self.place.now => v_flex().min_h(px(steps_line::NOW)).justify_center().child(self.reasoning(&app, cx)).into_any_element(),
            Shape::Reasoning => self.reasoning(&app, cx),
            Shape::Tool => self.tool(&app, cx),
            Shape::TurnEnd => self.turn_end(&app, cx),
            Shape::Divider => match row.as_ref() {
                Row::ContextEdit { edit, .. } => self.context_edit(edit, &app, cx),
                _ => self.divider(&app, cx),
            },
            Shape::Notice => self.notice(&app, cx),
            Shape::Line => self.line(&app),
        };
        let shown = match self.reach() {
            Some(reach) => div().relative().w_full().child(shown).child(reach).into_any_element(),
            None => shown,
        };
        match line {
            Some(line) => v_flex().w_full().gap(px(rows::gap_before(Some(Shape::Tool), Shape::Tool))).child(line).child(shown).into_any_element(),
            None => shown,
        }
    }
}
