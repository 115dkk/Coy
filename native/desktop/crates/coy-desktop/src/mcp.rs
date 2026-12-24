//! Settings, MCP (McpPanel of extension-panels.tsx, mcp-editor-dialog.tsx): the MCP servers whose tools the agent can use, how each
//! stands, and the form that adds or changes one. The core keeps them in its configuration, connects them and signs in to them.
//! It hands out the values of environment variables and headers as they are saved, so this page forgets them as it reads them: a
//! change names only what is new and what goes, and the core keeps the rest.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use coy_i18n::Arg;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::{CallOptions, ClientError, ConnectionStatus, ProtocolClient, engine::Client};
use mixdog_protocol::SectionName;
use serde_json::{Map, Value, json};

use crate::account::{SignInTarget, error_text};
use crate::confirm::{Question, ask};
use crate::connection::Core;
use crate::fonts::{self, CodeText};
use crate::provider_model::{Tone, failure_reason_summary};
use crate::providers::SignInView;
use crate::strings::{t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// How long the page waits before it reads the servers again: while something is on its way, and otherwise.
const SOON: Duration = Duration::from_secs(1);
const LATER: Duration = Duration::from_secs(4);
/// How long a save holds the form. The core refuses at once what it cannot take; after that it connects the server, which may
/// take half a minute and shows in the list.
const REFUSED_WITHIN: Duration = Duration::from_millis(700);

/// The core's codes for what it cannot do, in Mixdog's words (localized-error.ts).
const FAILURES: [(&str, &str); 20] = [
    ("MCP_NAME_REQUIRED", "Enter a server name."),
    ("MCP_COMMAND_OR_URL_REQUIRED", "Enter a server command or URL."),
    ("MCP_INVALID_URL", "The server URL is not valid."),
    ("MCP_URL_CREDENTIALS", "The server URL must not include a username or password."),
    ("MCP_INSECURE_URL", "The server URL must use https:// (http:// is only allowed for localhost)."),
    ("MCP_INSECURE_WEBSOCKET_URL", "The WebSocket URL must use wss:// (ws:// is only allowed for localhost)."),
    ("MCP_NOT_CONFIGURED", "This connector or server is not configured."),
    ("MCP_NAME_TAKEN", "That name is already in use. Choose another name."),
    ("MCP_PLUGIN_MANAGED", "This server is managed by a plugin and cannot be edited here."),
    ("MCP_DISABLED", "This connector or server is turned off."),
    ("MCP_NO_OAUTH", "This server does not use OAuth sign-in."),
    ("MCP_NOT_SIGNED_IN", "This server is not signed in."),
    ("MCP_MULTIPLE_ACCOUNTS", "Select the specific account to sign in."),
    ("MCP_INVALID_CONFIG", "The server configuration is not valid."),
    ("MCP_SESSION_UNAVAILABLE", "The session is no longer available."),
    ("MCP_LOGIN_TIMED_OUT", "Sign-in timed out. Try again."),
    ("MCP_LOGIN_NOT_PENDING", "Sign-in is no longer active. Start again."),
    ("MCP_LOGIN_NOT_COMPLETED", "Sign-in was not completed."),
    ("MCP_LOGIN_NOT_FOUND", "This sign-in request was not found. Start again."),
    ("MCP_CREDENTIAL_STORE", "Couldn't access the saved sign-ins on this computer. Try again."),
];

/// The catalog key of one of the core's codes.
pub fn code_key(code: &str) -> Option<&'static str> {
    FAILURES.iter().find(|(known, _)| *known == code).map(|(_, key)| *key)
}

/// The catalog key of a failed call, when the core gave a code for it.
pub fn failure_key(error: &ClientError) -> Option<&'static str> {
    let ClientError::Rpc(body) = error else { return None };
    code_key(body.data.as_ref()?.get("code")?.as_str()?)
}

async fn call(client: Arc<Client>, method: &'static str, params: Value) -> Result<Value, ClientError> {
    client.call_raw(method, params, CallOptions::default()).await
}

/// How Coy reaches a server: it starts a program, or it goes to an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Command,
    Address,
}

impl Kind {
    const ALL: [Kind; 2] = [Kind::Command, Kind::Address];

    fn label(self) -> &'static str {
        match self {
            Kind::Command => "Command",
            Kind::Address => "Address",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Kind::Command => "An MCP server that runs on this computer.",
            Kind::Address => "A remote MCP server. If it needs a sign-in, you are guided right after.",
        }
    }

    /// What of such a server the core keeps by name: the field, its title and what it is.
    fn pairs(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Kind::Command => ("env", "Environment", "Environment variables passed to the server."),
            Kind::Address => ("headers", "Headers", "HTTP request headers."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Connected,
    Connecting,
    SignIn,
    Failed,
    Off,
    Away,
}

impl State {
    pub fn read(status: &str) -> State {
        match status {
            "connected" => State::Connected,
            "pending" => State::Connecting,
            "sign-in required" => State::SignIn,
            "failed" => State::Failed,
            "disabled" => State::Off,
            _ => State::Away,
        }
    }

    pub fn words(self) -> (&'static str, Tone) {
        match self {
            State::Connected => ("Connected", Tone::Positive),
            State::Connecting => ("Connecting…", Tone::Neutral),
            State::SignIn => ("Sign-in required", Tone::Warning),
            State::Failed => ("Failed", Tone::Danger),
            State::Off => ("Disabled", Tone::Neutral),
            State::Away => ("Not connected", Tone::Neutral),
        }
    }
}

/// A server as the list shows it.
#[derive(Clone, Debug, PartialEq)]
struct Server {
    name: String,
    kind: Option<Kind>,
    /// The program that is started, or the host of the address.
    place: String,
    state: State,
    enabled: bool,
    tools: i64,
    error: Option<String>,
    warnings: Vec<String>,
    /// The plugin that brings the server, which is then not the person's to change.
    plugin: Option<String>,
    /// The configuration names it, and the plugin that brings it, if any, is on.
    switchable: bool,
    /// The person's own server, with one connection that the form can show.
    editable: bool,
    /// It stands in the person's configuration, and removing it by its name removes all of it.
    removable: bool,
    /// The name to sign in under, when the server has a sign-in. A server with accounts signs in by account.
    account: Option<String>,
    signed_in: bool,
}

impl Server {
    /// A row of `mcp/mcpStatus`, and what the person's configuration holds under its name.
    fn read(row: &Value, config: &Value) -> Option<Server> {
        let text = |value: &Value| value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let name = text(&row["name"])?;
        let kind = match row["transport"].as_str() {
            Some("stdio") => Some(Kind::Command),
            Some("http" | "sse" | "ws") => Some(Kind::Address),
            _ => None,
        };
        let place = match kind {
            Some(Kind::Command) => config["command"].as_str().map(program),
            Some(Kind::Address) => config["url"].as_str().and_then(host),
            None => None,
        };
        let plugin = row["owner"].is_object().then(|| text(&row["owner"]["id"]).unwrap_or_default());
        let accounts: Vec<&Value> = row["accounts"].as_array().into_iter().flatten().collect();
        let signed_in = |of: &&Value| of["oauth"]["signedIn"] == true;
        let account = if accounts.is_empty() {
            row["oauth"].is_object().then(|| name.clone())
        } else {
            let with_sign_in: Vec<&Value> = accounts.iter().copied().filter(|account| account["oauth"].is_object()).collect();
            with_sign_in.iter().find(|account| account["authRequired"] == true).or(with_sign_in.first()).and_then(|account| text(&account["name"]))
        };
        let own = plugin.is_none() && row["configured"] == true;
        Some(Server {
            kind,
            place: place.unwrap_or_default().to_owned(),
            state: State::read(row["status"].as_str().unwrap_or_default()),
            enabled: row["enabled"] != false,
            tools: row["toolCount"].as_i64().unwrap_or_default(),
            error: text(&row["error"]),
            warnings: row["warnings"].as_array().into_iter().flatten().filter_map(text).collect(),
            switchable: row["configured"] == true && row["pluginEnabled"] != false,
            plugin,
            editable: own && kind.is_some() && accounts.is_empty() && row["connector"].is_null(),
            removable: own && accounts.len() < 2,
            signed_in: signed_in(&row) || accounts.iter().any(signed_in),
            account,
            name,
        })
    }

    /// The rows of an answer: a read is the status itself, a change that names its server has it inside.
    fn list(answer: &Value, configs: &Value) -> Option<Vec<Server>> {
        let rows = answer["servers"].as_array().or(answer["status"]["servers"].as_array())?;
        Some(rows.iter().filter_map(|row| Server::read(row, &configs[row["name"].as_str()?])).collect())
    }
}

/// The file name of a program: its folder says little, and is long.
fn program(command: &str) -> &str {
    command.trim().rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or_default()
}

/// The host of an address, with its port. What follows it may hold a key.
fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    rest.split(['/', '?', '#']).next()?.rsplit('@').next()
}

