//! What "@" and "$" in the message field name: files of the session's project and skills (use-composer-palettes.ts,
//! composer-mention-rows.ts, composer-skill-mentions.tsx). It finds the sign that is being typed, asks the core for what may be
//! meant by it, and writes the name. `palette.rs` draws the list, `composer.rs` puts the name into the text.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use coy_presentation::Row;
use coy_presentation::search::{self, FileSearch, Match};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::{App, AppContext, Context, SharedString, Task};
use mixdog_app_protocol::error::ErrorData;
use mixdog_app_server_client::{CallOptions, ClientError, ClientEvent, ConnectionStatus, ProtocolClient, engine::Client};
use mixdog_view_model::display::skill_mentions::{is_in_markdown_code, is_reserved_mention_name};
use serde_json::{Value, json};
use tokio::sync::{broadcast::error::RecvError, mpsc, watch};

use crate::commands;
use crate::connection::Core;
use crate::palette::{Line, Listing, Note, Pick};
use crate::strings::t;

// ── the text ──

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    File,
    Skill,
}

/// The sign that is being typed, with a list of what may follow it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: Kind,
    /// From the sign to the cursor, in bytes.
    pub range: Range<usize>,
    /// What stands after the sign.
    pub query: String,
}

/// What may stand before "@" and "$". After anything else they are part of a word, as in an address.
fn opens(before: Option<char>) -> bool {
    before.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '"' | '\''))
}

/// The token that ends at the cursor.
pub fn token_at(text: &str, cursor: usize) -> Option<Token> {
    let before = text.get(..cursor)?;
    // A command is all there is in the field.
    if cursor == text.len()
        && let Some(query) = commands::being_typed(text)
    {
        return Some(Token { kind: Kind::Command, range: 0..cursor, query: query.to_owned() });
    }
    file_at(before).or_else(|| skill_at(text, before))
}

/// "@" and a part of a path. A name with a space is typed in quotes, as it is written.
fn file_at(before: &str) -> Option<Token> {
    before.rmatch_indices('@').find_map(|(at, _)| {
        let ahead = before[..at].chars().next_back();
        let rest = &before[at + 1..];
        let query = match rest.strip_prefix('"') {
            // This quote ends one that began before the "@".
            Some(_) if ahead == Some('"') => return None,
            Some(quoted) => quoted_name(quoted).err().filter(|name| !name.contains('\n'))?,
            None => Some(rest.to_owned()).filter(|name| !name.contains(ends_bare))?,
        };
        opens(ahead).then_some(Token { kind: Kind::File, range: at..before.len(), query })
    })
}

/// "$" and a part of a skill's name. In code it is a variable of a shell.
fn skill_at(text: &str, before: &str) -> Option<Token> {
    let at = before.rfind('$')?;
    let ahead = before[..at].chars().next_back();
    let query = &before[at + 1..];
    let is_name = query.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !query.starts_with('-') && query.len() <= 64;
    let in_code = || is_in_markdown_code(text, before[..at].encode_utf16().count() as i64);
    (is_name && (opens(ahead) || ahead == Some('`')) && !in_code()).then(|| Token { kind: Kind::Skill, range: at..before.len(), query: query.to_owned() })
}

/// The name in quotes that begins here and the bytes it takes with its last quote. `Err` has a name whose quote is still open.
fn quoted_name(text: &str) -> Result<(String, usize), String> {
    let mut name = String::new();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Ok((name, at + 1)),
            '\\' => name.push(chars.next_if(|(_, next)| matches!(next, '"' | '\\')).map_or('\\', |(_, next)| next)),
            c => name.push(c),
        }
    }
    Err(name)
}

/// What a name without quotes cannot have in it.
fn ends_bare(c: char) -> bool {
    c.is_whitespace() || c == '"'
}

/// What ends a sentence or a bracket is no part of the path that stands before it.
const TRAILING: [char; 10] = ['.', ',', ';', ':', '!', '?', ')', ']', '}', '\''];

/// A path as it is written into the text. One that would not be read back whole is in quotes, like the path of a dropped file.
pub fn file_mention(path: &str) -> String {
    if path.contains(ends_bare) || path.ends_with(TRAILING) { format!("@\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\"")) } else { format!("@{path}") }
}

/// The paths that a text names, in its order.
fn files_named(text: &str) -> Vec<String> {
    let named = text.match_indices('@').filter_map(|(at, _)| {
        let (ahead, rest) = (text[..at].chars().next_back(), &text[at + 1..]);
        let path = match rest.strip_prefix('"').filter(|_| ahead != Some('"')) {
            Some(quoted) => quoted_name(quoted).ok()?.0,
            None => rest.split(ends_bare).next()?.trim_end_matches(TRAILING).replace('\\', "/"),
        };
        (opens(ahead) && !path.is_empty()).then_some(path)
    });
    named.collect()
}

// ── the files ──

/// The file by which the core knows a project again, and its folder. They appear when a folder becomes a project, and are nobody's work.
const MARKER: [&str; 2] = [".coy/project.id", ".coy/"];
/// How many of the files that were named or changed lately stand over the others.
const RECENT: usize = 5;
/// How many files the core answers with.
const FOUND: u32 = 100;
/// How many changed files are asked when they changed.
const DATED: usize = 500;
/// For how long nothing may be typed before the core is asked (`MENTION_SEARCH_DEBOUNCE_MS`).
const PAUSE: Duration = Duration::from_millis(120);
/// For how long the lines wait for the recent files, which stand over the others. git can take seconds in a large project.
const HEAD_START: Duration = Duration::from_millis(300);

