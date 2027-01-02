//! What a message can name after a dollar sign or an at sign.

use std::sync::Arc;
use std::time::Duration;

use coy_presentation::search::FileSearch;
use coy_presentation::settings::skills::{DESCRIPTIONS, Source};
use mixdog_app_server_client::engine::{Client, new_op_id};
use mixdog_app_server_client::{CallOptions, ClientEvent, ConnectionStatus, Json, ProtocolClient};
use mixdog_protocol::ThreadSummary;
use serde_json::json;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until, timeout, timeout_at};

use super::files_seen::paths;
use super::{Connection, Inner, find, lock};
use crate::{LinkState, PhoneError};

/// Where a message is written: in a session, or for a new task in this folder (none: without a project).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Session(String),
    Folder(Option<String>),
}

/// A skill as it is named in a message, without the sign before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillName {
    pub name: String,
    pub about: String,
    pub plugin: Option<String>,
}

impl Connection {
    /// The skills that a message can name here, in the order in which the desktop lists them.
    pub async fn skills_here(&self, place: &Place) -> Result<Vec<SkillName>, PhoneError> {
        let params = match place {
            Place::Session(id) => json!({ "threadId": id, "options": { "scoped": true } }),
            Place::Folder(Some(folder)) => json!({ "options": { "cwd": folder } }),
            Place::Folder(None) => json!({ "options": { "projectPath": "" } }),
        };
        let client = self.inner.client().await?;
        let status: Json = find::read(&client, "skills/skillsStatus", params).await?;
        Ok(skills_in_use(&status))
    }
}

// The phone does not link mixdog-view-model directly. Keep its display::skill_mentions rule for amounts and shell variables.
fn reserved(name: &str) -> bool {
    const NAMES: &str = "path home user shell pwd tmpdir temp tmp lang term xdg_config_home userprofile appdata localappdata \
                         programfiles systemroot windir comspec";
    name.bytes().all(|b| b.is_ascii_digit()) || NAMES.split_whitespace().any(|key| key.eq_ignore_ascii_case(name))
}

fn skills_in_use(status: &Json) -> Vec<SkillName> {
    let mut skills: Vec<SkillName> = Vec::new();
    for skill in status["skills"].as_array().into_iter().flatten() {
        let name = skill["name"].as_str().unwrap_or_default().trim();
        let offered = skill["state"] == "inUse" && skill["activeHere"] != false && skill["userInvocable"] != false;
        if !offered || name.is_empty() || reserved(name) || skills.iter().any(|known| known.name == name) {
            continue;
        }
        let own = || skill["description"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
        let built_in = DESCRIPTIONS.iter().find(|(key, _)| skill["source"] == "builtin" && *key == name);
        let about = built_in.map_or_else(own, |(_, words)| (*words).to_owned());
        let plugin = match Source::read(skill["sourceKey"].as_str().unwrap_or_default()) {
            Source::Plugin(id) => Some(id),
            _ => name.rsplit_once(':').map(|(plugin, _)| plugin.to_owned()),
        };
        skills.push(SkillName { name: name.to_owned(), about, plugin });
    }
    skills
}

const WAIT: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_secs(30);

type Answer = Result<Vec<String>, PhoneError>;

#[derive(Clone)]
struct Question {
    place: Place,
    words: String,
    asked: Instant,
    answer: mpsc::Sender<Answer>,
}

/// Replacing a question answers it at once. Nobody has to wait for a round trip for an earlier letter.
pub(super) struct Searches(watch::Sender<Option<Question>>);

impl Searches {
    pub(super) fn new(inner: Arc<Inner>) -> Self {
        let (send, receive) = watch::channel(None);
        let link = inner.link.subscribe();
        tokio::spawn(search_files(inner, receive, link));
        Self(send)
    }

    pub(super) fn close(&self, client: Arc<Client>) -> impl Future<Output = ()> + Send + 'static {
        let questions = self.0.clone();
        async move {
            questions.closed().await;
            client.close().await;
        }
    }
}

impl Connection {
    /// Files and folders of the project here whose names answer `words`, the best first. A folder ends in a slash. Nothing without a project,
    /// and for a question that a newer one replaces. No answer in time is an error: it does not say that there is no such file.
    pub async fn files_here(&self, place: &Place, words: &str) -> Result<Vec<String>, PhoneError> {
        let (answer, mut result) = mpsc::channel(1);
        let asked = Instant::now();
        let question = (!matches!(place, Place::Folder(None))).then(|| Question { place: place.clone(), words: words.to_owned(), asked, answer });
        if matches!(self.link(), LinkState::Closed(_)) {
            return Err(PhoneError::Closed);
        }
        if let Some(previous) = self.searches.0.send_replace(question) {
            let _ = previous.answer.try_send(Ok(Vec::new()));
        }
        timeout_at(asked + WAIT, result.recv()).await.map_err(|_| find::cannot_search())?.unwrap_or_else(|| Ok(Vec::new()))
    }
}

// A session can work in a checkout of its own. Its ordinary cwd alone does not make a project (desktop's task_folder::works_in).
fn works_in(session: &ThreadSummary) -> Option<String> {
    if let Some(workspace) = &session.workspace {
        let text = |key: &str| workspace[key].as_str().filter(|s| !s.is_empty());
        if text("worktreeId").is_some()
            && text("projectPath").is_some()
            && let Some(folder) = text("cwd")
        {
            return Some(folder.to_owned());
        }
    }
    session.project_path.clone()
}

