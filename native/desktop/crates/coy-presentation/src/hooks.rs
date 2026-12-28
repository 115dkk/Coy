//! The hooks that run for a person, and the switches that stop one (docs/hooks.md, ADR 0053): the list as a screen shows it, and the card
//! that asks once about the hooks of a folder. The computer and the phone draw both from here. The words are theirs.
//!
//! The core says of each hook how its switch stands and what else keeps it from running. A change that is on its way is laid over that
//! ([`Switches`]), so that nothing jumps back before the core has told of it.

use std::collections::BTreeMap;

use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, ProtocolClientExt};
pub use mixdog_protocol::hooks::{FolderAnswer, Hook, HookFolder, HookKind, HookProblem, HookSilent, HookSource, HookSourceKind, HooksFolder, HooksList};
use serde_json::{Value, json};

pub use crate::settings::allotment::Who;
use crate::turns::Turns;

/// The core tells with it, and with nothing else in it, that the hooks are to be read again.
pub const CHANGED: &str = "hooks/changed";

/// When a hook runs, in the order of a list: first what comes at every step of the agent, last what hardly ever does.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Moment {
    BeforeTool,
    AfterTool,
    ToolFailed,
    /// After all tools of one answer.
    AfterTools,
    /// Before the model reads a message of the person.
    MessageSent,
    TurnEnds,
    TurnFails,
    AgentStarts,
    AgentEnds,
    ConversationOpens,
    ConversationCloses,
    BeforeCompaction,
    AfterCompaction,
    FolderChanges,
    /// One that Coy does not have, under the name that stands in the file. Its hooks never run.
    Unknown(String),
}

/// The names of docs/hooks.md.
const MOMENTS: [(&str, Moment); 14] = [
    ("PreToolUse", Moment::BeforeTool),
    ("PostToolUse", Moment::AfterTool),
    ("PostToolUseFailure", Moment::ToolFailed),
    ("PostToolBatch", Moment::AfterTools),
    ("UserPromptSubmit", Moment::MessageSent),
    ("Stop", Moment::TurnEnds),
    ("StopFailure", Moment::TurnFails),
    ("SubagentStart", Moment::AgentStarts),
    ("SubagentStop", Moment::AgentEnds),
    ("SessionStart", Moment::ConversationOpens),
    ("SessionEnd", Moment::ConversationCloses),
    ("PreCompact", Moment::BeforeCompaction),
    ("PostCompact", Moment::AfterCompaction),
    ("CwdChanged", Moment::FolderChanges),
];

impl Moment {
    pub fn read(event: &str) -> Moment {
        MOMENTS.iter().find(|(name, _)| *name == event).map_or_else(|| Moment::Unknown(event.to_owned()), |(_, moment)| moment.clone())
    }

    /// All that Coy has, in their order.
    pub fn known() -> impl Iterator<Item = Moment> {
        MOMENTS.into_iter().map(|(_, moment)| moment)
    }

    pub fn is_known(&self) -> bool {
        !matches!(self, Moment::Unknown(_))
    }
}

/// What a rule of the older kind does with a call. It starts no program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleAction {
    Allow,
    Ask,
    Refuse,
    /// It gives the tool something else than the model wrote.
    Change,
}

/// What runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Runs {
    /// A program with its arguments, or a line for a shell.
    Program(String),
    /// The address that is asked, without its query.
    Address(String),
    /// A tool of a connected service: the service, and the tool's name.
    Tool(String),
    /// What a model is asked, up to its first 200 characters. It costs a call each time.
    Question(String),
    Rule(RuleAction),
}

impl Runs {
    fn read(hook: &Hook) -> Runs {
        let line = hook.runs.trim().to_owned();
        match hook.kind {
            HookKind::Command | HookKind::Other => Runs::Program(line),
            HookKind::Http => Runs::Address(line),
            HookKind::McpTool => Runs::Tool(line),
            HookKind::Prompt => Runs::Question(line),
            HookKind::Rule => Runs::Rule(match line.as_str() {
                "deny" => RuleAction::Refuse,
                "ask" => RuleAction::Ask,
                "modify" => RuleAction::Change,
                _ => RuleAction::Allow,
            }),
        }
    }

    /// The text as it stands in the file; `None` for a rule, which only a screen has words for.
    pub fn line(&self) -> Option<&str> {
        match self {
            Runs::Program(line) | Runs::Address(line) | Runs::Tool(line) | Runs::Question(line) => Some(line),
            Runs::Rule(_) => None,
        }
    }