/// `path` as it is written inside the project; `None` when it lies elsewhere. Windows does not tell capitals from small letters.
fn inside(project: &str, path: &str) -> Option<String> {
    let slashes = |path: &str| if cfg!(windows) { path.replace('\\', "/") } else { path.to_owned() };
    let (project, path) = (slashes(project), slashes(path));
    let project = project.trim_end_matches('/');
    let start = path.get(..project.len())?;
    let same = if cfg!(windows) { start.to_lowercase() == project.to_lowercase() } else { start == project };
    Some(path[project.len()..].strip_prefix('/').filter(|_| same)?.to_owned())
}

/// The project's files that the messages name, the last first. Whether they are there is not known yet.
fn named_in<'a>(messages: impl DoubleEndedIterator<Item = &'a str>, project: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for path in messages.rev().flat_map(|text| files_named(text).into_iter().rev()) {
        let path = path.strip_prefix("./").unwrap_or(&path);
        let path = if Path::new(path).has_root() { inside(project, path) } else { Some(path.to_owned()) };
        if let Some(path) = path.filter(|path| !path.ends_with('/') && !path.split('/').any(|part| part == ".." || part.is_empty()) && !found.contains(path)) {
            found.push(path);
        }
    }
    found
}

/// The files that git reports as changed (`git/status`), new ones among them and deleted ones not.
fn changed_in(status: &Value, project: &str) -> Vec<String> {
    let root = status["root"].as_str().unwrap_or_default();
    let files = status["files"].as_array().into_iter().flatten().filter(|file| file["index"] != "D" && file["worktree"] != "D");
    let paths = files.filter_map(|file| file["path"].as_str()).filter(|path| !path.ends_with('/'));
    paths.filter_map(|path| inside(project, &format!("{root}/{path}"))).filter(|path| !MARKER.contains(&path.as_str())).collect()
}

/// The files that the person may mean before anything is typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Recent {
    named: Vec<String>,
    changed: Vec<String>,
}

/// Looks at the files: those that are named have to be there, and of the changed ones the last changed comes first.
fn look(named: Vec<String>, status: Option<Value>, project: &str) -> Recent {
    let folder = Path::new(project);
    let status = status.unwrap_or_default();
    let mut changed = changed_in(&status, project);
    // git names the folder without the links on the way to it.
    if changed.is_empty()
        && let Ok(real) = folder.canonicalize()
    {
        changed = changed_in(&status, &real.to_string_lossy());
    }
    changed.truncate(DATED);
    changed.sort_by_cached_key(|path| std::cmp::Reverse(folder.join(path).metadata().and_then(|file| file.modified()).ok()));
    Recent { named: named.into_iter().filter(|path| folder.join(path).is_file()).take(RECENT * 4).collect(), changed }
}

struct FileRow {
    path: String,
    /// Why it stands over the others.
    recent: Option<&'static str>,
    matched: Range<usize>,
}

/// The files for `query`: up to five of the recent ones that match, then what the core found.
fn file_rows(recent: &Recent, found: &[String], query: &str) -> Vec<FileRow> {
    let named = recent.named.iter().map(|path| (path, "Mentioned"));
    let changed = recent.changed.iter().filter(|path| !recent.named.contains(path)).map(|path| (path, "Changed"));
    let mut top: Vec<(&String, &'static str, Match)> =
        named.chain(changed).filter_map(|(path, why)| Some((path, why, search::matched(path, query)?))).collect();
    if !query.trim().is_empty() {
        top.sort_by(|a, b| search::compare((a.0, &a.2), (b.0, &b.2)));
    }
    top.truncate(RECENT);
    let others = found.iter().filter(|path| !MARKER.contains(&path.as_str()) && top.iter().all(|(taken, ..)| taken != path));
    // The list may still answer an earlier query.
    let others: Vec<_> =
        others.map(|path| FileRow { path: path.clone(), recent: None, matched: search::matched(path, query).map_or(0..0, |found| found.range) }).collect();
    top.into_iter().map(|(path, why, found)| FileRow { path: path.clone(), recent: Some(why), matched: found.range }).chain(others).collect()
}

fn file_line(row: FileRow, heading: Option<&'static str>) -> Line {
    let folder = row.path.trim_end_matches('/').rfind('/').map_or(0, |at| at + 1);
    Line {
        pick: Pick::File(row.path.clone()),
        heading,
        icon: Some(Icon::from(if row.path.ends_with('/') { IconName::Folder } else { IconName::File })),
        faint: 0..folder,
        matched: row.matched,
        name: row.path.into(),
        about: None,
        chip: row.recent,
    }
}

// ── the search ──

/// What is asked of a search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Question {
    query: String,
    /// The person said that the folder shall become a project.
    add: bool,
}

/// What came of it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    Files(Vec<String>),
    /// The folder is no project of the core's: it never was one, or the person took it out of them.
    NoProject,
    Failed,
}

struct Answer {
    query: String,
    found: Found,
}

