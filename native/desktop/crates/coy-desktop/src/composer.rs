//! The composer (Composer.tsx, ComposerFooter.tsx, 15-composer.css): the project chip and what the running turn is doing
//! above, the Kit textarea with input-method composition, and the model picker and send button below. Enter sends and
//! Shift+Enter starts a new line, as in Mixdog. While a turn runs, the button stops it for as long as nothing is typed, and Escape
//! always does. While the connection is down it takes no input and says why. Pictures and documents go with the prompt: pasted,
//! dropped on the conversation or picked with the plus button. What is typed after "/", "@" and "$" has a list over the field.

use std::rc::Rc;

use coy_i18n::{Arg, Strings};
use coy_presentation::reading::short_tokens;
use coy_presentation::{Activity, ContextUse, Lane, Queued};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Enter, IndentInline, InputEvent, MoveDown, MoveUp, Paste, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::v2::cache::CacheStatus;

use crate::attachments::{self, Attachment, Content, Prompt, Refusal, Taken};
use crate::cache_line::CacheLine;
use crate::commands::{self, Command};
use crate::connection::Core;
use crate::context_size::{ContextSize, SizePicked, context_ink};
use crate::dictation::{self, Dictation};
use crate::goal_strip::GoalStrip;
use crate::hooks_panel::card::FolderCard;
use crate::mentions::{self, Kind, Mentions};
use crate::model_picker::ModelPicker;
use crate::palette::{Line, Listing, Palette, Pick};
use crate::plan_line::PlanLine;
use crate::project::{self, Place};
use crate::run_strip::RunStrip;
use crate::settings::Category;
use crate::start_line::{Begins, Leads, STARTS_WITH, StartLine, start_ink};
use crate::steps_strip::StepsStrip;
use crate::strings::{self, I18n, elapsed, t};
use crate::task_folder::{Own, chip::FolderChip, choice::FolderChoice};
use crate::theme::AppTheme;
use crate::typed;
use crate::wait_strip::WaitStrip;
use crate::widgets::{self, Look, fact};
use crate::workbench;
use crate::working_mark::WorkingMark;

/// What an Enter press in the composer does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnterOutcome {
    /// Send this prompt and clear the field.
    Send(String),
    /// Leave it to the field: a new line (Shift+Enter), the input method's own Enter while it composes, or nothing to
    /// send.
    Keep,
}

/// Enter sends what was typed; Shift+Enter is a new line; Ctrl+Enter (the secondary Enter) sends too. An Enter while
/// the input method still composes a syllable belongs to the input method, and a field with only spaces sends nothing unless
/// something is attached.
pub fn on_enter(shift: bool, secondary: bool, composing: bool, text: &str, attached: bool, can_send: bool) -> EnterOutcome {
    if composing || (shift && !secondary) || !can_send {
        return EnterOutcome::Keep;
    }
    let prompt = text.trim();
    if prompt.is_empty() && !attached { EnterOutcome::Keep } else { EnterOutcome::Send(prompt.to_owned()) }
}

/// Whether an Enter is one that would send, and so ends a take of dictation while there is one: nothing is sent while somebody speaks.
fn ends_a_take(shift: bool, secondary: bool, composing: bool) -> bool {
    !composing && (secondary || !shift)
}

/// What the open session's turn is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub activity: Activity,
    /// The turn waits for the person, and for what.
    pub waits_for: Option<Wait>,
    /// It was told to stop and has not ended yet.
    pub stopping: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Approval,
    Answer,
}

impl Wait {
    pub fn of(lane: &Lane) -> Option<Wait> {
        if lane.awaiting_question { Some(Wait::Answer) } else { lane.awaiting_approval.then_some(Wait::Approval) }
    }
}

impl Running {
    /// The catalog's words for it (activity-verbs.ts, `RETRY_STATUS` among them).
    fn phrase(&self) -> &'static str {
        if self.stopping {
            return "Stopping…";
        }
        match self.waits_for {
            Some(Wait::Approval) => return "Waiting for approval",
            Some(Wait::Answer) => return "Waiting for your answer",
            None => {}
        }
        match (self.activity.mode.as_str(), self.activity.retry.as_deref()) {
            ("reconnecting", Some("rate_limited")) => "Waiting on the provider’s request limit…",
            ("reconnecting", Some("overloaded")) => "Provider overloaded…",
            ("reconnecting", Some("server_error")) => "Provider server error…",
            ("reconnecting", Some("auth")) => "Provider rejected the sign-in…",
            ("reconnecting", Some("policy")) => "Safety filter refused the reply…",
            ("reconnecting", Some("first_response_timeout")) => "No response from the provider yet…",
            ("reconnecting", Some("stalled")) => "Provider stopped sending data…",
            ("reconnecting", Some(_)) => "Reconnecting…",
            ("local-model", _) => match self.activity.waits_for.as_deref() {
                Some("measurement") => "Waiting for the speed optimization of a local model…",
                Some("request") => "Waiting for the local model to finish another answer…",
                Some("load") => "Loading model…",
                _ => "Waiting for a local model to be ready…",
            },
            _ if self.activity.compacts() => "Compacting conversation",
            ("tool-use" | "responding", _) if !self.activity.quiet => "Working",
            _ if self.activity.quiet => "Still thinking",
            _ => "Thinking",
        }
    }

    /// The status line: what it does, and for how long it has worked once that is a second.
    pub fn line(&self, strings: &Strings, now_ms: i64) -> (String, Option<String>) {
        let time = elapsed(strings, self.activity.worked_ms(now_ms));
        (strings.t(self.phrase()).into_owned(), Some(time).filter(|time| !time.is_empty()))
    }
}

pub use coy_presentation::settings::routes::RouteLabel;

pub enum ComposerEvent {
    Send(Prompt),
    /// The text or what is attached is another now.
    Edited,
    /// Stop the running turn.
    Stop,
    /// Take a queued prompt back into the field, by its id.
    Unqueue(String),
    /// The system's dialog shall ask for the new task's folder.
    PickFolder,
    /// The new task shall work here.
    Place(Place),
    /// Put a summary in place of what was said so far.
    Compact,
    /// Empty the model's context.
    Clear,
    /// Go on with a context of so many tokens.
    Size(i64),
    /// Turn ultracode on, or off when it is on.
    Ultracode,
    /// Show the chat beside this conversation, and ask it this, if there is something.
    SideChat(Option<String>),
    NewTask,
    /// Show the archived sessions.
    Archived,
    Automations,
    /// Bring conversations over from other apps.
    ImportTalks,
    /// Show the settings, or one page of them.
    Settings(Option<Category>),
    /// Show the list of the hooks.
    Hooks,
    /// Show the instructions: those of one model, or the ones that every model gets.
    Instructions {
        per_model: bool,
    },
}