    /// The same as short as it can be told from others: of a program its name alone.
    pub fn name(&self) -> Option<&str> {
        match self {
            Runs::Program(line) => Some(program_name(line)),
            other => other.line(),
        }
    }

    /// The line in two parts: what stands before the name of the program, and the rest from there on. Where there is no room for all of it the
    /// first part goes.
    pub fn parts(&self) -> (&str, &str) {
        let line = self.line().unwrap_or_default();
        let at = self.name().filter(|name| !name.is_empty()).map_or(0, |name| (name.as_ptr() as usize).saturating_sub(line.as_ptr() as usize));
        line.split_at_checked(at).unwrap_or(("", line))
    }

    pub fn asks_a_model(&self) -> bool {
        matches!(self, Runs::Question(_))
    }
}

/// Programs that only run another one, which is the one to be named.
const RUNNERS: [&str; 19] =
    ["bash", "bun", "cmd", "deno", "env", "exec", "node", "npx", "perl", "powershell", "pwsh", "py", "python", "python3", "ruby", "sh", "tsx", "uv", "zsh"];

/// The first word of a line for a shell and what comes after it. A path in quotes is one word, and so is a Windows path with spaces up to
/// the end of its program, for the core joins a program and its arguments with nothing but spaces.
fn word(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    if let Some(quote) = line.chars().next().filter(|first| matches!(first, '"' | '\'')) {
        let rest = &line[1..];
        // What follows the quote directly belongs to it: "${CLAUDE_PLUGIN_ROOT}"/bin/guard.
        return match rest.split_once(quote) {
            Some((inside, after)) if after.is_empty() || after.starts_with(char::is_whitespace) => (inside, after),
            Some((_, after)) => {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
            None => (rest, ""),
        };
    }
    if line.as_bytes().get(1) == Some(&b':') {
        let small = line.to_ascii_lowercase();
        let ends = [".exe", ".cmd", ".bat", ".ps1"].into_iter().filter_map(|kind| Some(small.find(kind)? + kind.len()));
        if let Some(end) = ends.min().filter(|end| line[*end..].is_empty() || line[*end..].starts_with(char::is_whitespace)) {
            return line.split_at(end);
        }
    }
    line.split_at(line.find(char::is_whitespace).unwrap_or(line.len()))
}

/// The last part of a path, of Windows too.
fn last_part(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The name of the program that a line runs: `guard.exe` of `C:\hooks\guard.exe --strict`, and `guard.mjs` of `node "/hooks/guard.mjs"`. A line
/// that holds a script of its own is known by the program that reads it.
pub fn program_name(line: &str) -> &str {
    let (mut first, mut rest) = word(line);
    // FOO=1 guard
    while first.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        && !rest.trim().is_empty()
    {
        (first, rest) = word(rest);
    }
    let program = last_part(first);
    let plain = program.to_ascii_lowercase();
    if !RUNNERS.contains(&plain.strip_suffix(".exe").unwrap_or(&plain)) {
        return program;
    }
    loop {
        let (next, after) = word(rest);
        // -c, -e and the like: what follows is no file.
        let is_script = matches!(next.to_ascii_lowercase().as_str(), "-c" | "-lc" | "-e" | "-p" | "-command" | "-encodedcommand" | "--eval" | "/c" | "/k");
        if next.is_empty() || is_script {
            return program;
        }
        if !next.starts_with('-') && next != "run" {
            return Some(last_part(next)).filter(|name| !name.is_empty()).unwrap_or(program);
        }
        rest = after;
    }
}

/// Why a hook that is switched on does not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiet {
    /// All hooks are off.
    AllOff,
    /// Nobody has said yet whether the hooks of its folder shall run.
    Unanswered,
    /// The person has said that they shall not.
    Refused,
    PluginOff,
    /// It is only for other systems than the computer's.
    OtherSystem,
    /// A hooks file says so: of a rule, or of all hooks with `disableAllHooks`.
    OffInFile,
    /// Coy never comes to such a moment.
    UnknownMoment,
    /// No agent has its plugin.
    Nobody,
}

impl Quiet {
    /// `all_off` and `answer` as they stand on the screen, which may be ahead of the core.
    fn of(hook: &Hook, on: bool, all_off: bool, answer: FolderAnswer) -> Option<Quiet> {
        if !on {
            return None;
        }
        if all_off {
            return Some(Quiet::AllOff);
        }
        match (hook.source.kind, answer) {
            (HookSourceKind::Project, FolderAnswer::None) => return Some(Quiet::Unanswered),
            (HookSourceKind::Project, FolderAnswer::No) => return Some(Quiet::Refused),
            _ => {}
        }
        match hook.silent {
            Some(HookSilent::PluginOff) => Some(Quiet::PluginOff),
            Some(HookSilent::Platform) => Some(Quiet::OtherSystem),
            Some(HookSilent::Disabled) => Some(Quiet::OffInFile),
            // What these say stands in `all_off` and `answer`.
            Some(HookSilent::AllOff | HookSilent::Folder | HookSilent::FolderNo) | None => match Moment::read(&hook.event) {
                Moment::Unknown(_) => Some(Quiet::UnknownMoment),
                _ if hook.agents.as_ref().is_some_and(Vec::is_empty) => Some(Quiet::Nobody),
                _ => None,
            },
        }
    }
}

/// Which tools, agents or reasons it is for, as a screen shows it: names with commas between them, or a regular expression as it was written.
/// `None` where it is for all.
pub fn applies_to(matcher: &str) -> Option<String> {
    let text = matcher.trim();
    if text.is_empty() || text == "*" {
        return None;
    }
    // The core reads these as names, and everything else as a pattern.
    if !text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ' ' | ',' | '|')) {
        return Some(text.to_owned());
    }
    let names: Vec<&str> = text.split(['|', ',']).map(str::trim).filter(|name| !name.is_empty()).collect();
    (!names.is_empty()).then(|| names.join(", "))
}

