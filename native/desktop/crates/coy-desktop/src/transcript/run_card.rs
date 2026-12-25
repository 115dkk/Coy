//! The card of a run of ultracode, where the head started it: the run's name, how far it is and a button that stops it. While it goes
//! on there is a line for each phase; opened, the card lists the agents, what the script logged, the script and its result. The other
//! cards about a run (the head asked after it, stopped it, or was told of its end) are one line that leads here.

use std::collections::HashSet;

use coy_presentation::{Progress, Run, RunAgent, RunAgentState, RunCard, RunPart, RunPhase, RunState, agent_rank, foremost, phase_rank};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Disableable, Size};

use super::*;
use crate::run_words;

/// How many phases, agents of a phase and lines of the log a card shows before it is asked for more.
const PHASES: usize = 8;
const AGENTS: usize = 8;
const LINES: usize = 5;
/// The height of an agent's line. A list of more agents than `LISTED` scrolls and draws only those that are seen.
const LINE: f32 = 26.;
const LISTED: usize = 14;
/// In a conversation less wide than this a card leaves out what can be missed: what the run is for, and each agent's model.
const NARROW: Pixels = px(560.);
/// The most that a script or a result takes of the conversation. More of it scrolls.
const CODE: Pixels = px(360.);

/// What the person has opened in the card, and what was read for it.
#[derive(Default)]
pub(super) struct Opened {
    /// The phases that show all of their agents, by their places.
    agents: HashSet<usize>,
    phases: bool,
    log: bool,
    script: bool,
    result: bool,
    read: Script,
    /// The result as it is drawn, and as the core sent it.
    shown: Option<(String, Entity<TextViewState>)>,
}

/// The script, which the card asks for when it is to be seen.
#[derive(Default)]
enum Script {
    #[default]
    Unread,
    Reading,
    Here(Entity<TextViewState>),
    Failed(SharedString),
}

impl TranscriptView {
    fn place_of_run(&self, run: &str) -> Option<usize> {
        self.mirror.rows().iter().position(|row| row.run().is_some_and(|card| card.id == run && card.part == RunPart::Begun))
    }

    /// Whether the card of this run is among the loaded rows.
    pub fn has_run(&self, run: &str) -> bool {
        self.place_of_run(run).is_some()
    }

    /// Brings the card of a run into view, once it is loaded.
    pub fn show_run(&mut self, run: String, cx: &mut Context<Self>) {
        let Some(at) = self.place_of_run(&run) else {
            self.wanted_run = Some(run);
            return;
        };
        self.wanted_run = None;
        self.finding.let_go();
        self.rail.update(cx, |rail, _| rail.leave_end());
        self.scroller.update(cx, |scroller, cx| scroller.scroll_to_item(at, cx));
        self.rows[at].update(cx, |row, cx| row.tint(cx));
    }

    pub(super) fn show_wanted_run(&mut self, cx: &mut Context<Self>) {
        if let Some(run) = self.wanted_run.take() {
            self.show_run(run, cx);
        }
    }

    /// Keeps what is read where it is although a row is about to grow: at its end the conversation would move up by as much, and
    /// what was clicked with it.
    pub(super) fn stay(&mut self, cx: &mut Context<Self>) {
        if !self.scroller.read(cx).is_scrolled_up() {
            self.rail.update(cx, |rail, _| rail.leave_end());
        }
        self.scroller.update(cx, |scroller, cx| {
            let top = scroller.logical_scroll_top();
            scroller.scroll_to_offset(top, cx);
        });
    }

    /// The runs that were told to stop and have not ended yet, and whether the core can be `reached` to stop another, or a file on its way.
    pub fn set_stopping(&mut self, runs: &HashSet<String>, reached: bool, cx: &mut Context<Self>) {
        if self.stopping != *runs || self.reached != reached {
            self.stopping.clone_from(runs);
            self.reached = reached;
            for (row, view) in self.mirror.rows().iter().zip(&self.rows) {
                if row.sent().is_some() || row.run().is_some_and(|card| card.part == RunPart::Begun) {
                    view.update(cx, |_, cx| cx.notify());
                }
            }
        }
    }

