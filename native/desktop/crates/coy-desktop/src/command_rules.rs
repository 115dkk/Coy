//! Settings, Commands: the shell that agents run commands with (`command_shell.rs`), and the command permissions (ADR 0031,
//! docs/command-permissions.md): the commands that always run and the ones that never run, what the agent reads when one is forbidden, and a field
//! that says what the lists make of a line. The core judges: the page sends it the lists as they stand here, with the rule that is being written.
//! What a change does to the lists is in `lists.rs`.

use coy_presentation::settings::words as settings_words;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
pub use mixdog_protocol::command_rules::SECTION;
use mixdog_protocol::command_rules::{CommandCheck, CommandList};
use serde_json::{Value, json};

use crate::account::error_text;
use crate::command_shell::ShellGroup;
use crate::connection::Core;
use crate::search_field::{FieldEvent, SearchField};
use crate::settings::follow_agent_section;
use crate::strings::t;
use lists::{Change, Draft, Entry, LISTS, Mark, Rules, after, commands_in, marks, question};

mod draw;
mod lists;
mod saved;
mod trial;

pub(crate) use draw::text_field;
pub use saved::GRANTS_CHANGED;

const UNREAD: &str = "Couldn't load settings.";
const UNSAVED: &str = settings_words::THE_SETTING_COULD_NOT_BE_SAVED;

/// How long a rule stays tinted that somebody was led to.
const TINT: Duration = Duration::from_millis(1600);

impl Core {
    /// The lists as the settings have them. The app feed would tell them too, but a section that is too long for it looks like one that
    /// holds nothing, and the next change would then be saved over all rules.
    pub(crate) async fn command_rules(client: Arc<Client>) -> Result<Rules, ClientError> {
        let mut answer = client.call_raw("config/read", json!({ "keys": [SECTION] }), CallOptions::default()).await?;
        Ok(Rules::read(answer["config"].get_mut(SECTION).map(Value::take)))
    }

    /// Makes the changes to the lists as they are now, and answers what they are then.
    async fn change_command_rules(client: Arc<Client>, changes: Vec<Change>, tried: usize) -> Result<Rules, ClientError> {
        let now = Core::command_rules(client.clone()).await?;
        let next = after(&now, &changes, tried);
        if next != now {
            Core::write_config(client, SECTION, next.value().clone()).await?;
        }
        Ok(next)
    }

    /// `commandRules/check`: what the lists make of a line. It runs nothing.
    pub(crate) async fn check_command(client: &Client, line: String, rules: &Rules) -> Result<CommandCheck, ClientError> {
        let answer = client.call_raw("commandRules/check", json!({ "command": line, "rules": rules.value() }), CallOptions::default()).await?;
        serde_json::from_value(answer).map_err(|error| ClientError::ProtocolViolation(format!("commandRules/check: {error}")))
    }
}

fn number(list: CommandList) -> usize {
    usize::from(list == CommandList::Deny)
}

/// The rule that is being written, in its place in the list.
struct Editor {
    list: CommandList,
    at: usize,
    was: Option<Value>,
    command: Entity<SearchField>,
    /// Only a forbidden command has one.
    message: Option<Entity<TextareaState>>,
    _subscriptions: Vec<Subscription>,
}

/// What the page is to be scrolled to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Editor,
    /// The row of this list that has the keys.
    Row(CommandList),
}

/// What can be taken back: a rule was removed, or several came by one paste.
struct Undo {
    back: Change,
    /// The command that was removed.
    gone: Option<String>,
}

/// What the core said last.
#[derive(Default)]
struct Judged {
    /// Of all rules at once.
    rules: Option<CommandCheck>,
    /// How long the lists were then. The places in an answer for other lists are none of these.
    long: [usize; 2],
    /// Of the line in the field.
    line: Option<CommandCheck>,
}