/// How a switch stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Switch {
    /// As the person has put it, also while the core does not know it yet. After a refusal as it was before.
    pub on: bool,
    /// A change of it is on its way. Until it is there no other is taken.
    pub is_changing: bool,
    /// Why the last change was refused, in the core's words, until the next one.
    pub refused: Option<String>,
}

/// A hook in a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// What its switch goes by. It holds a path or a plugin's id, and is not to be read by a person.
    pub name: String,
    pub moment: Moment,
    /// The name of the moment in the file, for those who write hooks.
    pub event: String,
    /// What it is for, by [`applies_to`].
    pub matcher: Option<String>,
    pub runs: Runs,
    pub switch: Switch,
    /// Why it does not run although it is on.
    pub quiet: Option<Quiet>,
    /// The agents that have its plugin.
    pub who: Who,
    /// Its plugin is only for some models. Which these are stands in the instructions for models.
    pub by_model: bool,
    /// It has come into the folder since the person has said yes, and nobody has seen it.
    pub is_new: bool,
}

impl Row {
    fn read(hook: &Hook, all_off: bool, answer: FolderAnswer, switches: &Switches) -> Row {
        let switch = switches.switch(&hook.name, hook.on);
        Row {
            name: hook.name.clone(),
            moment: Moment::read(&hook.event),
            event: hook.event.clone(),
            matcher: applies_to(&hook.matcher),
            runs: Runs::read(hook),
            quiet: Quiet::of(hook, switch.on, all_off, answer),
            switch,
            who: hook.agents.clone().map_or(Who::Everybody, Who::These),
            by_model: hook.models,
            is_new: hook.is_new,
        }
    }

    /// Whether it runs for every agent and every model.
    pub fn is_for_all(&self) -> bool {
        self.who == Who::Everybody && !self.by_model
    }
}

/// Whose hooks a group holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The person's own file.
    Own,
    /// The one file that the variable COY_HOOKS_FILE names. The core reads no other then.
    Env,
    Plugin {
        id: String,
        title: String,
    },
    Project {
        path: String,
    },
}

impl Owner {
    fn of(source: &HookSource) -> Owner {
        let id = source.id.clone().unwrap_or_default();
        match source.kind {
            HookSourceKind::Own => Owner::Own,
            HookSourceKind::Env => Owner::Env,
            HookSourceKind::Plugin => Owner::Plugin { title: source.title.clone().filter(|title| !title.is_empty()).unwrap_or_else(|| id.clone()), id },
            HookSourceKind::Project => Owner::Project { path: source.path.clone().unwrap_or_default() },
        }
    }