/// Why a server is not connected, as far as the core's text tells.
#[derive(Debug, PartialEq)]
struct Reason {
    /// The catalog key, and the program it names.
    words: Option<(&'static str, Option<String>)>,
    /// What stays to be shown as it came: the last lines that the server wrote, or a text without words of its own.
    detail: String,
}

impl Reason {
    fn read(error: &str) -> Reason {
        let (message, written) = error.split_once("\n--- server stderr (tail) ---\n").unwrap_or((error, ""));
        let message = message.trim();
        let message = message.strip_prefix("transport error: ").unwrap_or(message);
        let words = match message {
            _ if message.contains("timed out") => Some(("The server did not respond in time.", None)),
            _ if message.starts_with("request failed") => Some(("Could not reach the server. Check the address and try again.", None)),
            _ if message.ends_with("Connection closed") || message == "transport closed" => Some(("The server ended before it was ready.", None)),
            _ => message
                .strip_prefix("spawn ")
                .and_then(|rest| rest.strip_suffix(" ENOENT"))
                .map(|program| ("{{name}} was not found. Install it, then check again.", Some(program.to_owned()))),
        };
        let lines: Vec<&str> = written.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        let last = lines[lines.len().saturating_sub(3)..].iter().map(|line| failure_reason_summary(line));
        let own = words.is_none().then(|| failure_reason_summary(message));
        Reason { words, detail: own.into_iter().chain(last).collect::<Vec<_>>().join("\n") }
    }
}

/// The core's text for a server that is not connected: Coy's words where it has some, and under them what the server wrote.
pub fn reason_lines(error: &str, app: &AppTheme, cx: &App) -> Div {
    let Reason { words, detail } = Reason::read(error);
    let words = words.map(|(key, program)| match program {
        Some(program) => t_with(cx, key, &[("name", Arg::Str(&program))]),
        None => t(cx, key),
    });
    let detail = detail.lines().map(|line| div().truncate().text_color(app.text_muted).code_font(cx).child(line.to_owned())).collect::<Vec<_>>();
    v_flex().gap(px(2.)).children(words.map(|words| div().text_color(app.danger).child(words))).children(detail)
}

/// The names in the core's warning that a server's configuration speaks of variables that are not set.
fn unset_variables(warning: &str) -> Option<&str> {
    warning.strip_prefix("missing environment variable(s): ")
}

/// A name and a value that are saved. The value may be secret, so only one that names a variable instead is kept to be shown.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    key: String,
    reference: Option<String>,
}

impl Held {
    fn read(map: &Value) -> Vec<Held> {
        let held = |(key, value): (&String, &Value)| Held { key: key.clone(), reference: value.as_str().and_then(reference).map(str::to_owned) };
        map.as_object().into_iter().flatten().map(held).collect()
    }
}