pub struct Composer {
    input: Entity<TextareaState>,
    /// Why it takes no input (the connection is down), or `None` when it does.
    blocked: Option<SharedString>,
    /// A new task's composer: the project chip changes where the task works.
    draft: bool,
    /// It stands in the form of an automation, whose button saves what is written here. Nothing is sent from it, and it takes no commands.
    in_form: bool,
    /// Where the task works; `None` while that is not known.
    place: Option<Place>,
    /// The projects last worked in.
    recent: Rc<Vec<String>>,
    /// Whether a new task gets a folder of its own, and the one that a session has.
    folder_choice: Entity<FolderChoice>,
    folder_chip: Entity<FolderChip>,
    /// The question whether the hooks of the folder run. The window draws it, over the field.
    folder_card: Entity<FolderCard>,
    picker: Entity<ModelPicker>,
    running: Option<Running>,
    /// The task is still being started for its first prompt.
    starting: bool,
    /// The person has stopped the prompt before its turn has begun.
    stops: bool,
    queued: Vec<Queued>,
    goal: Entity<GoalStrip>,
    steps: Entity<StepsStrip>,
    wait: Entity<WaitStrip>,
    runs: Entity<RunStrip>,
    /// How full the session's context is.
    context: Option<ContextUse>,
    context_open: bool,
    /// The parts of its popover: the size, how long the provider holds its cache, and what is left there.
    size: Entity<ContextSize>,
    cache: Entity<CacheLine>,
    plan: Entity<PlanLine>,
    /// What stands there until the conversation has begun.
    start: Entity<StartLine>,
    /// Whether ultracode is on; `None` in a session that cannot have it.
    ultracode: Option<bool>,
    /// How wide the row of buttons was when it was last drawn.
    row_width: Pixels,
    /// The list over the field, and the files and skills that may stand in it.
    palette: Palette,
    mentions: Entity<Mentions>,
    attachments: Vec<Attachment>,
    /// Prompts to put back once the syllable that is being composed is done.
    coming_back: Vec<Prompt>,
    /// Words that were spoken, which wait for the same.
    spoken: Vec<String>,
    /// The button for that; `None` in a form.
    dictation: Option<Entity<dictation::Control>>,
    /// Why the last command did not run, until the text changes.
    not_run: Option<SharedString>,
    /// Why the last thing that was to be attached is not.
    refusal: Option<SharedString>,
    _subscriptions: [Subscription; 7],
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(draft: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder = t(cx, "Ask anything…");
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder(placeholder));
        Self::on(input, draft, false, window, cx)
    }

    /// The same field for what an automation does (`automations/editor.rs`): Enter is a new line there.
    pub fn in_form(placeholder: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(4, 14).placeholder(placeholder));
        Self::on(input, true, true, window, cx)
    }

    fn on(input: Entity<TextareaState>, draft: bool, in_form: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe_in(&input, window, |this, state, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.put_back(window, cx);
                this.text_changed(cx);
            }
            if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                this.palette.focus(matches!(event, InputEvent::Focus));
                this.follow_list(cx);
            }
            if let InputEvent::PressEnter { secondary, shift } = event
                && !this.in_form
            {
                let composing = state.update(cx, |state, cx| state.marked_text_range(window, cx)).is_some();
                let text = state.read(cx).value().to_string();
                if let EnterOutcome::Send(prompt) = on_enter(*shift, *secondary, composing, &text, !this.attachments.is_empty(), this.blocked.is_none()) {
                    this.send(prompt, window, cx);
                }
            }
        });
        // A composition that is cancelled is no change to the Kit: it only draws the field anew.
        let drawn = cx.observe_in(&input, window, |this, _, window, cx| {
            this.put_back_soon(window, cx);
            this.follow_text(cx);
            this.dress(window, cx);
        });
        let mentions = cx.new(|_| Mentions::default());
        let found = cx.observe_in(&mentions, window, |this, _, window, cx| {
            let listing = this.listing(cx);
            if let Some(pick) = this.palette.settle(listing.as_ref()) {
                this.take(pick, window, cx);
            }
            this.dress(window, cx);
            cx.notify();
        });
        let picker = cx.new(|cx| ModelPicker::new(window, cx));
        let size = cx.new(|_| ContextSize::default());
        let sized = cx.subscribe(&size, |this, _, SizePicked(tokens), cx| {
            if this.blocked.is_none() {
                cx.emit(ComposerEvent::Size(*tokens));
            }
        });
        let plan = cx.new(PlanLine::new);
        // The button has a mark for a limit that is nearly used up.
        let left = cx.observe(&plan, |_, _, cx| cx.notify());
        let start = cx.new(|_| StartLine::default());
        let expected = cx.observe(&start, |_, _, cx| cx.notify());
        let leads = cx.subscribe(&start, |this, _, leads: &Leads, cx| {
            this.show_context(false, cx);
            cx.emit(match *leads {
                Leads::To(Category::Instructions) => ComposerEvent::Instructions { per_model: false },
                Leads::To(page) => ComposerEvent::Settings(Some(page)),
                Leads::ToModelInstructions => ComposerEvent::Instructions { per_model: true },
            });
        });
        let composer = cx.weak_entity();
        let dictation = (!in_form).then(|| cx.new(|cx| dictation::Control::new(composer.clone(), window, cx)));
        // The line under the field tells how a take has ended.
        dictation.iter().for_each(|dictation| cx.observe(dictation, |_, _, cx| cx.notify()).detach());
        Composer {
            input,
            blocked: None,
            draft,
            in_form,
            place: None,
            recent: Rc::default(),
            folder_choice: cx.new(|cx| FolderChoice::new(composer.clone(), window, cx)),
            folder_card: cx.new(|cx| FolderCard::new(composer, cx)),
            folder_chip: cx.new(|_| FolderChip::default()),
            picker,
            running: None,
            starting: false,
            stops: false,
            queued: Vec::new(),
            goal: cx.new(|_| GoalStrip::default()),
            steps: cx.new(|_| StepsStrip::default()),
            wait: cx.new(|_| WaitStrip::default()),
            runs: cx.new(|_| RunStrip::default()),
            context: None,
            context_open: false,
            size,
            cache: cx.new(|_| CacheLine::default()),
            plan,
            start,
            ultracode: None,
            row_width: Pixels::MAX,
            palette: Palette::default(),
            mentions,
            attachments: Vec::new(),
            coming_back: Vec::new(),
            spoken: Vec::new(),
            dictation,
            not_run: None,
            refusal: None,
            _subscriptions: [subscription, drawn, found, sized, left, expected, leads],
        }
    }

    /// Stops the running turn, once. Without one a prompt may have been sent this moment, which only the window knows.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.blocked.is_none() && self.running.as_ref().is_none_or(|running| !running.stopping) {
            cx.emit(ComposerEvent::Stop);
        }
    }

    /// Sends the prompt. A new task needs a model first: without one the prompt stays, and the models are shown.
    fn send(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(question) = commands::beside(&text) {
            return self.ask_beside(question.to_owned(), true, window, cx);
        }
        if self.attachments.is_empty() {
            if let Some(words) = commands::goal(&text).map(str::to_owned) {
                self.set_text(String::new(), window, cx);
                return self.goal.update(cx, |goal, cx| goal.write(Some(words), window, cx));
            }
            let marked = self.listing(cx).and_then(|listing| Some(self.palette.marked(&listing.lines)?.pick.clone()));
            let command = if let Some(Pick::Command(command)) = marked { Some(Ok(command)) } else { commands::parse(&text) };
            match command {
                Some(Ok(command)) => return self.run(command, window, cx),
                Some(Err(name)) => {
                    self.not_run = Some(strings::t_with(cx, "Unknown command: /{{name}}", &[("name", Arg::Str(&name))]));
                    return cx.notify();
                }
                None => {}
            }
        }
        if self.draft && !self.picker.read(cx).has_route() {
            self.picker.update(cx, |picker, cx| picker.open_models(true, window, cx));
            return;
        }
        if let Some(refusal) = attachments::excess(&self.attachments) {
            self.refusal = Some(refusal.text(&cx.global::<I18n>().0).into());
            return cx.notify();
        }
        self.input.update(cx, |state, cx| state.set_value("", window, cx));
        self.refusal = None;
        Dictation::shared(cx).update(cx, Dictation::is_sent);
        cx.emit(ComposerEvent::Send(Prompt { text, attachments: std::mem::take(&mut self.attachments), lost: false }));
        self.put_back(window, cx);
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        // A line of the list only writes out what empties the context: it is given once it stands there and is sent.
        if command == Command::Clear && commands::parse(&self.text(cx)) != Some(Ok(command)) {
            return self.write_command(command, window, cx);
        }
        self.give(command, true, window, cx);
    }

    fn write_command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = commands::ALL.iter().find(|entry| entry.command == command) {
            self.write_mention(format!("/{}", entry.name), window, cx);
        }
    }

    /// Opens the chat beside the conversation, with a question for it when there is one. What cannot go there stays in the field.
    fn ask_beside(&mut self, question: String, typed: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.refusal = None;
        let why = match workbench::here(cx).and_then(|folder| folder.thread().map(str::to_owned)) {
            _ if self.draft => Some("Send a message first, then try /btw."),
            None => Some("The side chat is not available in this session."),
            Some(_) if !question.is_empty() && !self.attachments.is_empty() => Some("The side chat takes no files. Remove them, then send the question again."),
            Some(_) => None,
        };
        self.not_run = why.map(|why| t(cx, why));
        if why.is_none() {
            if typed {
                self.set_text(String::new(), window, cx);
            }
            cx.emit(ComposerEvent::SideChat(Some(question).filter(|question| !question.is_empty())));
        }
        cx.notify();
    }

    /// Gives a command. One that was `typed` stands in the field, which is empty afterwards; one from elsewhere leaves what is written there,
    /// with its cursor and what can be undone.
    pub(crate) fn give(&mut self, command: Command, typed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if command == Command::SideChat {
            return self.ask_beside(String::new(), typed, window, cx);
        }
        self.refusal = None;
        if matches!(command, Command::Compact | Command::Clear) && self.draft {
            self.not_run = Some(t(cx, "Start the task with a message before running this command."));
            return cx.notify();
        }
        if command == Command::Clear && (self.running.is_some() || self.starting || !self.queued.is_empty()) {
            self.not_run = Some(t(cx, "The context cannot be cleared while the agent is working."));
            return cx.notify();
        }
        if command == Command::Daybreak && !self.picker.read(cx).offers_daybreak() {
            self.not_run = Some(t(cx, "Daybreak is not available for this model and account."));
            return cx.notify();
        }
        if command == Command::Ultracode && !self.can_switch_ultracode() {
            self.not_run = Some(t(cx, "Ultracode is not available in this session."));
            return cx.notify();
        }
        if command == Command::Context && self.context.is_none() {
            self.not_run = Some(t(cx, "Start the task with a message before running this command."));
            return cx.notify();
        }
        if command == Command::Project && !self.draft {
            self.not_run = Some(t(cx, "The project is set when a task starts. Start a new task to work in another one."));
            return cx.notify();
        }
        if typed {
            self.set_text(String::new(), window, cx);
        }
        match command {
            Command::Compact => cx.emit(ComposerEvent::Compact),
            Command::Clear => cx.emit(ComposerEvent::Clear),
            Command::NewTask => cx.emit(ComposerEvent::NewTask),
            Command::Archived => cx.emit(ComposerEvent::Archived),
            Command::ImportTalks => cx.emit(ComposerEvent::ImportTalks),
            Command::Settings => cx.emit(ComposerEvent::Settings(None)),
            Command::Page(category) => cx.emit(ComposerEvent::Settings(Some(category))),
            Command::Hooks => cx.emit(ComposerEvent::Hooks),
            Command::Project => self.palette.show_projects(),
            Command::Context => self.show_context(true, cx),
            Command::Model => self.picker.update(cx, |picker, cx| picker.open_models(true, window, cx)),
            Command::Effort => self.picker.update(cx, |picker, cx| picker.open_efforts(true, cx)),
            Command::Daybreak => self.picker.update(cx, |picker, cx| picker.switch_daybreak(cx)),
            Command::Ultracode => cx.emit(ComposerEvent::Ultracode),
            Command::Goal => self.goal.update(cx, |goal, cx| goal.write(None, window, cx)),
            Command::Automations => cx.emit(ComposerEvent::Automations),
            Command::SideChat => {}
        }
        cx.notify();
    }

    // ── the list over the field (palette.rs) ──

    /// Looks what stands at the cursor. The field says nothing of a syllable that is being composed but that it is drawn anew.
    fn follow_text(&mut self, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let (text, composing) = (input.value(), input.is_composing());
        let cursor = (composing || input.selected_range().is_empty()).then(|| input.cursor());
        if self.palette.follow(text, cursor, composing, mentions::token_at) {
            self.follow_list(cx);
        }
    }

    /// Shows the text as it is meant: what can be called has a colour of its own, a mistyped name none, and Markdown its form.
    fn dress(&mut self, window: &Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let text = input.value();
        let selected = input.focus_handle(cx).is_focused(window).then(|| input.selected_range());
        let mut names = self.mentions.update(cx, |mentions, cx| mentions.called(&text, cx));
        if self.attachments.is_empty() && !self.in_form {
            names.extend(commands::named(&text));
        }
        let dressed = typed::dress(&text, names, selected.as_ref(), AppTheme::global(cx));
        // Setting the same again draws nothing.
        self.input.update(cx, |state, cx| {
            state.set_decorations(dressed.decorations(), cx);
            // Refused while a syllable is composed: the signs stay as they are until it is written.
            let _ = state.set_tokens(dressed.content(text), cx);
        });
    }

    /// Has the files and skills follow the list that is seen now.
    fn follow_list(&mut self, cx: &mut Context<Self>) {
        let token = self.palette.token().filter(|_| self.blocked.is_none()).cloned();
        self.mentions.update(cx, |mentions, cx| mentions.follow(token.as_ref(), cx));
        cx.notify();
    }

    /// The list for what is being typed, if it has one.
    fn listing(&self, cx: &App) -> Option<Listing> {
        if self.blocked.is_some() {
            return None;
        }
        if self.palette.has_projects() {
            return Some(Listing { label: "Select project", lines: project::lines(self.place.as_ref(), &self.recent, cx), ..Listing::default() });
        }
        let token = self.palette.token()?;
        match token.kind {
            Kind::Command if self.attachments.is_empty() && !self.in_form => {
                let offered = commands::matching(&token.query).into_iter().filter(|entry| match entry.command {
                    Command::Daybreak => self.picker.read(cx).offers_daybreak(),
                    Command::Ultracode => self.can_switch_ultracode(),
                    Command::Project => self.draft,
                    Command::Context => self.context.is_some(),
                    Command::SideChat => !self.draft,
                    _ => true,
                });
                let line = |entry: &commands::Entry| Line {
                    pick: Pick::Command(entry.command),
                    heading: None,
                    icon: None,
                    name: format!("/{}", entry.name).into(),
                    faint: 0..0,
                    matched: 0..0,
                    about: Some(t(cx, entry.about)),
                    chip: None,
                };
                let lines: Vec<_> = offered.map(line).chain(self.mentions.read(cx).plugin_commands(&token.query, cx)).collect();
                (!lines.is_empty()).then(|| Listing { label: "Commands", lines, ..Listing::default() })
            }
            Kind::Command => None,
            Kind::File if !self.mentions.read(cx).has_files() => None,
            Kind::File | Kind::Skill => Some(self.mentions.read(cx).listing(token, cx)),
        }
    }

    /// Moves the mark. Without a list, or with one of no lines, the key is the field's.
    fn mark(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(listing) = self.listing(cx).filter(|listing| !listing.lines.is_empty()) {
            cx.stop_propagation();
            self.palette.step(by, &listing.lines);
            cx.notify();
        }
    }

    pub(crate) fn point(&mut self, line: &Pick, at: usize, cx: &mut Context<Self>) {
        if self.palette.point(line, at) {
            cx.notify();
        }
    }

    /// The marked line, when a key that takes it was pressed. The key goes no further while the lines answer what was typed before,
    /// and takes its line once they answer this. One that ends what is `composed` belongs to the input method.
    fn marked(&mut self, composed: bool, cx: &mut Context<Self>) -> Option<Pick> {
        let listing = self.listing(cx)?;
        let line = self.palette.marked(&listing.lines);
        if line.is_some() || listing.waits {
            cx.stop_propagation();
        }
        if composed {
            return None;
        }
        if listing.waits {
            self.palette.owe();
            cx.notify();
            return None;
        }
        line.map(|line| line.pick.clone())
    }

    fn enter(&mut self, enter: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        let ends = !self.in_form && ends_a_take(enter.shift, enter.secondary, self.input.read(cx).is_composing());
        if ends && Dictation::shared(cx).update(cx, Dictation::enter) {
            return cx.stop_propagation();
        }
        if enter.shift || enter.secondary {
            return;
        }
        if let Some(pick) = self.marked(self.palette.ends_a_composition(), cx) {
            self.take(pick, window, cx);
        }
    }

    /// Tab writes a command out, and takes any other line as Enter does.
    fn tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let composing = self.input.read(cx).is_composing();
        // The line that adds the folder to the projects is not marked by itself. Tab goes to it, and not out of the field.
        let unmarked = |listing: &Listing| !listing.waits && self.palette.marked(&listing.lines).is_none();
        if !composing && self.listing(cx).is_some_and(|listing| unmarked(&listing)) {
            return self.mark(1, cx);
        }
        match self.marked(composing, cx) {
            Some(Pick::Command(command)) => self.write_command(command, window, cx),
            Some(pick) => self.take(pick, window, cx),
            None => {}
        }
    }

    pub(crate) fn take(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        match pick {
            Pick::Command(command) => return self.run(command, window, cx),
            Pick::File(path) => self.write_mention(mentions::file_mention(&path), window, cx),
            Pick::Skill(name) => self.write_mention(name, window, cx),
            Pick::Place(place) => cx.emit(ComposerEvent::Place(place)),
            Pick::Folder => cx.emit(ComposerEvent::PickFolder),
        }
        self.palette.put_away();
        self.focus(window, cx);
        cx.notify();
    }

    /// Writes `words` where the sign and what was typed after it stand, and goes on after a space.
    fn write_mention(&mut self, words: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self.palette.token().map(|token| token.range.clone()) else { return };
        self.input.update(cx, |state, cx| {
            // A click may come while a syllable is composed. It stays as it is, and is a part of what was typed.
            if state.is_composing() {
                state.unmark_text(window, cx);
            }
            let spaced = state.value().get(range.end..).is_some_and(|after| after.starts_with(' '));
            let end = range.start + words.len() + 1;
            state.set_selected_range(range, cx);
            state.replace(if spaced { words } else { words + " " }, window, cx);
            state.set_selected_range(end..end, cx);
        });
    }

    /// The session or the project whose files and skills are offered.
    pub fn set_work(&mut self, core: Option<&Core>, thread: Option<&String>, project: Option<&str>, cx: &mut Context<Self>) {
        self.cache.update(cx, |line, cx| line.set_work(core, thread, cx));
        self.size.update(cx, |size, _| size.set_core(core));
        self.start.update(cx, |line, _| line.set_core(core));
        self.folder_choice.update(cx, |choice, cx| choice.set(core, project.filter(|_| thread.is_none() && !self.in_form), cx));
        if !self.in_form {
            self.folder_card.update(cx, |card, cx| card.set(core, thread.map(String::as_str), project, cx));
        }
        if self.mentions.update(cx, |mentions, _| mentions.set_work(core, thread, project)) {
            self.palette.unmark();
            self.follow_list(cx);
        }
    }

    pub fn folder_card(&self) -> &Entity<FolderCard> {
        &self.folder_card
    }

    pub(crate) fn send_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().to_string();
        if let EnterOutcome::Send(prompt) = on_enter(false, false, false, &text, !self.attachments.is_empty(), self.blocked.is_none()) {
            self.send(prompt, window, cx);
        }
    }

    /// Puts a prompt that was not taken, or that the core gives back, into the field, above what has been typed since.
    pub fn take_back(&mut self, prompt: Prompt, window: &mut Window, cx: &mut Context<Self>) {
        if !prompt.is_empty() {
            self.coming_back.push(prompt);
            self.put_back(window, cx);
        }
    }

    /// Not while a syllable is composed: the input method would write it once more behind the new text.
    fn put_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.coming_back.is_empty() || self.input.update(cx, |state, cx| state.marked_text_range(window, cx)).is_some() {
            return;
        }
        let here = Prompt { text: self.text(cx), attachments: std::mem::take(&mut self.attachments), lost: false };
        let typed = !here.text.is_empty();
        let back = std::mem::take(&mut self.coming_back).into_iter().rev().fold(here, |later, prompt| prompt.before(later));
        self.attachments = back.attachments;
        let excess = attachments::excess(&self.attachments).map(|refusal| refusal.text(&cx.global::<I18n>().0));
        let told: Vec<String> = back.lost.then(|| t(cx, attachments::LOST).to_string()).into_iter().chain(excess).collect();
        self.refusal = (!told.is_empty()).then(|| told.join(" ").into());
        self.input.update(cx, |state, cx| {
            // Two edits that undo takes back, unlike `set_value`; the second leaves the cursor at the end and in view.
            if typed {
                state.replace_all("", window, cx);
            }
            state.insert(back.text, window, cx);
        });
        cx.emit(ComposerEvent::Edited);
        cx.notify();
    }

    /// Puts the prompts back that a composition held up, once nothing is composed any more. An input method may take away what it
    /// composed just before it writes it, and the prompt shall stand above that: it waits a moment for it.
    fn put_back_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.coming_back.is_empty() && self.spoken.is_empty() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
            let _ = this.update_in(cx, |composer, window, cx| {
                composer.put_back(window, cx);
                composer.put_spoken(window, cx);
            });
        })
        .detach();
    }

    /// Writes what somebody has said at the cursor, and leaves the keys where they are.
    pub fn take_spoken(&mut self, words: String, window: &mut Window, cx: &mut Context<Self>) {
        self.spoken.push(words);
        self.put_spoken(window, cx);
    }

    /// Not while a syllable is composed either, and not between two of them: they are one word. What is selected stays.
    fn put_spoken(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.spoken.is_empty() || self.input.read(cx).is_composing() {
            return;
        }
        for words in std::mem::take(&mut self.spoken) {
            self.input.update(cx, |state, cx| {
                let (at, text) = (state.cursor(), state.value());
                let (before, after) = text.split_at(at);
                let words = dictation::spaced(before, &words, after);
                // What is typed next goes on right behind the words.
                let end = at + words.trim_end().len();
                state.set_selected_range(at..at, cx);
                state.replace(words, window, cx);
                state.set_selected_range(end..end, cx);
            });
        }
        self.text_changed(cx);
    }

    /// Reads files away from the thread that draws, then attaches them or writes their paths into the text.
    pub fn take_files(&mut self, paths: Vec<std::path::PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked.is_some() || paths.is_empty() {
            return;
        }
        let reading = cx.background_spawn(async move { paths.iter().map(|path| attachments::read(path)).collect::<Vec<_>>() });
        cx.spawn_in(window, async move |this, cx| {
            let taken = reading.await;
            let _ = this.update_in(cx, |composer, window, cx| composer.put(taken, window, cx));
        })
        .detach();
    }

    /// Adds what was read; what does not go says why. The paths of many files are a long text like any other.
    pub fn put(&mut self, taken: Vec<Result<Taken, Refusal>>, window: &mut Window, cx: &mut Context<Self>) {
        let (mut paths, mut refused) = (Vec::new(), None);
        for taken in taken {
            match taken {
                Ok(Taken::Attached(attachment)) => refused = self.attach(attachment, cx).err().or(refused),
                Ok(Taken::Path(path)) => paths.push(path),
                Err(refusal) => refused = Some(refusal),
            }
        }
        if let Some(long) = attachments::long_text(&attachments::lines_of(&paths)) {
            refused = self.attach(long, cx).err().or(refused);
            paths.clear();
        }
        self.refusal = refused.map(|refusal| refusal.text(&cx.global::<I18n>().0).into());
        if !paths.is_empty() {
            let paths: Vec<_> = paths.iter().map(|path| attachments::written(path)).collect();
            self.input.update(cx, |state, cx| {
                let before = &state.value()[..state.cursor()];
                let gap = if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " };
                state.insert(format!("{gap}{} ", paths.join(" ")), window, cx);
            });
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn attach(&mut self, attachment: Attachment, cx: &mut Context<Self>) -> Result<(), Refusal> {
        attachments::admit(&self.attachments, &attachment)?;
        self.attachments.push(attachment);
        cx.emit(ComposerEvent::Edited);
        Ok(())
    }

    fn text_changed(&mut self, cx: &mut Context<Self>) {
        self.not_run = None;
        cx.emit(ComposerEvent::Edited);
        cx.notify();
    }

    /// Files, a picture and a long text on the clipboard are attached. Other text goes into the field, also where a program put a
    /// picture of it beside it: not by the field's own paste, which scrolls by the height from before it and leaves the cursor
    /// out of view.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard().filter(|_| self.blocked.is_none()) else { return };
        cx.stop_propagation();
        let (mut files, mut picture) = (Vec::new(), None);
        for entry in item.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => files.extend(paths.paths().iter().cloned()),
                ClipboardEntry::Image(image) => picture = Some(image.bytes.clone()),
                ClipboardEntry::String(_) => {}
            }
        }
        let text = item.text().filter(|text| !text.trim().is_empty());
        match (text, picture) {
            _ if !files.is_empty() => self.take_files(files, window, cx),
            (Some(text), _) => match attachments::long_text(&text) {
                Some(long) => self.put(vec![Ok(Taken::Attached(long))], window, cx),
                None => {
                    self.input.update(cx, |input, cx| input.replace(attachments::one_line_end(&text), window, cx));
                    self.text_changed(cx);
                }
            },
            (None, Some(bytes)) => {
                let name = t(cx, "Pasted image");
                let reading = cx.background_spawn(async move { attachments::pasted(bytes, name).map(Taken::Attached) });
                cx.spawn_in(window, async move |this, cx| {
                    let taken = reading.await;
                    let _ = this.update_in(cx, |composer, window, cx| composer.put(vec![taken], window, cx));
                })
                .detach();
            }
            (None, None) => {}
        }
    }

    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some(t(cx, "Attach files")) };
        let picked = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update_in(cx, |composer, window, cx| composer.take_files(paths, window, cx));
            }
        })
        .detach();
    }

    /// Puts a pasted text into the field after all.
    fn edit_text(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.attachments[index].editable() {
            self.detach(index, cx);
            self.input.update(cx, |state, cx| state.insert(text.to_string(), window, cx));
            self.focus(window, cx);
        }
    }

    fn detach(&mut self, index: usize, cx: &mut Context<Self>) {
        self.attachments.remove(index);
        self.refusal = None;
        cx.emit(ComposerEvent::Edited);
        cx.notify();
    }

    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Names files at the cursor, as the list after "@" writes them.
    pub fn write_files<'a>(&mut self, paths: impl Iterator<Item = &'a str>, window: &mut Window, cx: &mut Context<Self>) {
        let words = paths.map(|path| mentions::file_mention(path) + " ").collect::<String>();
        self.write(&words, |before| if before.is_empty() || before.ends_with(char::is_whitespace) { "" } else { " " }, window, cx);
    }

    /// Writes lines at the cursor that stand by themselves, and goes on below them.
    pub fn write_lines(&mut self, lines: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ahead = |before: &str| match before {
            "" => "",
            before if before.ends_with("\n\n") => "",
            before if before.ends_with('\n') => "\n",
            _ => "\n\n",
        };
        self.write(&format!("{}\n\n", lines.trim_end()), ahead, window, cx);
    }

    /// The same behind all that stands in the field.
    pub fn add_lines(&mut self, lines: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| {
            if state.is_composing() {
                state.unmark_text(window, cx);
            }
            let end = state.value().len();
            state.set_selected_range(end..end, cx);
        });
        self.write_lines(lines, window, cx);
    }

    /// Writes `words` at the cursor, or where text is selected behind it, after what `ahead` puts between them and the text before.
    fn write(&mut self, words: &str, ahead: impl Fn(&str) -> &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| {
            if state.is_composing() {
                state.unmark_text(window, cx);
            }
            let at = state.selected_range().end;
            let words = format!("{}{words}", ahead(state.value().get(..at).unwrap_or_default()));
            let end = at + words.len();
            state.set_selected_range(at..at, cx);
            state.replace(words, window, cx);
            state.set_selected_range(end..end, cx);
        });
        self.text_changed(cx);
    }

    pub fn set_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| state.set_value(text, window, cx));
        cx.emit(ComposerEvent::Edited);
    }

    /// All that is in the field and has not been sent.
    pub fn unsent(&self, cx: &App) -> Prompt {
        let here = Prompt { text: self.text(cx), attachments: self.attachments.clone(), lost: false };
        self.coming_back.iter().rev().cloned().fold(here, |later, prompt| prompt.before(later))
    }

    /// Nothing typed, nothing attached and nothing on its way back.
    pub fn is_empty(&self, cx: &App) -> bool {
        self.attachments.is_empty() && self.coming_back.is_empty() && self.input.read(cx).value().trim().is_empty()
    }

    /// Where the task works, or the automation.
    pub fn place(&self) -> Option<&Place> {
        self.place.as_ref()
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |state, cx| state.focus(window, cx));
    }

    /// The model and effort beside the send button.
    pub fn picker(&self) -> &Entity<ModelPicker> {
        &self.picker
    }

    /// The goal of the session, over the field.
    pub fn goal(&self) -> &Entity<GoalStrip> {
        &self.goal
    }

    /// Whether the new task gets a folder of its own.
    pub fn folder_choice(&self) -> &Entity<FolderChoice> {
        &self.folder_choice
    }

    /// The folder that the session has for itself.
    pub fn set_own_folder(&mut self, task: Option<(String, Own)>, cx: &mut Context<Self>) {
        self.folder_chip.update(cx, |chip, cx| chip.set(task, cx));
    }

    /// How far the agent is with its steps, over the field.
    pub fn steps(&self) -> &Entity<StepsStrip> {
        &self.steps
    }

    /// The line that says when the core goes on by itself.
    pub fn wait(&self) -> &Entity<WaitStrip> {
        &self.wait
    }

    /// The runs of ultracode over the field.
    pub fn runs(&self) -> &Entity<RunStrip> {
        &self.runs
    }

    pub fn set_blocked(&mut self, blocked: Option<SharedString>, cx: &mut Context<Self>) {
        self.picker.update(cx, |picker, cx| picker.set_enabled(blocked.is_none(), cx));
        self.size.update(cx, |size, cx| size.set_enabled(blocked.is_none(), cx));
        if self.blocked != blocked {
            self.blocked = blocked;
            self.follow_list(cx);
        }
    }

    pub fn set_draft(&mut self, draft: bool, cx: &mut Context<Self>) {
        if self.draft != draft {
            self.draft = draft;
            cx.notify();
        }
    }

    /// Where the task works, and the projects that a new one is offered.
    pub fn set_place(&mut self, place: Option<Place>, recent: Rc<Vec<String>>, cx: &mut Context<Self>) {
        if self.place != place || self.recent != recent {
            (self.place, self.recent) = (place, recent);
            cx.notify();
        }
    }

    pub fn set_running(&mut self, running: Option<Running>, cx: &mut Context<Self>) {
        if self.running != running {
            self.running = running;
            cx.notify();
        }
    }

    /// Whether the task that the first prompt went to is still being started. A folder on a slow disk can hold that up for long.
    /// `stops`: the person does not want it any more, and it ends as soon as it can.
    pub fn set_starting(&mut self, starting: bool, stops: bool, cx: &mut Context<Self>) {
        if (self.starting, self.stops) != (starting, stops) {
            (self.starting, self.stops) = (starting, stops);
            cx.notify();
        }
    }

    /// `chosen`: the size of the context from the next turn on. The picker has its route and its models already.
    pub fn set_context(&mut self, context: Option<ContextUse>, chosen: Option<i64>, cache: Option<CacheStatus>, cx: &mut Context<Self>) {
        let picker = self.picker.read(cx);
        let (route, model) = (picker.route().cloned(), picker.in_use().cloned());
        self.size.update(cx, |size, cx| size.set(context, chosen, model, cx));
        self.plan.update(cx, |plan, cx| match &route {
            Some(route) => plan.set(route.provider.as_deref(), &route.model, cx),
            None => plan.set(None, "", cx),
        });
        self.follow_start(cx);
        let was_known = self.cache.read(cx).is_known();
        let known = cache.is_some();
        self.cache.update(cx, |line, cx| line.set(cache, context.map_or(0, |context| context.used), cx));
        if self.context != context || known != was_known {
            self.context = context;
            cx.notify();
        }
    }

    /// What the task would begin with here. One that is being started has its own figure soon.
    fn follow_start(&mut self, cx: &mut Context<Self>) {
        let route = self.picker.read(cx).route();
        let model = route.and_then(|route| Some((route.provider.clone()?, route.model.clone())));
        let place = self.place.as_ref().filter(|_| self.draft && !self.in_form && !self.starting);
        let begins = place.map(|place| Begins { folder: place.folder().map(str::to_owned), model, ultracode: self.ultracode });
        self.start.update(cx, |line, cx| line.set(begins, cx));
    }

    /// The person comes back to the conversation, perhaps from what makes it smaller.
    pub fn look_at_start(&mut self, cx: &mut Context<Self>) {
        self.start.update(cx, |line, cx| line.look(cx));
    }

    fn show_context(&mut self, open: bool, cx: &mut Context<Self>) {
        self.context_open = open;
        if open {
            self.look_at_start(cx);
        }
        self.size.update(cx, |size, cx| size.fold(cx));
        self.cache.update(cx, |line, cx| if open { line.open(cx) } else { line.close() });
        self.plan.update(cx, |plan, cx| if open { plan.open(cx) } else { plan.close() });
        cx.notify();
    }

    pub fn set_ultracode(&mut self, ultracode: Option<bool>, cx: &mut Context<Self>) {
        if self.ultracode != ultracode {
            self.ultracode = ultracode;
            self.follow_start(cx);
            cx.notify();
        }
    }

    pub fn set_queued(&mut self, queued: Vec<Queued>, cx: &mut Context<Self>) {
        if self.queued != queued {
            self.queued = queued;
            cx.notify();
        }
    }

    /// The prompts that the agent gets at its next step, a line each, above the field they can be taken back into. One whose provider takes none
    /// while it works gets them when it has finished.
    fn queue(&self, app: &AppTheme, cx: &mut Context<Self>) -> Vec<Stateful<Div>> {
        let (title, edit) = (t(cx, "Delivered next"), t(cx, "Edit"));
        let rows = self.queued.iter().enumerate().map(|(index, queued)| {
            let (id, edit) = (queued.id.clone(), edit.clone());
            let line = queued.text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim().to_owned();
            h_flex()
                .id(("queued", index))
                .w_full()
                .h(px(28.))
                .gap(px(8.))
                .pl(px(8.))
                .text_size(app.font_meta)
                .text_color(app.text_muted)
                .child(div().flex_none().child(title.clone()))
                .child(div().min_w_0().flex_1().truncate().text_color(app.text_soft).child(line))
                .child(
                    div()
                        .id("unqueue")
                        .size(px(24.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(app.radius_md)
                        .cursor_pointer()
                        .hover(|style| style.bg(app.hover))
                        .child(Icon::new(gpui_kit::assets::IconName::Pencil).size(px(14.)).text_color(app.icon_muted))
                        .tooltip(move |window, cx| Tooltip::new(edit.clone()).build(window, cx))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ComposerEvent::Unqueue(id.clone())))),
                )
        });
        rows.collect()
    }

    /// How full the context is, as a bar and a figure, with a mark while a limit of the provider is nearly used up. It opens the tokens,
    /// what is left at the provider, and the button that compacts: to compact loses what was said for a summary of it, so it takes
    /// two presses.
    fn context_button(&self, narrow: bool, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let context = self.context?;
        let percent = context.percent();
        let ink = context_ink(&context, app);
        let label = strings::t_with(cx, "Context {{value0}}% used", &[("value0", Arg::Int(percent))]);
        let warning = self.plan.read(cx).warning(cx);
        let label = warning.as_ref().map_or(label.clone(), |warning| format!("{label}\n{warning}").into());
        let bar = div().w(px(24.)).flex_none().child(widgets::bar(percent as f64, px(4.), ink, app.border_muted));
        let trigger = Button::new("context").ghost().h(px(28.)).px(px(8.)).tooltip(label).child(
            h_flex()
                .gap(px(6.))
                .text_size(app.font_meta)
                .text_color(ink)
                .children((!narrow).then_some(bar))
                .child(format!("{percent}%"))
                .children(warning.map(|_| div().size(px(6.)).flex_none().rounded_full().bg(app.warning))),
        );
        let popover = Popover::new("context-popover")
            .anchor(Anchor::BottomRight)
            .open(self.context_open)
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| this.show_context(*open, cx)));
        if !self.context_open {
            return Some(popover);
        }
        let compacts = self.running.as_ref().is_some_and(|running| running.activity.compacts());
        let enabled = self.blocked.is_none() && !compacts;
        let does = if compacts { "Compacting conversation" } else { "Compact context" };
        let compact = widgets::action("compact", t(cx, does), Look::Plain, enabled, app).when(enabled, |button| {
            button.on_click(cx.listener(|this, _, _, cx| {
                this.show_context(false, cx);
                cx.emit(ComposerEvent::Compact);
            }))
        });
        let rule = || div().w_full().h(px(1.)).bg(app.border_muted);
        let (cache, plan) = (self.cache.read(cx).is_known(), self.plan.read(cx).is_shown(cx));
        let parts = v_flex()
            .w_full()
            .gap(px(10.))
            .child(self.size.clone())
            .when(cache, |list| list.child(self.cache.clone()))
            .when(plan, |list| list.child(rule()).child(self.plan.clone()))
            .when(cache || plan, |list| list.child(rule()))
            .child(h_flex().w_full().justify_end().child(compact));
        // In a low window it goes on out of sight, and is scrolled.
        let highest = (window.viewport_size().height - px(130.)).max(px(200.));
        Some(popover.child(div().id("context-parts").w(px(260.)).max_h(highest).overflow_y_scroll().p(px(4.)).child(parts)))
    }

    /// The same place before the conversation has begun: the tokens that it would begin with. It opens what they are made of.
    fn start_button(&self, narrow: bool, app: &AppTheme, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let start = self.start.read(cx).known().filter(|_| self.context.is_none())?;
        let (tokens, ink) = (short_tokens(start.tokens), start_ink(start, app));
        let bar = start.percent().filter(|_| !narrow);
        let bar = bar.map(|percent| div().w(px(24.)).flex_none().child(widgets::bar(percent as f64, px(4.), ink, app.border_muted)));
        let label = strings::t_with(cx, STARTS_WITH, &[("tokens", Arg::Str(&tokens))]);
        let trigger = Button::new("start").ghost().h(px(28.)).px(px(8.)).tooltip(label);
        let trigger = trigger.child(h_flex().gap(px(6.)).text_size(app.font_meta).text_color(ink).children(bar).child(tokens));
        let popover = Popover::new("start-popover")
            .anchor(Anchor::BottomRight)
            .open(self.context_open)
            .trigger(trigger)
            .on_open_change(cx.listener(|this, open: &bool, _, cx| this.show_context(*open, cx)));
        if !self.context_open {
            return Some(popover);
        }
        let plan = self.plan.read(cx).is_shown(cx);
        let rule = div().w_full().h(px(1.)).bg(app.border_muted);
        let parts = v_flex().w_full().gap(px(10.)).child(self.start.clone()).when(plan, |list| list.child(rule).child(self.plan.clone()));
        // In a low window it goes on out of sight, and is scrolled.
        let highest = (window.viewport_size().height - px(130.)).max(px(200.));
        Some(popover.child(div().id("start-parts").w(px(300.)).max_h(highest).overflow_y_scroll().p(px(4.)).child(parts)))
    }

    /// Not while the task is being started: the core has been told already how it starts.
    fn can_switch_ultracode(&self) -> bool {
        self.ultracode.is_some() && self.blocked.is_none() && !self.starting
    }

    /// The plus sign. In a form it attaches files, and there is nothing else to add; over a conversation its menu has the goal, too.
    fn adder(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        // The Kit's button takes more room for itself where the text is larger, and the sign keeps its own.
        let icon = Icon::new(IconName::Plus).size(px(16.)).flex_none().text_color(app.icon_muted);
        let button = Button::new("attach").ghost().size(px(28.)).p(px(0.)).flex_none().disabled(self.blocked.is_some()).child(icon);
        if self.in_form {
            let button = button.accessibility_label(t(cx, "Attach files")).tooltip(t(cx, "Attach files"));
            return button.on_click(cx.listener(|this, _, window, cx| this.pick_files(window, cx))).into_any_element();
        }
        let composer = cx.entity().downgrade();
        let button = button.accessibility_label(t(cx, "Add files or a goal")).tooltip(t(cx, "Add files or a goal"));
        let menu = button.dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, cx| {
            let item = |label: &str, icon: Icon, act: fn(&mut Composer, &mut Window, &mut Context<Composer>), cx: &App| {
                let composer = composer.clone();
                PopupMenuItem::new(t(cx, label)).icon(icon).on_click(move |_, window, cx| {
                    let _ = composer.update(cx, |composer, cx| act(composer, window, cx));
                })
            };
            let has_goal = composer.upgrade().is_some_and(|composer| composer.read(cx).goal.read(cx).has_goal());
            let files = item("Attach files", Icon::new(IconName::File), Composer::pick_files, cx);
            let goal = if has_goal { "Edit goal" } else { "Set a goal" };
            let goal = item(goal, Icon::new(gpui_kit::assets::IconName::Goal), |this, window, cx| this.give(Command::Goal, false, window, cx), cx);
            menu.item(files).item(goal)
        });
        menu.into_any_element()
    }

    /// The switch for ultracode, beside the model.
    fn ultracode_button(&self, narrow: bool, app: &AppTheme, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let on = self.ultracode?;
        let ink = if on { app.accent_ink } else { app.text_muted };
        let words = h_flex()
            .gap(px(6.))
            .text_size(app.font_ui)
            .text_color(ink)
            .child(Icon::new(gpui_kit::assets::IconName::Network).size(px(14.)).flex_none().text_color(ink))
            .when(!narrow, |words| words.child(t(cx, "Ultracode")));
        // A line each. Beside the picture alone, the first says what it is.
        let lines = [narrow.then_some("Ultracode"), Some("Uses many more tokens."), self.running.is_some().then_some("A change counts from the next turn.")];
        let about = SharedString::from(lines.into_iter().flatten().map(|line| t(cx, line).to_string()).collect::<Vec<_>>().join("\n"));
        let button = Button::new("ultracode")
            .ghost()
            .h(px(28.))
            .px(px(8.))
            .toggled(on)
            .accessibility_label(t(cx, "Ultracode"))
            .disabled(!self.can_switch_ultracode())
            .when(on, |button| button.bg(app.chip_bg))
            .child(words)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::Ultracode)));
        let tooltip = move |window: &mut Window, cx: &mut App| Tooltip::new(about.clone()).max_w(px(320.)).build(window, cx);
        Some(div().id("about-ultracode").flex_none().child(button).tooltip(tooltip))
    }

    /// Notes how wide the row is that this is a child of. Where the names do not fit beside each other, the pictures stand alone.
    fn measure_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (drawn, composer) = (self.row_width, cx.entity().downgrade());
        canvas(
            move |bounds, _, cx| {
                if bounds.size.width != drawn {
                    cx.defer(move |cx| {
                        let _ = composer.update(cx, |composer, cx| {
                            composer.row_width = bounds.size.width;
                            cx.notify();
                        });
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// What is attached: a picture as itself, a document by its name, each with a button that takes it off.
    fn attached(&self, app: &AppTheme, cx: &mut Context<Self>) -> Option<Div> {
        let tiles = self.attachments.iter().enumerate().map(|(index, attachment)| {
            let name = attachments::label(&attachment.name, &cx.global::<I18n>().0);
            let label = strings::t_with(cx, "Remove {{name}}", &[("name", Arg::Str(&name))]);
            let edit = attachment.editable().is_some().then(|| t(cx, "Edit pasted text"));
            let remove = div()
                .id(("detach", index))
                .absolute()
                .top(px(-6.))
                .right(px(-6.))
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(app.text)
                .cursor_pointer()
                .child(Icon::new(IconName::Close).size(px(12.)).text_color(app.sheet))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.detach(index, cx)));
            let tile = div().id(("attachment", index)).child(tile(&name, picture_of(attachment), px(56.), app)).when_some(edit, |tile, edit| {
                tile.cursor_pointer()
                    .tooltip(move |window, cx| Tooltip::new(edit.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| this.edit_text(index, window, cx)))
            });
            div().relative().flex_none().child(tile).child(remove)
        });
        let tiles: Vec<_> = tiles.collect();
        (!tiles.is_empty()).then(|| h_flex().w_full().flex_wrap().gap(px(10.)).px(px(16.)).pt(px(14.)).children(tiles))
    }

    /// What the running turn is doing, or that the task is being started, beside the project chip. The mark's steps draw the time
    /// anew; a turn that waits for the person stands still.
    fn status(&self, app: &AppTheme, cx: &App) -> Option<Div> {
        let running = self.running.as_ref();
        if self.blocked.is_some() || (running.is_none() && !self.starting) {
            return None;
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let now = i64::try_from(now.as_millis()).unwrap_or(i64::MAX);
        let starting = match self.folder_choice.read(cx).is_own(cx) {
            _ if self.stops => "Stopping…",
            true => "Making the folder of the task…",
            false => "Starting session",
        };
        let (phrase, time) = running.map_or_else(|| (t(cx, starting).to_string(), None), |running| running.line(&cx.global::<I18n>().0, now));
        let line = widgets::facts([fact(phrase).gives_way()].into_iter().chain(time.map(fact)));
        let mark = if running.is_some_and(|running| running.waits_for.is_some() && !running.stopping) {
            Icon::new(IconName::TriangleAlert).size(px(12.)).text_color(app.status_needs_you).into_any_element()
        } else {
            WorkingMark::new(app.status_running).with_size(Size::XSmall).into_any_element()
        };
        Some(h_flex().min_w_0().gap(px(6.)).text_size(app.font_meta).text_color(app.text_muted).child(mark).child(line))
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let nothing = self.is_empty(cx);
        let can_send = self.blocked.is_none() && !nothing;
        let stops = self.running.as_ref().filter(|_| self.blocked.is_none() && nothing);
        let can_stop = stops.is_some_and(|running| !running.stopping);
        let (mark, label) = if stops.is_some() {
            (div().size(px(10.)).rounded(px(2.)).bg(app.sheet).into_any_element(), t(cx, "Stop"))
        } else {
            (Icon::new(IconName::ArrowUp).size(px(16.)).text_color(app.sheet).into_any_element(), t(cx, "Send"))
        };
        let send = div()
            .id("send")
            .size(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(app.text)
            .child(mark)
            .map(|button| {
                if can_send || can_stop {
                    button.cursor_pointer().hover(|style| style.opacity(0.8)).on_click(cx.listener(move |this, _, window, cx| {
                        if can_stop {
                            this.stop(cx);
                        } else {
                            this.send_typed(window, cx);
                        }
                    }))
                } else {
                    button.opacity(0.6)
                }
            })
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx));
        let attach = self.adder(&app, cx);
        let dictate = self.dictation.clone().filter(|_| Dictation::is_on(cx));
        let picker = self.picker.read(cx);
        let beside = if picker.offers_daybreak() { DAYBREAK } else { picker.program().map_or(0., |_| PROGRAM) };
        let narrow = self.row_width < px(NARROW + beside) + if dictate.is_some() { dictation::LEAST } else { px(0.) };
        self.picker.update(cx, |picker, cx| picker.set_narrow(narrow, cx));
        // Left of the figure of the context: it grows into the room between when somebody speaks, and nothing in the row moves.
        let heard = dictate.as_ref().and_then(|control| {
            control.update(cx, |control, cx| {
                control.set(narrow, self.blocked.is_some(), cx);
                control.line(cx)
            })
        });
        let card = v_flex()
            .w_full()
            .rounded(app.radius_sheet)
            .bg(app.composer_surface)
            .border_1()
            .border_color(app.border_muted)
            .shadow(vec![BoxShadow {
                color: hsla(0., 0., 0., 0.16),
                offset: point(px(0.), px(12.)),
                blur_radius: px(24.),
                spread_radius: px(-4.),
                inset: false,
            }])
            .children(self.attached(&app, cx))
            .child(
                div()
                    .w_full()
                    .capture_action(cx.listener(Self::paste))
                    .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.mark(-1, cx)))
                    .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.mark(1, cx)))
                    .capture_action(cx.listener(Self::enter))
                    .capture_action(cx.listener(|this, _: &IndentInline, window, cx| this.tab(window, cx)))
                    .capture_key_down(cx.listener(|this, _, _, _| this.palette.pressed()))
                    .px(px(16.))
                    .pt(px(10.))
                    .pb(px(2.))
                    .min_h(px(44.))
                    .text_size(app.font_reply)
                    .line_height(app.line_body)
                    .child(
                        Textarea::new(&self.input)
                            .appearance(false)
                            .bordered(false)
                            .disabled(self.blocked.is_some())
                            .token(|_, _, _| typed::hidden())
                            .text_size(app.font_reply)
                            .line_height(app.line_body),
                    ),
            )
            .child(
                h_flex()
                    .relative()
                    .w_full()
                    .h(px(44.))
                    .px(px(8.))
                    .gap(px(4.))
                    .child(self.measure_row(cx))
                    .child(attach)
                    .child(
                        h_flex()
                            .min_w_0()
                            .when(dictate.is_none(), |names| names.flex_1())
                            .child(self.picker.clone())
                            .children(self.ultracode_button(narrow, &app, cx)),
                    )
                    .children(dictate.map(|dictate| h_flex().flex_1().min_w(dictation::LEAST).justify_end().child(dictate)))
                    .children(self.context_button(narrow, &app, window, cx))
                    .children(self.start_button(narrow, &app, window, cx))
                    .children((!self.in_form).then_some(send)),
            );
        let queue = self.queue(&app, cx);
        let list = self.listing(cx).map(|listing| {
            self.palette.drawn(&listing);
            self.palette.draw(&listing, &app, cx)
        });
        let card = div().relative().w_full().child(self.palette.measure()).children(list).child(card);
        let chip = project::chip(&cx.entity(), self.place.as_ref(), &self.recent, self.draft, &app, cx);
        // The runs of an automation work in the folder that it names.
        let own = (!self.in_form).then(|| [self.folder_choice.clone().into_any_element(), self.folder_chip.clone().into_any_element()]);
        let place = h_flex().min_w_0().child(div().min_w_0().child(chip)).children(own.into_iter().flatten());
        let band = h_flex().h(px(46.)).items_center().justify_between().gap(px(12.)).child(place);
        let escape = cx.listener(|this, event: &KeyDownEvent, _, cx| {
            if event.keystroke.key != "escape" || event.keystroke.modifiers.modified() {
                return;
            }
            // The list goes first: whoever puts it away does not mean the turn. Nor does whoever has just said something wrong.
            if this.listing(cx).is_none() {
                if this.in_form || !Dictation::shared(cx).update(cx, Dictation::escape) {
                    this.stop(cx);
                }
            } else {
                this.palette.put_away();
                this.follow_list(cx);
            }
        });
        v_flex()
            .w_full()
            .on_key_down(escape)
            .child(band.children(self.status(&app, cx).map(|status| status.pr(px(8.)))))
            // As the line of the turn: while the connection is down nobody knows how they stand.
            .children(self.blocked.is_none().then(|| self.runs.clone()))
            .child(self.goal.clone())
            .children(self.blocked.is_none().then(|| self.steps.clone()))
            .children(self.blocked.is_none().then(|| self.wait.clone()))
            .children(queue)
            .child(card)
            .child(h_flex().min_h(px(12.)).px(px(16.)).py(px(6.)).text_size(app.font_meta).text_color(app.text_muted).map(|line| {
                // It goes on in a second line where the window is narrow.
                let words = |words: &SharedString| div().min_w_0().child(words.clone());
                match (&self.blocked, self.not_run.as_ref().or(self.refusal.as_ref())) {
                    (Some(reason), _) => line.child(words(reason)),
                    (None, Some(refusal)) => line.text_color(app.danger).child(words(refusal)),
                    (None, None) => line.children(heard),
                }
            }))
    }
}