    /// The order on the screen: the person's own, the plugins by their titles, the project.
    fn place(&self) -> (u8, String, &str) {
        match self {
            Owner::Own | Owner::Env => (0, String::new(), ""),
            Owner::Plugin { id, title } => (1, title.to_lowercase(), id),
            Owner::Project { path } => (2, String::new(), path),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub owner: Owner,
    /// By the moment they run at, and those of one moment as they stand in the file.
    pub rows: Vec<Row>,
}

impl Group {
    /// How many are new.
    pub fn count_new(&self) -> usize {
        self.rows.iter().filter(|row| row.is_new).count()
    }

    /// Whether the plugin is known to be off. A row says it only while nothing else keeps it from running, so the list of plugins knows better.
    pub fn is_plugin_off(&self) -> bool {
        self.rows.iter().any(|row| row.quiet == Some(Quiet::PluginOff))
    }
}

/// What the person has said about the hooks of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub path: String,
    pub answer: FolderAnswer,
    pub is_changing: bool,
    pub refused: Option<String>,
}

impl Folder {
    fn read(folder: &HookFolder, switches: &Switches) -> Folder {
        let key = folder_key(&folder.path);
        let answer = match switches.turns.wish(&key) {
            Some(Change::Answer { answer, .. }) => *answer,
            _ => folder.answer,
        };
        Folder { path: folder.path.clone(), answer, is_changing: switches.turns.is_changing(&key), refused: switches.refused.get(&key).cloned() }
    }
}

/// All hooks, as `hooks/list` has them and the person has just put them.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The switch over all of them. The others keep their own position while it is off.
    pub all: Switch,
    pub groups: Vec<Group>,
    /// `None` without a project, and for one that has no hooks.
    pub folder: Option<Folder>,
    pub problems: Vec<HookProblem>,
}

impl Page {
    pub fn read(list: &HooksList, switches: &Switches) -> Page {
        let all = switches.switch(ALL, !list.all_off);
        let folder = list.folder.as_ref().map(|folder| Folder::read(folder, switches));
        let answer = folder.as_ref().map_or(FolderAnswer::None, |folder| folder.answer);
        let mut groups: Vec<Group> = Vec::new();
        for hook in &list.hooks {
            let (owner, row) = (Owner::of(&hook.source), Row::read(hook, !all.on, answer, switches));
            match groups.iter_mut().find(|group| group.owner == owner) {
                Some(group) => group.rows.push(row),
                None => groups.push(Group { owner, rows: vec![row] }),
            }
        }
        groups.sort_by(|a, b| a.owner.place().cmp(&b.owner.place()));
        groups.iter_mut().for_each(|group| group.rows.sort_by(|a, b| a.moment.cmp(&b.moment)));
        Page { all, groups, folder, problems: list.problems.clone() }
    }

    /// How many hooks are new.
    pub fn count_new(&self) -> usize {
        self.groups.iter().map(Group::count_new).sum()
    }
}

/// The question whether the hooks of a folder shall run.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// What the answer is for: the project, also in a task that works in a copy of it.
    pub path: String,
    /// Those that a yes would let run.
    pub rows: Vec<Row>,
    /// The answer is on its way.
    pub is_changing: bool,
    pub refused: Option<String>,
}

impl Card {
    /// From the answer to `hooks/folder` for a conversation, or to `hooks/list` for a new task. `None` where there is nothing to ask: nobody
    /// has to answer for hooks that are off, each by itself or all of them, or whose moment never comes.
    pub fn read(folder: Option<&HookFolder>, hooks: &[Hook], switches: &Switches) -> Option<Card> {
        let folder = folder?;
        // While all hooks are off the core gives that as the reason, and not the folder. `hooks/folder` says it nowhere else.
        let waits =
            |hook: &&Hook| hook.source.kind == HookSourceKind::Project && hook.silent == Some(HookSilent::Folder) && Moment::read(&hook.event).is_known();
        let mut rows: Vec<Row> = hooks.iter().filter(waits).map(|hook| Row::read(hook, false, FolderAnswer::None, switches)).collect();
        if folder.answer != FolderAnswer::None || rows.is_empty() {
            return None;
        }
        rows.sort_by(|a, b| a.moment.cmp(&b.moment));
        let Folder { path, is_changing, refused, .. } = Folder::read(folder, switches);
        Some(Card { path, rows, is_changing, refused })
    }
}

/// Something that a person does with the hooks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// One hook, by its name.
    Switch {
        name: String,
        on: bool,
    },
    All {
        on: bool,
    },
    /// What holds for a folder from now on. `None` forgets the answer, so that Coy asks again.
    Answer {
        path: String,
        answer: FolderAnswer,
    },
    /// The new hooks of the folder were on the screen.
    Seen {
        path: String,
    },
}