    /// The script of a run was read, or could not be.
    pub fn tell_script(&mut self, run: &str, script: Result<String, String>, cx: &mut Context<Self>) {
        let Some(at) = self.place_of_run(run) else { return };
        self.rows[at].update(cx, |row, cx| {
            row.opened.read = match script {
                Ok(script) => Script::Here(code_view(&script, "js", cx)),
                Err(why) => Script::Failed(why.into()),
            };
            cx.notify();
        });
    }
}

fn code_view(text: &str, language: &str, cx: &mut App) -> Entity<TextViewState> {
    let block = run_words::code_block(text, language);
    cx.new(|cx| TextViewState::markdown(&block, cx))
}

/// The mark of how an agent stands.
fn agent_mark(state: RunAgentState, app: &AppTheme) -> AnyElement {
    let icon = |icon: IconName, ink: Hsla| Icon::new(icon).size(px(12.)).text_color(ink).into_any_element();
    let mark = match state {
        RunAgentState::Running => WorkingMark::new(app.status_running).with_size(Size::XSmall).into_any_element(),
        RunAgentState::Done | RunAgentState::Kept => icon(IconName::Check, app.text_muted),
        RunAgentState::Failed => icon(IconName::CircleX, app.danger),
        RunAgentState::Stopped => icon(IconName::Close, app.text_muted),
        RunAgentState::Queued => div().size(px(7.)).rounded_full().border_1().border_color(app.icon_muted).into_any_element(),
    };
    div().size(px(14.)).flex_none().flex().items_center().justify_center().child(mark).into_any_element()
}

/// The mark of how a run stands. One that was stopped is no failure.
fn run_mark(state: RunState, app: &AppTheme) -> Option<AnyElement> {
    match state {
        RunState::Running => state_mark(ToolState::Running, app),
        RunState::Done => state_mark(ToolState::Done, app),
        RunState::Failed => state_mark(ToolState::Failed, app),
        RunState::Stopped => Some(Icon::new(IconName::Close).size(px(14.)).text_color(app.text_muted).into_any_element()),
    }
}

/// How much of the work is done, in the colour of work, how much failed, and how much was stopped.
fn bar(progress: Progress, app: &AppTheme) -> Div {
    let inks = [app.status_running, app.danger, app.icon_muted];
    let part = |share: f32, ink: Hsla| div().h_full().flex_none().w(relative(share)).bg(ink);
    let parts = h_flex().size_full().children(progress.shares().into_iter().zip(inks).map(|(share, ink)| part(share, ink)));
    div().w(relative(0.28)).h(px(4.)).flex_none().rounded_full().overflow_hidden().bg(app.border_muted).child(parts)
}

/// The square of the composer's stop button beside its word.
pub fn stop_button(id: impl Into<ElementId>, stopping: bool, app: &AppTheme, cx: &App) -> Button {
    let square = div().size(px(8.)).flex_none().rounded(px(1.5)).bg(app.text_muted);
    let words = if stopping { t(cx, "Stopping…") } else { t(cx, "Stop") };
    Button::new(id)
        .ghost()
        .h(px(24.))
        .px(px(8.))
        .disabled(stopping)
        .when(stopping, |button| button.opacity(LOCKED))
        .accessibility_label(words)
        .child(h_flex().gap(px(6.)).text_size(app.font_meta).text_color(app.text_muted).child(square).child(t(cx, "Stop")))
}

impl RowView {
    fn narrow(&self, cx: &App) -> bool {
        self.transcript.read_with(cx, |transcript, _| transcript.laid_out.get().is_some_and(|(width, _)| width < NARROW)).unwrap_or_default()
    }

    pub(super) fn emit(&self, event: TranscriptEvent, cx: &mut Context<Self>) {
        let _ = self.transcript.update(cx, |_, cx| cx.emit(event));
    }