/// Searches `project` for what is asked, until nobody asks any more.
async fn search_files(client: Arc<Client>, project: String, mut asked: watch::Receiver<Question>, answers: mpsc::UnboundedSender<Answer>) {
    let mut events = client.events();
    let mut open: Option<FileSearch> = None;
    let mut ask = true;
    // Why the core does not search here. It is not asked again with every letter.
    let mut refused: Option<Found> = None;
    loop {
        if std::mem::take(&mut ask) {
            let question = asked.borrow_and_update().clone();
            if question.add {
                refused.take_if(|why| *why == Found::NoProject);
            }
            if refused.is_none()
                && let Err(error) = ask_for(&client, &project, &mut open, &question).await
            {
                refused = Some(if is_no_project(&error) && !question.add {
                    Found::NoProject
                } else {
                    log::warn!("the files of a project could not be searched: {error}");
                    Found::Failed
                });
            }
            if let Some(found) = refused.clone() {
                let _ = answers.send(Answer { query: question.query, found });
            }
        }
        tokio::select! {
            changed = asked.changed() => {
                if changed.is_err() {
                    break;
                }
                while let Ok(Ok(())) = tokio::time::timeout(PAUSE, asked.changed()).await {}
                ask = true;
            }
            event = events.recv() => match event {
                Ok(ClientEvent::Notification(notification)) => {
                    if let Some((search, files)) = open.as_ref().and_then(|search| Some((search, search.read(&notification)?))) {
                        let _ = answers.send(Answer { query: search.asked().unwrap_or_default().to_owned(), found: Found::Files(files) });
                    }
                }
                // The search went with the connection it was opened on.
                Ok(ClientEvent::Status(ConnectionStatus::Ready { .. })) => (open, ask, refused) = (None, true, None),
                // The answer may be among what was missed.
                Err(RecvError::Lagged(_)) => ask = true,
                Err(RecvError::Closed) => return,
                Ok(_) => {}
            }
        }
    }
    if let Some(search) = open {
        // First the feed, so that the client looks for nothing more on it.
        for (method, params) in [("feed/unsubscribe", json!({ "feedId": search.feed() })), ("search/stop", json!({ "sessionId": search.id() }))] {
            if let Err(error) = client.call_raw(method, params, CallOptions::default()).await {
                log::debug!("{method}: {error}");
            }
        }
    }
}

/// Asks the core a question, in a search of its own that is opened first when there is none or when the core has lost it.
async fn ask_for(client: &Client, project: &str, open: &mut Option<FileSearch>, question: &Question) -> Result<(), ClientError> {
    for lost in [false, true] {
        let search = match open {
            Some(search) => search,
            None => open.insert(open_search(client, project, question.add).await?),
        };
        match client.call_raw("search/update", search.ask(&question.query), CallOptions::default()).await {
            Err(ClientError::Rpc(_)) if !lost => *open = None,
            answer => return answer.map(drop),
        }
    }
    Ok(())
}

/// The core searches projects alone, and does not take a folder for one because a task works in it. To make it one writes a file into
/// it, and brings it back into a list that the person may have taken it out of: only when they say so (`add`).
async fn open_search(client: &Client, project: &str, add: bool) -> Result<FileSearch, ClientError> {
    static OPENED: AtomicU64 = AtomicU64::new(0);
    let search = FileSearch::new(format!("coy-desktop-{}-{}", std::process::id(), OPENED.fetch_add(1, Ordering::Relaxed)));
    let start = async |folder: &str| {
        let params = json!({ "sessionId": search.id(), "roots": [folder], "limit": FOUND, "includeDirectories": true });
        client.call_raw("search/start", params, CallOptions::default()).await.map(drop)
    };
    let mut started = start(project).await;
    // A project is known by its real path, and a link to it is refused.
    if started.as_ref().is_err_and(is_no_project)
        && let Some(real) = real_path(project).await
    {
        started = start(&real).await;
    }
    if add && started.as_ref().is_err_and(is_no_project) {
        let made = client.call_raw("project/create", json!({ "path": project }), CallOptions::default()).await?;
        started = start(made["project"]["path"].as_str().unwrap_or(project)).await;
    }
    started?;
    // The client hands on what comes on a feed only when it was asked for by this name.
    client.call_raw("feed/subscribe", json!({ "feedId": search.feed() }), CallOptions::default()).await?;
    Ok(search)
}