/// The switch over all hooks. No hook has such a name.
const ALL: &str = "all";

fn folder_key(path: &str) -> String {
    format!("folder {path}")
}

impl Change {
    /// What it is a change of: one after another is made of the same.
    pub fn key(&self) -> String {
        match self {
            Change::Switch { name, .. } => name.clone(),
            Change::All { .. } => ALL.to_owned(),
            Change::Answer { path, .. } => folder_key(path),
            Change::Seen { path } => format!("seen {path}"),
        }
    }

    /// The method, and what it takes. The client adds the `opId`.
    pub fn call(&self) -> (&'static str, Value) {
        match self {
            Change::Switch { name, on } => ("hooks/setSwitch", json!({ "name": name, "on": on })),
            Change::All { on } => ("hooks/setAll", json!({ "on": on })),
            Change::Answer { path, answer } => {
                let run = match answer {
                    FolderAnswer::Yes => Some(true),
                    FolderAnswer::No => Some(false),
                    FolderAnswer::None => None,
                };
                ("hooks/answerFolder", json!({ "path": path, "run": run }))
            }
            Change::Seen { path } => ("hooks/markSeen", json!({ "path": path })),
        }
    }
}

/// The changes on their way and what was refused, over what the core has said last.
#[derive(Debug, Default)]
pub struct Switches {
    turns: Turns<Change>,
    /// The core's words, by the key of the change.
    refused: BTreeMap<String, String>,
}

impl Switches {
    /// The number of a read that begins. Its answer goes to [`Self::answered`].
    pub fn read(&mut self) -> usize {
        self.turns.read()
    }

    /// `read` is answered; `false` when the answer to a later one is there already, and this one is not to be shown.
    pub fn answered(&mut self, read: usize) -> bool {
        self.turns.answered(read)
    }

    /// The change is asked for. It is shown from now on. `false` while another of the same is on its way: then it is not to be sent.
    pub fn begin(&mut self, change: &Change) -> bool {
        let key = change.key();
        if self.turns.is_changing(&key) {
            return false;
        }
        self.refused.remove(&key);
        self.turns.begin(&key, change.clone());
        true
    }

    /// The core has made the change. It is shown until a read that begins from now on has it.
    pub fn made(&mut self, change: &Change) {
        self.turns.made(&change.key());
    }

    /// The core has not made it, and why, in its words. What was before is shown again.
    pub fn refused(&mut self, change: &Change, why: String) {
        self.turns.refused(&change.key());
        self.refused.insert(change.key(), why);
    }

    /// Another core, or another link to it: nothing of the old one is waited for.
    pub fn forget(&mut self) {
        self.turns.forget();
        self.refused.clear();
    }

    /// The switch of `key`, which the core has as `holds`.
    fn switch(&self, key: &str, holds: bool) -> Switch {
        let on = match self.turns.wish(key) {
            Some(Change::Switch { on, .. } | Change::All { on }) => *on,
            _ => holds,
        };
        Switch { on, is_changing: self.turns.is_changing(key), refused: self.refused.get(key).cloned() }
    }
}

/// The hooks of the person and of the plugins, and those of `project` when there is one.
pub async fn list(client: &dyn ProtocolClient, project: Option<&str>) -> Result<HooksList, ClientError> {
    let params = project.map_or_else(|| json!({}), |path| json!({ "projectPath": path }));
    client.call_typed("hooks/list", &params, CallOptions::default()).await
}

/// The hooks of the folder that a conversation works in.
pub async fn of_conversation(client: &dyn ProtocolClient, thread_id: &str) -> Result<HooksFolder, ClientError> {
    client.call_typed("hooks/folder", &json!({ "threadId": thread_id }), CallOptions::default()).await
}

/// Has the core make `change`.
pub async fn make(client: &dyn ProtocolClient, change: &Change) -> Result<(), ClientError> {
    let (method, params) = change.call();
    client.call_raw(method, params, CallOptions::default()).await.map(drop)
}

/// The core is older than the switches, or does not give them to this device. Then there is no page and no card.
pub fn is_missing(error: &ClientError) -> bool {
    let ClientError::Rpc(body) = error else { return false };
    let reason = body.data.as_ref().and_then(|data| data["reason"].as_str());
    body.code == mixdog_app_protocol::error::METHOD_NOT_FOUND || matches!(reason, Some("methodNotFound" | "permissionDenied"))
}

#[cfg(test)]
mod tests;