/// `${NAME}`, alone or after `Bearer`: it says where the secret is and not what it is.
fn reference(value: &str) -> Option<&str> {
    let named = value.strip_prefix("Bearer ").unwrap_or(value).strip_prefix("${")?.strip_suffix('}')?;
    (!named.is_empty() && named.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(value)
}

/// What the form needs to know of a saved server.
#[derive(Clone, Debug, PartialEq)]
struct Saved {
    name: String,
    kind: Kind,
    command: String,
    arguments: Vec<String>,
    address: String,
    pairs: Vec<Held>,
}

impl Saved {
    /// `mcp/getMcpServerConfig`.
    fn read(answer: &Value) -> Option<Saved> {
        let config = &answer["config"];
        let text = |key: &str| config[key].as_str().unwrap_or_default().trim().to_owned();
        let (command, address) = (text("command"), text("url"));
        let kind = if address.is_empty() { Kind::Command } else { Kind::Address };
        Some(Saved {
            name: answer["name"].as_str()?.to_owned(),
            arguments: config["args"].as_array().into_iter().flatten().map(argument).filter(|argument| !argument.is_empty()).collect(),
            pairs: Held::read(&config[kind.pairs().0]),
            kind,
            command,
            address,
        })
    }
}

/// An argument as the core starts the program with it. One written into the configuration by hand may be a number.
fn argument(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

/// A line of environment variables or headers in the form.
#[derive(Clone, Debug, PartialEq)]
enum Entry {
    /// A saved value that stays as it is.
    Kept(String),
    Typed(String, String),
}

/// What the form cannot send: the field's title is told with it.
#[derive(Debug, PartialEq)]
enum Problem {
    NoKey,
    Twice(String),
}

/// What the form holds.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    name: String,
    kind: Kind,
    command: String,
    /// As they are typed, spaces and line breaks too. The core drops an empty one, and so does the form.
    arguments: Vec<String>,
    address: String,
    pairs: Vec<Entry>,
}

impl Draft {
    /// The `input` of `mcp/addMcpServer`, or of `mcp/saveMcpServer` for a `saved` server; `None` when nothing changed. The core
    /// lays a change over what it holds, so this names only what is other than before, and a name that goes is set to null.
    /// The core reads the kind from the fields: named, it would turn a server that streams in another way into an ordinary one.
    fn input(&self, saved: Option<&Saved>) -> Result<Option<Value>, Problem> {
        let mut input = Map::new();
        let before = saved.filter(|saved| saved.kind == self.kind);
        match self.kind {
            Kind::Command => {
                if before.is_none_or(|saved| saved.command != self.command) {
                    input.insert("command".into(), json!(self.command));
                }
                if before.is_none_or(|saved| saved.arguments != self.arguments) {
                    input.insert("args".into(), json!(self.arguments));
                }
            }
            Kind::Address => {
                if before.is_none_or(|saved| saved.address != self.address) {
                    input.insert("url".into(), json!(self.address));
                }
            }
        }
        let pairs = self.changed_pairs(before.map(|saved| saved.pairs.as_slice()).unwrap_or_default())?;
        if !pairs.is_empty() {
            input.insert(self.kind.pairs().0.into(), Value::Object(pairs));
        }
        if input.is_empty() {
            return Ok(None);
        }
        input.insert("name".into(), json!(saved.map_or(&self.name, |saved| &saved.name)));
        if let Some(saved) = saved {
            input.insert("originalName".into(), json!(saved.name));
        }
        Ok(Some(Value::Object(input)))
    }

    fn changed_pairs(&self, held: &[Held]) -> Result<Map<String, Value>, Problem> {
        // HTTP does not tell headers apart by their letters' case.
        let same = |a: &str, b: &str| if self.kind == Kind::Address { a.eq_ignore_ascii_case(b) } else { a == b };
        let kept = |key: &str| self.pairs.iter().any(|entry| matches!(entry, Entry::Kept(kept) if kept == key));
        let mut changed: Map<String, Value> = held.iter().filter(|held| !kept(&held.key)).map(|held| (held.key.clone(), Value::Null)).collect();
        let mut named: Vec<&str> = Vec::new();
        for entry in &self.pairs {
            let key = match entry {
                Entry::Kept(key) => key.as_str(),
                Entry::Typed(key, value) if key.trim().is_empty() && value.trim().is_empty() => continue,
                Entry::Typed(key, _) => key.trim(),
            };
            if key.is_empty() {
                return Err(Problem::NoKey);
            }
            if named.iter().any(|other| same(other, key)) {
                return Err(Problem::Twice(key.to_owned()));
            }
            named.push(key);
            if let Entry::Typed(_, value) = entry {
                changed.insert(key.to_owned(), json!(value));
            }
        }
        Ok(changed)
    }

    /// Whether the core has what it needs.
    fn ready(&self) -> bool {
        let place = if self.kind == Kind::Command { &self.command } else { &self.address };
        nameable(&self.name) && !place.is_empty()
    }
}

/// The core would put hyphens where it cannot take a character, so that a name in Korean comes to nothing. The form asks for a
/// name that is saved as it is typed, but for capital letters, which become small.
fn nameable(name: &str) -> bool {
    let name = name.trim();
    let allowed = name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    allowed && !name.is_empty() && !name.starts_with('-') && !name.ends_with('-')
}

/// What the text of the command field comes to when it is more than a program: a command line that was pasted whole, as the
/// instructions of most servers give it, or a path in quotes, as a file manager copies it. Quotes hold words together. `None` for a
/// text that stays as it is, one with quotes that do not end or the path of a program that is there.
#[allow(clippy::disallowed_methods, reason = "asked once, when a command was put in")]
fn command_line(text: &str) -> Option<(String, Vec<String>)> {
    if Path::new(text).is_file() {
        return None;
    }
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    for c in text.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    if quote.is_some() || words.first().is_none_or(|program| program.is_empty() || program == text) {
        return None;
    }
    let program = words.remove(0);
    words.retain(|word| !word.is_empty());
    Some((program, words))
}

/// Why something did not work, and the core's words for it.
type Words = (SharedString, Option<SharedString>);

/// The form on the page, and those whose saves are on their way. A save has the number that its form went under, so that its
/// answer reaches that form and no other, in whatever order the answers come.
struct Forms<F> {
    open: Option<F>,
    /// Why the form on the page is not saved.
    problem: Option<Words>,
    /// The save that the form on the page waits for.
    held: Option<usize>,
    /// The forms of the saves that the core has taken and still works on.
    sent: Vec<(usize, F)>,
    /// Forms that were not saved after all. Each comes back once there is none on the page.
    back: VecDeque<(F, Option<Words>)>,
    /// Saves made so far.
    saves: usize,
}

impl<F> Default for Forms<F> {
    fn default() -> Self {
        Forms { open: None, problem: None, held: None, sent: Vec::new(), back: VecDeque::new(), saves: 0 }
    }
}

impl<F> Forms<F> {
    fn open(&mut self, form: F) {
        (self.open, self.problem) = (Some(form), None);
    }

    fn close(&mut self) {
        (self.open, self.problem) = (None, None);
        self.next();
    }

    fn next(&mut self) {
        if self.open.is_none()
            && let Some((form, problem)) = self.back.pop_front()
        {
            (self.open, self.problem) = (Some(form), problem);
        }
    }

    /// The form on the page is on its way; its save's number.
    fn save(&mut self) -> usize {
        self.saves += 1;
        (self.held, self.problem) = (Some(self.saves), None);
        self.saves
    }

    /// The core works on `save`, which the list shows: its form leaves the page. `false` when it no longer waits there.
    fn taken(&mut self, save: usize) -> bool {
        if self.held != Some(save) {
            return false;
        }
        self.held = None;
        self.sent.extend(self.open.take().map(|form| (save, form)));
        self.next();
        true
    }

    /// `save` is done, or failed with a `problem`. `false` when nobody waits for its answer.
    fn answered(&mut self, save: usize, problem: Option<Words>) -> bool {
        if self.held == Some(save) {
            self.held = None;
            match problem {
                None => self.close(),
                problem => self.problem = problem,
            }
            return true;
        }
        let Some(at) = self.sent.iter().position(|(sent, _)| *sent == save) else { return false };
        let (_, form) = self.sent.remove(at);
        if problem.is_some() {
            self.back.push_back((form, problem));
            self.next();
        }
        true
    }

    /// Nobody will say what came of the saves that were on their way, so what was typed comes back.
    fn lost(&mut self) {
        self.held = None;
        self.back.extend(self.sent.drain(..).map(|(_, form)| (form, None)));
        self.next();
    }
}

/// An argument in the form. It has a field to itself, so that it is saved as it stands there, and the field takes more lines, since
/// an argument may hold a line break: a small script, for one.
struct Argument {
    id: usize,
    field: Entity<TextareaState>,
    _subscription: Subscription,
}

/// A line of the form: a saved value that stays hidden until it is replaced, or a name and a value to type.
struct Pair {
    id: usize,
    held: Option<Held>,
    replaced: bool,
    key: Entity<InputState>,
    value: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

/// The form that adds or changes a server.
struct Form {
    /// The server that is changed; `None` for a new one.
    saved: Option<Saved>,
    kind: Kind,
    name: Entity<InputState>,
    command: Entity<InputState>,
    /// At least one, which may be empty.
    arguments: Vec<Argument>,
    address: Entity<InputState>,
    environment: Vec<Pair>,
    headers: Vec<Pair>,
    /// Lines made so far, for their ids.
    made: usize,
    _subscriptions: [Subscription; 3],
}

impl Form {
    fn pairs(&self) -> &[Pair] {
        if self.kind == Kind::Command { &self.environment } else { &self.headers }
    }

    fn pairs_mut(&mut self) -> &mut Vec<Pair> {
        if self.kind == Kind::Command { &mut self.environment } else { &mut self.headers }
    }

    fn draft(&self, cx: &App) -> Draft {
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let entry = |pair: &Pair| {
            let value = pair.value.read(cx).value().to_string();
            match &pair.held {
                Some(held) if !pair.replaced || value.is_empty() => Entry::Kept(held.key.clone()),
                Some(held) => Entry::Typed(held.key.clone(), value),
                None => Entry::Typed(text(&pair.key), value),
            }
        };
        Draft {
            name: self.saved.as_ref().map_or_else(|| text(&self.name), |saved| saved.name.clone()),
            kind: self.kind,
            command: text(&self.command),
            arguments: self.arguments.iter().map(|argument| argument.field.read(cx).value().to_string()).filter(|text| !text.is_empty()).collect(),
            address: text(&self.address),
            pairs: self.pairs().iter().map(entry).collect(),
        }
    }

    /// Nothing was typed that closing the form would lose.
    fn untouched(&self, cx: &App) -> bool {
        let draft = self.draft(cx);
        match &self.saved {
            Some(saved) => draft.input(Some(saved)) == Ok(None),
            None => {
                let typed = |entry: &Entry| *entry != Entry::Typed(String::new(), String::new());
                [&draft.name, &draft.command, &draft.address].into_iter().all(String::is_empty) && draft.arguments.is_empty() && !draft.pairs.iter().any(typed)
            }
        }
    }
}

/// A server's menu: what it offers, and what that does.
type Act = fn(&mut McpPanel, &Server, &mut Window, &mut Context<McpPanel>);

pub struct McpPanel {
    core: Option<Core>,
    /// `None` until the core has listed them.
    servers: Option<Vec<Server>>,
    forms: Forms<Form>,
    /// The servers with a change on its way, and how their switch will stand after it.
    changing: BTreeMap<String, Option<bool>>,
    /// What went wrong with the list or a server in it.
    error: Option<Words>,
    /// Counts the reads and the changes, so that an answer from before the last of them is dropped.
    reads: usize,
    /// The page was drawn since the servers were last asked for.
    drawn: bool,
    following: Option<Task<()>>,
}

impl McpPanel {
    pub fn new(core: Option<Core>) -> Self {
        McpPanel { core, servers: None, forms: Forms::default(), changing: BTreeMap::new(), error: None, reads: 0, drawn: false, following: None }
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        (self.servers, self.following) = (None, None);
        self.changing.clear();
        self.forms.lost();
        cx.notify();
    }

    /// Reads the servers again and again while the page is on the screen. The core tells when their configuration changes, but
    /// not when one connects or is lost, so the page has to ask. It stops once it was not drawn since the last answer.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.drawn = true;
        let Some(core) = self.core.clone().filter(|_| self.following.is_none()) else { return };
        self.following = Some(cx.spawn(async move |this, cx| {
            loop {
                let read = this.update(cx, |panel, _| {
                    if !std::mem::take(&mut panel.drawn) {
                        panel.following = None;
                        return None;
                    }
                    panel.reads += 1;
                    Some(panel.reads)
                });
                let Ok(Some(read)) = read else { break };
                let answer = core.spawn(call(core.client.clone(), "mcp/mcpStatus", json!({}))).await;
                let Ok(pause) = this.update(cx, |panel, cx| panel.answered(read, answer, cx)) else { break };
                cx.background_executor().timer(pause).await;
            }
        }));
    }

    /// Ends the wait for the next read.
    fn read_now(&mut self, cx: &mut Context<Self>) {
        self.following = None;
        cx.notify();
    }

    fn answered(&mut self, read: usize, answer: Option<Result<Value, ClientError>>, cx: &mut Context<Self>) -> Duration {
        match answer {
            Some(Ok(answer)) if read == self.reads => {
                if self.servers.is_none() {
                    self.error = None;
                }
                self.adopt(&answer);
            }
            Some(Err(error)) => {
                log::warn!("reading the MCP servers: {error}");
                if self.servers.is_none() {
                    self.error = Some(self.words(&error, "Couldn't load your setup.", cx));
                }
            }
            _ => {}
        }
        // It also has the page drawn again, by which the next read knows that it is on the screen.
        cx.notify();
        let moving = self.servers.iter().flatten().any(|server| server.state == State::Connecting);
        if moving || !self.changing.is_empty() || !self.forms.sent.is_empty() { SOON } else { LATER }
    }

    fn adopt(&mut self, answer: &Value) {
        let Some(core) = &self.core else { return };
        let agent = core.section(SectionName::Config, Some("agent")).unwrap_or_default();
        if let Some(servers) = Server::list(answer, &agent["mcpServers"]) {
            self.servers = Some(servers);
        }
        self.reads += 1;
    }

    /// A failure in Coy's words where the core gives a code for it, else in the core's.
    fn words(&self, error: &ClientError, summary: &str, cx: &App) -> Words {
        let detail = failure_key(error).map_or_else(|| SharedString::from(error_text(error)), |key| t(cx, key));
        (t(cx, summary), Some(detail))
    }

    /// Changes the server `name`; the answer holds every server as it is then. `on` is how its switch will stand.
    fn change(&mut self, name: &str, on: Option<bool>, method: &'static str, params: Value, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let name = name.to_owned();
        self.changing.insert(name.clone(), on);
        self.error = None;
        let asked = core.spawn(call(core.client.clone(), method, params));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                panel.changing.remove(&name);
                match answer {
                    Some(Ok(answer)) => panel.adopt(&answer),
                    Some(Err(error)) => {
                        log::warn!("{method}: {error}");
                        panel.error = Some(panel.words(&error, "The setting could not be saved.", cx));
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn switch(&mut self, name: &str, on: bool, cx: &mut Context<Self>) {
        self.change(name, Some(on), "mcp/setMcpServerEnabled", json!({ "name": name, "enabled": on }), cx);
    }

    fn reconnect(&mut self, server: &Server, _: &mut Window, cx: &mut Context<Self>) {
        self.change(&server.name, None, "mcp/reconnectMcp", json!({ "name": server.name }), cx);
    }

    fn sign_in(&mut self, server: &Server, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(core), Some(account)) = (self.core.clone(), server.account.clone()) else { return };
        let dialog = SignInView::open(core, account, server.name.clone(), SignInTarget::McpServer, window, cx);
        cx.observe_release(&dialog, |panel, _, cx| panel.read_now(cx)).detach();
    }

    fn sign_out(&mut self, server: &Server, _: &mut Window, cx: &mut Context<Self>) {
        self.change(&server.name, None, "mcp/signOutMcpServer", json!({ "name": server.name }), cx);
    }

    fn remove(&mut self, server: &Server, window: &mut Window, cx: &mut Context<Self>) {
        let about = t_with(cx, "{{name}} will be removed.", &[("name", Arg::Str(&server.name))]);
        let question = Question { title: t(cx, "Remove MCP server?"), about, confirm: t(cx, "Remove"), look: ButtonVariant::Danger };
        let (panel, name) = (cx.entity().downgrade(), server.name.clone());
        ask(question, window, cx, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| panel.change(&name, None, "mcp/removeMcpServer", json!({ "name": name }), cx));
        });
    }

    // ── the form ──

    /// Reads what is saved of the server, then shows it in the form.
    fn edit(&mut self, server: &Server, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let name = server.name.clone();
        self.changing.insert(name.clone(), None);
        self.error = None;
        let asked = core.spawn(call(core.client.clone(), "mcp/getMcpServerConfig", json!({ "name": name })));
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                panel.changing.remove(&name);
                match answer {
                    // A form that came back in the meantime is not thrown away for this one.
                    Some(Ok(answer)) if panel.forms.open.is_none() => panel.open(Saved::read(&answer), window, cx),
                    Some(Ok(_)) => {}
                    Some(Err(error)) => panel.error = Some(panel.words(&error, "Couldn't load your setup.", cx)),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Shows the form, with what is `saved` or empty for a new server.
    fn open(&mut self, saved: Option<Saved>, window: &mut Window, cx: &mut Context<Self>) {
        let of = |read: fn(&Saved) -> String| saved.as_ref().map(read).unwrap_or_default();
        let mut field = |value: String, placeholder: &'static str| cx.new(|cx| InputState::new(window, cx).default_value(value).placeholder(placeholder));
        let name = field(String::new(), "my-server");
        let command = field(of(|saved| saved.command.clone()), "npx -y @example/mcp-server");
        let address = field(of(|saved| saved.address.clone()), "https://example.com/mcp");
        let subscriptions = [&name, &command, &address].map(|field| Self::watch(field, window, cx));
        let kind = saved.as_ref().map_or(Kind::Command, |saved| saved.kind);
        match (&saved, kind) {
            (None, _) => name.update(cx, |field, cx| field.focus(window, cx)),
            (_, Kind::Command) => command.update(cx, |field, cx| field.focus(window, cx)),
            (_, Kind::Address) => address.update(cx, |field, cx| field.focus(window, cx)),
        }
        self.error = None;
        let (arguments, held) = saved.as_ref().map(|saved| (saved.arguments.clone(), saved.pairs.clone())).unwrap_or_default();
        self.forms.open(Form {
            saved,
            kind,
            name,
            command,
            arguments: Vec::new(),
            address,
            environment: Vec::new(),
            headers: Vec::new(),
            made: 0,
            _subscriptions: subscriptions,
        });
        self.set_arguments(arguments, window, cx);
        for held in held {
            self.add_pair(Some(held), window, cx);
        }
        cx.notify();
    }

    /// Follows a field of the form: Enter saves, and a command line is taken apart when the field is left.
    fn watch<F: EventEmitter<InputEvent>>(field: &Entity<F>, window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe_in(field, window, |this, field, event: &InputEvent, window, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { shift: false, .. } => this.save(window, cx),
            InputEvent::Blur if this.forms.open.as_ref().is_some_and(|form| form.command.entity_id() == field.entity_id()) => this.split_command(window, cx),
            _ => {}
        })
    }

    /// A command line that was pasted whole goes into the fields it is for, and takes the place of every argument that was there.
    fn split_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.forms.open else { return };
        let command = form.command.read(cx).value().trim().to_owned();
        if form.saved.as_ref().is_some_and(|saved| saved.command == command) {
            return;
        }
        let Some((program, arguments)) = command_line(&command) else { return };
        form.command.update(cx, |field, cx| field.set_value(program, window, cx));
        if !arguments.is_empty() {
            self.set_arguments(arguments, window, cx);
        }
    }

    /// Puts `arguments` in place of those in the form. The fields that are there are used again: one of them may have the focus.
    fn set_arguments(&mut self, mut arguments: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        if arguments.is_empty() {
            arguments.push(String::new());
        }
        while self.forms.open.as_ref().is_some_and(|form| form.arguments.len() < arguments.len()) {
            self.add_argument(window, cx);
        }
        let Some(form) = &mut self.forms.open else { return };
        form.arguments.truncate(arguments.len());
        for (argument, text) in form.arguments.iter().zip(arguments) {
            argument.field.update(cx, |field, cx| {
                let end = text.len();
                field.set_value(text, window, cx);
                field.set_selected_range(end..end, cx);
            });
        }
    }

    fn add_argument(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<TextareaState>> {
        let form = self.forms.open.as_mut()?;
        let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).submit_on_enter(true).placeholder("--argument"));
        let _subscription = Self::watch(&field, window, cx);
        form.made += 1;
        form.arguments.push(Argument { id: form.made, field: field.clone(), _subscription });
        cx.notify();
        Some(field)
    }

    fn remove_argument(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.forms.open else { return };
        form.arguments.retain(|argument| argument.id != id);
        if form.arguments.is_empty() {
            self.add_argument(window, cx);
        }
        cx.notify();
    }

    fn add_pair(&mut self, held: Option<Held>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.forms.open else { return };
        let (named, hidden) = (t(cx, "Key"), if held.is_some() { t(cx, "Leave empty to keep the saved value") } else { t(cx, "Value") });
        let key = cx.new(|cx| InputState::new(window, cx).placeholder(named));
        let value = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(hidden));
        if held.is_none() {
            key.update(cx, |field, cx| field.focus(window, cx));
        }
        let subscriptions = [&key, &value].map(|field| Self::watch(field, window, cx));
        form.made += 1;
        let pair = Pair { id: form.made, held, replaced: false, key, value, _subscriptions: subscriptions };
        form.pairs_mut().push(pair);
        cx.notify();
    }

    fn replace_value(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pair) = self.forms.open.as_mut().and_then(|form| form.pairs_mut().iter_mut().find(|pair| pair.id == id)) {
            pair.replaced = true;
            pair.value.update(cx, |field, cx| field.focus(window, cx));
        }
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.forms.close();
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone().filter(|_| self.forms.held.is_none()) else { return };
        self.split_command(window, cx);
        let Some(form) = &self.forms.open else { return };
        let draft = form.draft(cx);
        if !draft.ready() {
            return;
        }
        let input = match draft.input(form.saved.as_ref()) {
            Ok(Some(input)) => input,
            Ok(None) => return self.close(cx),
            Err(problem) => {
                let field = t(cx, draft.kind.pairs().1);
                let text = match problem {
                    Problem::NoKey => t_with(cx, "{{field}} contains a value without a key.", &[("field", Arg::Str(&field))]),
                    Problem::Twice(key) => t_with(cx, "{{field}} contains duplicate key \"{{key}}\".", &[("field", Arg::Str(&field)), ("key", Arg::Str(&key))]),
                };
                self.forms.problem = Some((text, None));
                return cx.notify();
            }
        };
        let (method, failed) = match &form.saved {
            Some(_) => ("mcp/saveMcpServer", "Couldn't save the MCP server."),
            None => ("mcp/addMcpServer", "Couldn't add the MCP server."),
        };
        let save = self.forms.save();
        let asked = core.spawn(call(core.client.clone(), method, json!({ "input": input })));
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                match answer {
                    Some(Ok(answer)) => {
                        if panel.forms.answered(save, None) {
                            panel.adopt(&answer);
                        }
                    }
                    Some(Err(error)) => {
                        log::warn!("{method}: {error}");
                        let problem = panel.words(&error, failed, cx);
                        panel.forms.answered(save, Some(problem));
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REFUSED_WITHIN).await;
            let _ = this.update(cx, |panel, cx| {
                // Without a connection the save has not reached the core, and there is nothing yet to show in the list.
                if matches!(core.client.status(), ConnectionStatus::Ready { .. }) && panel.forms.taken(save) {
                    panel.read_now(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    // ── what is drawn ──

    /// A button that Tab reaches, and Enter or Space presses.
    fn button(&self, id: impl Into<ElementId>, label: SharedString, look: Look, enabled: bool, app: &AppTheme) -> Stateful<Div> {
        let ring = app.border_strong;
        widgets::action(id, label, look, enabled, app)
            .border_1()
            .border_color(transparent_black())
            .when(enabled, |button| button.tab_index(0).focus_visible(move |style| style.border_color(ring)))
    }

    fn add_button(&self, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let connected = self.core.is_some();
        self.button("add-mcp", t(cx, "Add MCP server"), Look::Primary, connected, app)
            .when(connected, |button| button.on_click(cx.listener(|this, _, window, cx| this.open(None, window, cx))))
    }

    fn list(&self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(servers) = &self.servers else {
            let waiting = if self.core.is_some() { "Loading MCP servers…" } else { "Not connected" };
            return widgets::card(vec![div().py(px(20.)).child(widgets::muted(t(cx, waiting), app)).into_any_element()], app).into_any_element();
        };
        if servers.is_empty() {
            let about = t(cx, "MCP servers give the agent more tools, such as searching your issues or reading a database.");
            let words = v_flex()
                .gap(px(4.))
                .child(div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(t(cx, "No MCP servers yet")))
                .child(widgets::muted(about, app));
            let empty = v_flex().w_full().items_start().py(px(20.)).gap(px(14.)).child(words).child(self.add_button(app, cx));
            return widgets::card(vec![empty.into_any_element()], app).into_any_element();
        }
        let rows = servers.iter().enumerate().map(|(at, server)| self.row(server, at + 1 == servers.len(), app, cx)).collect();
        widgets::group(t(cx, "MCP servers"), Some(self.add_button(app, cx).into_any_element()), rows, app).into_any_element()
    }

    fn row(&self, server: &Server, last: bool, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let name = SharedString::from(server.name.clone());
        let id = |what: &str| SharedString::from(format!("{what}-{name}"));
        let changing = self.changing.get(&server.name);
        let idle = self.core.is_some() && changing.is_none();
        let on = changing.copied().flatten().unwrap_or(server.enabled);
        let (state, tone) = server.state.words();
        let title = h_flex()
            .flex_wrap()
            .gap_x(px(8.))
            .gap_y(px(4.))
            .child(
                div()
                    .id(id("mcp-name"))
                    .max_w_full()
                    .truncate()
                    .text_size(app.font_ui)
                    .line_height(app.line_ui)
                    .font_weight(fonts::LABEL)
                    .text_color(app.text)
                    .child(name.clone())
                    .tooltip({
                        let name = name.clone();
                        move |window, cx| Tooltip::new(name.clone()).build(window, cx)
                    }),
            )
            .child(widgets::pill(t(cx, state), tone, app));
        let mut about: Vec<SharedString> = Vec::new();
        about.extend(server.plugin.as_ref().map(|plugin| SharedString::from(format!("{} {plugin}", t(cx, "Plugin")))));
        about.extend(server.kind.map(|kind| t(cx, kind.label())));
        about.extend(Some(&server.place).filter(|place| !place.is_empty()).map(SharedString::from));
        if server.state == State::Connected {
            about.push(t_with(cx, "{{count}} tools", &[("count", Arg::Int(server.tools))]));
        }
        let copy = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(4.))
            .child(title)
            .child(widgets::muted(about.join(" · "), app).truncate())
            .children(self.trouble(server, app, cx));
        let sign_in = (server.state == State::SignIn && server.account.is_some()).then(|| {
            let server = server.clone();
            self.button(id("mcp-sign-in"), t(cx, "Sign in"), Look::Primary, idle, app)
                .when(idle, |button| button.on_click(cx.listener(move |this, _, window, cx| this.sign_in(&server, window, cx))))
        });
        let switch = Switch::new(id("mcp-on")).checked(on).disabled(!idle || !server.switchable).on_click({
            let name = server.name.clone();
            cx.listener(move |this, on: &bool, _, cx| this.switch(&name, *on, cx))
        });
        h_flex()
            .w_full()
            .items_start()
            .py(px(12.))
            .gap(px(16.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(copy)
            .child(h_flex().flex_none().min_h(px(28.)).gap(px(8.)).children(sign_in).child(switch).child(self.menu(server, idle, app, cx)))
            .into_any_element()
    }

    /// Why the server does not work, or what is amiss with one that does. The whole of the core's text is in the tooltip.
    fn trouble(&self, server: &Server, app: &AppTheme, cx: &App) -> Option<Stateful<Div>> {
        let error = server.error.as_ref().filter(|_| server.state == State::Failed);
        let warnings: &[String] = if server.enabled { &server.warnings } else { &[] };
        if error.is_none() && warnings.is_empty() {
            return None;
        }
        let warnings = warnings.iter().map(|warning| match unset_variables(warning) {
            Some(names) => t_with(cx, "These environment variables are not set: {{names}}", &[("names", Arg::Str(names))]),
            None => SharedString::from(warning),
        });
        let reason = error.map(|error| reason_lines(error, app, cx));
        let whole = error.map(|error| SharedString::from(error.chars().take(2000).collect::<String>()));
        Some(
            v_flex()
                .id(SharedString::from(format!("mcp-trouble-{}", server.name)))
                .w_full()
                .gap(px(2.))
                .text_size(app.font_meta)
                .line_height(app.line_meta)
                .children(reason)
                .children(warnings.map(|warning| div().text_color(app.warning).child(warning)))
                .when_some(whole, |lines, whole| lines.tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx))),
        )
    }

    fn menu(&self, server: &Server, idle: bool, app: &AppTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut offers: Vec<(SharedString, Act)> = Vec::new();
        if server.editable {
            offers.push((t(cx, "Edit"), Self::edit));
        }
        if server.enabled {
            offers.push((t(cx, "Reconnect"), Self::reconnect));
        }
        if server.account.is_some() {
            match server.signed_in {
                true => offers.push((t(cx, "Sign out"), Self::sign_out)),
                false if server.enabled => offers.push((t(cx, "Sign in"), Self::sign_in)),
                false => {}
            }
        }
        let remove = server.removable.then(|| t(cx, "Remove"));
        let nothing = offers.is_empty() && remove.is_none();
        let (panel, server) = (cx.entity().downgrade(), server.clone());
        Button::new(SharedString::from(format!("mcp-more-{}", server.name)))
            .ghost()
            .size(px(28.))
            .icon(Icon::new(IconName::Ellipsis).size(px(16.)).text_color(app.icon_muted))
            .tooltip(t(cx, "More actions"))
            .disabled(!idle || nothing)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let item = |label: &SharedString, act: Act| {
                    let (panel, server) = (panel.clone(), server.clone());
                    PopupMenuItem::new(label.clone()).on_click(move |_, window, cx| {
                        let _ = panel.update(cx, |panel, cx| act(panel, &server, window, cx));
                    })
                };
                let menu = offers.iter().fold(menu, |menu, (label, act)| menu.item(item(label, *act)));
                match &remove {
                    Some(label) if offers.is_empty() => menu.item(item(label, Self::remove).danger()),
                    Some(label) => menu.separator().item(item(label, Self::remove).danger()),
                    None => menu,
                }
            })
    }

    /// The title over the fields, with what can be done beside it: the fields may be longer than the window.
    fn form_head(&self, form: &Form, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let saving = self.forms.held.is_some();
        let ready = self.core.is_some() && !saving && form.draft(cx).ready();
        let title = form.saved.as_ref().map_or_else(|| t(cx, "Add MCP server"), |saved| SharedString::from(&saved.name));
        let title =
            div().flex_1().min_w_0().truncate().text_size(app.font_body).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text).child(title);
        let cancel = self
            .button("cancel-mcp", t(cx, "Cancel"), Look::Plain, !saving, app)
            .when(!saving, |button| button.on_click(cx.listener(|this, _, _, cx| this.close(cx))));
        let save = self
            .button("save-mcp", t(cx, if saving { "Saving…" } else { "Save" }), Look::Primary, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, window, cx| this.save(window, cx))));
        h_flex().w_full().gap(px(8.)).child(title).child(cancel).child(save)
    }

    fn fields(&self, form: &Form, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let section = |title: SharedString, help: Vec<(SharedString, Hsla)>, last: bool| {
            let help = help.into_iter().map(|(help, ink)| widgets::muted(help, app).text_color(ink));
            let head = v_flex()
                .gap(px(4.))
                .child(div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title))
                .children(help);
            v_flex().w_full().py(px(14.)).gap(px(8.)).when(!last, |section| section.border_b_1().border_color(app.border_muted)).child(head)
        };
        let muted = app.text_muted;
        let mut fields = Vec::new();
        if form.saved.is_none() {
            let typed = form.name.read(cx).value();
            let ink = if typed.trim().is_empty() || nameable(&typed) { muted } else { app.danger };
            let help = t(cx, "Letters a to z, digits, dots, hyphens and underscores. It cannot be changed later.");
            fields.push(section(t(cx, "Name"), vec![(help, ink)], false).child(widgets::field(&form.name, app)));
        }
        let kinds = Kind::ALL.map(|kind| {
            let look = if kind == form.kind { Look::Primary } else { Look::Plain };
            self.button(kind.label(), t(cx, kind.label()), look, true, app).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = &mut this.forms.open {
                    form.kind = kind;
                }
                cx.notify();
            }))
        });
        fields.push(section(t(cx, "Connection"), vec![(t(cx, form.kind.about()), muted)], false).child(h_flex().gap(px(6.)).children(kinds)));
        match form.kind {
            Kind::Command => {
                let help = t(cx, "The program that starts the server. You can paste a whole command line.");
                fields.push(section(t(cx, "Command"), vec![(help, muted)], false).child(widgets::field(&form.command, app)));
                let arguments: Vec<_> = form.arguments.iter().map(|argument| self.argument(argument, form.arguments.len() == 1, app, cx)).collect();
                let add = self.button("add-argument", t(cx, "Add"), Look::Plain, true, app).on_click(cx.listener(|this, _, window, cx| {
                    if let Some(field) = this.add_argument(window, cx) {
                        field.update(cx, |field, cx| field.focus(window, cx));
                    }
                }));
                let section = section(t(cx, "Arguments"), vec![(t(cx, "One command argument per row."), muted)], false);
                fields.push(section.children(arguments).child(h_flex().child(add)));
            }
            Kind::Address => fields.push(section(t(cx, "Address"), vec![], false).child(widgets::field(&form.address, app))),
        }
        let (_, title, help) = form.kind.pairs();
        let hidden = t(cx, "Saved values are not shown. Write ${NAME} to use an environment variable of this computer.");
        let lines: Vec<_> = form.pairs().iter().map(|pair| self.pair(pair, app, cx)).collect();
        let add = self.button("add-pair", t(cx, "Add"), Look::Plain, true, app).on_click(cx.listener(|this, _, window, cx| this.add_pair(None, window, cx)));
        fields.push(section(t(cx, title), vec![(t(cx, help), muted), (hidden, muted)], true).children(lines).child(h_flex().child(add)));
        widgets::card(fields.into_iter().map(IntoElement::into_any_element).collect(), app).into_any_element()
    }

    fn argument(&self, argument: &Argument, only: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let id = argument.id;
        let field = Textarea::new(&argument.field).aria_label(t(cx, "Arguments")).appearance(false).bordered(false);
        // With a single line it is as tall as the other fields, and its text begins where theirs does.
        let field = field.small().text_size(app.font_ui).line_height(app.line_ui);
        let plate = div().flex_1().min_w_0().px(px(2.)).py(px(3.)).rounded(app.radius_md).bg(app.bg_base).border_1().border_color(app.border);
        let field = plate.child(field);
        // The only one there is, and empty: nothing to take away.
        let nothing = only && argument.field.read(cx).value().is_empty();
        let remove = (!nothing)
            .then(|| remove_button("remove-argument", id, app, cx).on_click(cx.listener(move |this, _, window, cx| this.remove_argument(id, window, cx))));
        h_flex().w_full().items_start().gap(px(8.)).child(field).child(div().flex_none().w(px(28.)).py(px(2.)).children(remove))
    }

    fn pair(&self, pair: &Pair, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let id = pair.id;
        let plain = |text: SharedString| div().w_full().min_w_0().px(px(10.)).truncate().text_size(app.font_ui).line_height(app.line_ui).child(text);
        let key = match &pair.held {
            Some(held) => plain(held.key.clone().into()).text_color(app.text),
            None => widgets::field(&pair.key, app),
        };
        let value = match &pair.held {
            Some(held) if !pair.replaced => {
                let shown = held.reference.clone().map_or(SharedString::new_static("••••••••"), SharedString::from);
                let replace = self
                    .button(("replace-pair", id), t(cx, "Replace"), Look::Plain, true, app)
                    .on_click(cx.listener(move |this, _, window, cx| this.replace_value(id, window, cx)));
                h_flex().w_full().gap(px(8.)).child(plain(shown).flex_1().text_color(app.text_muted)).child(replace)
            }
            _ => secret_field(&pair.value, app),
        };
        let remove = remove_button("remove-pair", id, app, cx).on_click(cx.listener(move |this, _, _, cx| {
            if let Some(form) = &mut this.forms.open {
                form.pairs_mut().retain(|pair| pair.id != id);
            }
            cx.notify();
        }));
        h_flex()
            .w_full()
            .min_h(px(32.))
            .gap(px(8.))
            .child(h_flex().w(relative(0.36)).flex_none().child(key))
            .child(h_flex().flex_1().min_w_0().child(value))
            .child(remove)
    }
}