pub struct CommandRulesPanel {
    core: Option<Core>,
    /// Made when the page is first drawn, where the core goes by it.
    shell: Option<Entity<ShellGroup>>,
    /// Hears when another window, or an agent that sets Coy up, has chosen another one.
    following: Option<Task<()>>,
    /// Moves the page.
    scroll: ScrollHandle,
    /// The lists as the core has them; `None` until they were read.
    held: Option<Rules>,
    /// What the person has changed since and is not saved yet.
    waiting: Vec<Change>,
    /// How many of those a write was begun with that has not said how it ended.
    tried: usize,
    /// The lists with that, as the page shows them.
    page: Rules,
    reading: Option<Task<()>>,
    saving: Option<Task<()>>,
    /// What went wrong, and the core's words for it.
    error: Option<(&'static str, SharedString)>,
    editor: Option<Editor>,
    undo: Vec<Undo>,
    /// The forbidden commands whose preview is open.
    unfolded: Vec<String>,
    /// The keys of a list are on one of its rows, and the arrows move them. Tab goes past the others.
    keys: [FocusHandle; 2],
    row: [usize; 2],
    /// The line that is tried.
    line: Entity<TextareaState>,
    text_open: bool,
    judged: Judged,
    /// The lists with the rule that is being written, as the core is asked about them, and where that rule stands in them.
    drafted: Rules,
    written: Option<(CommandList, usize)>,
    /// What is marked in those, by list.
    marks: [Vec<(usize, Mark)>; 2],
    judging: Option<Task<()>>,
    /// A rule that is to be shown once the lists are here: its list and the command.
    wanted: Option<(CommandList, String)>,
    /// That rule is not on its list any more.
    missing: Option<String>,
    /// It is scrolled to when it is drawn.
    reveal: Option<Spot>,
    /// The list whose row gets the keys when it is drawn: somebody was led to it.
    led: Option<CommandList>,
    tinted: Option<(CommandList, usize, Task<()>)>,
    /// What was allowed for good on approval cards.
    saved: Vec<saved::Saved>,
    saved_task: Option<Task<()>>,
    _subscription: Subscription,
}

impl CommandRulesPanel {
    pub fn new(core: Option<Core>, scroll: ScrollHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // A pasted line may have several lines, as a script in quotes has. Enter alone does nothing here: the answer is there at once.
        let line = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).submit_on_enter(true).placeholder("cd app && npm test"));
        let subscription = cx.subscribe(&line, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.judge(cx);
            }
        });
        let mut panel = CommandRulesPanel {
            core: None,
            shell: None,
            following: None,
            scroll,
            held: None,
            waiting: Vec::new(),
            tried: 0,
            page: Rules::default(),
            reading: None,
            saving: None,
            error: None,
            editor: None,
            undo: Vec::new(),
            unfolded: Vec::new(),
            keys: LISTS.map(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            row: [0; 2],
            line,
            text_open: false,
            judged: Judged::default(),
            drafted: Rules::default(),
            written: None,
            marks: Default::default(),
            judging: None,
            wanted: None,
            missing: None,
            reveal: None,
            led: None,
            tinted: None,
            saved: Vec::new(),
            saved_task: None,
            _subscription: subscription,
        };
        panel.set_core(core, cx);
        panel
    }

    /// What is not saved yet stays, and is saved when a core is there again.
    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        if let Some(shell) = &self.shell {
            shell.update(cx, |shell, cx| shell.set_core(core.clone(), cx));
        }
        self.following = core.as_ref().map(|core| {
            follow_agent_section(core, cx, |panel: &mut Self, cx| {
                if let Some(shell) = &panel.shell {
                    shell.update(cx, |shell, cx| shell.read_again(cx));
                }
            })
        });
        self.core = core;
        (self.held, self.saving, self.reading, self.error) = (None, None, None, None);
        (self.saved, self.saved_task) = (Vec::new(), None);
        self.read(cx);
        cx.notify();
    }

    /// The page comes on the screen. The core tells nobody when an agent has chosen another shell by a tool.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        if let Some(shell) = &self.shell {
            shell.update(cx, |shell, cx| shell.shown(cx));
        }
    }

    /// The page goes off the screen. What was removed can be brought back while one looks at the list.
    pub fn left(&mut self) {
        self.undo.clear();
        self.missing = None;
    }

    // ---- the lists and the core ----

    /// Reads the lists anew: another window or a hand in the file may have changed them.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.read_saved(cx);
        // What is being saved is read before and after.
        let Some(core) = self.core.as_ref().filter(|_| self.saving.is_none()) else { return };
        let asked = core.spawn(Core::command_rules(core.client.clone()));
        self.reading = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(rules)) => {
                        panel.error.take_if(|(what, _)| *what == UNREAD);
                        panel.hold(rules, cx);
                        if panel.error.is_none() {
                            panel.save(cx);
                        }
                    }
                    Some(Err(error)) => {
                        log::warn!("reading {SECTION} failed: {error}");
                        panel.error = Some((UNREAD, error_text(&error).into()));
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    fn hold(&mut self, rules: Rules, cx: &mut Context<Self>) {
        self.held = Some(rules);
        self.settle(cx);
        self.show_wanted(cx);
    }

    /// Puts together what the page shows, and has the core judge it.
    fn settle(&mut self, cx: &mut Context<Self>) {
        self.page = after(self.held.as_ref().unwrap_or(&Rules::default()), &self.waiting, self.tried);
        if let Some(editor) = &mut self.editor
            && let Some(was) = &editor.was
        {
            match self.page.nearest(editor.list, was, editor.at) {
                Some(at) => editor.at = at,
                // Somebody else has changed or removed it: what is written here comes beside it.
                None => editor.was = None,
            }
        }
        for list in LISTS {
            self.row[number(list)] = self.row[number(list)].min(self.page.entries(list).len());
        }
        self.judge(cx);
        cx.notify();
    }

    /// Shows the change at once and saves it.
    fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        for undo in &mut self.undo {
            undo.back.at = change.moves(undo.back.list, undo.back.at);
        }
        if let Some(editor) = &mut self.editor {
            editor.at = change.moves(editor.list, editor.at);
        }
        self.missing = None;
        self.waiting.push(change);
        self.settle(cx);
        self.save(cx);
    }

    /// Saves what waits. One write is on its way at a time, and what comes meanwhile goes with the next one.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref().filter(|_| self.saving.is_none() && self.held.is_some() && !self.waiting.is_empty()) else { return };
        (self.reading, self.error) = (None, None);
        let count = self.waiting.len();
        let writing = core.spawn(Core::change_command_rules(core.client.clone(), self.waiting.clone(), self.tried));
        self.tried = count;
        self.saving = Some(cx.spawn(async move |this, cx| {
            let answer = writing.await;
            let _ = this.update(cx, |panel, cx| {
                panel.saving = None;
                match answer {
                    Some(Ok(rules)) => {
                        panel.waiting.drain(..count);
                        panel.tried = 0;
                        panel.hold(rules, cx);
                        panel.save(cx);
                        // Somebody else may have changed them while this was on its way.
                        panel.read(cx);
                    }
                    Some(Err(error)) => {
                        log::warn!("writing {SECTION} failed: {error}");
                        panel.error = Some((UNSAVED, error_text(&error).into()));
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Gives up what could not be saved.
    fn discard(&mut self, cx: &mut Context<Self>) {
        self.waiting.clear();
        self.undo.clear();
        (self.tried, self.error) = (0, None);
        self.settle(cx);
        self.read(cx);
    }

    fn put_marks(&mut self) {
        let fits = LISTS.map(|list| self.drafted.long(list)) == self.judged.long;
        self.marks = marks(&self.drafted, self.judged.rules.as_ref().filter(|_| fits));
    }

    /// Asks the core what it makes of the rules and of the line that is tried. A newer question takes the place of an older one.
    fn judge(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let draft = self.draft(cx);
        let drafted = draft.as_ref().map(|draft| (draft.list, draft.on(&self.page)));
        (self.drafted, self.written) = match drafted {
            Some((list, (rules, at))) => (rules, Some((list, at))),
            None => (self.page.clone(), None),
        };
        self.put_marks();
        let line = self.line.read(cx).value().to_string();
        if line.trim().is_empty() {
            self.judged.line = None;
        }
        let Some(core) = self.core.as_ref().filter(|_| self.held.is_some()) else {
            self.judging = None;
            return;
        };
        let rules = self.drafted.clone();
        let long = LISTS.map(|list| rules.long(list));
        let client = core.client.clone();
        let asked = core.spawn_while_wanted(async move {
            let all = Core::check_command(&client, question(&rules), &rules).await?;
            let line = if line.trim().is_empty() { None } else { Some(Core::check_command(&client, line, &rules).await?) };
            Ok::<_, ClientError>((all, line))
        });
        self.judging = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok((all, line))) => panel.judged = Judged { rules: Some(all), long, line },
                    Some(Err(error)) => {
                        log::warn!("commandRules/check: {error}");
                        panel.judged = Judged::default();
                    }
                    None => {}
                }
                panel.put_marks();
                cx.notify();
            });
        }));
    }

    // ---- writing a rule ----

    fn draft(&self, cx: &App) -> Option<Draft> {
        let editor = self.editor.as_ref()?;
        Some(Draft {
            list: editor.list,
            at: editor.at,
            was: editor.was.clone(),
            command: editor.command.read(cx).text().to_string(),
            message: editor.message.as_ref().map(|message| message.read(cx).value().to_string()).unwrap_or_default(),
        })
    }

    /// Opens a rule to be changed, or the place `at` for a new one.
    fn write(&mut self, list: CommandList, at: usize, entry: Option<&Entry>, window: &mut Window, cx: &mut Context<Self>) {
        let (example, label) = match list {
            CommandList::Allow => ("npm test", draw::ALLOWED),
            CommandList::Deny => ("git push --force", draw::FORBIDDEN),
        };
        let label = t(cx, label);
        let command = cx.new(|cx| SearchField::new(example.into(), window, cx).called(label));
        let mut subscriptions = vec![cx.subscribe_in(&command, window, |this, _, event: &FieldEvent, window, cx| match event {
            FieldEvent::Typed => this.judge(cx),
            FieldEvent::Enter { .. } => this.enter(window, cx),
            FieldEvent::Escape => this.give_up(window, cx),
            FieldEvent::Move(_) => {}
        })];
        let message = (list == CommandList::Deny).then(|| {
            let hint = t(cx, "A reason, or what to do instead. It may stay empty.");
            let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 10).placeholder(hint));
            subscriptions.push(cx.subscribe_in(&field, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => this.judge(cx),
                InputEvent::PressEnter { secondary: true, .. } => this.enter(window, cx),
                _ => {}
            }));
            field
        });
        if let Some(entry) = entry {
            command.update(cx, |command, cx| command.set_text(entry.command.clone().unwrap_or_default(), window, cx));
            if let Some(message) = &message {
                message.update(cx, |message, cx| message.set_value(entry.message.clone(), window, cx));
            }
        }
        command.update(cx, |command, cx| command.take_keys_at_end(window, cx));
        self.editor = Some(Editor { list, at, was: entry.map(|entry| entry.stored.clone()), command, message, _subscriptions: subscriptions });
        self.reveal = Some(Spot::Editor);
        self.judge(cx);
    }

    /// Opens the row that was pressed. A rule that is being written is saved first.
    fn open(&mut self, list: CommandList, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        if self.keep(cx).is_none() {
            return;
        }
        if let Some(at) = self.page.nearest(list, &entry.stored, entry.at) {
            self.write(list, at, Some(entry), window, cx);
        }
    }

    /// Opens the place for a new rule at the end of the list.
    fn add(&mut self, list: CommandList, window: &mut Window, cx: &mut Context<Self>) {
        if self.keep(cx).is_some() {
            self.write(list, self.page.long(list), None, window, cx);
        }
    }

    /// Saves what is written and closes the field. Answers the place behind it, for the next one; `None` where the field stays, because
    /// the list has the command already or a message has none.
    fn keep(&mut self, cx: &mut Context<Self>) -> Option<usize> {
        let Some(draft) = self.draft(cx) else { return Some(0) };
        let commands = commands_in(&draft.command).len();
        let forgotten = commands == 0 && draft.was.is_none() && !draft.message.trim().is_empty();
        let change = draft.change(&self.page);
        if forgotten || (commands > 0 && change.is_none() && draft.double(&self.page).is_some()) {
            self.reveal = Some(Spot::Editor);
            cx.notify();
            return None;
        }
        self.editor = None;
        let at = draft.place(&self.page).unwrap_or(draft.at);
        let Some(change) = change else {
            self.judge(cx);
            return Some(at + usize::from(commands > 0));
        };
        let gone = change.into.is_empty().then(|| change.out.first().and_then(|out| lists::command_of(draft.list, out))).flatten();
        let next = at + change.into.len();
        let undo = (gone.is_some() || change.into.len() > 1).then(|| Undo { back: change.back(), gone });
        self.change(change, cx);
        self.undo.extend(undo);
        Some(next)
    }

    /// Saves the rule and begins the next one below it. An empty field ends the writing.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let (list, empty) = (editor.list, editor.command.read(cx).text().trim().is_empty());
        let Some(next) = self.keep(cx) else { return };
        if empty {
            self.take_keys(list, next, window, cx);
        } else {
            self.write(list, next, None, window, cx);
        }
    }

    /// Saves the rule and writes no other.
    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(list) = self.editor.as_ref().map(|editor| editor.list) else { return };
        if let Some(next) = self.keep(cx) {
            self.take_keys(list, next.saturating_sub(1), window, cx);
        }
    }

    fn give_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.take() else { return };
        self.judge(cx);
        self.take_keys(editor.list, editor.at, window, cx);
    }

    /// Several lines come as so many rules. Answers whether the text was taken; a single line is the field's own to paste.
    fn paste(&mut self, pasted: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // Counted before doubles are left out: the field would join two lines of the same command into one word.
        let lines = pasted.lines().filter(|line| !line.trim().is_empty()).count();
        let Some(editor) = self.editor.as_ref().filter(|_| lines > 1) else { return false };
        let (list, field) = (editor.list, editor.command.clone());
        let text = field.read(cx).with_pasted(pasted, cx);
        let draft = self.draft(cx).map(|draft| Draft { command: text.clone(), ..draft });
        let Some((draft, change)) = draft.and_then(|draft| Some((draft.clone(), draft.change(&self.page)?))) else {
            // All of them are there already. The field says so of the first.
            let first = commands_in(&text).first().copied().unwrap_or_default().to_owned();
            field.update(cx, |field, cx| field.set_text(first, window, cx));
            return true;
        };
        let next = draft.place(&self.page).unwrap_or(draft.at) + change.into.len();
        self.editor = None;
        let undo = Undo { back: change.back(), gone: None };
        self.change(change, cx);
        self.undo.push(undo);
        self.write(list, next, None, window, cx);
        true
    }

    fn remove(&mut self, list: CommandList, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        let change = Change::removal(list, entry);
        let gone = entry.command.clone().unwrap_or_else(|| entry.stored.to_string());
        let undo = Undo { back: change.back(), gone: Some(gone) };
        self.change(change, cx);
        self.undo.push(undo);
        // The row that had the keys has gone, and the next one has them.
        if self.editor.is_none() {
            self.take_keys(list, entry.at, window, cx);
        }
    }

    fn take_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(undo) = self.undo.pop() else { return };
        let (list, at) = (undo.back.list, undo.back.at);
        self.change(undo.back, cx);
        if self.editor.is_none() {
            self.take_keys(list, at, window, cx);
        }
    }

    // ---- moving on the page ----

    /// Gives the keys to the row of the rule that stands at `at` in the list, or to the one behind it.
    fn take_keys(&mut self, list: CommandList, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.page.entries(list);
        self.row[number(list)] = entries.iter().position(|entry| entry.at >= at).unwrap_or(entries.len());
        self.reveal = Some(Spot::Row(list));
        self.keys[number(list)].focus(window, cx);
        cx.notify();
    }

    /// The arrows go from row to row, and to the line below them that adds one.
    fn step(&mut self, list: CommandList, down: bool, cx: &mut Context<Self>) {
        let (row, last) = (&mut self.row[number(list)], self.page.entries(list).len());
        *row = if down { (*row + 1).min(last) } else { row.saturating_sub(1) };
        self.reveal = Some(Spot::Row(list));
        cx.notify();
    }

    /// Shows the rule of the forbidden list that a card names.
    pub fn show_rule(&mut self, rule: String, cx: &mut Context<Self>) {
        self.lead_to(CommandList::Deny, rule, cx);
    }

    fn lead_to(&mut self, list: CommandList, rule: String, cx: &mut Context<Self>) {
        (self.wanted, self.missing) = (Some((list, rule)), None);
        self.show_wanted(cx);
    }

    fn show_wanted(&mut self, cx: &mut Context<Self>) {
        if self.held.is_none() {
            return;
        }
        let Some((list, rule)) = self.wanted.take() else { return };
        cx.notify();
        let (entries, written) = (self.page.entries(list), self.written.filter(|(of, _)| *of == list).map(|(_, at)| at));
        // The trial names the rule that is being written, too.
        if written.is_some() && self.drafted.find(list, &rule).map(|found| found.at) == written {
            self.reveal = Some(Spot::Editor);
            return;
        }
        let Some(row) = self.page.find(list, &rule).and_then(|found| entries.iter().position(|entry| entry.at == found.at)) else {
            self.missing = Some(rule);
            self.scroll.set_offset(Point::default());
            return;
        };
        self.row[number(list)] = row;
        (self.reveal, self.led) = (Some(Spot::Row(list)), Some(list));
        if list == CommandList::Deny && !self.unfolded.contains(&rule) {
            self.unfolded.push(rule);
        }
        let fades = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TINT).await;
            let _ = this.update(cx, |panel, cx| {
                panel.tinted = None;
                cx.notify();
            });
        });
        self.tinted = Some((list, entries[row].at, fades));
    }
}