/// Where a path with links on the way leads; `None` when it has none.
async fn real_path(folder: &str) -> Option<String> {
    let path = folder.to_owned();
    let real = tokio::task::spawn_blocking(move || std::fs::canonicalize(path)).await.ok()?.ok()?;
    let real = real.to_str()?;
    // Windows writes such a path with a sign of its own before it, and the core without.
    let real = real.strip_prefix(r"\\?\").unwrap_or(real);
    (real != folder).then(|| real.to_owned())
}

fn is_no_project(error: &ClientError) -> bool {
    matches!(error.error_data(), Some(ErrorData::DomainError { code: Some(code), .. }) if code == "PROJECT_UNAVAILABLE")
}

// ── the skills ──

#[derive(Clone, Debug, PartialEq, Eq)]
struct Skill {
    name: String,
    /// What it does, on one line. For a skill of Coy's own it is a key of the catalogs.
    about: String,
}

/// What Coy's own skills do, in Mixdog's words (skill-presentation.ts): their files say it to the model, in English.
const BUILT_IN: [(&str, &str); 17] = [
    ("browser-use", "Browse websites and complete tasks using signed-in sessions."),
    ("computer-use", "Operate desktop apps with the mouse and keyboard."),
    ("docx", "Create, edit, and review Word documents."),
    ("pdf", "Read, create, and edit PDF documents."),
    ("xlsx", "Create and analyze spreadsheets and CSV data."),
    ("pptx", "Create, edit, and review slide presentations."),
    ("image", "Generate and edit still images."),
    ("video", "Generate, extend, and animate videos."),
    ("history-recall", "Find information from previous conversations."),
    ("memory-management", "Manage saved user preferences and constraints."),
    ("local-provider", "Download and run AI models on this device."),
    ("setup", "Configure models, tools, and application settings."),
    ("setup-guide", "Guide first setup and explain Coy concepts."),
    ("skill-creator", "Create, review, and improve reusable skills."),
    ("code-tidy", "Format, lint, and tidy code across languages."),
    ("test-suite", "Write, run, and maintain tests without overloading your machine."),
    ("visualize", "Show mockups, documents, and other results beside the chat."),
];

/// The skills that a "$" in this session calls (`skills/skillsStatus`), in the core's order: the person's own come first.
fn skills_in_use(status: &Value) -> Vec<Skill> {
    let mut skills: Vec<Skill> = Vec::new();
    for skill in status["skills"].as_array().into_iter().flatten() {
        let name = skill["name"].as_str().unwrap_or_default().trim();
        let usable = skill["state"] == "inUse" && skill["activeHere"] != false && !name.is_empty() && !is_reserved_mention_name(name);
        if !usable || skills.iter().any(|known| known.name == name) {
            continue;
        }
        let own_words = || skill["description"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let built_in = BUILT_IN.iter().find(|(built_in, _)| skill["source"] == "builtin" && *built_in == name);
        skills.push(Skill { name: name.to_owned(), about: built_in.map_or_else(own_words, |(_, about)| (*about).to_owned()) });
    }
    skills
}

/// Those whose name begins with `query`, then those that have it further on, each with the part that matches.
fn skill_rows<'a>(skills: &'a [Skill], query: &str) -> Vec<(&'a Skill, Range<usize>)> {
    let mut rows: Vec<_> = skills.iter().filter_map(|skill| skill.name.find(query).map(|at| (skill, at..at + query.len()))).collect();
    rows.sort_by_key(|(_, matched)| matched.start > 0);
    rows
}

// ── what the lists show ──

/// The line that makes the folder a project, and what the person has to know of it.
const ADD_PROJECT: &str = "Add this folder to your projects";
const ADD_WRITES: &str = "Coy can then search its files, and puts a small file into it: .coy/project.id";

/// The files of one list, from the "@" on until it goes.
struct Files {
    /// The search ends with it.
    asked: watch::Sender<Question>,
    question: Question,
    /// The query that `found` answers; `None` before the first answer.
    answered: Option<String>,
    found: Found,
    /// `None` until they are read.
    recent: Option<Recent>,
    /// [`HEAD_START`] is over: the lines wait no longer for the recent files.
    late: bool,
    _tasks: [Task<()>; 3],
}

impl Files {
    /// Has the core asked what `change` makes of the last question, when that is another.
    fn ask(&mut self, change: impl FnOnce(&mut Question)) {
        let before = self.question.clone();
        change(&mut self.question);
        if self.question != before {
            let _ = self.asked.send(self.question.clone());
        }
    }
}

/// The files and skills that a composer offers.
#[derive(Default)]
pub struct Mentions {
    core: Option<Core>,
    /// The open session; a new task has none.
    thread: Option<String>,
    /// The folder of its project.
    project: Option<String>,
    files: Option<Files>,
    /// The skills when they were last read here.
    skills: Option<Vec<Skill>>,
    skills_failed: bool,
    /// Reads them anew each time that their list opens.
    reading_skills: Option<Task<()>>,
}

impl Mentions {
    /// Whose files and skills they are; true when that is another session or project than before.
    pub fn set_work(&mut self, core: Option<&Core>, thread: Option<&String>, project: Option<&str>) -> bool {
        let same_core = match (&self.core, core) {
            (Some(one), Some(other)) => Arc::ptr_eq(&one.client, &other.client),
            (one, other) => one.is_none() && other.is_none(),
        };
        if same_core && self.thread.as_ref() == thread && self.project.as_deref() == project {
            return false;
        }
        *self = Mentions { core: core.cloned(), thread: thread.cloned(), project: project.map(str::to_owned), ..Mentions::default() };
        true
    }

    /// A session without a project has no files to name.
    pub fn has_files(&self) -> bool {
        self.project.is_some()
    }

    /// Reads what the list of `token` shows, and ends what the last list needed.
    pub fn follow(&mut self, token: Option<&Token>, cx: &mut Context<Self>) {
        match token.filter(|token| token.kind == Kind::File) {
            Some(token) => self.ask(&token.query, cx),
            None => self.files = None,
        }
        match token.filter(|token| token.kind == Kind::Skill) {
            Some(_) if self.reading_skills.is_none() => self.read_skills(cx),
            Some(_) => {}
            None => self.reading_skills = None,
        }
        cx.notify();
    }

    fn ask(&mut self, query: &str, cx: &mut Context<Self>) {
        let (Some(core), Some(project)) = (self.core.clone(), self.project.clone()) else { return };
        if let Some(files) = &mut self.files {
            return files.ask(|question| question.query = query.to_owned());
        }
        let question = Question { query: query.to_owned(), add: false };
        let (asked, questions) = watch::channel(question.clone());
        let (answer, mut answers) = mpsc::unbounded_channel();
        drop(core.spawn(search_files(core.client.clone(), project.clone(), questions, answer)));
        let answered = cx.spawn(async move |this, cx| {
            while let Some(answer) = answers.recv().await {
                if this.update(cx, |mentions, cx| mentions.answered(answer, cx)).is_err() {
                    break;
                }
            }
        });
        let rows = self.thread.as_ref().map(|thread| core.model.rows(thread)).unwrap_or_default();
        let messages = rows.iter().filter_map(|row| if let Row::UserMessage { text, .. } = row.as_ref() { Some(text.as_str()) } else { None });
        let named = named_in(messages, &project);
        let status = core.spawn({
            let (client, params) = (core.client.clone(), json!({ "cwd": project, "skipLineStats": true }));
            async move { client.call_raw("git/status", params, CallOptions::default()).await.ok() }
        });
        // A disk may take long to say what is on it.
        let looking = cx.background_spawn(async move { look(named, status.await.flatten(), &project) });
        let recent = cx.spawn(async move |this, cx| {
            let recent = looking.await;
            let _ = this.update(cx, |mentions, cx| {
                if let Some(files) = &mut mentions.files {
                    files.recent = Some(recent);
                    cx.notify();
                }
            });
        });
        let late = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HEAD_START).await;
            let _ = this.update(cx, |mentions, cx| {
                if let Some(files) = &mut mentions.files {
                    files.late = true;
                    cx.notify();
                }
            });
        });
        let _tasks = [answered, recent, late];
        self.files = Some(Files { asked, question, answered: None, found: Found::Files(Vec::new()), recent: None, late: false, _tasks });
    }

    /// The person wants the folder to be a project, so that its files are found.
    pub fn add_project(&mut self, cx: &mut Context<Self>) {
        if let Some(files) = &mut self.files {
            (files.found, files.answered) = (Found::Files(Vec::new()), None);
            files.ask(|question| question.add = true);
            cx.notify();
        }
    }

    fn answered(&mut self, answer: Answer, cx: &mut Context<Self>) {
        if let Some(files) = &mut self.files {
            (files.found, files.answered) = (answer.found, Some(answer.query));
            cx.notify();
        }
    }

    fn read_skills(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let params = match (&self.thread, &self.project) {
            (Some(thread), _) => json!({ "threadId": thread, "options": { "scoped": true } }),
            (None, Some(folder)) => json!({ "options": { "cwd": folder } }),
            (None, None) => json!({ "options": { "projectPath": "" } }),
        };
        let client = core.client.clone();
        let reading = core.spawn(async move { client.call_raw("skills/skillsStatus", params, CallOptions::default()).await });
        self.reading_skills = Some(cx.spawn(async move |this, cx| {
            let Some(read) = reading.await else { return };
            let _ = this.update(cx, |mentions, cx| {
                mentions.skills_failed = read.is_err();
                match read {
                    Ok(status) => mentions.skills = Some(skills_in_use(&status)),
                    Err(error) => log::warn!("skills/skillsStatus: {error}"),
                }
                cx.notify();
            });
        }));
    }

    /// The list for `token`, which this follows.
    pub fn listing(&self, token: &Token, cx: &App) -> Listing {
        match token.kind {
            Kind::Skill => self.skill_listing(&token.query, cx),
            _ => self.file_listing(&token.query, |words| t(cx, words)),
        }
    }

    fn file_listing(&self, query: &str, say: impl Fn(&str) -> SharedString) -> Listing {
        let label = "Project files";
        let searching = Note { words: "Searching project files…", working: true };
        let Some(files) = &self.files else { return Listing { label, ..Listing::default() } };
        // The recent files stand over the others. Those that came first would move from under the hand.
        if files.recent.is_none() && !files.late {
            return Listing { label, note: Some(searching), waits: true, ..Listing::default() };
        }
        let none = Recent::default();
        let (found, no_project) = match &files.found {
            Found::Files(found) => (found.as_slice(), false),
            found => (&[][..], *found == Found::NoProject),
        };
        // The letters that follow change nothing about a folder that is not searched.
        let waits = !no_project && files.answered.as_deref() != Some(query);
        let rows = file_rows(files.recent.as_ref().unwrap_or(&none), found, query);
        // One heading would part nothing.
        let parted = rows.first().is_some_and(|row| row.recent.is_some());
        let mut last = None;
        let mut lines = Vec::new();
        for row in rows {
            let heading = if row.recent.is_some() { "Recent work" } else { "Project" };
            let first = parted && last != Some(heading);
            last = Some(heading);
            lines.push(file_line(row, first.then_some(heading)));
        }
        if no_project {
            lines.push(Line {
                pick: Pick::AddProject,
                heading: parted.then_some("Project"),
                icon: Some(Icon::from(IconName::Plus)),
                name: say(ADD_PROJECT),
                faint: 0..0,
                matched: 0..0,
                about: None,
                chip: None,
            });
        }
        let note = match () {
            () if no_project => Some(Note { words: ADD_WRITES, working: false }),
            () if !lines.is_empty() => None,
            () if waits => Some(searching),
            () if files.found == Found::Failed => Some(Note { words: "Search failed.", working: false }),
            () => Some(Note { words: "No matching files.", working: false }),
        };
        Listing { label, lines, note, waits }
    }

    fn skill_listing(&self, query: &str, cx: &App) -> Listing {
        let known = self.skills.as_deref().unwrap_or_default();
        let lines: Vec<Line> = skill_rows(known, query)
            .into_iter()
            .map(|(skill, matched)| Line {
                pick: Pick::Skill(skill.name.clone()),
                heading: None,
                icon: Some(Icon::from(gpui_kit::assets::IconName::Blocks)),
                name: format!("${}", skill.name).into(),
                faint: 0..1,
                matched: matched.start + 1..matched.end + 1,
                about: Some(t(cx, &skill.about)).filter(|about| !about.is_empty()),
                chip: None,
            })
            .collect();
        let note = match &self.skills {
            _ if !lines.is_empty() => None,
            None if self.skills_failed => Some(Note { words: "Skills unavailable.", working: false }),
            None => Some(Note { words: "Loading skills…", working: true }),
            Some(known) if known.is_empty() => Some(Note { words: "No skills are on.", working: false }),
            Some(_) => Some(Note { words: "No matching skills.", working: false }),
        };
        // Those that were read before stand there while they are read anew.
        Listing { label: "Skills", waits: lines.is_empty() && self.skills.is_none() && !self.skills_failed, lines, note }
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::*;
    use crate::connection::tests::{answered, connected, sent};

    /// The token at the `|` in the text.
    fn typed(text: &str) -> Option<(Kind, &str, String)> {
        let cursor = text.find('|').unwrap();
        let all = text.replace('|', "");
        let token = token_at(&all, cursor)?;
        assert_eq!(token.range.end, cursor);
        Some((token.kind, &text[token.range], token.query))
    }

    #[test]
    fn an_at_sign_begins_a_path_where_a_word_begins() {
        for (text, token, query) in [
            ("@|", "@", ""),
            ("고쳐 줘 @설계|", "@설계", "설계"),
            ("(@src/ma|in.rs)", "@src/ma", "src/ma"),
            ("줄 하나\n@a|", "@a", "a"),
            ("@icon@2x|", "@icon@2x", "icon@2x"),
            ("see @\"설계 문|", "@\"설계 문", "설계 문"),
            ("\"@a|", "@a", "a"),
        ] {
            assert_eq!(typed(text), Some((Kind::File, token, query.to_owned())), "{text}");
        }
        for text in ["mail@example|", "@a b|", "a|", "@\"a b\"|", "@\"a\nb|", "\"@\"|", "@a |"] {
            assert_eq!(typed(text), None, "{text}");
        }
    }

    #[test]
    fn a_dollar_sign_begins_a_skill_outside_code() {
        for (text, token, query) in [("$|", "$", ""), ("이걸 $wee|로", "$wee", "wee"), ("한글 `코드` $a-1|", "$a-1", "a-1")] {
            assert_eq!(typed(text), Some((Kind::Skill, token, query.to_owned())), "{text}");
        }
        for text in ["$HOME|", "a$b|", "한글 `echo $a|`", "```\n$a|\n```", "$-a|", "$a b|"] {
            assert_eq!(typed(text), None, "{text}");
        }
        assert_eq!(token_at("한", 1), None, "inside a letter");
    }

    #[test]
    fn a_command_is_all_there_is_in_the_field() {
        assert_eq!(typed("/mo|"), Some((Kind::Command, "/mo", "mo".to_owned())));
        for text in ["/m|o", "/model |", "/src/a|", "a /m|"] {
            assert_eq!(typed(text), None, "{text}");
        }
    }

    #[test]
    fn a_path_is_read_back_as_it_was_written() {
        let paths = ["src/main.rs", "docs/설계 문서/첫 화면.md", "a \"b\" \\c.txt", "copy (1)", "what?", "say\"hi\"", "src/", "icon@2x.png"];
        for path in paths {
            assert_eq!(files_named(&format!("보세요 {} 이것", file_mention(path))), [path], "{path}");
        }
        assert_eq!(file_mention("src/main.rs"), "@src/main.rs");
        assert_eq!(file_mention("docs/첫 화면.md"), "@\"docs/첫 화면.md\"");
        assert_eq!(files_named("(@a.rs), \"@b.rs\" me@c.rs @"), ["a.rs", "b.rs"]);
    }

    #[test]
    fn the_files_named_last_come_first() {
        let messages = ["@old.rs and @src/a.rs", "@./src/b.rs @/w/app/src/a.rs @/etc/passwd @../x @src/ @/w/apps/c.rs"];
        assert_eq!(named_in(messages.into_iter(), "/w/app"), ["src/a.rs", "src/b.rs", "old.rs"]);
        assert_eq!(named_in(messages.into_iter(), "/w/app/"), ["src/a.rs", "src/b.rs", "old.rs"]);
    }

    fn git(root: &str, files: &[(&str, &str, &str)]) -> Value {
        json!({ "root": root, "files": files.iter().map(|(path, index, worktree)| json!({ "path": path, "index": index, "worktree": worktree })).collect::<Vec<_>>() })
    }

    #[test]
    fn changed_files_are_those_of_the_project_that_are_there() {
        let status = git(
            "/w",
            &[("app/a.rs", " ", "M"), ("app/gone.rs", " ", "D"), ("other/b.rs", "M", " "), ("app/new/", "?", "?"), ("app/.coy/project.id", "?", "?")],
        );
        assert_eq!(changed_in(&status, "/w/app"), ["a.rs"]);
        assert!(changed_in(&json!({ "repository": false, "root": "", "files": [] }), "/w/app").is_empty());
    }

    #[test]
    fn the_file_changed_last_comes_first() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().to_str().unwrap();
        for (name, age) in [("a.rs", 300), ("b.rs", 100), ("c.rs", 200)] {
            let file = std::fs::File::create(folder.path().join(name)).unwrap();
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age)).unwrap();
        }
        let status = git(project, &[("a.rs", " ", "M"), ("b.rs", " ", "M"), ("c.rs", "?", "?")]);
        let recent = look(vec!["gone.rs".into(), "a.rs".into()], Some(status), project);
        assert_eq!(recent, Recent { named: vec!["a.rs".into()], changed: vec!["b.rs".into(), "c.rs".into(), "a.rs".into()] });
        assert_eq!(look(Vec::new(), None, project), Recent::default());
    }

    #[test]
    fn the_recent_files_stand_over_the_others_and_nowhere_else() {
        let strings = |paths: &[&str]| paths.iter().map(|path| (*path).to_owned()).collect::<Vec<_>>();
        let recent = Recent { named: strings(&["src/main.rs"]), changed: strings(&["b.rs", "src/main.rs", "c", "d", "e", "f"]) };
        let rows =
            |found: &[&str], query: &str| -> Vec<_> { file_rows(&recent, &strings(found), query).into_iter().map(|row| (row.path, row.recent)).collect() };
        let row = |path: &str, recent| (path.to_owned(), recent);
        let all = rows(&[".coy/", "src/", "b.rs", "z.rs"], "");
        assert_eq!(all[..2], [row("src/main.rs", Some("Mentioned")), row("b.rs", Some("Changed"))]);
        assert_eq!(all[4..], [row("e", Some("Changed")), row("src/", None), row("z.rs", None)]);
        assert_eq!(rows(&["src/main.rs", "src/domain.rs"], "main"), [row("src/main.rs", Some("Mentioned")), row("src/domain.rs", None)]);
    }

    #[test]
    fn a_dollar_sign_offers_the_skills_in_use() {
        let skill = |name: &str, state: &str, source: &str, about: &str| json!({ "name": name, "state": state, "source": source, "description": about });
        let mut elsewhere = skill("elsewhere", "inUse", "global", "x");
        elsewhere["activeHere"] = json!(false);
        let rows = [
            skill("weekly-report", "inUse", "global", " 한 주의 일을\n정리합니다. "),
            skill("pdf", "off", "builtin", "x"),
            skill("setup", "inUse", "builtin", "Inspect or change"),
            skill("report", "inUse", "plugin", ""),
            skill("report", "hidden", "global", ""),
            skill("path", "inUse", "global", "x"),
            elsewhere,
        ];
        let skills = skills_in_use(&json!({ "skills": rows }));
        let names: Vec<_> = skills.iter().map(|skill| (skill.name.as_str(), skill.about.as_str())).collect();
        assert_eq!(names, [("weekly-report", "한 주의 일을 정리합니다."), ("setup", "Configure models, tools, and application settings."), ("report", "")]);
        let rows: Vec<_> = skill_rows(&skills, "re").into_iter().map(|(skill, matched)| (skill.name.as_str(), matched)).collect();
        assert_eq!(rows, [("report", 0..2), ("weekly-report", 7..9)]);
    }

    #[test]
    fn the_words_of_the_lists_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let notes = [
            "Searching project files…",
            "Search failed.",
            "No matching files.",
            "Skills unavailable.",
            "Loading skills…",
            "No skills are on.",
            "No matching skills.",
        ];
        let others = ["Project files", "Recent work", "Project", "Mentioned", "Changed", "Skills", "Commands", "Select project", ADD_PROJECT, ADD_WRITES];
        for words in BUILT_IN.iter().map(|(_, about)| *about).chain(notes).chain(others) {
            assert_ne!(ko.t(words), words);
        }
    }

    /// The next call, which the core refuses with `code`.
    async fn refused(conn: &mixdog_app_server_client::mock::MockConn, code: &str) -> String {
        let call = sent(conn).await;
        let data = json!({ "reason": "domainError", "domain": "workspace", "code": code });
        conn.server_send(&json!({ "id": call["id"], "error": { "code": -32600, "message": "domainError", "data": data } }));
        call["method"].as_str().unwrap().to_owned()
    }

    fn question(query: &str) -> Question {
        Question { query: query.to_owned(), add: false }
    }

    async fn next(answers: &mut mpsc::UnboundedReceiver<Answer>) -> Answer {
        tokio::time::timeout(Duration::from_secs(5), answers.recv()).await.expect("an answer").unwrap()
    }

    #[tokio::test]
    async fn a_project_is_searched_until_the_list_goes() {
        let (client, conn, _) = connected().await;
        let (asked, questions) = watch::channel(question(""));
        let (answer, mut answers) = mpsc::unbounded_channel();
        let searching = tokio::spawn(search_files(client, "/w/app".to_owned(), questions, answer));
        let subscription = json!({ "subscription": { "id": "s", "mode": "snapshot", "epoch": "e", "startSeq": 1 } });
        let (start, params) = answered(&conn, subscription.clone()).await;
        let id = params["sessionId"].clone();
        assert_eq!((start.as_str(), &params["roots"]), ("search/start", &json!(["/w/app"])));
        let feed = json!(format!("search:{}", id.as_str().unwrap()));
        let (listen, params) = answered(&conn, subscription).await;
        assert_eq!((listen.as_str(), &params["feedId"]), ("feed/subscribe", &feed));
        assert_eq!(answered(&conn, json!({})).await, ("search/update".to_owned(), json!({ "sessionId": id, "query": "" })));
        let found = |query: &str, seq: u64| {
            let files = json!([{ "path": format!("{query}.rs"), "matchType": "file" }]);
            json!({ "method": "search/updated", "params": { "sessionId": id, "query": query, "files": files }, "feed": { "id": feed, "epoch": "e", "seq": seq } })
        };
        // Two letters are typed, and the first question is answered late.
        asked.send(question("m")).unwrap();
        asked.send(question("ma")).unwrap();
        assert_eq!(answered(&conn, json!({})).await.1["query"], "ma");
        conn.server_send(&found("m", 1));
        conn.server_send(&found("ma", 2));
        let answer = next(&mut answers).await;
        assert_eq!((answer.query.as_str(), answer.found), ("ma", Found::Files(vec!["ma.rs".to_owned()])));
        drop(asked);
        assert_eq!(answered(&conn, json!({})).await, ("feed/unsubscribe".to_owned(), json!({ "feedId": feed })));
        assert_eq!(answered(&conn, json!({})).await, ("search/stop".to_owned(), json!({ "sessionId": id })));
        searching.await.unwrap();
    }

    #[tokio::test]
    async fn a_folder_becomes_a_project_only_when_the_person_says_so() {
        let (client, conn, _) = connected().await;
        let (asked, questions) = watch::channel(question("a"));
        let (answer, mut answers) = mpsc::unbounded_channel();
        tokio::spawn(search_files(client, "/w/app".to_owned(), questions, answer));
        assert_eq!(refused(&conn, "PROJECT_UNAVAILABLE").await, "search/start");
        assert_eq!(next(&mut answers).await.found, Found::NoProject);
        asked.send(question("ab")).unwrap();
        let answer = next(&mut answers).await;
        assert_eq!((answer.query.as_str(), answer.found), ("ab", Found::NoProject));

        // The next that the core hears is this.
        asked.send(Question { add: true, ..question("ab") }).unwrap();
        assert_eq!(refused(&conn, "PROJECT_UNAVAILABLE").await, "search/start");
        let (made, params) = answered(&conn, json!({ "project": { "path": "/disk/app" } })).await;
        assert_eq!((made.as_str(), &params["path"]), ("project/create", &json!("/w/app")));
        let (start, params) = answered(&conn, json!({ "subscription": { "id": "s", "mode": "snapshot", "epoch": "e", "startSeq": 1 } })).await;
        assert_eq!((start.as_str(), &params["roots"]), ("search/start", &json!(["/disk/app"])), "under the name that the core gives it");
    }

    #[tokio::test]
    async fn a_folder_that_cannot_become_a_project_is_asked_for_once() {
        let (client, conn, _) = connected().await;
        let add = |query: &str| Question { add: true, ..question(query) };
        let (asked, questions) = watch::channel(add("a"));
        let (answer, mut answers) = mpsc::unbounded_channel();
        let searching = tokio::spawn(search_files(client.clone(), "/gone".to_owned(), questions, answer));
        assert_eq!(refused(&conn, "PROJECT_UNAVAILABLE").await, "search/start");
        assert_eq!(refused(&conn, "pathMissing").await, "project/create");
        assert_eq!(next(&mut answers).await.found, Found::Failed);
        asked.send(add("ab")).unwrap();
        assert_eq!(next(&mut answers).await.query, "ab");
        drop(asked);
        searching.await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(50), conn.next_sent()).await.is_err(), "nothing more was asked");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_to_a_project_is_searched_where_it_leads() {
        let folder = tempfile::tempdir().unwrap();
        let (real, link) = (folder.path().canonicalize().unwrap().join("app"), folder.path().join("link"));
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let (client, conn, _) = connected().await;
        let (_asked, questions) = watch::channel(question(""));
        let (answer, _answers) = mpsc::unbounded_channel();
        tokio::spawn(search_files(client, link.to_str().unwrap().to_owned(), questions, answer));
        assert_eq!(refused(&conn, "PROJECT_UNAVAILABLE").await, "search/start");
        let (start, params) = answered(&conn, json!({})).await;
        assert_eq!((start.as_str(), &params["roots"]), ("search/start", &json!([real.to_str().unwrap()])));
    }

    #[tokio::test]
    async fn a_search_that_the_core_lost_is_opened_again_once_and_a_failure_is_told() {
        let (client, conn, _) = connected().await;
        let (_asked, questions) = watch::channel(question("a"));
        let (answer, mut answers) = mpsc::unbounded_channel();
        tokio::spawn(search_files(client, "/w/app".to_owned(), questions, answer));
        let subscription = json!({ "subscription": { "id": "s", "mode": "snapshot", "epoch": "e", "startSeq": 1 } });
        for _ in 0..2 {
            assert_eq!(answered(&conn, subscription.clone()).await.0, "search/start");
            assert_eq!(answered(&conn, subscription.clone()).await.0, "feed/subscribe");
            assert_eq!(refused(&conn, "gone").await, "search/update");
        }
        let answer = next(&mut answers).await;
        assert_eq!((answer.query.as_str(), answer.found), ("a", Found::Failed));
    }

    /// The list of files while `query` stands in the field, as far as the answers have come.
    fn listing(query: &str, change: impl FnOnce(&mut Files)) -> Listing {
        let _tasks = [Task::ready(()), Task::ready(()), Task::ready(())];
        let (asked, _) = watch::channel(question(query));
        let mut files = Files { asked, question: question(query), answered: None, found: Found::Files(Vec::new()), recent: None, late: false, _tasks };
        change(&mut files);
        Mentions { files: Some(files), ..Mentions::default() }.file_listing(query, |words| words.to_owned().into())
    }

    fn picks(listing: &Listing) -> Vec<&str> {
        listing.lines.iter().map(|line| if let Pick::File(path) = &line.pick { path } else { "+" }).collect()
    }

    fn found(files: &mut Files, paths: &[&str]) {
        (files.found, files.answered) = (Found::Files(paths.iter().map(|path| (*path).to_owned()).collect()), Some(files.question.query.clone()));
    }

    #[test]
    fn an_enter_takes_the_line_that_was_seen_though_git_answers_after_the_search() {
        let quick = listing("ma", |files| found(files, &["src/main.rs"]));
        assert!(quick.lines.is_empty() && quick.waits, "git has a moment to answer first");
        let mut palette = crate::palette::Palette::default();
        let shown = listing("ma", |files| (found(files, &["src/main.rs"]), files.late = true).0);
        palette.drawn(&shown);
        let later = listing("ma", |files| {
            found(files, &["src/main.rs"]);
            (files.recent, files.late) = (Some(Recent { named: Vec::new(), changed: vec!["docs/manual.md".to_owned()] }), true);
        });
        assert_eq!((picks(&shown), picks(&later)), (vec!["src/main.rs"], vec!["docs/manual.md", "src/main.rs"]));
        assert!(!shown.waits && !later.waits);
        assert_eq!(palette.marked(&later.lines).unwrap().pick, Pick::File("src/main.rs".to_owned()));
    }

    #[test]
    fn a_folder_that_is_no_project_shows_its_recent_files_and_the_line_that_adds_it() {
        let refused = |files: &mut Files| (files.found, files.answered) = (Found::NoProject, Some(String::new()));
        let alone = listing("con", |files| (refused(files), files.recent = Some(Recent::default())).0);
        assert_eq!((picks(&alone), alone.waits, alone.lines[0].heading), (vec!["+"], false, None), "a letter more is no reason to wait");
        assert_eq!(alone.note, Some(Note { words: ADD_WRITES, working: false }));
        let with_recent = listing("con", |files| {
            refused(files);
            files.recent = Some(Recent { named: Vec::new(), changed: vec!["src/config.rs".to_owned()] });
        });
        assert_eq!(picks(&with_recent), ["src/config.rs", "+"]);
        assert_eq!(with_recent.lines[1].heading, Some("Project"));
    }
}