/// The cross at the end of a line of the form.
fn remove_button(name: &'static str, id: usize, app: &AppTheme, cx: &App) -> Button {
    Button::new((name, id)).ghost().size(px(28.)).icon(Icon::new(IconName::Close).size(px(14.)).text_color(app.icon_muted)).tooltip(t(cx, "Remove"))
}

/// A field whose text is dots until the person has it shown.
fn secret_field(state: &Entity<InputState>, app: &AppTheme) -> Div {
    div()
        .w_full()
        .h(px(32.))
        .rounded(app.radius_md)
        .bg(app.bg_base)
        .border_1()
        .border_color(app.border)
        .child(Input::new(state).appearance(false).bordered(false).mask_toggle().h(px(30.)).text_size(app.font_ui))
}

impl Render for McpPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow(cx);
        let app = AppTheme::global(cx).clone();
        let notice = |words: &Option<Words>| words.clone().map(|(summary, detail)| widgets::error_notice(summary, detail, &app));
        let page = v_flex().w_full().gap(px(16.));
        let Some(form) = &self.forms.open else {
            return page.children(notice(&self.error)).child(self.list(&app, cx));
        };
        page.on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
            let escape = event.keystroke.key == "escape" && !event.keystroke.modifiers.modified();
            if escape && this.forms.held.is_none() && this.forms.open.as_ref().is_some_and(|form| form.untouched(cx)) {
                this.close(cx);
            }
        }))
        .child(self.form_head(form, &app, cx))
        .children(notice(&self.forms.problem))
        .child(self.fields(form, &app, cx))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::{Value, json};

    use super::{Draft, Entry, FAILURES, Forms, Kind, Problem, Reason, Saved, Server, State, Words, code_key, command_line, reference};

    fn draft(kind: Kind) -> Draft {
        Draft { name: "issues".into(), kind, command: "npx".into(), arguments: vec!["-y".into()], address: "https://a.example/mcp".into(), pairs: Vec::new() }
    }

    fn typed(key: &str, value: &str) -> Entry {
        Entry::Typed(key.into(), value.into())
    }

    fn saved(config: Value) -> Saved {
        Saved::read(&json!({ "name": "issues", "enabled": true, "config": config })).unwrap()
    }

    #[test]
    fn a_new_server_names_its_kind_by_its_fields() {
        let command = Draft { pairs: vec![typed("TOKEN", "s3cret"), typed("", "")], ..draft(Kind::Command) };
        assert_eq!(command.input(None), Ok(Some(json!({ "name": "issues", "command": "npx", "args": ["-y"], "env": { "TOKEN": "s3cret" } }))));
        assert_eq!(draft(Kind::Address).input(None), Ok(Some(json!({ "name": "issues", "url": "https://a.example/mcp" }))));
    }

    #[test]
    fn a_change_names_what_is_new_and_what_goes_and_never_a_kept_value() {
        let saved =
            saved(json!({ "type": "stdio", "command": "npx", "args": ["-y"], "cwd": "/x", "env": { "TOKEN": "s3cret", "OLD": "1", "HOME_IS": "${HOME}" } }));
        assert_eq!(
            saved.pairs.iter().map(|held| (held.key.as_str(), held.reference.as_deref())).collect::<Vec<_>>(),
            [("TOKEN", None), ("OLD", None), ("HOME_IS", Some("${HOME}"))]
        );
        assert!(!format!("{saved:?}").contains("s3cret"), "the page forgets a value as it reads it");

        let kept = |keys: &[&str]| keys.iter().map(|key| Entry::Kept((*key).into())).collect::<Vec<_>>();
        let same = Draft { pairs: kept(&["TOKEN", "OLD", "HOME_IS"]), ..draft(Kind::Command) };
        assert_eq!(same.input(Some(&saved)), Ok(None));

        let mut pairs = kept(&["TOKEN", "HOME_IS"]);
        pairs.push(typed(" NEW ", " spaces stay "));
        let changed = Draft { pairs, arguments: vec!["-y".into(), "server".into()], ..draft(Kind::Command) };
        assert_eq!(
            changed.input(Some(&saved)),
            Ok(Some(json!({ "name": "issues", "originalName": "issues", "args": ["-y", "server"], "env": { "OLD": null, "NEW": " spaces stay " } })))
        );
        let replaced = Draft { pairs: vec![typed("TOKEN", "new"), Entry::Kept("OLD".into()), Entry::Kept("HOME_IS".into())], ..draft(Kind::Command) };
        assert_eq!(replaced.input(Some(&saved)).unwrap().unwrap()["env"], json!({ "TOKEN": "new" }));
        // Another kind is another connection: nothing of the old one is spoken of.
        assert_eq!(draft(Kind::Address).input(Some(&saved)), Ok(Some(json!({ "name": "issues", "originalName": "issues", "url": "https://a.example/mcp" }))));
    }

    #[test]
    fn a_name_stands_once_and_a_value_has_one() {
        let of = |kind, pairs| Draft { pairs, ..draft(kind) }.input(None).map(drop);
        assert_eq!(of(Kind::Command, vec![typed("", "x")]), Err(Problem::NoKey));
        assert_eq!(of(Kind::Command, vec![typed("A", "1"), typed("A", "2")]), Err(Problem::Twice("A".into())));
        assert_eq!(of(Kind::Command, vec![typed("A", "1"), typed("a", "2")]), Ok(()));
        assert_eq!(of(Kind::Address, vec![typed("Authorization", "1"), typed("authorization", "2")]), Err(Problem::Twice("authorization".into())));
    }

    #[test]
    fn the_form_is_ready_with_a_name_the_core_takes_and_a_place() {
        assert!(draft(Kind::Command).ready());
        for (name, ready) in [("GitHub_2.x", true), ("my server", false), ("내 서버", false), ("내서버2", false), ("-a", false), ("", false)] {
            assert_eq!(Draft { name: name.into(), ..draft(Kind::Command) }.ready(), ready, "{name}");
        }
        assert!(!Draft { address: String::new(), ..draft(Kind::Address) }.ready());
    }

    #[test]
    fn a_saved_argument_stays_byte_for_byte() {
        let script = "cd /tmp\nexec node tiny.mjs";
        let saved = saved(json!({ "command": "sh", "args": ["-c", script, " spaces \t", "", 8080] }));
        assert_eq!(saved.arguments, ["-c", script, " spaces \t", "8080"], "an empty one goes, as it does in the core");
        let same = Draft { command: "sh".into(), arguments: saved.arguments.clone(), ..draft(Kind::Command) };
        assert_eq!(same.input(Some(&saved)), Ok(None));
        let more = Draft { arguments: same.arguments.iter().cloned().chain(["--verbose".into()]).collect(), ..same };
        assert_eq!(more.input(Some(&saved)).unwrap().unwrap()["args"], json!(["-c", script, " spaces \t", "8080", "--verbose"]));
    }

    #[test]
    fn a_pasted_command_line_is_taken_apart() {
        let words = |text: &str| command_line(text).map(|(program, arguments)| (program, arguments.join("|")));
        let parts = |program: &str, arguments: &str| Some((program.to_owned(), arguments.to_owned()));
        assert_eq!(words("npx -y @a/server  /home/me"), parts("npx", "-y|@a/server|/home/me"));
        assert_eq!(words(r#""C:\Program Files\node.exe" 'a b' --x="1 2" """#), parts(r"C:\Program Files\node.exe", "a b|--x=1 2"));
        assert_eq!([words("npx"), words("npx 'open"), words("\"\""), words("")], [None, None, None, None]);
    }

    #[test]
    fn a_path_in_quotes_loses_them_and_leaves_the_arguments() {
        for (text, path) in [(r#""/opt/node 22/bin/node""#, "/opt/node 22/bin/node"), (r#""C:\Program Files\node.exe""#, r"C:\Program Files\node.exe")] {
            assert_eq!(command_line(text), Some((path.to_owned(), vec![])));
        }
    }

    fn page<'a>(forms: &'a Forms<&'static str>) -> (Option<&'static str>, Option<&'a str>, bool) {
        (forms.open, forms.problem.as_ref().map(|(summary, _)| summary.as_ref()), forms.held.is_some())
    }

    fn why(text: &'static str) -> Option<Words> {
        Some((text.into(), None))
    }

    #[test]
    fn an_answer_reaches_the_form_of_its_own_save() {
        // The first server is slow, so its form has left the page when the second is saved.
        let start = || {
            let mut forms = Forms::default();
            forms.open("a");
            let a = forms.save();
            assert!(forms.taken(a));
            assert_eq!(page(&forms), (None, None, false));
            forms.open("b");
            (a, forms.save(), forms)
        };
        let (a, b, mut forms) = start();
        assert!(forms.answered(a, None));
        assert_eq!(page(&forms), (Some("b"), None, true), "the second form still waits for its own answer");
        assert!(forms.answered(b, None));
        assert_eq!(page(&forms), (None, None, false));
        assert!(!forms.taken(b), "it is done before the wait for a refusal is over");

        // Both are slow: neither takes the other's place.
        let (a, b, mut forms) = start();
        assert!(forms.taken(b));
        assert!(forms.answered(b, None));
        assert!(forms.answered(a, why("a failed")));
        assert_eq!(page(&forms), (Some("a"), Some("a failed"), false));

        // The first fails while the second is on the page. That one stays, and is not blamed for it.
        let (a, b, mut forms) = start();
        assert!(forms.answered(a, why("a failed")));
        assert_eq!(page(&forms), (Some("b"), None, true));
        assert!(forms.answered(b, why("b refused")));
        assert_eq!(page(&forms), (Some("b"), Some("b refused"), false));
        forms.close();
        assert_eq!(page(&forms), (Some("a"), Some("a failed"), false), "the first comes back with its reason");
        forms.close();
        assert_eq!(page(&forms), (None, None, false));
    }

    #[test]
    fn what_was_typed_comes_back_when_the_core_is_gone() {
        let mut forms = Forms::default();
        forms.open("a");
        let a = forms.save();
        forms.taken(a);
        forms.open("b");
        let b = forms.save();
        forms.lost();
        assert_eq!(page(&forms), (Some("b"), None, false));
        assert!(!forms.answered(a, None) && !forms.answered(b, None), "nobody waits for the old core's answers");
        assert_eq!(page(&forms), (Some("b"), None, false));
        forms.close();
        assert_eq!(page(&forms), (Some("a"), None, false));
    }

    #[test]
    fn a_row_says_what_can_be_done_with_the_server() {
        let read = |row: Value, config: Value| Server::read(&row, &config).unwrap();
        let own = read(
            json!({ "name": "issues", "configured": true, "enabled": true, "status": "connected", "transport": "stdio", "toolCount": 3, "error": null }),
            json!({ "command": "/opt/node/bin/node", "env": { "TOKEN": "x" } }),
        );
        assert_eq!((own.kind, own.place.as_str(), own.state, own.tools), (Some(Kind::Command), "node", State::Connected, 3));
        assert!(own.editable && own.removable && own.switchable && own.account.is_none());

        let remote = read(
            json!({ "name": "linear", "configured": true, "enabled": true, "status": "sign-in required", "transport": "http", "oauth": { "signedIn": false } }),
            json!({ "url": "https://mcp.linear.app:8443/mcp?key=s3cret" }),
        );
        assert_eq!(
            (remote.place.as_str(), remote.state, remote.account.as_deref(), remote.signed_in),
            ("mcp.linear.app:8443", State::SignIn, Some("linear"), false)
        );

        let plugin = read(
            json!({ "name": "plugin_x", "configured": true, "enabled": false, "status": "disabled", "transport": "stdio",
                "owner": { "kind": "plugin", "id": "x" }, "pluginEnabled": false }),
            Value::Null,
        );
        assert!(!plugin.editable && !plugin.removable && !plugin.switchable);

        let accounts = read(
            json!({ "name": "notion", "configured": true, "enabled": true, "status": "sign-in required", "transport": "http", "connector": "notion",
                "accounts": [{ "name": "notion", "oauth": { "signedIn": true } },
                    { "name": "notion-2", "authRequired": true, "oauth": { "signedIn": false } }] }),
            Value::Null,
        );
        assert_eq!((accounts.account.as_deref(), accounts.signed_in), (Some("notion-2"), true), "the account that waits signs in");
        assert!(!accounts.editable && !accounts.removable && accounts.switchable);
        assert!(!read(json!({ "name": "stray", "configured": false, "status": "connected" }), Value::Null).switchable);
    }

    #[test]
    fn an_answer_lists_the_servers_whatever_it_answers() {
        let row = json!({ "name": "a", "status": "pending", "transport": "http" });
        let configs = json!({ "a": { "url": "https://a.example" } });
        for answer in [json!({ "servers": [row] }), json!({ "name": "a", "status": { "servers": [row] } })] {
            let servers = Server::list(&answer, &configs).unwrap();
            assert_eq!((servers[0].state, servers[0].place.as_str()), (State::Connecting, "a.example"));
        }
        assert_eq!(Server::list(&json!({ "ok": true }), &configs), None);
    }

    #[test]
    fn a_failure_is_told_in_words_with_what_the_server_wrote() {
        let read = |error: &str| {
            let reason = Reason::read(error);
            (reason.words.map(|(key, _)| key), reason.detail)
        };
        let ended = "MCP error -32000: Connection closed\n--- server stderr (tail) ---\none\ntwo\n\nthree\nfour";
        assert_eq!(read(ended), (Some("The server ended before it was ready."), "two\nthree\nfour".into()));
        assert_eq!(Reason::read("spawn no-such ENOENT").words, Some(("{{name}} was not found. Install it, then check again.", Some("no-such".into()))));
        assert_eq!(read("transport error: request failed: error sending request").0, Some("Could not reach the server. Check the address and try again."));
        assert_eq!(read("request failed: timed out").0, Some("The server did not respond in time."));
        assert_eq!(read("transport error: HTTP 403: no"), (None, "HTTP 403: no".into()));
    }

    #[test]
    fn a_value_is_shown_only_when_it_names_a_variable() {
        assert_eq!((reference("${TOKEN}"), reference("Bearer ${TOKEN}")), (Some("${TOKEN}"), Some("Bearer ${TOKEN}")));
        for hidden in ["s3cret", "Bearer s3cret", "s3cret${X}", "${}", "${A:-s3cret}", ""] {
            assert_eq!(reference(hidden), None, "{hidden}");
        }
    }

    #[test]
    fn the_words_kept_in_tables_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let states = [State::Connected, State::Connecting, State::SignIn, State::Failed, State::Off, State::Away].map(|state| state.words().0);
        let kinds = Kind::ALL.iter().flat_map(|kind| [kind.label(), kind.about(), kind.pairs().1, kind.pairs().2]);
        let reasons = ["The server did not respond in time.", "The server ended before it was ready."];
        for text in FAILURES.iter().map(|(_, key)| *key).chain(states).chain(kinds).chain(reasons) {
            assert_ne!(ko.t(text), text);
        }
        assert_eq!(code_key("MCP_NAME_TAKEN"), Some("That name is already in use. Choose another name."));
    }
}