impl Place {
    pub(super) async fn project(&self, inner: &Inner) -> Result<Option<String>, PhoneError> {
        match self {
            Self::Folder(path) => Ok(path.clone()),
            Self::Session(id) => {
                if let Some(session) = lock(&inner.list).get(id) {
                    return Ok(works_in(session));
                }
                let client = inner.client().await?;
                let session = find::read_session(&client, id).await?;
                let works = works_in(&session);
                // The core names a checkout in the list alone. Here it is a folder that lies outside the project.
                let outside = |project: &String| !session.cwd.is_empty() && paths::inside(project, &session.cwd.replace('\\', "/")).is_none();
                Ok(if session.workspace.is_none() && works.as_ref().is_some_and(outside) { Some(session.cwd) } else { works })
            }
        }
    }
}

struct Held {
    place: Place,
    client: Arc<Client>,
    search: FileSearch,
}

impl Held {
    fn new(client: Arc<Client>, place: Place) -> Self {
        let search = FileSearch::new(format!("coy-phone-{}", new_op_id()));
        Self { place, client, search }
    }

    async fn open(&self, root: &str) -> Result<(), PhoneError> {
        let params = json!({ "sessionId": self.search.id(), "roots": [root], "limit": 100, "includeDirectories": true });
        self.client.call_raw("search/start", params, CallOptions::default()).await?;
        self.client.call_raw("feed/subscribe", json!({ "feedId": self.search.feed() }), CallOptions::default()).await?;
        Ok(())
    }

    async fn stop(self) {
        // Leave the feed first so that the client no longer expects its next frame.
        let leave = json!({ "feedId": self.search.feed() });
        let stop = json!({ "sessionId": self.search.id() });
        for (method, params) in [("feed/unsubscribe", leave), ("search/stop", stop)] {
            if !matches!(self.client.status(), ConnectionStatus::Ready { .. }) {
                break;
            }
            let _ = timeout(Duration::from_secs(1), self.client.call_raw(method, params, CallOptions::default())).await;
        }
    }

    async fn ask(&mut self, words: &str) -> Answer {
        // Listen before asking. The feed can answer before the call returns.
        let mut events = self.client.events();
        self.client.call_raw("search/update", self.search.ask(words), CallOptions::default()).await?;
        loop {
            if let ClientEvent::Notification(notification) = events.recv().await.map_err(|_| PhoneError::Lost)?
                && let Some(mut files) = self.search.read(&notification)
            {
                files.retain(|path| path != ".coy/" && path != ".coy/project.id" && !path.ends_with("/.coy/project.id"));
                return Ok(files);
            }
        }
    }
}

type Questions = watch::Receiver<Option<Question>>;

async fn stop(held: &mut Option<Held>) {
    if let Some(search) = held.take() {
        search.stop().await;
    }
}

async fn answer(inner: &Inner, held: &mut Option<Held>, question: &Question, mut next: Questions) -> Answer {
    let search = match held {
        Some(search) => search,
        None => {
            let Some(root) = question.place.project(inner).await? else { return Ok(Vec::new()) };
            let search = held.insert(Held::new(inner.client().await?, question.place.clone()));
            search.open(&root).await?;
            search
        }
    };
    // Opening is shared by letters typed in the meantime. Only the last of them needs an update.
    tokio::select! {
        biased;
        _ = next.changed() => Ok(Vec::new()),
        answer = search.ask(&question.words) => answer,
    }
}

async fn respond(inner: &Inner, held: &mut Option<Held>, questions: &Questions, question: &Question, mut link: watch::Receiver<LinkState>) {
    let mut place = questions.clone();
    let elsewhere = |next: &Option<Question>| next.as_ref().is_none_or(|next| next.place != question.place);
    let work = answer(inner, held, question, questions.clone());
    let (files, broken) = tokio::select! {
        biased;
        // Leave the change unread for the loop to distinguish reconnecting from closing.
        _ = link.changed() => (Err(PhoneError::Lost), false),
        () = async { drop(place.wait_for(elsewhere).await) } => {
            stop(held).await;
            return;
        }
        result = timeout_at(question.asked + WAIT, work) => match result {
            Ok(result) => {
                let broken = result.is_err();
                (result, broken)
            }
            // The core may still read a large project. Only a search whose subscription was not confirmed cannot take the next question.
            Err(_) => (Err(find::cannot_search()), held.as_ref().is_some_and(|s| s.search.asked().is_none())),
        },
    };
    if !questions.borrow().has_changed() {
        let _ = question.answer.try_send(files);
    }
    if broken {
        stop(held).await;
    }
}

async fn search_files(inner: Arc<Inner>, mut questions: Questions, mut link: watch::Receiver<LinkState>) {
    let mut held: Option<Held> = None;
    let mut until = Instant::now();
    loop {
        tokio::select! {
            biased;
            _ = link.changed() => {
                if matches!(*link.borrow(), LinkState::Closed(_)) { break }
                // A search belongs to one connection. The core has already stopped it.
                held = None;
                continue;
            }
            () = sleep_until(until), if held.is_some() => {
                stop(&mut held).await;
                continue;
            }
            // Take the latest question once the link stands, unless its five seconds are up by then.
            changed = questions.changed(), if matches!(*link.borrow(), LinkState::Online(_)) => if changed.is_err() { break },
        }
        let question = questions.borrow_and_update().clone();
        let Some(question) = question else {
            stop(&mut held).await;
            continue;
        };
        if held.as_ref().is_some_and(|search| search.place != question.place) {
            stop(&mut held).await;
        }
        if question.answer.is_closed() {
            continue;
        }
        until = question.asked + QUIET;
        respond(&inner, &mut held, &questions, &question, link.clone()).await;
    }
    if let Some(question) = &*questions.borrow() {
        let _ = question.answer.try_send(Err(PhoneError::Closed));
    }
    stop(&mut held).await;
}