    /// Opens or closes a part of the card, or all of it.
    pub(super) fn unfold(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Self)) {
        let _ = self.transcript.update(cx, |transcript, cx| transcript.stay(cx));
        change(self);
        cx.notify();
    }

    pub(super) fn run_card(&mut self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let row = self.row.clone();
        let Some(card) = row.run() else { return div().into_any_element() };
        if card.part != RunPart::Begun {
            return self.run_note(card, app, cx);
        }
        let strings = cx.global::<I18n>().0;
        let run = card.run.as_ref();
        let goes_on = run.is_some_and(|run| run.state == RunState::Running);
        if goes_on {
            self.tick(cx);
        }
        let told = |transcript: &TranscriptView, _: &App| (transcript.stopping.contains(&card.id), transcript.reached);
        let (stopping, reached) = self.transcript.read_with(cx, told).unwrap_or_default();
        let open = self.open && run.is_some();
        let outcome = run.map(|run| {
            let state = if run.state == RunState::Failed { ToolState::Failed } else { ToolState::Running };
            outcome_line(run_words::outcome(&strings, run, stopping, now_ms()), state, app)
        });
        let stop = (goes_on && reached).then(|| {
            let id = card.id.clone();
            stop_button("stop-run", stopping, app, cx).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.emit(TranscriptEvent::StopRun(id.clone()), cx);
            }))
        });
        let fold = run.map(|_| {
            let label = if open { t(cx, "Collapse") } else { t(cx, "Show details") };
            Button::new("fold-run").ghost().size(px(24.)).tooltip(label.clone()).accessibility_label(label).child(fold_mark(open, app)).on_click(cx.listener(
                |this, _, _, cx| {
                    cx.stop_propagation();
                    this.unfold(cx, |this| this.open = !this.open);
                },
            ))
        });
        // The picture says that it is a run, and which one it is and how it stands stay readable.
        let narrow = self.narrow(cx);
        let name = Some(card.name().to_owned()).filter(|name| !name.is_empty());
        let label = (!narrow || name.is_none()).then(|| div().flex_none().text_color(app.text_muted).child(run_words::part(&strings, card.part)));
        let name = name.map(|name| {
            let name = div().truncate().font_weight(fonts::LABEL).text_color(app.text).child(name);
            if narrow { name.flex_1().min_w(px(48.)) } else { name.flex_none().max_w(relative(0.4)) }
        });
        let about = run.filter(|_| !narrow).map(|run| run.description.clone());
        let about = (!narrow || name.is_none()).then(|| div().min_w_0().flex_1().truncate().text_color(app.text_soft).children(about));
        let header = h_flex()
            .id("run-header")
            .w_full()
            .min_h(px(34.))
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(5.))
            .bg(app.card_header)
            .text_size(app.font_code)
            .line_height(app.line_ui)
            .child(Icon::new(Lucide::Network).size(px(14.)).text_color(app.icon_muted).flex_none())
            .children(label)
            .children(name)
            .children(about)
            .children(outcome)
            .children(stop)
            .children(run.and_then(|run| run_mark(run.state, app)).map(|mark| div().flex_none().child(mark)))
            .children(fold)
            .when(run.is_some(), |line| line.cursor_pointer().on_click(cx.listener(|this, _, _, cx| this.unfold(cx, |this| this.open = !this.open))));
        let body = run.and_then(|run| if open { Some(self.run_opened(card, run, app, cx)) } else { goes_on.then(|| self.run_phases(run, false, app, cx))? });
        v_flex()
            .w_full()
            .overflow_hidden()
            .rounded(app.radius_lg)
            .border_1()
            .border_color(if self.tinted.is_some() { app.accent_ink } else { app.border_muted })
            .child(header)
            .children(body.map(|body| body.w_full().px(px(10.)).py(px(8.)).border_t_1().border_color(app.border_muted)))
            .into_any_element()
    }

    /// The line of a card that only tells of a run. It leads to the run's own card, unless that is not loaded.
    fn run_note(&self, card: &RunCard, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let here = self.transcript.read_with(cx, |transcript, _| transcript.has_run(&card.id)).unwrap_or_default();
        let label = t(cx, "Go to the run");
        let id = card.id.clone();
        let link = here.then(|| {
            let id = id.clone();
            Button::new("to-run")
                .ghost()
                .with_size(px(14. / 0.75))
                .size(px(24.))
                .icon(Icon::new(IconName::ArrowUp).text_color(app.icon_muted))
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.emit(TranscriptEvent::ShowRun(id.clone()), cx);
                }))
        });
        let mark = if let RunPart::Ended(state) = card.part { run_mark(state, app) } else { None };
        h_flex()
            .id("run-note")
            .w_full()
            .min_h(px(34.))
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(5.))
            .rounded(app.radius_lg)
            .border_1()
            .border_color(app.border_muted)
            .bg(app.card_header)
            .text_size(app.font_code)
            .line_height(app.line_ui)
            .child(Icon::new(Lucide::Network).size(px(14.)).text_color(app.icon_muted).flex_none())
            .child(div().flex_none().text_color(app.text_muted).child(run_words::part(&strings, card.part)))
            .child(div().min_w_0().flex_1().truncate().text_color(app.text_soft).child(card.name().to_owned()))
            .children(mark.map(|mark| div().flex_none().child(mark)))
            .children(link)
            .when(here, |line| line.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.emit(TranscriptEvent::ShowRun(id.clone()), cx))))
            .into_any_element()
    }

    /// A quiet button of words, whose place is where the text around it begins.
    pub(super) fn quiet_button(&self, id: impl Into<ElementId>, words: SharedString, open: Option<bool>, app: &AppTheme) -> Button {
        let words = h_flex().gap(px(4.)).text_size(app.font_meta).text_color(app.text_muted).child(words);
        Button::new(id).ghost().h(px(24.)).px(px(6.)).ml(px(-6.)).child(words.children(open.map(|open| fold_mark(open, app))))
    }

    /// The phases with how far each is; `None` for a run that has none yet. `open`: and with their agents.
    fn run_phases(&self, run: &Arc<Run>, open: bool, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        if run.phases.is_empty() {
            return None;
        }
        let most = if self.opened.phases { run.phases.len() } else { PHASES };
        let shown = foremost(run.phases.len(), most, |at| phase_rank(&run.phases[at]));
        let more = run.phases.len() - shown.len();
        let mut list = v_flex().gap(px(if open { 10. } else { 0. }));
        for at in shown {
            let phase = &run.phases[at];
            let line = self.phase_line(run, phase, app, cx);
            // Opened, it is the heading of its agents.
            list = list.child(if open { v_flex().w_full().child(line.font_weight(fonts::LABEL)).children(self.phase_agents(run, at, app, cx)) } else { line });
        }
        let toggle = (more > 0).then(|| {
            let words = t_with(cx, "Show {{count}} more", &[("count", Arg::Int(more as i64))]);
            self.quiet_button("more-phases", words, None, app).on_click(cx.listener(|this, _, _, cx| this.unfold(cx, |this| this.opened.phases = true)))
        });
        Some(list.children(toggle.map(|toggle| h_flex().child(toggle))))
    }

    fn phase_line(&self, run: &Run, phase: &RunPhase, app: &AppTheme, cx: &App) -> Div {
        let strings = cx.global::<I18n>().0;
        let progress = Progress::of_phase(phase);
        let begun = progress.all > 0;
        h_flex()
            .w_full()
            .h(px(24.))
            .gap(px(10.))
            .text_size(app.font_meta)
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(if begun { app.text } else { app.text_muted })
                    .child(run_words::phase(&strings, phase).into_owned()),
            )
            .children(run_words::failed(&strings, progress).map(|failed| div().flex_none().text_color(app.danger).child(failed)))
            .when(run.state == RunState::Running, |line| line.child(bar(progress, app)))
            .child(div().min_w(px(44.)).flex_none().text_right().text_color(app.text_muted).child(run_words::share(progress)))
    }

    /// A phase's agents: eight of them, what failed and what works among them, until all are asked for.
    fn phase_agents(&self, run: &Arc<Run>, at: usize, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let agents = &run.phases[at].agents;
        if agents.is_empty() {
            return None;
        }
        let all = self.opened.agents.contains(&at);
        let list = if all && agents.len() > LISTED {
            let (run, app) = (run.clone(), app.clone());
            let lines = cx.processor(move |this: &mut Self, range: Range<usize>, _, cx| {
                let agents = &run.phases[at].agents;
                range.filter_map(|place| Some(this.agent_line(agents.get(place)?, &app, cx))).collect::<Vec<_>>()
            });
            uniform_list(("agents", at), agents.len(), lines).w_full().h(px(LINE * LISTED as f32)).into_any_element()
        } else {
            let shown = foremost(agents.len(), if all { agents.len() } else { AGENTS }, |place| agent_rank(&agents[place]));
            v_flex().w_full().children(shown.into_iter().map(|place| self.agent_line(&agents[place], app, cx))).into_any_element()
        };
        let toggle = (agents.len() > AGENTS).then(|| {
            let words = if all { t(cx, "Show less") } else { t_with(cx, "Show {{count}} more", &[("count", Arg::Int((agents.len() - AGENTS) as i64))]) };
            self.quiet_button(("more-agents", at), words, None, app).on_click(cx.listener(move |this, _, _, cx| {
                this.unfold(cx, |this| {
                    if !this.opened.agents.remove(&at) {
                        this.opened.agents.insert(at);
                    }
                });
            }))
        });
        Some(v_flex().w_full().child(list).children(toggle.map(|toggle| h_flex().pl(px(20.)).child(toggle))))
    }

    /// An agent: how it stands, its name, why it has no answer, its model, its time, and the way to its session.
    fn agent_line(&self, agent: &RunAgent, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let strings = cx.global::<I18n>().0;
        let failed = agent.state == RunAgentState::Failed;
        let remark = run_words::remark(&strings, agent);
        let session = agent.session_id.as_ref().map(|session| session.0.clone());
        let link = session.clone().map(|session| {
            let label = t(cx, "Open session");
            Button::new(("agent-session", agent.index as usize))
                .ghost()
                .with_size(px(14. / 0.75))
                .size(px(24.))
                .icon(Icon::new(Lucide::ArrowUpRight).text_color(app.icon_muted))
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.emit(TranscriptEvent::OpenSession(session.clone()), cx);
                }))
        });
        let line = h_flex()
            .id(("agent", agent.index as usize))
            .w_full()
            .h(px(LINE))
            .gap(px(8.))
            .text_size(app.font_meta)
            .child(agent_mark(agent.state, app))
            .child(
                div()
                    .min_w_0()
                    .when(remark.is_some(), |name| name.max_w(relative(0.45)).flex_none())
                    .truncate()
                    .text_color(app.text_soft)
                    .child(agent.label.clone()),
            )
            .child(
                div()
                    .id(("remark", agent.index as usize))
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_color(if failed { app.danger } else { app.text_muted })
                    // The whole of what the line cuts off.
                    .when_some(remark.clone().filter(|_| failed), |remark, why| {
                        remark.tooltip(move |window, cx| {
                            let why = why.clone();
                            Tooltip::element(move |_, _| div().max_w(px(420.)).child(why.clone())).build(window, cx)
                        })
                    })
                    .children(remark),
            )
            .children(agent.model.clone().filter(|_| !self.narrow(cx)).map(|model| {
                let mut model = div().min_w_0().max_w(relative(0.25)).truncate().text_color(app.text_muted).child(model);
                model.style().flex_shrink = Some(100.);
                model
            }))
            .child(div().min_w(px(56.)).flex_none().text_right().text_color(app.text_muted).child(run_words::agent_time(&strings, agent, now_ms())))
            .child(div().size(px(24.)).flex_none().children(link));
        match session {
            Some(session) => line
                .cursor_pointer()
                .rounded(app.radius_sm)
                .hover(|style| style.bg(app.hover))
                .on_click(cx.listener(move |this, _, _, cx| this.emit(TranscriptEvent::OpenSession(session.clone()), cx)))
                .into_any_element(),
            None => line.into_any_element(),
        }
    }

    /// Everything the card has: why there is no result, the phases with their agents, the log, the script and the result.
    fn run_opened(&mut self, card: &RunCard, run: &Arc<Run>, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let strings = cx.global::<I18n>().0;
        let failure = run_words::failure(&strings, run);
        let heading = |words: SharedString| div().text_size(app.font_meta).line_height(px(24.)).text_color(app.text_muted).child(words);
        let failure = failure.map(|why| {
            let error = why.error.map(|error| div().w_full().min_w_0().text_size(app.font_code).text_color(app.text_muted).code_font(cx).child(error));
            v_flex().w_full().gap(px(4.)).line_height(app.line_ui).child(div().text_size(app.font_ui).text_color(app.text).child(why.whole)).children(error)
        });
        let phases = self.run_phases(run, true, app, cx);
        let log = (!run.log.is_empty()).then(|| {
            let from = if self.opened.log { 0 } else { run.log.len().saturating_sub(LINES) };
            let more = (from > 0).then(|| {
                let words = t_with(cx, "Show {{count}} more", &[("count", Arg::Int(from as i64))]);
                self.quiet_button("more-log", words, None, app).on_click(cx.listener(|this, _, _, cx| this.unfold(cx, |this| this.opened.log = true)))
            });
            let lines = run.log[from..].iter().map(|line| div().w_full().min_w_0().line_clamp(3).child(line.clone()));
            let lines = v_flex().w_full().gap(px(2.)).text_size(app.font_meta).line_height(app.line_ui).text_color(app.text_soft).children(lines);
            v_flex().w_full().child(h_flex().gap(px(14.)).child(heading(t(cx, "Logs"))).children(more)).child(lines)
        });
        let script = self.script_part(card, app, cx);
        let result = self.result_part(card, run, app, cx);
        v_flex().gap(px(10.)).children(failure).children(phases).children(log).child(v_flex().w_full().gap(px(2.)).child(script).children(result))
    }

    /// The script, folded. It is read when it is first opened.
    fn script_part(&self, card: &RunCard, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let (open, id) = (self.opened.script, card.id.clone());
        let again = id.clone();
        let button = self.quiet_button("run-script", t(cx, "Script"), Some(open), app).on_click(cx.listener(move |this, _, _, cx| {
            this.unfold(cx, |this| this.opened.script = !this.opened.script);
            if this.opened.script && !matches!(this.opened.read, Script::Here(_) | Script::Reading) {
                this.opened.read = Script::Reading;
                this.emit(TranscriptEvent::ReadRun(id.clone()), cx);
            }
        }));
        let shown = open.then(|| match &self.opened.read {
            Script::Here(script) => code_frame("script", script, cx),
            Script::Failed(why) => {
                let retry = action("read-again", t(cx, "Retry"), Look::Plain, true, app).on_click(cx.listener(move |this, _, _, cx| {
                    this.opened.read = Script::Reading;
                    this.emit(TranscriptEvent::ReadRun(again.clone()), cx);
                    cx.notify();
                }));
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .text_size(app.font_meta)
                    .child(div().min_w_0().flex_1().text_color(app.danger).child(why.clone()))
                    .child(retry)
                    .into_any_element()
            }
            Script::Unread | Script::Reading => div().text_size(app.font_meta).text_color(app.text_muted).child(t(cx, "Loading…")).into_any_element(),
        });
        v_flex().w_full().gap(px(4.)).child(h_flex().child(button)).children(shown)
    }

    fn result_part(&mut self, card: &RunCard, run: &Run, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let sent = run.result.as_ref()?;
        let open = self.opened.result;
        let button = self.quiet_button("run-result", t(cx, "Result"), Some(open), app).on_click(cx.listener(|this, _, _, cx| {
            this.unfold(cx, |this| this.opened.result = !this.opened.result);
        }));
        let shown = open.then(|| {
            let result = run_words::result(sent);
            if self.opened.shown.as_ref().is_none_or(|(held, _)| held != sent) {
                self.opened.shown = Some((sent.clone(), code_view(&result.text, result.language, cx)));
            }
            let code = self.opened.shown.as_ref().map(|(_, view)| code_frame("result", view, cx));
            let rest = card.folder.as_ref().filter(|_| result.cut).map(|folder| {
                let file = std::path::Path::new(folder).join("result.json").display().to_string();
                let words = t_with(cx, "This is only the start. The whole result is in {{file}}.", &[("file", Arg::Str(&file))]);
                div().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(words)
            });
            v_flex().w_full().gap(px(6.)).children(code).children(rest)
        });
        Some(v_flex().w_full().gap(px(4.)).child(h_flex().child(button)).children(shown))
    }
}

/// Code with its copy button. A long one scrolls within the card.
fn code_frame(id: &'static str, code: &Entity<TextViewState>, cx: &App) -> AnyElement {
    let app = AppTheme::global(cx);
    div().id(id).w_full().max_h(CODE).overflow_y_scroll().text_size(app.font_code).line_height(app.line_ui).child(markdown_text(code, cx)).into_any_element()
}