/// Below this width the row under the field keeps its room for the model's name: the switches show their pictures alone, and the
/// context its figure. The switch for Daybreak needs this much more, and the name of a program of Anthropic's the last.
const NARROW: f32 = 520.;
const DAYBREAK: f32 = 120.;
/// The field is 800 wide at most, and with the microphone in its row this is the largest that fits there.
const PROGRAM: f32 = 180.;

fn picture_of(attachment: &Attachment) -> Option<ImageSource> {
    if let Content::Picture(picture) = &attachment.content { Some(picture.clone().into()) } else { None }
}

/// An attachment as the composer and the transcript show it: its picture in a square of `side`, or its name beside a mark.
pub fn tile(name: &SharedString, picture: Option<ImageSource>, side: Pixels, app: &AppTheme) -> AnyElement {
    let frame = h_flex().flex_none().overflow_hidden().rounded(app.radius_lg).border_1().border_color(app.border_muted).bg(app.pressed);
    match picture {
        Some(picture) => {
            // A picture is not cut by the frame's corners: it has its own, inside the border.
            let inner = (app.radius_lg - px(1.)).max(px(0.));
            frame.size(side).child(img(picture).size_full().rounded(inner).object_fit(ObjectFit::Cover)).into_any_element()
        }
        None => frame
            .h(side.min(px(56.)))
            .max_w(px(240.))
            .gap(px(8.))
            .px(px(12.))
            .text_size(app.font_meta)
            .text_color(app.text)
            .child(Icon::new(IconName::File).size(px(16.)).flex_none().text_color(app.icon_muted))
            .child(div().min_w_0().truncate().child(name.clone()))
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the Kit's glob brings GPUI's own `test` attribute, which would shadow Rust's.
    use coy_i18n::{Locale, Strings};
    use coy_presentation::Activity;

    use super::{EnterOutcome, RouteLabel, Running, Wait, ends_a_take, on_enter};

    #[test]
    fn the_buttons_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in [
            "Context usage",
            "Compact context",
            "Compact failed",
            "Compacting conversation",
            "Ultracode",
            "Uses many more tokens.",
            "A change counts from the next turn.",
            "The agent keeps only a summary of the conversation so far. You can still read all of it.",
            "Context {{value0}}% used",
            "Making the folder of the task…",
        ] {
            assert_ne!(ko.t(text), text);
        }
    }

    #[test]
    fn the_status_says_what_the_turn_does_and_for_how_long() {
        let activity = Activity { mode: "requesting".into(), since: 10_000, paused_since: None, quiet: false, retry: None, waits_for: None };
        let running = |activity: Activity| Running { activity, waits_for: None, stopping: false };
        let line = |running: &Running| match running.line(&Strings::new(Locale::En), 75_000) {
            (phrase, Some(time)) => format!("{phrase} | {time}"),
            (phrase, None) => phrase,
        };
        let with = |change: &dyn Fn(&mut Activity)| {
            let mut changed = activity.clone();
            change(&mut changed);
            line(&running(changed))
        };
        assert_eq!(running(activity.clone()).line(&Strings::new(Locale::En), 10_900), ("Thinking".into(), None), "no time under a second");
        assert_eq!(with(&|_| {}), "Thinking | 1m 05s");
        assert_eq!(with(&|a| a.mode = "tool-use".into()), "Working | 1m 05s");
        assert_eq!(with(&|a| (a.mode, a.quiet) = ("responding".into(), true)), "Still thinking | 1m 05s");
        assert_eq!(with(&|a| a.mode = "compacting".into()), "Compacting conversation | 1m 05s");
        assert_eq!(with(&|a| a.mode = "reconnecting".into()), "Thinking | 1m 05s", "the first retry is no news");
        assert_eq!(with(&|a| (a.mode, a.retry) = ("reconnecting".into(), Some("overloaded".into()))), "Provider overloaded… | 1m 05s");
        assert_eq!(with(&|a| (a.mode, a.retry) = ("reconnecting".into(), Some("other".into()))), "Reconnecting… | 1m 05s");
        for (what, line) in [
            ("measurement", "Waiting for the speed optimization of a local model… | 1m 05s"),
            ("maintenance", "Waiting for a local model to be ready… | 1m 05s"),
            ("request", "Waiting for the local model to finish another answer… | 1m 05s"),
            ("load", "Loading model… | 1m 05s"),
        ] {
            assert_eq!(with(&|a| (a.mode, a.waits_for) = ("local-model".into(), Some(what.into()))), line);
        }
        // A wait on the person stops the time, and a stop is said before anything else.
        let waiting = Running { activity: Activity { paused_since: Some(22_000), ..activity }, waits_for: Some(Wait::Approval), stopping: false };
        assert_eq!(line(&waiting), "Waiting for approval | 12s");
        assert_eq!(line(&Running { waits_for: Some(Wait::Answer), ..waiting.clone() }), "Waiting for your answer | 12s");
        assert_eq!(line(&Running { stopping: true, ..waiting }), "Stopping… | 12s");
    }

    #[test]
    fn enter_sends_and_shift_enter_is_a_new_line() {
        assert_eq!(on_enter(false, false, false, "  make the build  ", false, true), EnterOutcome::Send("make the build".into()));
        assert_eq!(on_enter(true, false, false, "line one", false, true), EnterOutcome::Keep);
        assert_eq!(on_enter(true, true, false, "ctrl-shift-enter sends", false, true), EnterOutcome::Send("ctrl-shift-enter sends".into()));
        assert_eq!(on_enter(false, true, false, "ctrl-enter sends", false, true), EnterOutcome::Send("ctrl-enter sends".into()));
    }

    #[test]
    fn enter_never_sends_while_composing_when_empty_or_disconnected() {
        assert_eq!(on_enter(false, false, true, "안녕하세", false, true), EnterOutcome::Keep, "the input method owns an Enter while it composes");
        assert_eq!(on_enter(false, false, false, " \n\t", false, true), EnterOutcome::Keep);
        assert_eq!(on_enter(false, false, false, " ", true, true), EnterOutcome::Send(String::new()), "a picture needs no words");
        assert_eq!(on_enter(false, false, false, "hello", false, false), EnterOutcome::Keep);
        assert_eq!(on_enter(false, false, false, "줄 하나\n줄 둘", false, true), EnterOutcome::Send("줄 하나\n줄 둘".into()));
    }

    #[test]
    fn every_enter_that_would_send_ends_a_take_first() {
        for (shift, secondary, composing) in (0..8).map(|at| (at & 1 > 0, at & 2 > 0, at & 4 > 0)) {
            let sends = matches!(on_enter(shift, secondary, composing, "hello", false, true), EnterOutcome::Send(_));
            assert_eq!(ends_a_take(shift, secondary, composing), sends, "shift {shift}, secondary {secondary}, composing {composing}");
        }
    }

    #[test]
    fn the_route_label_reads_like_mixdogs_footer() {
        let route = RouteLabel::from_value(&serde_json::json!({"provider":"custom-1111","model":"smoke","effort":"high"})).unwrap();
        assert_eq!(route.model, "smoke");
        assert_eq!(route.provider_name(), None);
        assert_eq!(route.effort.as_deref(), Some("high"));
        let named = RouteLabel::from_value(&serde_json::json!({"provider":"anthropic-oauth","model":"claude-opus-5-5"})).unwrap();
        assert_eq!(named.provider_name().as_deref(), Some("anthropic"));
        assert_eq!(named.effort, None);
        assert_eq!(RouteLabel::from_value(&serde_json::json!({"provider":"p"})), None);
    }
}
