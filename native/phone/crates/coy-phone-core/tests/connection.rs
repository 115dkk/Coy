//! The phone against a scripted core (`mixdog_app_server_client::mock`): what it asks, what it tells the app, and what becomes of both
//! when the connection ends.

#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

mod commands;
mod computer_update;
mod contract;
mod files_seen;
mod folders;
mod goals;
mod going_back;
mod hooks;
mod settings;
mod side_chat;

use std::future::Future;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use coy_phone_core::presentation::compaction::NotCompacted;
use coy_phone_core::presentation::{Older, Pace, STANDS_STILL};
use coy_phone_core::{
    AmountKind, Answer, ApprovalRemember, Closed, Connection, ConnectionOptions, Connector, ConversationState, CoreRef, Damage, Edit, LinkState, Message,
    NewTask, PhoneError, Place, QuestionAnswer, Refused, RequestKind, Row, SkillName, Target, TransportHalves, Update, Updates, WayOn,
};
use mixdog_app_server_client::mock::{MockConn, MockNetwork};
use serde_json::{Value, json};
use tokio::time::timeout;

/// No wait is this long: one that is hangs.
const WAIT: Duration = Duration::from_secs(10);

async fn soon<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future).await.unwrap_or_else(|_| panic!("{what} did not come"))
}

const NAME: &str = "4f0e4504-17a9-4e89-9f76-79415a3554cc";
fn message(text: &str) -> Message {
    Message { files: vec![], name: NAME.into(), text: text.into() }
}

fn summary(id: &str, at: i64, more: Value) -> Value {
    let mut summary =
        json!({ "id": id, "title": id, "preview": "", "updatedAt": at, "messageCount": 0, "cwd": "/w", "classification": "task", "projectPath": null });
    for (key, value) in more.as_object().unwrap() {
        summary[key] = value.clone();
    }
    summary
}

fn subscription(mode: &str, seq: u64) -> Value {
    json!({ "id": "s", "mode": mode, "epoch": "e", "startSeq": seq })
}

fn agent(id: &str, text: &str) -> Value {
    json!({ "type": "agentMessage", "id": id, "text": text })
}

/// The core's end of one connection. What the phone asks by itself is answered with the list `threads`.
struct Core {
    conn: MockConn,
    threads: Vec<Value>,
}

impl Core {
    async fn accept(net: &MockNetwork) -> (Self, Value) {
        let conn = soon("a connection", net.accept()).await;
        let mut core = Core { conn, threads: vec![summary("a", 1, json!({}))] };
        let hello = core.asked("initialize").await;
        (core, hello)
    }

    fn welcome(&self, hello: &Value) {
        let known: Value = serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap();
        let mut result = known["initializeResult"].clone();
        result["serverInstanceId"] = json!("core");
        self.answer(hello, result);
    }

    async fn greet(net: &MockNetwork) -> Self {
        let (core, hello) = Self::accept(net).await;
        core.welcome(&hello);
        core
    }

    async fn next(&self) -> Value {
        let frame = serde_json::from_str(&soon("a frame", self.conn.next_sent()).await).unwrap();
        contract::check_sent(&frame);
        frame
    }

    fn answer(&self, call: &Value, result: Value) {
        self.conn.server_send(&json!({ "id": call["id"], "result": result }));
    }

    fn refuse(&self, call: &Value, data: Value) {
        self.conn.server_send(&json!({ "id": call["id"], "error": { "code": -32600, "message": "refused", "data": data } }));
    }

    fn tell(&self, feed: &str, seq: u64, method: &str, params: Value) {
        self.conn.server_send(&json!({ "method": method, "feed": { "id": feed, "epoch": "e", "seq": seq }, "params": params }));
    }

    /// The next frame that is `method`, or the answer to something the core asked.
    async fn asked(&mut self, method: &str) -> Value {
        loop {
            let frame = self.next().await;
            match frame["method"].as_str() {
                Some(name) if name == method => return frame,
                None if method.is_empty() => return frame,
                Some("initialized") => {}
                Some("config/getPromptCacheSettings") => self.answer(&frame, Value::Null),
                Some("ultracode/list") => self.answer(&frame, json!({"runs":[]})),
                Some("app/subscribe") => self.answer(&frame, json!({ "subscription": subscription("snapshot", 1) })),
                Some("thread/list") => self.answer(&frame, json!({ "data": self.threads })),
                Some("op/status") if frame["params"]["opIds"] == json!([]) => self.answer(&frame, json!({ "ops": [] })),
                _ => panic!("the phone sent {frame} in place of {method}"),
            }
        }
    }

    /// Answers what the phone asks by itself for as long as `done` takes.
    async fn serve<T>(&mut self, done: impl Future<Output = T>) -> T {
        let served = async {
            loop {
                let left = self.asked("thread/unsubscribe").await;
                self.answer(&left, json!({}));
            }
        };
        tokio::select! {
            done = soon("what the core serves", done) => done,
            () = served => unreachable!("it goes on for ever"),
        }
    }

    /// The page the app reads, not the look of the presentation model at its open conversations.
    async fn page(&mut self) -> Value {
        loop {
            let call = self.asked_list().await;
            if call["params"]["limit"].is_number() {
                return call;
            }
            self.answer(&call, json!({ "data": [] }));
        }
    }

    async fn asked_list(&mut self) -> Value {
        self.asked("thread/list").await
    }
}

fn options(net: &Arc<MockNetwork>) -> ConnectionOptions {
    let core = CoreRef { id: "one".into(), name: "At home".into() };
    ConnectionOptions { core, connector: net.clone(), device: "Pixel".into(), version: "2.0.0-test".into() }
}

fn phone() -> (Arc<MockNetwork>, Connection, App) {
    let net = Arc::new(MockNetwork::default());
    let (phone, updates) = Connection::start(options(&net));
    (net, phone, App::new(updates))
}

/// An app that does what the updates say.
struct App {
    updates: Updates,
    sessions: Vec<String>,
    more: bool,
    rows: Vec<Arc<Row>>,
    requests: Vec<coy_phone_core::Request>,
    link: Option<LinkState>,
    back: Vec<String>,
    ended: Vec<String>,
    state: ConversationState,
    hooks: Vec<(coy_phone_core::HookTarget, coy_phone_core::HookView)>,
    main_updates: usize,
    side: Option<coy_phone_core::SideInfo>,
    exchanges: Vec<coy_phone_core::SideItem>,
    replaced: bool,
    refused: Vec<coy_phone_core::presentation::side_chat::Refused>,
}

fn edit<T, U>(list: &mut Vec<U>, edits: Vec<Edit<T>>, show: impl Fn(T) -> U) {
    for edit in edits {
        match edit {
            Edit::Splice { at, remove, insert } => drop(list.splice(at..at + remove, insert.into_iter().map(&show)).collect::<Vec<_>>()),
            Edit::Replace { at, item } => list[at] = show(item),
        }
    }
}

impl App {
    fn new(updates: Updates) -> Self {
        App {
            updates,
            sessions: vec![],
            more: false,
            rows: vec![],
            requests: vec![],
            link: None,
            back: vec![],
            ended: vec![],
            state: ConversationState::default(),
            hooks: vec![],
            main_updates: 0,
            side: None,
            exchanges: vec![],
            replaced: false,
            refused: vec![],
        }
    }

    /// Takes in one update; false at the end.
    async fn take(&mut self) -> bool {
        match self.updates.next().await {
            Some(Update::Link(link)) => self.link = Some(link),
            Some(Update::Sessions { edits, more, .. }) => {
                self.more = more;
                edit(&mut self.sessions, edits, |session| session.title);
            }
            Some(Update::Requests(requests)) => self.requests = requests,
            Some(Update::Conversation { edits, state, .. }) => {
                self.main_updates += 1;
                edit(&mut self.rows, edits, |row| row);
                self.state = state.map_or_else(|| std::mem::take(&mut self.state), |state| *state);
            }
            Some(Update::ConversationEnded { session }) => self.ended.push(session),
            Some(Update::Hooks { target, view }) => self.hooks.push((target, *view)),
            Some(Update::SideChat { session, reset, edits, info }) => {
                assert_eq!(session, "a");
                if reset {
                    self.exchanges.clear();
                }
                self.replaced = matches!(edits.as_slice(), [Edit::Replace { at: 0, .. }]);
                edit(&mut self.exchanges, edits, |item| item);
                self.side = Some(*info);
            }
            Some(Update::SideRefused { session, refused }) => {
                assert_eq!(session, "a");
                self.refused.push(refused);
            }
            Some(Update::GivenBack { text, .. }) => self.back.push(text),
            None => return false,
        }
        true
    }

    async fn until(&mut self, what: &str, there: impl Fn(&Self) -> bool) {
        soon(what, async {
            while !there(self) {
                assert!(self.take().await, "the updates ended before {what}");
            }
        })
        .await;
    }

    fn texts(&self) -> Vec<(&str, &str)> {
        fn text(row: &Row) -> &str {
            if let Row::AgentMessage { text, .. } = row { text } else { "" }
        }
        self.rows.iter().map(|row| (row.id(), text(row))).collect()
    }
}

/// A phone that is connected and has read the list.
async fn online() -> (Arc<MockNetwork>, Arc<Connection>, App, Core) {
    let (net, phone, mut app) = phone();
    let mut core = Core::greet(&net).await;
    core.serve(app.until("the list", |app| !app.sessions.is_empty())).await;
    (net, Arc::new(phone), app, core)
}

/// The same, with the conversation of session `a` open and a message in it.
async fn reading() -> (Arc<MockNetwork>, Arc<Connection>, App, Core) {
    let (net, phone, mut app, mut core) = online().await;
    let opening = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.open("a").await })
    };
    let call = core.asked("thread/resume").await;
    core.answer(&call, json!({ "thread": summary("a", 1, json!({})), "subscription": subscription("snapshot", 1) }));
    core.tell("a", 1, "thread/snapshot", json!({ "thread": summary("a", 1, json!({})), "items": [agent("one", "first")] }));
    soon("the open conversation", opening).await.unwrap().unwrap();
    app.until("its rows", |app| app.rows.len() == 1).await;
    (net, phone, app, core)
}

#[tokio::test]
async fn it_connects_again_and_again_and_what_is_asked_meanwhile_waits() {
    let net = Arc::new(MockNetwork::default());
    net.fail_next(2);
    let (phone, updates) = Connection::start(options(&net));
    let phone = Arc::new(phone);
    let mut app = App::new(updates);
    let stopping = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.stop("a").await })
    };
    app.until("a failed try", |app| matches!(&app.link, Some(LinkState::Connecting { attempt, problem: Some(_) }) if *attempt > 0)).await;
    phone.wake();
    phone.wake();
    let (mut core, hello) = Core::accept(&net).await;
    let client = &hello["params"]["clientInfo"];
    assert_eq!((&client["title"], &client["kind"], &client["version"]), (&json!("Pixel"), &json!("phone"), &json!("2.0.0-test")));
    assert_eq!(hello["params"]["capabilities"]["approvalsInbox"], true);
    core.welcome(&hello);
    let stop = core.asked("turn/interrupt").await;
    core.answer(&stop, json!({ "cancelRequested": true, "aborted": true, "restoreText": "", "restoredSubmissionIds": [] }));
    assert_eq!(soon("the stop", stopping).await.unwrap(), Ok(None));
    app.until("being online", |app| matches!(app.link, Some(LinkState::Online(_)))).await;
    let Some(LinkState::Online(info)) = &app.link else { unreachable!() };
    let said: Value = serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap();
    let (said, can) = (&said["initializeResult"], info.can);
    assert_eq!((&json!(info.version), &json!(info.system)), (&said["serverVersion"], &said["platformOs"]));
    for (name, there) in [("office", can.office), ("browser", can.browser), ("computer", can.computer), ("voice", can.voice)] {
        assert_eq!(there, said["capabilities"][name]["state"] == "available", "{name}");
    }
}

#[tokio::test]
async fn a_phone_has_a_connection_to_each_core_it_knows() {
    let (home, away) = (Arc::new(MockNetwork::default()), Arc::new(MockNetwork::default()));
    let mut apps = Vec::new();
    for (net, title) in [(&home, "at home"), (&away, "away")] {
        let options = ConnectionOptions { core: CoreRef { id: title.into(), name: title.into() }, ..options(net) };
        let (connection, updates) = Connection::start(options);
        assert_eq!(connection.core().name, title);
        let mut core = Core::greet(net).await;
        core.threads = vec![summary("a", 1, json!({ "title": title }))];
        let mut app = App::new(updates);
        core.serve(app.until("the list", |app| !app.sessions.is_empty())).await;
        apps.push((connection, app, core));
    }
    // The same id names another session at each, and one that ends leaves the other alone.
    let (first, mut app, _core) = apps.remove(0);
    first.close().await;
    app.until("the end", |app| matches!(app.link, Some(LinkState::Closed(Closed::ByApp)))).await;
    let (second, app, core) = &mut apps[0];
    assert!(app.sessions == ["away"] && matches!(second.link(), LinkState::Online(_)));
    core.tell("app", 1, "thread/deleted", json!({ "threadId": "a" }));
    app.until("the end of its session", |app| app.sessions.is_empty()).await;
}

#[tokio::test]
async fn a_core_of_another_version_ends_it_and_says_both() {
    let (net, phone, mut app) = phone();
    let (core, hello) = Core::accept(&net).await;
    core.refuse(&hello, json!({ "reason": "clientOutdated", "serverVersion": "3.0.0", "clientVersion": "2.0.0-test" }));
    let over = LinkState::Closed(Closed::OtherVersion { core: "3.0.0".into(), app: "2.0.0-test".into() });
    app.until("the end", |app| app.link.as_ref() == Some(&over)).await;
    assert!(!soon("the end of the updates", app.take()).await);
    assert_eq!(phone.send("a", message("hello")).await, Err(PhoneError::Closed));
}

#[tokio::test]
async fn closing_ends_what_waits_and_the_updates() {
    let (_net, phone, mut app, mut core) = online().await;
    let sending = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.send("a", message("hello")).await })
    };
    core.asked("turn/start").await;
    soon("closing", phone.close()).await;
    assert_eq!(soon("the message", sending).await.unwrap(), Err(PhoneError::Closed));
    app.until("the end", |app| app.link == Some(LinkState::Closed(Closed::ByApp))).await;
    assert!(!soon("the end of the updates", app.take()).await);
    assert_eq!(core.conn.client_close(), Some(1000));
}

/// A way to a core that fails, but not before it is told to, and until then holds the thread it runs on.
struct Stuck {
    entered: Sender<()>,
    fail: Mutex<Receiver<()>>,
}

#[async_trait]
impl Connector for Stuck {
    async fn open(&self, _: &Target) -> Result<TransportHalves, String> {
        self.entered.send(()).unwrap();
        self.fail.lock().unwrap().recv_timeout(WAIT).unwrap();
        Err("no way".into())
    }
}

/// What connects runs on to its next wait after it was ended. It must not open the link again by then.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_closed_while_it_connects_stays_closed() {
    let ((entered, connecting), (fail, failing)) = (channel(), channel());
    let connector = Arc::new(Stuck { entered, fail: Mutex::new(failing) });
    let (connection, _updates) = Connection::start(ConnectionOptions { connector: connector.clone(), ..options(&Arc::default()) });
    connecting.recv_timeout(WAIT).unwrap();
    connection.close().await;
    fail.send(()).unwrap();
    // It holds the connector for as long as it runs.
    soon("its end", async {
        while Arc::strong_count(&connector) > 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_eq!(connection.link(), LinkState::Closed(Closed::ByApp));
    assert_eq!(soon("the refusal", connection.send("a", message("late"))).await, Err(PhoneError::Closed));
}

#[tokio::test]
async fn a_phone_that_is_let_go_connects_no_more() {
    let (net, phone, mut app, core) = online().await;
    // The way to the core is gone, and something waits for it.
    net.fail_next(usize::MAX);
    core.conn.server_close(1006, "gone");
    app.until("the loss", |app| matches!(app.link, Some(LinkState::Reconnecting { .. }))).await;
    let refreshing = tokio::spawn({
        let inner = phone.clone();
        async move { inner.refresh_sessions().await }
    });
    tokio::task::yield_now().await;
    refreshing.abort();
    let _ = refreshing.await;
    drop(phone);
    app.until("the end", |app| app.link == Some(LinkState::Closed(Closed::ByApp))).await;
    drop(app);
    soon("the end of the client", async {
        while Arc::strong_count(&net) > 1 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn the_list_comes_page_by_page_and_stays_current() {
    let (net, phone, mut app) = phone();
    let phone = Arc::new(phone);
    let mut core = Core::greet(&net).await;
    // A page that shows too little is followed by the next: archived sessions and those of sub-agents are on it as well.
    let call = core.page().await;
    assert_eq!(call["params"], json!({ "limit": 50 }));
    let mut first = vec![summary("old", 1, json!({ "archived": true })), summary("agent", 2, json!({ "agentSession": true }))];
    first.push(summary("one", 1000, json!({ "projectPath": "/w/app" })));
    core.answer(&call, json!({ "data": first, "nextCursor": "p2" }));
    let call = core.page().await;
    assert_eq!(call["params"]["cursor"], "p2");
    // Told while the page was on its way, and newer than it.
    core.tell("app", 1, "thread/summary/updated", json!({ "thread": summary("s29", 5000, json!({ "title": "renamed", "working": true })) }));
    let page: Vec<Value> = (0..30).map(|n| summary(&format!("s{n}"), 100 - n, json!({}))).collect();
    // The event has to be taken in before the page is.
    core.serve(app.until("the event", |app| app.sessions.contains(&"renamed".to_owned()))).await;
    core.answer(&call, json!({ "data": page, "nextCursor": "p3" }));
    core.serve(app.until("the list", |app| app.sessions.len() == 31)).await;
    assert_eq!((app.sessions[0].as_str(), app.sessions[1].as_str(), app.sessions[2].as_str()), ("renamed", "one", "s0"));
    let sessions = phone.sessions();
    assert!(sessions.known && sessions.more && app.more);
    assert!(sessions.items[0].working && !sessions.items[1].working);
    assert_eq!((sessions.items[1].folder.as_deref(), sessions.items[2].folder.as_deref()), (Some("/w/app"), None));

    let reading = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.more_sessions().await })
    };
    let call = core.page().await;
    assert_eq!(call["params"]["cursor"], "p3");
    core.answer(&call, json!({ "data": [summary("last", 1, json!({}))] }));
    soon("the page", reading).await.unwrap().unwrap();
    app.until("the last page", |app| !app.more).await;
    assert_eq!(app.sessions.last().unwrap(), "last");

    core.tell("app", 2, "thread/started", json!({ "thread": summary("new", 9000, json!({})) }));
    app.until("the new session", |app| app.sessions[0] == "new").await;
    core.tell("app", 3, "thread/deleted", json!({ "threadId": "new" }));
    app.until("its end", |app| app.sessions[0] == "renamed").await;
    assert_eq!(app.sessions, phone.sessions().items.into_iter().map(|session| session.title).collect::<Vec<_>>());

    // Over a new connection as much of it is read as there was.
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let call = core.page().await;
    assert_eq!(call["params"], json!({ "limit": 50 }));
    core.answer(&call, json!({ "data": [summary("only", 1, json!({}))] }));
    app.until("the new list", |app| app.sessions == ["only"]).await;
}

#[tokio::test]
async fn the_archive_reads_past_children_and_leaves_the_list_alone() {
    let (_net, phone, _app, mut core) = online().await;
    let before = phone.sessions();
    let reading = tokio::spawn({
        let phone = phone.clone();
        async move { phone.archived_sessions(Some("older")).await }
    });
    let first = core.page().await;
    assert_eq!(first["params"], json!({ "archived": true, "cursor": "older", "limit": 50 }));
    let mut rows: Vec<_> = (1..30).map(|n| summary(&format!("s{n}"), n, json!({ "archived": true }))).collect();
    rows.push(summary("child", 40, json!({ "archived": true, "parentThreadId": "s1" })));
    rows.push(summary("agent", 50, json!({ "archived": true, "agentSession": true })));
    core.answer(&first, json!({ "data": rows, "nextCursor": "next" }));
    let second = core.page().await;
    assert_eq!(second["params"], json!({ "archived": true, "cursor": "next", "limit": 50 }));
    let last = summary("last", 0, json!({ "archived": true, "title": "Old task", "preview": "Do this", "projectPath": "/work" }));
    core.answer(&second, json!({ "data": [last], "nextCursor": "more" }));
    let found = soon("the archive", reading).await.unwrap().unwrap();
    assert_eq!(found.next.as_deref(), Some("more"));
    assert_eq!(found.sessions.len(), 30);
    assert!(found.sessions.iter().all(|s| s.archived && s.passage.is_none()));
    assert_eq!(found.sessions[0].id, "s29");
    let last = &found.sessions[29];
    assert_eq!((last.title.as_str(), last.begins.as_str(), last.folder.as_deref()), ("Old task", "Do this", Some("/work")));
    assert_eq!(phone.sessions(), before);
}

#[tokio::test]
async fn all_sessions_come_in_parts_with_the_archived_and_without_those_of_agents() {
    let (_net, phone, _app, mut core) = online().await;
    let before = phone.sessions();
    let reading = tokio::spawn({
        let phone = phone.clone();
        async move { phone.all_sessions(None).await }
    });
    let first = core.page().await;
    assert_eq!(first["params"], json!({ "limit": 200 }));
    // A part of agents alone is none: whoever asks gets the next.
    core.answer(&first, json!({ "data": [summary("agent", 9, json!({ "agentSession": true }))], "nextCursor": "next" }));
    let second = core.page().await;
    assert_eq!(second["params"], json!({ "limit": 200, "cursor": "next" }));
    core.answer(&second, json!({ "data": [summary("old", 2, json!({ "archived": true })), summary("older", 1, json!({}))], "nextCursor": "more" }));
    let found = soon("the sessions", reading).await.unwrap().unwrap();
    assert_eq!(found.next.as_deref(), Some("more"));
    assert_eq!(found.sessions.iter().map(|s| (s.id.as_str(), s.archived)).collect::<Vec<_>>(), [("old", true), ("older", false)]);
    assert_eq!(phone.sessions(), before);
}

#[tokio::test]
async fn project_changes_follow_the_worktree_and_name_each_file_once_in_the_desktops_order() {
    use coy_phone_core::Became::*;
    let (_net, phone, _app, mut core) = online().await;
    assert_eq!(core.serve(phone.project_changes("a")).await.unwrap(), None);
    let read = tokio::spawn({
        let phone = phone.clone();
        async move { phone.project_changes("old").await }
    });
    let call = core.asked("thread/read").await;
    let workspace = json!({ "worktreeId": "task", "cwd": "/two", "projectPath": "/one" });
    core.answer(&call, json!({ "thread": summary("old", 1, json!({ "projectPath": "/one", "workspace": workspace })) }));
    let call = core.asked("git/status").await;
    assert_eq!(call["params"], json!({"cwd":"/two"}));
    let files = json!([
        {"path":"unstaged", "index":" ", "worktree":"M"},
        {"path":"new", "untracked":true, "additions":4},
        {"path":"staged", "index":"A", "worktree":" "},
        {"path":"both", "index":"M", "worktree":"M", "additions":8, "deletions":3, "stagedAdditions":2},
        {"path":"renamed", "index":"R", "oldPath":"was"},
        {"path":"gone", "worktree":"D"},
        {"path":"conflict", "index":"U", "worktree":"U", "conflicted":true},
        {"path":"nested/.coy/project.id", "untracked":true},
        {"path":".coy/project.id", "index":"M"},
        {"path":"gone", "untracked":true}
    ]);
    core.answer(&call, json!({"repository":true, "branch":"test", "files":files, "untrackedOmitted":6}));
    let project = read.await.unwrap().unwrap().unwrap();
    assert_eq!((project.branch.as_deref(), project.left_out), (Some("test"), 6));
    let names: Vec<_> = project.files.iter().map(|file| (file.path.as_str(), file.became)).collect();
    assert_eq!(
        names,
        [
            ("conflict", Changed),
            ("staged", Added),
            ("both", Changed),
            ("renamed", Renamed),
            (".coy/project.id", Changed),
            ("unstaged", Changed),
            ("gone", Deleted),
            ("new", Added),
        ]
    );
    assert_eq!((project.files[2].added, project.files[2].removed, project.files[7].added), (8, 3, 4));
    assert_eq!(project.files[3].before.as_deref(), Some("was"));
    let plain = tokio::spawn(async move { phone.project_changes("plain").await });
    let call = core.asked("thread/read").await;
    core.answer(&call, json!({ "thread": summary("plain", 1, json!({ "projectPath": "/one", "cwd": "/one" })) }));
    let call = core.asked("git/status").await;
    assert_eq!(call["params"], json!({"cwd":"/one"}));
    core.answer(&call, json!({"repository":false}));
    assert_eq!(plain.await.unwrap().unwrap(), None);
}

#[tokio::test]
async fn a_turns_patch_asks_only_for_the_named_file_and_keeps_its_line_numbers() {
    let (_net, phone, _app, mut core) = online().await;
    let read = tokio::spawn(async move {
        let of = coy_phone_core::ChangesOf::Turn { session: "a".into(), checkpoint: "cp".into() };
        phone.change_of(&of, "a.txt").await
    });
    let call = core.asked("review/diff/get").await;
    assert_eq!(call["params"], json!({"scope":"turn", "threadId":"a", "checkpointId":"cp", "patch":true, "path":"a.txt"}));
    core.answer(&call, json!({"status":"ready", "patch":"--- a/a.txt\n+++ b/a.txt\n@@ -21,2 +24,2 @@\n here\n-old\n+new\n"}));
    let change = read.await.unwrap().unwrap().unwrap();
    assert_eq!(change.path, "a.txt");
    assert!(!change.cut && !change.hunks[0].relative);
    let lines = &change.hunks[0].lines;
    assert_eq!((lines[0].old, lines[0].new, lines[1].old, lines[2].new), (Some(21), Some(24), Some(22), Some(25)));
}

#[tokio::test]
async fn a_project_patch_is_from_the_last_commit_or_all_new_lines_or_nothing_to_show() {
    let (_net, phone, mut app, mut core) = online().await;
    let session = summary("a", 2, json!({ "projectPath": "/one", "title": "one" }));
    core.tell("app", 1, "thread/summary/updated", json!({ "thread": session }));
    app.until("the project", |app| app.sessions == ["one"]).await;
    for path in ["both", "new", "binary", "large", "renamed"] {
        let read = tokio::spawn({
            let phone = phone.clone();
            async move { phone.change_of(&coy_phone_core::ChangesOf::Project { session: "a".into() }, path).await }
        });
        let status = core.asked("git/status").await;
        assert_eq!(status["params"], json!({"cwd":"/one"}));
        core.answer(
            &status,
            json!({"repository":true, "files":[
                {"path":"both", "index":"M", "worktree":"M"}, {"path":"new", "untracked":true}, {"path":"binary", "index":"M"},
                {"path":"large", "worktree":"M"}, {"path":"renamed", "oldPath":"old", "index":"R"}
            ]}),
        );
        let call = core.asked("git/diff").await;
        let spec = if path == "renamed" { "." } else { path };
        assert_eq!(call["params"], json!({"cwd":"/one", "path":spec, "staged":false, "worktreeOnly":false, "untracked":path == "new"}));
        match path {
            "both" => core.answer(&call, json!("@@ -1 +1 @@\n-first\n+last\n")),
            "new" => core.answer(&call, json!(format!("--- /dev/null\n+++ b/new\n@@ -0,0 +1,2001 @@\n{}", "+a\n".repeat(2001)))),
            "binary" => core.answer(&call, json!("Binary files a/binary and b/binary differ\n")),
            "renamed" => core.answer(
                &call,
                json!(concat!(
                    "diff --git a/both b/both\n--- a/both\n+++ b/both\n@@ -1 +1 @@\n-no\n+no\n",
                    "diff --git a/old b/renamed\n--- a/old\n+++ b/renamed\n@@ -8 +8 @@\n-first\n+last\n"
                )),
            ),
            _ => core.refuse(&call, json!({"reason":"domainError", "domain":"git", "code":"OUTPUT_TOO_LARGE"})),
        }
        let answer = read.await.unwrap().unwrap();
        match path {
            "both" | "renamed" => {
                let change = answer.unwrap();
                assert_eq!((change.path.as_str(), change.hunks.len(), change.hunks[0].lines[1].text.as_str()), (path, 1, "last"));
            }
            "new" => {
                let change = answer.unwrap();
                let lines = &change.hunks[0].lines;
                assert!(change.cut && lines.iter().all(|line| line.old.is_none()));
                assert_eq!((lines.len(), lines[1999].new), (2000, Some(2000)));
            }
            _ => assert_eq!(answer, None),
        }
    }
}

fn undo(phone: &Arc<Connection>, again: bool) -> tokio::task::JoinHandle<Result<coy_phone_core::UndoTold, PhoneError>> {
    let phone = phone.clone();
    tokio::spawn(async move { phone.undo_changes("a", "cp", again).await })
}

async fn change_turn(core: &mut Core, revision: i64, again: bool) -> Value {
    let read = core.asked("review/diff/get").await;
    assert_eq!(read["params"], json!({ "scope":"turn", "threadId":"a", "checkpointId":"cp" }));
    core.answer(&read, json!({ "status":"ready", "revision":revision, "canUndo":!again, "canReapply":again }));
    let call = core.asked(if again { "thread/reapplyTurnChanges" } else { "thread/revertTurnChanges" }).await;
    let mut params = call["params"].clone();
    assert!(params.as_object_mut().unwrap().remove("opId").unwrap().is_string());
    assert_eq!(params, json!({ "threadId":"a", "checkpointId":"cp", "revision":revision, "file":null }));
    call
}

#[tokio::test]
async fn undo_reads_again_once_when_stale_and_names_only_the_files_left_alone() {
    let (_net, phone, _app, mut core) = online().await;
    let doing = undo(&phone, false);
    let call = change_turn(&mut core, 3, false).await;
    core.refuse(&call, json!({"reason":"domainError", "domain":"turnReview", "code":"staleRevision"}));
    let retry = change_turn(&mut core, 4, false).await;
    assert_ne!(call["params"]["opId"], retry["params"]["opId"]);
    let outcomes = json!([
        {"path":"a", "status":"restored_in_place"}, {"path":"b", "status":"left_untouched_changed_after_turn"},
        {"path":"c", "status":"not_captured", "excludedReason":"over_size_limit"}, {"path":"d", "status":"already_in_target_state"}
    ]);
    core.answer(&retry, json!({"undoResult":{"status":"partial", "outcomes":outcomes, "notCoveredScopes":["shared_folder_command_changes"]}}));
    let told = doing.await.unwrap().unwrap();
    assert!(told.done);
    assert_eq!(told.files, ["b", "c"]);
    let says = told.says.unwrap();
    assert_eq!(says.text, "Partly undone, and {{count}} files were left as they are");
    assert_eq!(says.given, [("count".into(), "2".into())]);
    assert_eq!(told.reasons[0].text, "changed after this turn");
    assert_eq!(told.reasons[1].text, "over the 2 MiB file limit");
    assert!(told.note.unwrap().text.starts_with("Command changes"));
    let doing = undo(&phone, true);
    let call = change_turn(&mut core, 5, true).await;
    core.answer(&call, json!({"undoResult":{"status":"complete"}}));
    let told = doing.await.unwrap().unwrap();
    assert!(told.done && told.says.is_none() && told.files.is_empty());
}

#[tokio::test]
async fn undo_stops_at_a_missing_or_unfinished_record_and_explains_a_refusal() {
    let (_net, phone, _app, mut core) = online().await;
    for (status, why) in [("missing", None), ("pending", Some("Record still being written")), ("ready", Some("this change can’t be reverted"))] {
        let doing = undo(&phone, false);
        let read = core.asked("review/diff/get").await;
        core.answer(&read, json!({ "status":status }));
        let told = doing.await.unwrap().unwrap();
        assert!(!told.done);
        assert_eq!(told.says.unwrap().text, if why.is_none() { "This turn’s change record is no longer kept." } else { "Couldn’t undo" });
        assert_eq!(told.why.as_ref().map(|s| s.text.as_str()), why);
    }
    let doing = undo(&phone, true);
    let call = change_turn(&mut core, 9, true).await;
    let detail = json!({ "cause":"changedAfterTurn", "path":"one.txt" });
    core.refuse(&call, json!({ "reason":"domainError", "domain":"turnReview", "code":"other", "message":"raw", "detail":detail }));
    let told = doing.await.unwrap().unwrap();
    assert!(!told.done);
    assert_eq!(told.says.unwrap().text, "Couldn’t reapply");
    assert_eq!(told.why.unwrap().text, "a file changed after this turn");
    assert_eq!(told.files, ["one.txt"]);
}

#[tokio::test]
async fn a_refusal_with_its_own_words_is_not_a_filename() {
    let (_net, phone, _app, mut core) = online().await;
    let doing = undo(&phone, false);
    let call = change_turn(&mut core, 1, false).await;
    core.refuse(&call, json!({"reason":"domainError", "domain":"turnReview", "message":"Disk full"}));
    let told = doing.await.unwrap().unwrap();
    assert!(told.files.is_empty());
    let why = told.why.unwrap();
    assert!(why.own && why.text == "Disk full");
}

#[tokio::test]
async fn search_keeps_the_order_and_reads_only_the_missing_session() {
    let (_net, phone, _app, mut core) = online().await;
    let finding = tokio::spawn(async move { phone.search("  cafe\u{301}\n").await });
    let call = core.asked("thread/search").await;
    assert_eq!(call["params"], json!({ "query": "café" }));
    core.answer(
        &call,
        json!([
            { "sessionId": "old", "snippet": "  **café**\n  near `a**b`  ", "role": "assistant", "rank": 2 },
            { "sessionId": "a", "snippet": "Which café?", "role": "user", "rank": 1 }
        ]),
    );
    let read = core.asked("thread/read").await;
    assert_eq!(read["params"], json!({ "threadId": "old", "window": { "lastItems": 1 } }));
    let old = summary("old", 0, json!({ "archived": true, "title": "Lunch", "preview": "Nearby", "projectPath": "/c", "activityAt": 5 }));
    core.answer(&read, json!({ "thread": old }));
    let found = soon("the matches", finding).await.unwrap().unwrap();
    assert_eq!(found.len(), 2);
    let (old, known) = (&found[0], &found[1]);
    assert_eq!((old.id.as_str(), old.title.as_str(), old.begins.as_str(), old.active_at), ("old", "Lunch", "Nearby", 5));
    assert!(old.archived && old.folder.as_deref() == Some("/c"));
    assert_eq!((known.id.as_str(), known.title.as_str(), known.active_at, known.archived), ("a", "a", 1, false));
    let passage = old.passage.as_ref().unwrap();
    assert_eq!((passage.text.as_str(), passage.by_person), ("café near a**b", false));
    let passage = known.passage.as_ref().unwrap();
    assert_eq!((passage.text.as_str(), passage.by_person), ("Which café?", true));
}

#[tokio::test]
async fn search_distinguishes_no_question_no_answer_and_no_matches() {
    let (_net, phone, _app, mut core) = online().await;
    let finding = tokio::spawn(async move {
        assert!(phone.search(" \t\n").await.unwrap().is_empty());
        let refused = phone.search("first").await;
        assert!(matches!(refused, Err(PhoneError::Refused { code: Some(code), .. }) if code == "searchUnavailable"));
        phone.search("second").await
    });
    let first = core.asked("thread/search").await;
    assert_eq!(first["params"], json!({ "query": "first" }));
    core.answer(&first, Value::Null);
    let second = core.asked("thread/search").await;
    assert_eq!(second["params"], json!({ "query": "second" }));
    core.answer(&second, json!([]));
    assert_eq!(soon("no matches", finding).await.unwrap(), Ok(vec![]));
}

#[tokio::test]
async fn search_uses_the_answer_then_the_list_and_finds_two_more_on_one_page() {
    let (net, phone, mut app) = phone();
    let mut core = Core::greet(&net).await;
    let first = core.page().await;
    let mut rows: Vec<_> = (0..30).map(|n| summary(&format!("s{n}"), n, json!({}))).collect();
    rows.push(summary("kept", 40, json!({ "archived": true })));
    core.answer(&first, json!({ "data": rows, "nextCursor": "older" }));
    app.until("the list", |app| app.more).await;
    let before = phone.sessions();
    let (found, ()) = tokio::join!(soon("the matches", phone.search("where")), async {
        let call = core.asked("thread/search").await;
        core.answer(
            &call,
            json!([
                { "sessionId": "x", "snippet": "where", "role": "assistant" },
                { "sessionId": "s1", "thread": summary("s1", 45, json!({ "title": "New name" })) },
                { "sessionId": "kept", "snippet": "where", "role": "user" },
                { "sessionId": "y", "snippet": "where", "role": "user" }
            ]),
        );
        let page = core.page().await;
        assert_eq!(page["params"]["cursor"], "older");
        assert!(page["params"].get("archived").is_none());
        core.answer(&page, json!({ "data": [summary("y", 2, json!({})), summary("x", 1, json!({}))], "nextCursor": "unused" }));
    });
    let found = found.unwrap();
    assert_eq!(found.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["x", "New name", "kept", "y"]);
    assert!(found[2].archived);
    assert_eq!(phone.sessions(), before);
}

#[tokio::test]
async fn search_leaves_out_children_and_a_session_that_has_gone_since() {
    let (_net, phone, _app, mut core) = online().await;
    let finding = tokio::spawn(async move { phone.search("where").await });
    let call = core.asked("thread/search").await;
    core.answer(
        &call,
        json!([
            { "sessionId": "child", "thread": summary("child", 1, json!({ "agentSession": true })) },
            { "sessionId": "gone", "snippet": "where", "role": "user" },
            { "sessionId": "a", "snippet": "where", "role": "user" }
        ]),
    );
    let read = core.asked("thread/read").await;
    assert_eq!(read["params"]["threadId"], "gone");
    core.refuse(&read, json!({ "reason": "threadNotFound", "threadId": "gone" }));
    let found = soon("the matches", finding).await.unwrap().unwrap();
    assert_eq!(found.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["a"]);
}

#[tokio::test]
async fn search_repeats_only_the_read_that_lost_its_answer() {
    let (net, phone, _app, mut core) = online().await;
    let finding = tokio::spawn(async move { phone.search("where").await });
    let search = core.asked("thread/search").await;
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let again = core.asked("thread/search").await;
    assert_eq!(again["params"], search["params"]);
    core.answer(&again, json!([{ "sessionId": "old", "role": "user", "snippet": "where" }]));
    let read = core.asked("thread/read").await;
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let again = core.asked("thread/read").await;
    assert_eq!(again["params"], read["params"]);
    core.answer(&again, json!({ "thread": summary("old", 1, json!({})) }));
    assert_eq!(soon("the matches", finding).await.unwrap().unwrap()[0].id, "old");
}

#[tokio::test]
async fn a_message_names_only_the_skills_a_person_can_call_here_in_the_cores_order() {
    let (_net, phone, _app, mut core) = online().await;
    let reading = tokio::spawn(async move { phone.skills_here(&Place::Session("a".into())).await });
    let call = core.asked("skills/skillsStatus").await;
    assert_eq!(call["params"], json!({ "threadId": "a", "options": { "scoped": true } }));
    let status = json!({ "skills": [
        { "name": " tidy ", "state": "inUse", "description": " Clean\n  up " },
        { "name": "off", "state": "off" }, { "name": "hidden", "state": "hidden" },
        { "name": "elsewhere", "state": "inUse", "activeHere": false },
        { "name": "alone", "state": "inUse", "userInvocable": false },
        { "name": "HOME", "state": "inUse" }, { "name": "123", "state": "inUse" }, { "name": " ", "state": "inUse" },
        { "name": "tidy", "state": "inUse" },
        { "name": "docs:read", "state": "inUse", "sourceKey": "plugin:docs" },
        { "name": "tools:build", "state": "inUse", "source": "plugin" },
        { "name": "pdf", "state": "inUse", "source": "builtin", "description": "For the model" }
    ] });
    core.answer(&call, status);
    assert_eq!(
        soon("the skills", reading).await.unwrap().unwrap(),
        [
            SkillName { name: "tidy".into(), about: "Clean up".into(), plugin: None },
            SkillName { name: "docs:read".into(), about: String::new(), plugin: Some("docs".into()) },
            SkillName { name: "tools:build".into(), about: String::new(), plugin: Some("tools".into()) },
            SkillName { name: "pdf".into(), about: "Read, create, and edit PDF documents.".into(), plugin: None },
        ]
    );
}

#[tokio::test]
async fn a_new_task_asks_for_skills_with_or_without_a_folder() {
    let (_net, phone, _app, mut core) = online().await;
    for (path, options) in [(Some("/docs".into()), json!({ "cwd": "/docs" })), (None, json!({ "projectPath": "" }))] {
        let phone = phone.clone();
        let reading = tokio::spawn(async move { phone.skills_here(&Place::Folder(path)).await });
        let call = core.asked("skills/skillsStatus").await;
        assert_eq!(call["params"], json!({ "options": options }));
        core.answer(&call, json!({ "skills": [{ "name": "demo", "state": "inUse" }, { "name": "other", "state": "off" }] }));
        assert_eq!(soon("the skills", reading).await.unwrap().unwrap(), [SkillName { name: "demo".into(), about: String::new(), plugin: None }]);
    }
}

fn files(phone: &Arc<Connection>, place: Place, words: &'static str) -> tokio::task::JoinHandle<Result<Vec<String>, PhoneError>> {
    let phone = phone.clone();
    tokio::spawn(async move { phone.files_here(&place, words).await })
}

impl Core {
    async fn start_search(&mut self, root: &str) -> String {
        let start = self.asked("search/start").await;
        let id = start["params"]["sessionId"].as_str().unwrap();
        assert_eq!(start["params"], json!({ "sessionId": id, "roots": [root], "limit": 100, "includeDirectories": true }));
        self.answer(&start, subscription("snapshot", 1));
        let subscribe = self.asked("feed/subscribe").await;
        assert_eq!(subscribe["params"], json!({ "feedId": format!("search:{id}") }));
        self.answer(&subscribe, json!({ "subscription": subscription("snapshot", 1) }));
        id.to_owned()
    }

    async fn stop_search(&mut self, id: &str) {
        let leave = self.asked("feed/unsubscribe").await;
        assert_eq!(leave["params"], json!({ "feedId": format!("search:{id}") }));
        self.answer(&leave, json!({}));
        let stop = self.asked("search/stop").await;
        assert_eq!(stop["params"], json!({ "sessionId": id }));
        self.answer(&stop, json!({}));
    }

    async fn query(&mut self, id: &str, words: &str) {
        let ask = self.asked("search/update").await;
        assert_eq!(ask["params"], json!({ "sessionId": id, "query": words }));
        self.answer(&ask, json!({}));
    }

    fn found(&self, id: &str, seq: u64, words: &str, files: Value) {
        self.tell(&format!("search:{id}"), seq, "search/updated", json!({ "sessionId": id, "query": words, "files": files }));
    }
}

#[tokio::test(start_paused = true)]
async fn files_of_a_project_answer_two_questions_over_one_search() {
    let (_net, phone, _app, mut core) = online().await;
    let place = Place::Folder(Some("/docs".into()));
    let first = files(&phone, place.clone(), "");
    let id = core.start_search("/docs").await;
    core.query(&id, "").await;
    core.found(
        &id,
        1,
        "",
        json!([
            { "path": "src", "matchType": "directory" }, { "path": "a b" }, { "path": ".coy", "matchType": "directory" }, { "path": ".coy/project.id" }
        ]),
    );
    assert_eq!(soon("the list", first).await.unwrap().unwrap(), ["src/", "a b"]);
    let second = files(&phone, place, "a");
    core.query(&id, "a").await;
    core.found(&id, 2, "a", json!([{ "path": "a b" }]));
    assert_eq!(soon("the shorter list", second).await.unwrap().unwrap(), ["a b"]);
}

#[tokio::test(start_paused = true)]
async fn files_answer_only_the_latest_question_even_when_the_first_update_is_still_on_its_way() {
    let (_net, phone, _app, mut core) = online().await;
    let place = Place::Folder(Some("/project".into()));
    let first = files(&phone, place.clone(), "a");
    let id = core.start_search("/project").await;
    let old = core.asked("search/update").await;
    let second = files(&phone, place, "ab");
    assert!(timeout(Duration::from_secs(1), first).await.unwrap().unwrap().unwrap().is_empty());
    core.query(&id, "ab").await;
    core.refuse(&old, json!({ "reason": "permissionDenied" }));
    core.found(&id, 1, "a", json!([{ "path": "another" }]));
    core.found(&id, 2, "ab", json!([{ "path": "about" }]));
    assert_eq!(soon("the newest answer", second).await.unwrap().unwrap(), ["about"]);
}

#[tokio::test(start_paused = true)]
async fn files_follow_the_sessions_project_or_its_own_folder_and_stop_elsewhere() {
    let (_net, phone, mut app, mut core) = online().await;
    let session = summary("a", 2, json!({ "projectPath": "/one", "title": "one" }));
    core.tell("app", 1, "thread/summary/updated", json!({ "thread": session }));
    app.until("the project", |app| app.sessions == ["one"]).await;
    let first = files(&phone, Place::Session("a".into()), "a");
    let id = core.start_search("/one").await;
    core.query(&id, "a").await;
    let second = files(&phone, Place::Session("old".into()), "b");
    core.stop_search(&id).await;
    assert!(first.await.unwrap().unwrap().is_empty());
    let call = core.asked("thread/read").await;
    assert_eq!(call["params"], json!({ "threadId": "old", "window": { "lastItems": 1 } }));
    let workspace = json!({ "worktreeId": "task", "cwd": "/two", "projectPath": "/one" });
    core.answer(&call, json!({ "thread": summary("old", 1, json!({ "projectPath": "/one", "workspace": workspace })) }));
    let next = core.start_search("/two").await;
    assert_ne!(next, id);
    core.query(&next, "b").await;
    core.found(&next, 1, "b", json!([{ "path": "best" }]));
    assert_eq!(second.await.unwrap().unwrap(), ["best"]);
    let none = files(&phone, Place::Folder(None), "");
    core.stop_search(&next).await;
    assert!(none.await.unwrap().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn files_are_not_sought_in_a_sessions_cwd_without_a_project() {
    let (_net, phone, _app, mut core) = online().await;
    assert!(core.serve(phone.files_here(&Place::Session("a".into()), "a")).await.unwrap().is_empty());
    assert!(core.serve(phone.files_here(&Place::Folder(None), "a")).await.unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn files_wait_five_seconds_and_the_search_ends_thirty_seconds_after_the_last_question() {
    let (_net, phone, _app, mut core) = online().await;
    let place = Place::Folder(Some("/docs".into()));
    let first = files(&phone, place.clone(), "one");
    let id = core.start_search("/docs").await;
    core.query(&id, "one").await;
    core.found(&id, 1, "one", json!([{ "path": "one" }]));
    assert_eq!(first.await.unwrap().unwrap(), ["one"]);
    tokio::time::advance(Duration::from_secs(28)).await;
    let asked = tokio::time::Instant::now();
    let second = files(&phone, place, "two");
    core.query(&id, "two").await;
    let late = second.await.unwrap();
    assert!(matches!(late, Err(PhoneError::Refused { code: Some(code), .. }) if code == "searchUnavailable"), "nobody knows that there is none");
    assert_eq!(asked.elapsed(), Duration::from_secs(5));
    tokio::time::advance(Duration::from_secs(24)).await;
    assert_eq!(core.conn.queued(), 0);
    core.stop_search(&id).await;
    assert_eq!(asked.elapsed(), Duration::from_secs(30));
}

#[tokio::test(start_paused = true)]
async fn files_start_afresh_after_a_lost_connection_and_stop_when_the_phone_closes_it() {
    let (net, phone, mut app, mut core) = online().await;
    let place = Place::Folder(Some("/docs".into()));
    let first = files(&phone, place.clone(), "a");
    let id = core.start_search("/docs").await;
    core.query(&id, "a").await;
    core.found(&id, 1, "a", json!([{ "path": "a" }]));
    assert_eq!(first.await.unwrap().unwrap(), ["a"]);
    core.conn.server_close(1006, "gone");
    app.until("the loss", |app| matches!(app.link, Some(LinkState::Reconnecting { .. }))).await;
    let mut core = Core::greet(&net).await;
    core.serve(app.until("the new connection", |app| matches!(app.link, Some(LinkState::Online(_))))).await;
    let second = files(&phone, place, "ab");
    let next = core.start_search("/docs").await;
    assert_ne!(id, next);
    core.query(&next, "ab").await;
    core.found(&next, 1, "ab", json!([{ "path": "abc" }]));
    assert_eq!(second.await.unwrap().unwrap(), ["abc"]);
    let closing = tokio::spawn(async move { phone.close().await });
    core.stop_search(&next).await;
    soon("the end", closing).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn files_wait_for_the_connection_and_share_an_opening_search() {
    let (net, phone, _app) = phone();
    let phone = Arc::new(phone);
    let place = Place::Folder(Some("/docs".into()));
    let first = files(&phone, place.clone(), "a");
    let (mut core, hello) = Core::accept(&net).await;
    tokio::task::yield_now().await;
    core.welcome(&hello);
    let start = core.asked("search/start").await;
    let id = start["params"]["sessionId"].as_str().unwrap();
    let second = files(&phone, place, "ab");
    assert!(timeout(Duration::from_secs(1), first).await.unwrap().unwrap().unwrap().is_empty());
    core.answer(&start, subscription("snapshot", 1));
    let subscribe = core.asked("feed/subscribe").await;
    core.answer(&subscribe, json!({ "subscription": subscription("snapshot", 1) }));
    core.query(id, "ab").await;
    core.found(id, 1, "ab", json!([{ "path": "about" }]));
    assert_eq!(second.await.unwrap().unwrap(), ["about"]);
}

#[tokio::test(start_paused = true)]
async fn files_leave_a_slow_opening_search_as_soon_as_there_is_no_project() {
    let (_net, phone, _app, mut core) = online().await;
    let first = files(&phone, Place::Folder(Some("/docs".into())), "a");
    let start = core.asked("search/start").await;
    let id = start["params"]["sessionId"].as_str().unwrap();
    core.answer(&start, subscription("snapshot", 1));
    let _held = core.asked("feed/subscribe").await;
    let none = phone.files_here(&Place::Folder(None), "");
    assert!(timeout(Duration::from_secs(1), none).await.unwrap().unwrap().is_empty());
    assert!(first.await.unwrap().unwrap().is_empty());
    timeout(Duration::from_secs(1), core.stop_search(id)).await.unwrap();
}

fn todo(steps: &[(&str, &str)]) -> Value {
    let tasks: Vec<Value> = steps.iter().map(|(content, status)| json!({ "content": content, "status": status })).collect();
    json!({ "phases": [{ "name": "Tasks", "tasks": tasks }], "updatedAt": 1 })
}

fn active(works: bool) -> Value {
    json!({ "threadId": "a", "status": if works { json!({ "type": "active", "activeFlags": [] }) } else { json!({ "type": "idle" }) } })
}

/// How far each session of the list is.
fn far(phone: &Connection) -> Vec<Option<(usize, usize)>> {
    phone.sessions().items.iter().map(|session| session.how_far.as_ref().map(|far| (far.count.done, far.count.of))).collect()
}

/// The summaries are made up: the core of today says nothing of the steps in them, and is read as well.
#[tokio::test]
async fn the_list_says_how_far_each_is_that_works() {
    let (net, phone, mut app) = phone();
    let mut core = Core::greet(&net).await;
    let call = core.page().await;
    let works = |id: &str, at: i64, todo: Value| summary(id, at, json!({ "working": true, "todo": todo }));
    let page = [
        works("a", 9, json!({ "completed": 3, "total": 8 })),
        works("b", 8, Value::Null),
        summary("c", 7, json!({ "todo": { "completed": 1, "total": 2 } })),
        summary("d", 6, json!({ "working": true })),
    ];
    core.answer(&call, json!({ "data": page }));
    core.serve(app.until("the list", |app| app.sessions.len() == 4)).await;
    assert_eq!(far(&phone), [Some((3, 8)), None, None, None], "one that does not work says nothing of its steps");
    core.tell("app", 1, "thread/summary/updated", json!({ "thread": works("b", 10, json!({ "completed": 0, "total": 5, "current": "Look" })) }));
    app.until("the news", |app| app.sessions[0] == "b").await;
    assert_eq!(far(&phone)[..2], [Some((0, 5)), Some((3, 8))]);
    assert_eq!(phone.sessions().items[0].how_far.as_ref().and_then(|far| far.in_hand.as_deref()), Some("Look"));
}

#[tokio::test(start_paused = true)]
async fn the_steps_go_on_with_the_conversation_and_are_said_to_have_stopped_after_a_while() {
    let (_net, phone, mut app, core) = reading().await;
    assert_eq!(app.state.steps, None);
    core.tell("a", 2, "thread/status/changed", active(true));
    core.tell(
        "app",
        1,
        "thread/summary/updated",
        json!({ "thread": summary("a", 2, json!({ "working": true, "title": "a2", "todo": { "completed": 1, "total": 2 } })) }),
    );
    app.until("its summary", |app| app.sessions == ["a2"]).await;
    assert_eq!(far(&phone), [Some((1, 2))], "it is open, and its own list has not come yet");
    core.tell("a", 3, "thread/todo/updated", json!({ "value": todo(&[("one", "completed"), ("two", "in_progress"), ("three", "pending")]) }));
    app.until("the steps", |app| app.state.steps.is_some()).await;
    let now = app.state.steps.clone().unwrap();
    assert_eq!((now.steps.pace, now.is_still), (Pace::GoesOn, false));
    assert_eq!(far(&phone), [Some((1, 3))], "its own list is known, whatever its summary says");

    let ended = tokio::time::Instant::now();
    core.tell("a", 4, "thread/status/changed", active(false));
    app.until("the end of the turn", |app| app.state.steps.as_ref().is_some_and(|now| now.steps.pace == Pace::Stopped)).await;
    assert!(!app.state.steps.as_ref().unwrap().is_still, "the next turn may begin right away");
    assert_eq!(far(&phone), [None]);
    // Nothing more comes from the core.
    app.until("that they have stopped", |app| app.state.steps.as_ref().unwrap().is_still).await;
    assert!(ended.elapsed() >= STANDS_STILL);

    core.tell("a", 5, "thread/status/changed", active(true));
    app.until("the next turn", |app| app.state.steps.as_ref().is_some_and(|now| !now.is_still && now.steps.pace == Pace::GoesOn)).await;
    core.tell("a", 6, "thread/todo/updated", json!({ "value": null }));
    app.until("a list that is taken away", |app| app.state.steps.is_none()).await;
}

#[tokio::test]
async fn an_open_conversation_is_told_as_edits_until_it_is_closed() {
    let (_net, phone, mut app, mut core) = reading().await;
    core.tell("a", 2, "thread/status/changed", json!({ "threadId": "a", "status": { "type": "active", "activeFlags": [] } }));
    core.tell("a", 3, "item/started", json!({ "item": agent("two", "") }));
    app.until("the new row", |app| app.rows.len() == 2).await;
    core.tell("a", 4, "item/agentMessage/delta", json!({ "itemId": "two", "delta": "sec" }));
    core.tell("a", 5, "item/agentMessage/delta", json!({ "itemId": "two", "delta": "ond" }));
    app.until("its text", |app| app.texts() == [("one", "first"), ("two", "second")]).await;
    assert!(phone.sessions().items[0].working);

    phone.close_conversation("a");
    let call = core.asked("thread/unsubscribe").await;
    assert_eq!(call["params"]["threadId"], "a");
    core.answer(&call, json!({}));
    // It can be opened again, and is told from its beginning.
    app.rows.clear();
    let opening = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.open("a").await })
    };
    let call = core.asked("thread/resume").await;
    core.answer(&call, json!({ "thread": summary("a", 1, json!({})), "subscription": subscription("snapshot", 1) }));
    core.tell("a", 1, "thread/snapshot", json!({ "thread": summary("a", 1, json!({})), "items": [agent("one", "first"), agent("two", "second")] }));
    soon("the open conversation", opening).await.unwrap().unwrap();
    app.until("its rows", |app| app.rows.len() == 2).await;

    // Left and opened again at once: the end of the one goes ahead of the other. And one that is left while it opens is closed.
    phone.close_conversation("a");
    let opening = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.open("a").await })
    };
    let end = core.asked("thread/unsubscribe").await;
    core.answer(&end, json!({}));
    let call = core.asked("thread/resume").await;
    phone.close_conversation("a");
    core.answer(&call, json!({ "thread": summary("a", 1, json!({})), "subscription": subscription("snapshot", 1) }));
    let end = core.asked("thread/unsubscribe").await;
    core.answer(&end, json!({}));
    soon("the opening that nobody wants", opening).await.unwrap().unwrap();

    let opening = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.open("a").await })
    };
    let call = core.asked("thread/resume").await;
    core.answer(&call, json!({ "thread": summary("a", 1, json!({})), "subscription": subscription("snapshot", 1) }));
    soon("the open conversation", opening).await.unwrap().unwrap();
    core.tell("app", 1, "thread/deleted", json!({ "threadId": "a" }));
    core.serve(app.until("the end of it", |app| app.ended == ["a"])).await;
}

#[tokio::test]
async fn a_session_that_is_not_there_does_not_open() {
    let (_net, phone, _app, mut core) = online().await;
    for _ in 0..2 {
        let opening = {
            let phone = phone.clone();
            tokio::spawn(async move { phone.open("gone").await })
        };
        let call = core.asked("thread/resume").await;
        core.refuse(&call, json!({ "reason": "domainError", "domain": "session", "code": "notFound", "message": "no such session" }));
        let refused = PhoneError::Refused { code: Some("notFound".into()), message: "no such session".into() };
        assert_eq!(soon("the refusal", opening).await.unwrap(), Err(refused));
    }
}

#[tokio::test]
async fn a_turn_goes_on_over_a_new_connection_without_a_lost_or_a_doubled_row() {
    let (net, _phone, mut app, core) = reading().await;
    core.tell("a", 2, "item/started", json!({ "item": agent("two", "") }));
    core.tell("a", 3, "item/agentMessage/delta", json!({ "itemId": "two", "delta": "half" }));
    app.until("half of it", |app| app.texts() == [("one", "first"), ("two", "half")]).await;
    core.conn.server_close(1006, "gone");
    app.until("the loss", |app| matches!(app.link, Some(LinkState::Reconnecting { .. }))).await;
    assert_eq!(app.rows.len(), 2, "what was there stays");

    // The core has what came meanwhile and sends it from where the phone stopped.
    let mut core = Core::greet(&net).await;
    let call = core.asked("thread/resume").await;
    assert_eq!((&call["params"]["resumeFrom"]["epoch"], &call["params"]["resumeFrom"]["seq"]), (&json!("e"), &json!(3)));
    core.answer(&call, json!({ "thread": summary("a", 1, json!({})), "subscription": subscription("replay", 4) }));
    core.tell("a", 4, "item/agentMessage/delta", json!({ "itemId": "two", "delta": " and half" }));
    core.tell("a", 5, "item/completed", json!({ "item": agent("two", "half and half") }));
    core.serve(app.until("the rest of it", |app| app.texts() == [("one", "first"), ("two", "half and half")])).await;

    // It was away for too long, and the core sends the conversation whole.
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let call = core.asked("thread/resume").await;
    core.answer(&call, json!({ "thread": summary("a", 1, json!({})), "subscription": subscription("snapshot", 9) }));
    let items = [agent("one", "first"), agent("two", "half and half"), agent("three", "third")];
    core.tell("a", 9, "thread/snapshot", json!({ "thread": summary("a", 1, json!({})), "items": items }));
    core.serve(app.until("the third", |app| app.rows.len() == 3)).await;
    assert_eq!(app.texts(), [("one", "first"), ("two", "half and half"), ("three", "third")]);
}

#[tokio::test]
async fn one_submission_survives_a_lost_operation_an_unknown_outcome_and_a_restart() {
    let (net, phone, _app, mut core) = online().await;
    let send = || {
        let phone = phone.clone();
        tokio::spawn(async move { phone.send("a", message("go on")).await })
    };
    let sending = send();
    let first = core.asked("turn/start").await;
    let name = first["params"]["input"]["options"]["clientSubmissionId"].as_str().unwrap().to_owned();
    assert_eq!(name, NAME);
    assert_eq!((&first["params"]["threadId"], &first["params"]["input"]["prompt"]), (&json!("a"), &json!("go on")));
    core.conn.server_close(1006, "gone");

    // The core never had it, and has it on record now that it does not take it later.
    let mut core = Core::greet(&net).await;
    let status = core.asked("op/status").await;
    assert_eq!((&status["params"]["opIds"][0], &status["params"]["fence"]), (&first["params"]["opId"], &json!(true)));
    core.answer(&status, json!({ "ops": [{ "opId": first["params"]["opId"], "state": "notApplied" }] }));
    let second = core.asked("turn/start").await;
    assert_ne!(second["params"]["opId"], first["params"]["opId"], "the first operation never runs");
    assert_eq!(second["params"]["input"], first["params"]["input"], "it is the same message");
    // Like the session actor, keep the first receipt by submission, not by operation.
    let mut turns = Vec::new();
    let mut receipts = std::collections::HashMap::new();
    let mut accept = |call: &Value| {
        let id = call["params"]["input"]["options"]["clientSubmissionId"].as_str().unwrap().to_owned();
        receipts
            .entry(id.clone())
            .or_insert_with(|| {
                turns.push(id);
                json!({"kind":"started","turnId":turns.len().to_string()})
            })
            .clone()
    };
    accept(&second);
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let status = core.asked("op/status").await;
    core.refuse(&status, json!({ "reason": "invalidParams", "path": "opIds", "expected": "operations of this connection" }));
    let retry = core.asked("turn/start").await;
    assert_ne!(retry["params"]["opId"], second["params"]["opId"]);
    core.answer(&retry, accept(&retry));
    assert_eq!(soon("the message", sending).await.unwrap(), Ok(name));
    phone.close().await;
    let (_net, restarted, _app, mut core) = online().await;
    let again = tokio::spawn(async move { restarted.send("a", message("go on")).await });
    let call = core.asked("turn/start").await;
    core.answer(&call, accept(&call));
    assert_eq!(again.await.unwrap(), Ok(NAME.into()));
    assert_eq!(turns, [NAME]);
}

#[tokio::test]
async fn a_new_task_is_one_request_with_its_message_and_one_task_however_often_it_is_asked() {
    let (net, phone, mut app, mut core) = online().await;
    let starting = {
        let phone = phone.clone();
        tokio::spawn(async move {
            phone
                .start_task(NewTask {
                    model: None,
                    files: vec![],
                    name: NAME.into(),
                    ultracode: Some(true),
                    folder: Some("/w/app".into()),
                    text: "Fix it".into(),
                })
                .await
        })
    };
    let route = core.asked("agent/getLeadHomeRoute").await;
    let chosen = json!({ "provider": "a", "model": "b", "effort": "high" });
    core.answer(&route, chosen.clone());
    let first = core.asked("thread/start").await;
    assert_eq!(first["params"]["draft"]["route"], chosen);
    let params = &first["params"];
    assert_eq!((&params["kind"], &params["projectPath"], &params["draft"]["projectPath"]), (&json!("task"), &json!("/w/app"), &json!("/w/app")));
    assert_eq!(params["initialInput"]["options"]["clientSubmissionId"], NAME);
    assert_eq!(params["draft"]["ultracode"], true);
    assert_eq!(params["initialInput"]["prompt"], "Fix it");
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let status = core.asked("op/status").await;
    core.refuse(&status, json!({ "reason": "invalidParams", "path": "opIds", "expected": "operations of this connection" }));
    let second = core.asked("thread/start").await;
    assert_eq!(second["params"]["initialInput"], params["initialInput"], "the core knows the task by the name of its message");
    core.answer(&second, json!({ "thread": summary("new", 50, json!({ "projectPath": "/w/app" })) }));
    let session = soon("the task", starting).await.unwrap().unwrap();
    assert_eq!((session.id.as_str(), session.folder.as_deref()), ("new", Some("/w/app")));
    core.serve(app.until("the task in the list", |app| app.sessions[0] == "new")).await;

    let starting = {
        let phone = phone.clone();
        tokio::spawn(async move {
            phone.start_task(NewTask { model: None, files: vec![], name: NAME.into(), ultracode: None, folder: None, text: "Think".into() }).await
        })
    };
    let route = core.asked("agent/getLeadHomeRoute").await;
    core.refuse(&route, json!({ "reason": "forbidden" }));
    let call = core.asked("thread/start").await;
    assert!(call["params"].get("projectPath").is_none() && call["params"]["draft"] == json!({}));
    core.refuse(&call, json!({ "reason": "domainError", "domain": "route", "message": "No model is chosen." }));
    assert_eq!(soon("the refusal", starting).await.unwrap(), Err(PhoneError::Refused { code: None, message: "No model is chosen.".into() }));
}

#[tokio::test]
async fn an_empty_task_keeps_its_operation_name_across_a_lost_answer_and_a_restart() {
    let (net, phone, _app, mut core) = online().await;
    let task = coy_phone_core::OpenTask {
        folder: Some("/w/app".into()),
        model: Some(coy_phone_core::ModelChoice { provider: "a".into(), model: "b".into(), effort: None }),
        ultracode: Some(true),
        name: "0190f3c2-7a31-7c00-8000-000000000522".into(),
    };
    let start = || {
        let (phone, task) = (phone.clone(), task.clone());
        tokio::spawn(async move { phone.open_task(task).await })
    };
    let first = start();
    let call = core.asked("thread/start").await;
    let params = &call["params"];
    assert!(params.get("initialInput").is_none());
    assert_eq!(params["opId"], task.name);
    assert_eq!(params["projectPath"], "/w/app");
    assert_eq!(params["draft"], json!({"projectPath":"/w/app", "ultracode":true, "route":{"provider":"a", "model":"b"}}));
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let status = core.asked("op/status").await;
    core.refuse(&status, json!({ "reason": "invalidParams", "path": "scope", "expected": "an op scope of this core" }));
    for opening in std::iter::once(first).chain(std::iter::once_with(start)) {
        let again = core.asked("thread/start").await;
        assert_eq!(&again["params"], params);
        core.answer(&again, json!({"thread":summary("new",50,json!({}))}));
        assert_eq!(soon("the empty task", opening).await.unwrap().unwrap().id, "new");
    }
}

fn approval(id: &str, order: u64) -> Value {
    json!({ "id": id, "method": "item/tool/requestApproval", "params": { "threadId": "a", "kind": "shell", "tool": "bash", "order": order, "requestedAt": 5,
        "request": { "reason": "It writes files.", "remember": ["once", "session"], "args": { "command": "mkdir build", "cwd": "/w" } } } })
}

#[tokio::test]
async fn a_request_names_the_files_that_a_hook_asks_about() {
    let (_net, _phone, mut app, core) = online().await;
    let asks = |id: &str, order: u64, tool: &str, args: Value| {
        json!({ "id": id, "method": "item/tool/requestApproval", "params": { "threadId": "a", "kind": "builtin", "tool": tool, "order": order,
            "requestedAt": 5, "request": { "reason": "Every call is asked about.", "remember": ["once"], "args": args } } })
    };
    core.conn.server_send(&asks("1", 1, "send_to_phone", json!({ "paths": ["a.apk", "dist/b.zip"], "phone": "Pixel" })));
    core.conn.server_send(&asks("2", 2, "read", json!({ "path": "/w/a.apk" })));
    core.conn.server_send(&asks("3", 3, "list_sessions", json!({ "paths": [] })));
    app.until("the requests", |app| app.requests.len() == 3).await;
    let about = app.requests.iter().map(|request| match &request.kind {
        RequestKind::Tool { target, phone, .. } => (target.as_deref(), phone.as_deref()),
        other => panic!("{other:?}"),
    });
    assert_eq!(about.collect::<Vec<_>>(), [(Some("a.apk\ndist/b.zip"), Some("Pixel")), (Some("/w/a.apk"), None), (None, None)]);
}

#[tokio::test]
async fn a_command_is_allowed_from_now_on_by_the_rules_that_the_computer_proposes() {
    let (_net, phone, mut app, mut core) = online().await;
    let asks = |id: &str, order: u64, remember: Value| {
        let mut request = approval(id, order);
        request["params"]["request"]["remember"] = remember;
        request
    };
    core.conn.server_send(&asks("7", 1, json!(["once", "session", "always"])));
    let mut edit = asks("8", 2, json!(["once", "always"]));
    (edit["params"]["kind"], edit["params"]["tool"]) = (json!("builtin"), json!("write"));
    core.conn.server_send(&edit);
    app.until("the requests", |app| app.requests.len() == 2).await;
    let lasting = app.requests.iter().map(|request| match &request.kind {
        RequestKind::Tool { lasting, .. } => *lasting,
        other => panic!("{other:?}"),
    });
    let expected = [Some(ApprovalRemember::Session), Some(ApprovalRemember::Always)];
    assert_eq!(lasting.collect::<Vec<_>>(), expected, "always would answer for all commands, in every conversation");
    let section = json!({ "allow": ["git status"] });
    let computer = async {
        let read = core.asked("config/read").await;
        core.answer(&read, json!({ "config": { "commandRules": section } }));
        let check = core.asked("commandRules/check").await;
        assert_eq!(check["params"], json!({ "command": "mkdir build", "rules": section }));
        let part = json!({ "text": "mkdir build", "state": "neither", "proposal": "mkdir" });
        core.answer(&check, json!({ "verdict": "neither", "parts": [part], "ignored": [] }));
    };
    let (_, rules) = tokio::join!(computer, phone.rules_for("7"));
    assert_eq!(rules, Ok(vec!["mkdir".to_owned()]));
    assert_eq!(phone.rules_for("8").await, Ok(vec![]), "it runs no command");

    let answering = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.answer("7", Answer::AllowBy { rules: vec!["mkdir".to_owned()] }).await })
    };
    let allow = core.asked("commandRules/allow").await;
    assert_eq!(allow["params"]["rules"], json!(["mkdir"]));
    core.answer(&allow, json!({ "added": ["mkdir"], "section": { "allow": ["git status", "mkdir"] } }));
    assert_eq!(core.asked("").await, json!({ "id": "7", "result": { "approved": true } }));
    core.conn.server_send(&resolved("7", true));
    assert_eq!(soon("the answer", answering).await.unwrap(), Ok(()));
}

fn resolved(id: &str, approved: bool) -> Value {
    let resolution = json!({ "kind": "decided", "decision": { "approved": approved }, "device": "Pixel", "connectionKind": "phone", "at": 6 });
    json!({ "method": "serverRequest/resolved", "params": { "threadId": "a", "requestId": id, "resolution": resolution } })
}

#[tokio::test]
async fn a_request_is_shown_until_it_is_decided_and_an_answer_waits_for_the_next_connection() {
    let (net, phone, mut app, mut core) = online().await;
    core.conn.server_send(&approval("7", 1));
    app.until("the request", |app| app.requests.len() == 1).await;
    let request = app.requests[0].clone();
    let lasting = Some(ApprovalRemember::Session);
    assert_eq!(request.kind, RequestKind::Tool { change: None, tool: "bash".into(), target: Some("mkdir build".into()), lasting, phone: None });
    assert_eq!((request.id.as_str(), request.session.as_str(), request.folder.as_deref()), ("7", "a", Some("/w")));
    assert!(phone.sessions().items[0].needs_approval);

    let answer = |answer| {
        let phone = phone.clone();
        tokio::spawn(async move { phone.answer("7", answer).await })
    };
    let wrong = answer(Answer::Dismiss);
    assert_eq!(soon("the wrong answer", wrong).await.unwrap(), Err(PhoneError::WrongAnswer));
    let answering = answer(Answer::AllowAlways);
    assert_eq!(core.asked("").await, json!({ "id": "7", "result": { "approved": true, "remember": "session" } }));
    // It never arrived. The core asks again, and another request has come in between.
    core.conn.server_close(1006, "gone");
    app.until("the loss", |app| matches!(app.link, Some(LinkState::Reconnecting { .. }))).await;
    assert_eq!(app.requests.len(), 1, "it stays on the screen");
    let mut core = Core::greet(&net).await;
    core.conn.server_send(&approval("7", 1));
    core.conn.server_send(&approval("8", 2));
    assert_eq!(core.asked("").await["id"], "7", "the answer goes to the request it was meant for");
    core.serve(app.until("the second request", |app| app.requests.len() == 2)).await;
    assert!(!answering.is_finished());
    core.conn.server_send(&resolved("7", true));
    assert_eq!(soon("the answer", answering).await.unwrap(), Ok(()));
    app.until("the first to go", |app| app.requests.len() == 1 && app.requests[0].id == "8").await;

    // Another device was faster.
    let answering = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.answer("8", Answer::Allow).await })
    };
    core.asked("").await;
    core.conn.server_send(&resolved("8", false));
    assert_eq!(soon("the answer", answering).await.unwrap(), Err(PhoneError::NotAsked));
    app.until("the second to go", |app| app.requests.is_empty()).await;

    // Another device decides it while the phone is away.
    core.conn.server_send(&approval("9", 3));
    app.until("the third request", |app| app.requests.len() == 1).await;
    core.conn.server_close(1006, "gone");
    let late = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.answer("9", Answer::Deny { reason: None }).await })
    };
    let mut core = Core::greet(&net).await;
    assert_eq!(core.serve(late).await.unwrap(), Err(PhoneError::NotAsked));
    core.serve(app.until("the third to go", |app| app.requests.is_empty())).await;
}

#[tokio::test]
async fn questions_take_answers_words_or_none() {
    let (_net, phone, mut app, mut core) = online().await;
    let questions = json!([{ "question": "Which colour?", "options": [{ "label": "Blue" }, { "label": "Red" }] }, { "question": "Why?" }]);
    let ask = |id: &str| json!({ "id": id, "method": "item/tool/requestUserInput", "params": { "threadId": "a", "order": 1, "requestedAt": 5, "questions": questions } });
    let blue = QuestionAnswer { selected: vec!["Blue".into()], text: None };
    let cases = [
        (Answer::Answers(vec![Some(blue), None]), json!({ "approved": true, "answers": [{ "selected": ["Blue"] }, null] })),
        (Answer::Reply("You decide".into()), json!({ "approved": true, "reply": "You decide" })),
        (Answer::Dismiss, json!({ "approved": false, "reason": "dismissed by user" })),
    ];
    for (at, (given, sent)) in cases.into_iter().enumerate() {
        let id = at.to_string();
        core.conn.server_send(&ask(&id));
        app.until("the questions", |app| app.requests.iter().any(|request| request.id == id)).await;
        assert!(matches!(&app.requests[0].kind, RequestKind::Questions(asked) if asked.len() == 2 && asked[0].options.len() == 2));
        assert!(phone.sessions().items[0].has_question);
        let answering = {
            let (phone, id) = (phone.clone(), id.clone());
            tokio::spawn(async move { phone.answer(&id, given).await })
        };
        assert_eq!(core.asked("").await["result"], sent);
        core.conn.server_send(&resolved(&id, sent["approved"] == true));
        assert_eq!(soon("the answer", answering).await.unwrap(), Ok(()));
    }
}

#[tokio::test]
async fn a_message_comes_back_once_to_the_phone_that_sent_it() {
    let (_net, phone, mut app, mut core) = reading().await;
    let send = |text: &'static str| {
        let phone = phone.clone();
        tokio::spawn(async move { phone.send("a", Message { name: mixdog_app_server_client::engine::new_op_id(), ..message(text) }).await })
    };
    let mut names = Vec::new();
    for text in ["first", "second"] {
        let sending = send(text);
        let call = core.asked("turn/start").await;
        core.answer(&call, json!({ "kind": "started", "turnId": "t" }));
        names.push(soon("the message", sending).await.unwrap().unwrap());
    }
    let back = |id: &str, name: &str, text: &str| json!({ "value": { "id": id, "ids": [name], "text": text, "device": "Pixel" } });
    core.tell("a", 2, "thread/promptRestore", back("r1", &names[0], "first"));
    app.until("the first back", |app| app.back == ["first"]).await;
    core.tell("a", 3, "thread/promptRestore", back("r1", &names[0], "first"));
    core.tell("a", 4, "thread/promptRestore", back("r2", "of-another", "theirs"));

    // It is asked for here, and the core tells everybody as well.
    let stopping = {
        let phone = phone.clone();
        tokio::spawn(async move { phone.stop("a").await })
    };
    let call = core.asked("turn/interrupt").await;
    assert_eq!(call["params"], json!({ "threadId": "a", "restorePrompt": true }));
    core.answer(&call, json!({ "cancelRequested": true, "aborted": true, "restoreText": "second", "restoredSubmissionIds": [names[1]] }));
    assert_eq!(soon("the stop", stopping).await.unwrap(), Ok(Some("second".into())));
    core.tell("a", 5, "thread/promptRestore", back("r3", &names[1], "second"));
    core.tell("a", 6, "item/started", json!({ "item": agent("last", "") }));
    app.until("the row after all that", |app| app.rows.iter().any(|row| row.id() == "last")).await;
    assert_eq!(app.back, ["first"]);
}

fn run(state: &str) -> Value {
    json!({"id":"r", "name":"Check", "description":"", "state":"running", "startedAt":7, "phases":[{"title":"Read","agents":[{"label":"one","index":0,"state":state},{"label":"two","index":1,"state":"running"},{"label":"three","index":2,"state":"failed"}]}], "outputTokens":0, "log":[],"agents":{"queued":0,"running":1,"done":1,"kept":0,"failed":1}})
}

#[tokio::test]
async fn a_run_counts_up_without_sending_the_rows_again() {
    let (_net, phone, mut app, mut core) = reading().await;
    let call = core.asked("ultracode/list").await;
    assert_eq!(call["params"]["threadId"], "a");
    let card = json!({"type":"toolCall","id":"c","name":"ultracode","input":{"action":"run"},"meta":{"status":"completed"},"run":{"toolMeta":{"code":"ultracode","missing":[],"runId":"r"},"result":"Started"}});
    core.tell("a", 2, "item/completed", json!({"item":card}));
    app.until("the run's card", |app| app.rows.len() == 2).await;
    core.answer(&call, json!({"runs":[run("running")]}));
    for done in 0..=1 {
        if done == 1 {
            core.tell("a", 4, "ultracode/run/updated", json!({"threadId":"a","run":run("done")}));
        } else {
            core.tell("a", 3, "thread/ultracode/updated", json!({"value":true}));
        }
        loop {
            if let Some(Update::Conversation { edits, state, .. }) = soon("the count", app.updates.next()).await {
                assert!(edits.is_empty(), "a step sent the rows");
                let state = state.unwrap();
                if state.runs.is_empty() || state.ultracode != Some(true) {
                    continue;
                }
                let line = &state.runs[0];
                assert_eq!((line.phase.as_deref(), line.done, line.failed, line.all, line.since), (Some("Read"), done, 1, 3, 7));
                break;
            }
        }
    }
    let setting = tokio::spawn({
        let phone = phone.clone();
        async move { phone.set_ultracode("a", false).await }
    });
    let call = core.asked("thread/setUltracode").await;
    assert_eq!(call["params"]["on"], false);
    core.answer(&call, json!({}));
    setting.await.unwrap().unwrap();
    assert!(phone.stop_run("b", "r").await.is_err());
    let stop = tokio::spawn(async move { phone.stop_run("a", "r").await });
    let call = core.asked("ultracode/stop").await;
    assert_eq!(call["params"]["runId"], "r");
    core.answer(&call, json!({}));
    stop.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_cache_stop_is_optional_and_scoped_to_the_conversation() {
    let (_net, phone, _app, mut core) = reading().await;
    for (keep, at) in [(false, Some(80)), (false, None), (true, None)] {
        let phone = phone.clone();
        let setting = tokio::spawn(async move { phone.set_cache_keep("a", keep).await });
        let call = core.asked("thread/setCacheKeep").await;
        assert_eq!(call["params"]["threadId"], "a");
        assert_eq!(call["params"]["keep"], keep);
        assert!(call["params"]["opId"].is_string());
        if keep {
            core.refuse(&call, json!({"reason":"methodNotFound"}));
            assert!(matches!(setting.await.unwrap(), Err(coy_phone_core::SettingsRefused::OldComputer)));
        } else {
            let plan = json!({"action":"summary","actsAt":at,"held":true,"canStop":at.is_some(),"stopped":"off","done":0,"most":19});
            core.answer(&call, json!({"state":"live","proof":"usage","expiresAt":100,"keep":plan}));
            let answer = setting.await.unwrap().unwrap();
            assert_eq!(answer.keep.unwrap().acts_at, at);
        }
    }
}

#[tokio::test]
async fn take_back_uses_the_cores_count_when_a_turn_has_just_begun() {
    let (_net, phone, _app, mut core) = reading().await;
    for count in [1, 0] {
        let taking = tokio::spawn({
            let phone = phone.clone();
            async move { phone.take_back("a", NAME).await }
        });
        let call = core.asked("thread/queue/delete").await;
        let params = &call["params"];
        assert_eq!((&params["threadId"], &params["queuedId"], &params["restore"]), (&json!("a"), &json!(NAME), &json!(true)));
        if count == 0 {
            core.tell("a", 2, "thread/queue/changed", json!({"queued":[]}));
        }
        let text = if count == 1 { "go on" } else { "" };
        core.answer(&call, json!({"count":count,"text":text}));
        assert_eq!(taking.await.unwrap(), Ok((count == 1).then(|| "go on".into())));
    }
}

#[tokio::test]
async fn older_messages_come_before_the_first_one_and_the_state_says_how_that_goes() {
    let (_net, phone, mut app, mut core) = reading().await;
    core.tell("a", 2, "thread/snapshot", json!({ "thread": summary("a", 1, json!({})), "items": [agent("one", "first")], "hasOlder": true }));
    app.until("older ones", |app| app.state.older == Older::More).await;
    let read = || {
        let phone = phone.clone();
        tokio::spawn(async move { phone.read_older("a").await })
    };
    let reading = read();
    let call = core.asked("thread/items/list").await;
    assert_eq!((&call["params"]["cursor"], &call["params"]["limit"], &call["params"]["sortDirection"]), (&json!("one"), &json!(60), &json!("desc")));
    app.until("the reading", |app| app.state.older == Older::Reading).await;
    core.refuse(&call, json!({"reason":"internalError"}));
    assert!(reading.await.unwrap().is_err());
    app.until("the failure", |app| app.state.older == Older::Failed).await;

    let reading = read();
    let call = core.asked("thread/items/list").await;
    core.answer(&call, json!({ "data": [agent("zero", "before")], "hasOlder": false, "hasNewer": true }));
    reading.await.unwrap().unwrap();
    app.until("the older one", |app| app.texts() == [("zero", "before"), ("one", "first")] && app.state.older == Older::None).await;
}

#[tokio::test]
async fn clearing_context_reports_its_size_or_a_busy_conversation() {
    let (_net, phone, _app, mut core) = online().await;
    let mut names = std::collections::HashSet::new();
    for (session, cleared, before) in [("a", true, 38_413), ("b", false, 0), ("busy", false, 0)] {
        let clearing = tokio::spawn({
            let phone = phone.clone();
            async move { phone.clear_context(session).await }
        });
        let call = core.asked("thread/contextClear").await;
        let name = call["params"]["opId"].as_str().unwrap();
        assert_eq!(uuid::Uuid::parse_str(name).unwrap().get_version_num(), 7);
        assert!(names.insert(name.to_owned()));
        assert_eq!(call["params"], json!({"opId":name,"threadId":session}));
        if session == "busy" {
            core.refuse(&call, json!({"reason":"domainError","domain":"session","code":"CONTEXT_BUSY","message":"Try later"}));
            assert_eq!(clearing.await.unwrap(), Err(PhoneError::Refused { code: Some("CONTEXT_BUSY".into()), message: "Try later".into() }));
        } else {
            core.answer(&call, json!({"cleared":cleared,"tokensBefore":before}));
            let result = clearing.await.unwrap().unwrap();
            assert_eq!((result.cleared, result.tokens_before), (cleared, before));
        }
    }
}

#[tokio::test]
async fn compact_and_rename_name_the_conversation_and_tell_of_a_refusal() {
    let (_net, phone, _app, mut core) = online().await;
    let writes = tokio::spawn(async move {
        phone.rename("a", " \n ").await.unwrap();
        for refused in [false, true] {
            for result in [phone.compact("a").await.map(|failed| assert_eq!(failed, None)), phone.rename("b", "  New name\t").await] {
                if refused {
                    assert_eq!(result, Err(PhoneError::Refused { code: Some("busy".into()), message: "Try later".into() }));
                } else {
                    result.unwrap();
                }
            }
        }
    });
    let mut names = std::collections::HashSet::new();
    for refused in [false, true] {
        let compact = ("thread/compact/start", json!({ "threadId": "a" }));
        let rename = ("thread/name/set", json!({ "threadId": "b", "title": "New name" }));
        for (method, mut params) in [compact, rename] {
            let call = core.asked(method).await;
            let name = call["params"]["opId"].as_str().unwrap();
            assert_eq!(uuid::Uuid::parse_str(name).unwrap().get_version_num(), 7);
            assert!(names.insert(name.to_owned()));
            params["opId"] = json!(name);
            assert_eq!(call["params"], params);
            if refused {
                core.refuse(&call, json!({ "reason": "domainError", "domain": "session", "code": "busy", "message": "Try later" }));
            } else {
                core.answer(&call, Value::Null);
            }
        }
    }
    soon("both writes", writes).await.unwrap();
}

/// The state says that the record is damaged, until the core has repaired it. One that cannot be repaired goes on in a copy.
#[tokio::test]
async fn a_damaged_conversation_is_repaired_or_copied() {
    let (_net, phone, mut app, mut core) = reading().await;
    core.tell("a", 2, "thread/damage/updated", json!({ "value": { "repairable": true, "keptUntil": 5 } }));
    app.until("the damage", |app| app.state.damage == Some(Damage { repairable: true, kept_until: Some(5) })).await;
    let repairing = tokio::spawn({
        let phone = phone.clone();
        async move { phone.repair("a").await }
    });
    let call = core.asked("thread/repair").await;
    assert_eq!(call["params"], json!({ "threadId": "a" }));
    core.answer(&call, json!({ "repaired": false }));
    assert!(matches!(soon("no repair", repairing).await.unwrap(), Err(PhoneError::Refused { .. })), "it did not do it");
    let repairing = tokio::spawn({
        let phone = phone.clone();
        async move { phone.repair("a").await }
    });
    let call = core.asked("thread/repair").await;
    core.tell("a", 3, "thread/damage/updated", json!({ "value": null }));
    core.answer(&call, json!({ "repaired": true, "keptUntil": 5 }));
    soon("the repair", repairing).await.unwrap().unwrap();
    app.until("a whole one", |app| app.state.damage.is_none()).await;
    let copying = tokio::spawn({
        let phone = phone.clone();
        async move { phone.copy_whole("a").await }
    });
    let call = core.asked("thread/fork").await;
    assert_eq!(call["params"]["threadId"], "a");
    core.answer(&call, json!({ "thread": { "id": "b" } }));
    assert_eq!(soon("the copy", copying).await.unwrap().unwrap(), "b");
}

/// The core answers at the end, and one that failed as it does one that was done. The session's own status knows nothing of it.
#[tokio::test]
async fn a_compaction_is_work_until_it_ends_and_says_when_it_failed() {
    let (_net, phone, mut app, mut core) = reading().await;
    let error = "Compact failed on Anthropic OAuth claude: Overloaded";
    for (at, answer, outcome) in [
        (2, json!({ "changed": true }), None),
        (4, json!({ "changed": false, "error": error }), Some(NotCompacted { why: Some("Overloaded".into()) })),
        (6, json!({ "changed": false, "error": "Session \"a\" closed: runtime abort (reason=user-cancel)" }), None),
    ] {
        let compacting = tokio::spawn({
            let phone = phone.clone();
            async move { phone.compact("a").await }
        });
        let call = core.asked("thread/compact/start").await;
        let status = json!({ "active": true, "verb": "Compacting conversation", "startedAt": 7, "mode": "compacting" });
        core.tell("a", at, "thread/runtime/updated", json!({ "value": { "busy": false, "commandBusy": true, "commandStatus": status } }));
        app.until("the compaction", |app| app.state.working).await;
        assert!(app.state.activity.as_ref().unwrap().compacts() && !compacting.is_finished());
        assert!(!phone.sessions().items[0].working, "nobody is told that a turn has ended");
        core.tell("a", at + 1, "thread/runtime/updated", json!({ "value": { "busy": false, "commandBusy": false, "commandStatus": null } }));
        core.answer(&call, answer);
        assert_eq!(soon("its end", compacting).await.unwrap().unwrap(), outcome);
        app.until("rest", |app| !app.state.working && app.state.activity.is_none()).await;
    }
}

#[tokio::test]
async fn a_lost_rename_is_asked_about_and_not_sent_again() {
    let (net, phone, _app, mut core) = online().await;
    let writing = tokio::spawn({
        let phone = phone.clone();
        async move { phone.rename("a", "New name").await }
    });
    let first = core.asked("thread/name/set").await;
    let name = first["params"]["opId"].as_str().unwrap();
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let status = core.asked("op/status").await;
    assert_eq!(status["params"]["opIds"], json!([name]));
    core.answer(&status, json!({ "ops": [{ "opId": name, "state": "expired" }] }));
    assert_eq!(core.serve(writing).await.unwrap(), Err(PhoneError::Unknown { name: name.into() }));
}

#[tokio::test]
async fn a_refused_archive_reveals_the_latest_summary() {
    let (_net, phone, mut app, mut core) = online().await;
    let archive = || {
        let phone = phone.clone();
        tokio::spawn(async move { phone.archive("a").await })
    };
    let pending = archive();
    let call = core.asked("thread/archive").await;
    assert_eq!(call["params"]["threadId"], "a");
    app.until("hidden before the answer", |app| app.sessions.is_empty()).await;
    core.tell("app", 1, "thread/summary/updated", json!({"thread":summary("a",2,json!({"title":"new"}))}));
    core.tell("app", 2, "thread/started", json!({"thread":summary("b",1,json!({}))}));
    app.until("the next summary", |app| app.sessions.contains(&"b".into())).await;
    assert_eq!(app.sessions, ["b"]);
    core.refuse(&call, json!({"reason":"domainError","domain":"session"}));
    assert!(pending.await.unwrap().is_err());
    assert_eq!(phone.sessions().items[0].title, "new");
    app.until("back", |app| app.sessions == ["new", "b"]).await;
    let pending = archive();
    let call = core.asked("thread/archive").await;
    core.answer(&call, json!({}));
    pending.await.unwrap().unwrap();
    app.until("archived", |app| app.sessions == ["b"]).await;
    let undo = tokio::spawn({
        let phone = phone.clone();
        async move { phone.unarchive("a").await }
    });
    let call = core.asked("thread/unarchive").await;
    core.answer(&call, json!({}));
    undo.await.unwrap().unwrap();
    app.until("restored", |app| app.sessions == ["new", "b"]).await;
}

fn picture(path: &std::path::Path) -> coy_phone_core::PromptFile {
    coy_phone_core::PromptFile { path: path.to_str().unwrap().into(), name: "photo.png".into(), mime: "image/png".into() }
}

#[tokio::test]
async fn a_missing_or_oversized_file_refuses_the_message_by_name() {
    use coy_phone_core::FileRefusal;
    let (_net, phone, _app, _core) = online().await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("copy");
    for why in [FileRefusal::Missing, FileRefusal::TooLarge, FileRefusal::Unsupported] {
        let mut file = picture(&path);
        if why == FileRefusal::TooLarge {
            std::fs::File::create(&path).unwrap().set_len(12_000_001).unwrap();
        }
        if why == FileRefusal::Unsupported {
            file.mime = "image/heic".into();
        }
        assert_eq!(
            soon("refusal", phone.send("a", Message { files: vec![file], ..message("look") })).await,
            Err(PhoneError::File { file: "photo.png".into(), why })
        );
    }
}

#[tokio::test]
async fn an_interrupted_upload_starts_again_before_sending_the_message() {
    let (net, phone, _app, mut core) = online().await;
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut bytes = vec![42; 450_000];
    bytes[..4].copy_from_slice(b"\x89PNG");
    std::fs::write(file.path(), bytes).unwrap();
    let msg = Message { files: vec![picture(file.path())], ..message("") };
    let sent = tokio::spawn(async move { phone.send("a", msg).await });
    let first = core.asked("blob/put").await;
    core.answer(&first, json!({}));
    let next = core.asked("blob/put").await;
    assert_ne!(next["params"]["offset"], 0);
    core.conn.server_close(1006, "gone");
    let mut core = Core::greet(&net).await;
    let again = core.asked("blob/put").await;
    assert_eq!(again["params"], first["params"]);
    core.answer(&again, json!({}));
    for _ in 0..2 {
        let chunk = core.asked("blob/put").await;
        core.answer(&chunk, json!({}));
    }
    let call = core.asked("turn/start").await;
    let input = &call["params"]["input"];
    assert_eq!(input["prompt"][1]["data"]["$blobRef"], first["params"]["digest"]);
    assert_eq!(input["options"]["pastedImages"]["1"]["filename"], "photo.png");
    assert_eq!(input["options"]["displayText"], "[Image #1]");
    assert_eq!(input["options"]["clientSubmissionId"], NAME);
    core.answer(&call, json!({"kind":"started","turnId":"t"}));
    assert_eq!(sent.await.unwrap(), Ok(NAME.into()));
}

#[tokio::test]
async fn the_first_message_carries_pdf_and_text_and_a_thumbnail_is_bytes() {
    let (_net, phone, _app, mut core) = online().await;
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str, mime: &str, text: &str| {
        let path = folder.path().join(name);
        std::fs::write(&path, text).unwrap();
        coy_phone_core::PromptFile { path: path.to_str().unwrap().into(), name: name.into(), mime: mime.into() }
    };
    let files = vec![file("a.pdf", "application/pdf", "%PDF-1.7"), file("a.txt", "text/plain", "hello")];
    let task = NewTask { model: None, name: NAME.into(), folder: None, ultracode: None, text: "read".into(), files };
    let starting = tokio::spawn({
        let phone = phone.clone();
        async move { phone.start_task(task).await }
    });
    let route = core.asked("agent/getLeadHomeRoute").await;
    core.answer(&route, Value::Null);
    let call = core.asked("thread/start").await;
    let input = &call["params"]["initialInput"];
    assert_eq!(input["prompt"][1]["mimeType"], "application/pdf");
    assert_eq!(input["options"]["pastedTexts"]["2"]["text"], "hello");
    assert!(!input.to_string().contains(folder.path().to_str().unwrap()));
    core.answer(&call, json!({"thread":summary("new",1,json!({}))}));
    starting.await.unwrap().unwrap();
    let reading = tokio::spawn(async move { phone.thumbnail("pic").await });
    let call = core.asked("desktop/attachment/thumbnail").await;
    assert_eq!(call["params"]["attachmentRef"], "pic");
    core.answer(&call, json!({"dataUrl":"data:image/png;base64,iVBORw=="}));
    assert_eq!(reading.await.unwrap(), Ok(Some(vec![137, 80, 78, 71])));
}

#[tokio::test]
async fn the_picker_keeps_order_and_a_gone_model_is_not_a_success() {
    let (_net, phone, _app, mut core) = online().await;
    let list = tokio::spawn({
        let phone = phone.clone();
        async move { phone.models().await }
    });
    let call = core.asked("model/list").await;
    assert_eq!(call["params"]["quick"], false);
    core.answer(&call,json!([{"provider":"p","providerName":"First","id":"one","display":"One","effortOptions":[{"value":"low"},{"value":"high"}],"savedEffort":"gone","defaultEffort":"high"},{"provider":"a","id":"two"},{"provider":"p","id":"hidden","hidden":true},{"provider":"p","id":"three"},{"provider":"a","id":"gone","available":false}]));
    let models = list.await.unwrap().unwrap();
    assert_eq!((models.len(), models[0].name.as_str(), models[1].models.len()), (2, "First", 1));
    let first = &models[0].models;
    assert_eq!(first.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["one", "three"]);
    assert_eq!(first[0].efforts, ["low", "high"]);
    assert_eq!(first[0].default_effort.as_deref(), Some("high"));
    let choice = coy_phone_core::ModelChoice { provider: "p".into(), model: "one".into(), effort: Some("high".into()) };
    let starting = tokio::spawn({
        let phone = phone.clone();
        let choice = choice.clone();
        async move { phone.start_task(NewTask { model: Some(choice), files: vec![], text: "go".into(), name: NAME.into(), folder: None, ultracode: None }).await }
    });
    let task = core.asked("thread/start").await;
    assert_eq!(task["params"]["draft"]["route"], json!(choice));
    core.answer(&task, json!({"thread":summary("new",4,json!({}))}));
    starting.await.unwrap().unwrap();
    let default = tokio::spawn({
        let phone = phone.clone();
        async move { phone.new_task_model().await }
    });
    let home = core.asked("agent/getLeadHomeRoute").await;
    core.refuse(&home, json!({"reason":"forbidden"}));
    assert_eq!(default.await.unwrap(), Ok(None));
    let set = tokio::spawn(async move { phone.set_model("a", choice).await });
    let call = core.asked("route/set").await;
    assert_eq!(call["params"]["route"], json!({"provider":"p","model":"one","effort":"high","applyToCurrentSession":true,"keepMainModel":true}));
    core.refuse(&call, json!({"reason":"domainError","domain":"route","code":"unavailable","message":"No such model"}));
    assert!(matches!(set.await.unwrap(),Err(PhoneError::Refused{code:Some(code),..}) if code=="unavailable"));
}

#[tokio::test]
async fn what_a_task_would_begin_with_is_asked_for_its_folder_and_its_model() {
    let (_net, phone, _app, mut core) = online().await;
    let ask = |folder: Option<&'static str>, model: Option<coy_phone_core::ModelChoice>, ultracode: Option<bool>| {
        let phone = phone.clone();
        tokio::spawn(async move { phone.starting_context(folder, model.as_ref(), ultracode).await })
    };
    let asked = ask(Some("/work/app"), None, None);
    let call = core.asked("thread/startingContext").await;
    assert_eq!(call["params"], json!({ "cwd": "/work/app" }));
    core.answer(&call, json!({ "tokens": 900, "window": 200_000, "parts": [{ "key": "tools", "tokens": 900 }], "waiting": [] }));
    assert_eq!(asked.await.unwrap().unwrap().map(|start| (start.tokens, start.parts.len())), Some((900, 1)));
    // How much the model is to think changes nothing of it.
    let choice = coy_phone_core::ModelChoice { provider: "p".into(), model: "one".into(), effort: Some("high".into()) };
    let asked = ask(Some("/work/app"), Some(choice), Some(true));
    let call = core.asked("thread/startingContext").await;
    assert_eq!(call["params"], json!({ "cwd": "/work/app", "provider": "p", "model": "one", "ultracode": true }));
    core.answer(&call, json!({ "tokens": 700, "window": 100_000, "parts": [], "waiting": [] }));
    assert_eq!(asked.await.unwrap().unwrap().map(|start| start.tokens), Some(700));
    // One in no project, on a computer whose Coy does not know the question.
    let asked = ask(None, None, None);
    let call = core.asked("thread/startingContext").await;
    assert_eq!(call["params"], json!({}));
    core.refuse(&call, json!({ "reason": "unknownMethod" }));
    assert_eq!(asked.await.unwrap(), Ok(None));
}

#[tokio::test]
async fn whether_a_new_task_starts_with_ultracode_is_read_from_the_settings() {
    let (_net, phone, _app, mut core) = online().await;
    for (answer, says) in [
        (Some(json!({ "config": { "ultracode": { "newTasks": true } } })), Some(true)),
        (Some(json!({ "config": {} })), Some(false)),
        // A computer that keeps its settings to itself.
        (None, None),
    ] {
        let asked = tokio::spawn({
            let phone = phone.clone();
            async move { phone.new_task_ultracode().await }
        });
        let call = core.asked("config/read").await;
        assert_eq!(call["params"], json!({ "keys": ["ultracode"] }));
        match answer {
            Some(answer) => core.answer(&call, answer),
            None => core.refuse(&call, json!({ "reason": "permissionDenied" })),
        }
        assert_eq!(asked.await.unwrap(), Ok(says));
    }
}

#[tokio::test]
async fn the_same_handoff_tool_can_ask_for_a_secret_or_a_takeover() {
    use coy_phone_core::CoreOnly;
    let (_net, phone, mut app, core) = online().await;
    for (at, (kind, what)) in
        [("secret", CoreOnly::Secret), ("takeover", CoreOnly::Takeover), ("permission", CoreOnly::Other { word: "permission".into() })].into_iter().enumerate()
    {
        core.conn.server_send(&json!({"id":kind,"method":"item/tool/requestApproval","params":{"threadId":"a","kind":kind,"name":"handoff_user","card":{"kind":kind},"order":at+1,"requestedAt":5}}));
        app.until("the handoff", |app| app.requests.len() == at + 1).await;
        assert_eq!(app.requests[at].kind, RequestKind::AtTheCore { what });
        assert_eq!(phone.answer(kind, Answer::Allow).await, Err(PhoneError::WrongAnswer));
    }
}

#[tokio::test]
async fn what_an_agent_sends_from_a_page_can_be_allowed() {
    let (_net, phone, mut app, core) = online().await;
    let asks = |id: &str, order: u64, request: Value| {
        json!({ "id": id, "method": "item/browser/requestApproval", "params": { "threadId": "a", "order": order, "requestedAt": 5, "action": "click",
            "request": request } })
    };
    let post = json!({ "url": "https://a.test/new", "pageTitle": "New post", "target": "Post", "reason": "It posts.",
        "formFields": [{ "label": "Text", "value": "Hello" }, { "label": "Tag", "value": "news" }], "remember": { "kinds": ["post"], "session": true } });
    core.conn.server_send(&asks("1", 1, post));
    let upload = json!({ "url": "https://a.test/up", "files": [{ "name": "b.pdf", "path": "/w/b.pdf", "size": 3, "outside": false }], "shared": true });
    core.conn.server_send(&asks("2", 2, upload));
    core.conn.server_send(&asks("3", 3, json!({ "url": "https://a.test/pay", "target": "Pay", "payment": true })));
    let mut script = asks("4", 4, json!({ "url": "https://a.test/", "target": "fetch('/x')" }));
    script["params"]["action"] = json!("evaluate");
    core.conn.server_send(&script);
    let mut agrees = asks("5", 5, json!({ "url": "https://a.test/mail", "target": "Delete this draft?", "shared": true }));
    agrees["params"]["action"] = json!("handle_dialog");
    core.conn.server_send(&agrees);
    // The text of a message is a field without a name, and sometimes the core cannot read it.
    let message = json!([{ "label": "", "value": "See you at six", "sentText": true }]);
    core.conn.server_send(&asks("6", 6, json!({ "url": "https://a.test/chat", "target": "Send", "formFields": message })));
    core.conn.server_send(&asks("7", 7, json!({ "url": "https://a.test/chat", "target": "Send", "reason": "It answers.", "sendTextUnread": true })));
    app.until("the requests", |app| app.requests.len() == 7).await;
    let about = app.requests.iter().map(|request| match &request.kind {
        RequestKind::Tool { tool, target, lasting, .. } => (tool.as_str(), target.as_deref().unwrap_or_default(), *lasting),
        other => panic!("{other:?}"),
    });
    assert_eq!(
        about.collect::<Vec<_>>(),
        [
            ("browser:send", "https://a.test/new\nText: Hello\nTag: news", Some(ApprovalRemember::Session)),
            ("browser:upload", "https://a.test/up\nb.pdf: /w/b.pdf", None),
            ("browser:pay", "https://a.test/pay\nPay", None),
            ("browser:script", "https://a.test/\nfetch('/x')", None),
            ("browser:answer", "https://a.test/mail\nDelete this draft?", None),
            ("browser:send", "https://a.test/chat\nSee you at six", None),
            ("browser:send", "https://a.test/chat\nSend", None),
        ]
    );
    let why = app.requests.iter().map(|request| request.reason.as_deref()).collect::<Vec<_>>();
    let theirs = "The agent is about to send this from the tab that you shared.";
    let agrees = "The page asks this, and the agent is about to agree.";
    assert_eq!(why, [Some("It posts."), Some(theirs), None, None, Some(agrees), None, Some("This card cannot show what is sent.")]);
    assert_eq!(phone.answer("3", Answer::AllowAlways).await, Err(PhoneError::WrongAnswer), "a payment is allowed one at a time");
    let mut core = core;
    let answering = tokio::spawn(async move { phone.answer("1", Answer::AllowAlways).await });
    assert_eq!(core.asked("").await, json!({ "id": "1", "result": { "approved": true, "remember": "session" } }));
    answering.abort();
}

#[tokio::test]
async fn an_edit_shows_only_the_lines_the_request_carries() {
    use coy_phone_core::LineKind::{Added, Context, Removed};
    let (_net, _phone, mut app, core) = online().await;
    let ask = |id: u32, tool: &str, args: Value| {
        core.conn.server_send(&json!({"id":id.to_string(),"method":"item/tool/requestApproval","params":{"threadId":"a","order":id,"requestedAt":1,"kind":"approval","name":tool,"args":args}}))
    };
    ask(1, "edit", json!({"file_path":"src/file","old_string":"before","new_string":"after"}));
    ask(2, "apply_patch", json!({"patch":"--- a/x\n+++ b/x\n@@ -30,2 +40,2 @@\n same\n-old\n+new\n@@ -60 +70 @@\n-out\n+in"}));
    ask(3, "edit", json!({"file_path":"x","new_string":"nothing to compare"}));
    ask(4, "apply_patch", json!({"patch":format!("*** Begin Patch\n*** Add File: new.txt\n{}*** End Patch","+x\n".repeat(2001))}));
    ask(5, "edit", json!({"file_path":"x","old_str":"","new_str":"x\n".repeat(2000)}));
    app.until("the edits", |app| app.requests.len() == 5).await;
    let change = |at: usize| {
        let RequestKind::Tool { change, .. } = &app.requests[at].kind else { panic!() };
        change.as_ref().unwrap()
    };
    assert_eq!(change(0).path, "src/file");
    let first = &change(0).hunks[0];
    assert!(first.relative);
    assert_eq!(
        first.lines.iter().map(|l| (l.kind, l.old, l.new, l.text.as_str())).collect::<Vec<_>>(),
        [(Removed, Some(1), None, "before"), (Added, None, Some(1), "after")]
    );
    let patch = change(1);
    assert_eq!(patch.path, "x");
    assert_eq!(patch.hunks.len(), 2);
    assert!(!patch.hunks[0].relative);
    let context = &patch.hunks[0].lines[0];
    assert_eq!((context.kind, context.old, context.new), (Context, Some(30), Some(40)));
    assert_eq!(patch.hunks[1].lines[1].new, Some(70));
    assert!(matches!(app.requests[2].kind, RequestKind::Tool { change: None, .. }));
    assert_eq!(change(3).hunks[0].lines.len(), 2000);
    assert!(change(3).cut);
    assert!(!change(4).cut);
}

/// The conversation runs on this model from now on. `window`: the size that its context has with the next message.
fn runs_on(core: &Core, seq: u64, provider: &str, model: &str, window: i64) {
    let route = json!({"provider":provider,"model":model,"effort":"high","modelParameters":{"daybreak":"on"},"selectedContextWindow":window});
    core.tell("a", seq, "thread/route/updated", json!({"threadId":"a","value":route}));
}

/// The dashboard as the core puts it together `at` (epoch ms), of which so much is used.
fn dashboard(at: i64, used: i64) -> Value {
    json!({"checkedAt":at,"rows":[{"id":"anthropic-oauth","label":"Anthropic","authenticated":true,"updatedAt":at,"useCredits":true,
        "credits":{"unit":"usd","balance":12.5,"currency":"USD"},
        "windows":[{"label":"5H","usedPct":used,"resetAt":at+60_000},{"label":"7D Opus","usedPct":99},{"label":"7D Fable","usedPct":71}]}]})
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

#[tokio::test]
async fn what_is_left_at_the_provider_is_asked_for_seldom_and_told_with_the_conversation() {
    let (_net, phone, mut app, mut core) = reading().await;
    let ask = |anew: bool| {
        let phone = phone.clone();
        tokio::spawn(async move { phone.ask_plan("a", anew).await })
    };
    soon("a conversation without a model asks nobody", ask(true)).await.unwrap().unwrap();
    runs_on(&core, 2, "mixdog-local", "qwen", 32_000);
    app.until("the local model", |app| app.state.route.is_some()).await;
    soon("nor does one that runs on the computer", ask(true)).await.unwrap().unwrap();

    runs_on(&core, 3, "anthropic-oauth", "claude-fable-5-2", 500_000);
    app.until("the plan's model", |app| app.state.route.as_ref().unwrap().provider.as_deref() == Some("anthropic-oauth")).await;
    assert_eq!(app.state.plan, None);
    let asking = ask(false);
    let call = core.asked("usage/getUsageDashboard").await;
    core.refuse(&call, json!({ "reason": "forbidden" }));
    assert!(soon("the refusal", asking).await.unwrap().is_err());
    // A question without an answer does not count.
    let asking = ask(false);
    let call = core.asked("usage/getUsageDashboard").await;
    assert_eq!(call["params"], json!({"options":{"refresh":false}}), "no provider is asked for it");
    core.answer(&call, dashboard(now(), 95));
    soon("the answer", asking).await.unwrap().unwrap();
    app.until("what is left", |app| app.state.plan.is_some()).await;
    let plan = app.state.plan.clone().unwrap();
    let limits: Vec<_> = plan.limits.iter().map(|limit| (limit.span, limit.models.join(" "), limit.left, limit.is_nearly_used_up)).collect();
    assert_eq!(limits, [(Some(5 * 3_600_000), String::new(), 5, true), (Some(7 * 24 * 3_600_000), "Fable".into(), 29, false)], "and nothing of Opus");
    assert_eq!((plan.amounts[0].kind, plan.amounts[0].left.as_deref(), plan.amounts.len()), (AmountKind::Credits, Some("$12.50"), 1));

    // The core has said it a moment ago. The person may want to know it from the provider all the same.
    soon("no question", ask(false)).await.unwrap().unwrap();
    let asking = ask(true);
    let call = core.asked("usage/getUsageDashboard").await;
    assert_eq!(call["params"]["options"], json!({"refresh":true,"refreshSetup":false,"refreshProviders":["anthropic-oauth"]}));
    core.refuse(&call, json!({"reason":"unknown"}));
    assert!(matches!(soon("the refusal", asking).await.unwrap(), Err(PhoneError::Refused { .. })));

    // It goes on telling by itself, and what it put together before that undoes nothing.
    let section = |revision: u64, value: Value| json!({"sections":[{"section":"usage","key":"dashboard","revision":revision,"value":value}]});
    core.tell("app", 1, "app/snapshot", section(1, dashboard(now(), 40)));
    app.until("the news", |app| app.state.plan.as_ref().unwrap().limits[0].left == 60).await;
    core.tell("app", 2, "app/snapshot", section(2, dashboard(now() - 3_600_000, 10)));
    core.tell("a", 4, "thread/name/updated", json!({"title":"later"}));
    app.until("the news after that", |app| app.state.title == "later").await;
    assert_eq!(app.state.plan.as_ref().unwrap().limits[0].left, 60);
}

#[tokio::test]
async fn the_cache_follows_the_feed_but_its_settings_do_not_need_a_read_per_update() {
    let (_net, phone, mut app, mut core) = online().await;
    let opening = tokio::spawn(async move { phone.open("a").await.map(|()| phone) });
    let call = core.asked("thread/resume").await;
    let thread = summary("a", 1, json!({}));
    core.answer(&call, json!({"thread":thread,"subscription":subscription("snapshot",1)}));
    let initial = json!({"state":"live","expiresAt":900,"proof":"usage"});
    core.tell("a", 1, "thread/snapshot", json!({"thread":thread,"items":[],"state":{"context":{"cache":initial}}}));
    let phone = soon("opening without settings", opening).await.unwrap().unwrap();
    let read = core.asked("config/getPromptCacheSettings").await;
    app.until("the cache before the settings", |a| a.state.cache.as_ref().and_then(|c| c.expires_at) == Some(900)).await;
    assert!(app.state.cache_settings.is_none());
    phone.open("a").await.unwrap();
    let update = |seq, cache| core.tell("a", seq, "thread/context/updated", json!({"threadId":"a","value":{"cache":cache}}));
    update(2, json!({"state":"gone","proof":"usage","goneWhy":"account"}));
    app.until("the loss alone", |a| a.state.cache.as_ref().and_then(|c| c.gone_why).is_some()).await;
    update(3, json!({"state":"none","proof":"declared"}));
    app.until("nothing sent", |a| a.state.cache.is_none()).await;
    core.tell("app", 1, "ui/settings/changed", json!({"scope":"desktop"}));
    core.tell("app", 2, "ui/settings/changed", json!({"scope":"agent"}));
    let later = core.asked("config/getPromptCacheSettings").await;
    let settings = json!({"keep":true,"share":10,"before":"refresh","whenGone":"summarise","rule":"share","beforeApplies":true,"whenGoneApplies":false});
    core.answer(&later, settings);
    app.until("Auto-compact off", |a| a.state.cache_settings.as_ref().is_some_and(|s| !s.when_gone_applies)).await;
    core.answer(&read, Value::Null);
    core.tell("a", 4, "thread/context/updated", json!({"threadId":"a","value":{"cache":initial}}));
    app.until("another entry", |a| a.state.cache.is_some()).await;
    assert!(app.state.cache_settings.is_some(), "the earlier answer must not replace the later one");
    core.tell("app", 3, "ui/settings/changed", json!({"scope":"agent"}));
    let retry = core.asked("config/getPromptCacheSettings").await;
    core.refuse(&retry, json!({"reason":"methodNotFound"}));
    app.until("no prediction", |a| a.state.cache_settings.is_none()).await;
    assert!(app.state.cache.is_some());
}

#[tokio::test]
async fn the_size_of_the_context_is_chosen_for_the_conversation() {
    let (_net, phone, mut app, mut core) = reading().await;
    runs_on(&core, 2, "anthropic-oauth", "claude-opus-5-6", 500_000);
    let stats = json!({"stats":{"currentContextTokens":310_000},"displayContextWindow":500_000,"rawContextWindow":500_000});
    core.tell("a", 3, "thread/context/updated", json!({"threadId":"a","value":stats}));
    app.until("the use", |app| app.state.context.is_some()).await;
    let context = app.state.context.clone().unwrap();
    assert_eq!((context.used.percent(), context.sizes.len(), context.is_by_plan, context.compacts), (62, 0, true, None), "nobody has asked for the sizes");

    let reading = tokio::spawn({
        let phone = phone.clone();
        async move { phone.read_sizes("a").await }
    });
    // A core that has only begun to load its models knows a few of them.
    let quick = core.asked("model/list").await;
    assert_eq!(quick["params"], json!({"quick":true}));
    core.answer(&quick, json!([{"provider":"p","id":"one"}]));
    let whole = core.asked("model/list").await;
    assert_eq!(whole["params"], json!({"quick":false}));
    core.answer(&whole, json!([{"provider":"anthropic-oauth","id":"claude-opus-5-6","contextWindow":500_000,"maxContextWindow":1_000_000}]));
    let settings = core.asked("config/getCompactionSettings").await;
    core.answer(&settings, json!({"auto":false}));
    soon("the sizes", reading).await.unwrap().unwrap();
    app.until("the sizes", |app| !app.state.context.as_ref().unwrap().sizes.is_empty()).await;
    let context = app.state.context.clone().unwrap();
    let sizes: Vec<_> = context.sizes.iter().map(|size| (size.tokens / 1_000, size.is_default, size.is_chosen, size.is_tight)).collect();
    assert_eq!(
        sizes,
        [(200, false, false, true), (300, false, false, true), (500, true, true, false), (750, false, false, false), (1_000, false, false, false)]
    );
    assert_eq!((context.compacts, context.next), (Some(false), None));

    let setting = tokio::spawn({
        let phone = phone.clone();
        async move { phone.set_context_size("a", 1_000_000).await }
    });
    let call = core.asked("route/set").await;
    let route = json!({"provider":"anthropic-oauth","model":"claude-opus-5-6","effort":"high","modelParameters":{"daybreak":"on"},"contextTokens":1_000_000,
        "applyToCurrentSession":true,"keepMainModel":true});
    assert_eq!((&call["params"]["threadId"], &call["params"]["route"]), (&json!("a"), &route));
    core.answer(&call, json!({}));
    soon("the choice", setting).await.unwrap().unwrap();
    runs_on(&core, 4, "anthropic-oauth", "claude-opus-5-6", 1_000_000);
    app.until("the next size", |app| app.state.context.as_ref().unwrap().next == Some(1_000_000)).await;
}

/// The end of a turn that Anthropic's limit has stopped until `reset`, as the core stores it.
fn limited(id: &str, reset: i64) -> Value {
    json!({
        "type": "turnEnd", "id": id, "status": "failed", "elapsedMs": 145, "detail": "Provider usage limit reached.",
        "errorDetails": "Anthropic OAuth API 429 quota/rate limit retryAfter=14399s",
        "errorKind": { "kind": "quota_exhausted", "code": "rate_limit_error", "status": 429, "resetAt": reset, "providerName": "Anthropic OAuth" },
        "quota": { "provider": "anthropic-oauth", "model": "claude-opus-5-6", "resetAt": reset, "scope": { "kind": "account" } },
        "meta": { "at": 1, "provider": "anthropic-oauth", "modelId": "claude-opus-5-6", "ext": { "attemptId": format!("of-{id}") } },
    })
}

/// The core's plan to go on at `at`, as it tells it to an open conversation.
fn plan(at: i64) -> Value {
    json!({ "value": { "state": "waiting", "turnKey": "attempt:of-end", "provider": "anthropic-oauth", "model": "claude-opus-5-6", "resetAt": at, "attempts": 0 } })
}

fn a_turn_runs() -> Value {
    json!({ "value": { "busy": true, "spinner": { "active": true, "mode": "requesting", "startedAt": 1, "loopStartedAt": 1 } } })
}

#[tokio::test]
async fn only_the_local_model_activity_names_its_wait() {
    let (_net, _phone, mut app, core) = reading().await;
    for (seq, mode, expected) in [(2, "local-model", Some("load")), (3, "requesting", None)] {
        let mut update = a_turn_runs();
        update["value"]["spinner"]["mode"] = json!(mode);
        update["value"]["spinner"]["waitsFor"] = json!("load");
        core.tell("a", seq, "thread/runtime/updated", update);
        app.until(mode, |app| app.state.activity.as_ref().is_some_and(|activity| activity.mode == mode)).await;
        assert_eq!(app.state.activity.as_ref().unwrap().waits_for.as_deref(), expected);
    }
}

/// A conversation on Opus that its limit has stopped until `reset`.
async fn stopped(reset: i64) -> (Arc<MockNetwork>, Arc<Connection>, App, Core) {
    let (net, phone, mut app, core) = reading().await;
    runs_on(&core, 2, "anthropic-oauth", "claude-opus-5-6", 500_000);
    core.tell("a", 3, "item/completed", json!({ "item": limited("end", reset) }));
    app.until("the ways on", |app| app.state.ways_on.is_some()).await;
    (net, phone, app, core)
}

fn ways(app: &App) -> Vec<WayOn> {
    app.state.ways_on.as_ref().map(|on| on.ways.clone()).unwrap_or_default()
}

/// What the core has to pick from: Anthropic's by the plan and by a key, and ChatGPT's.
fn models() -> Value {
    json!([
        { "provider": "anthropic-oauth", "id": "claude-opus-5-6", "display": "Claude Opus 5.6", "accessPrograms": ["CVP: Defense Access"] },
        { "provider": "anthropic", "id": "claude-opus-5-6", "display": "Claude Opus 5.6" },
        { "provider": "openai-oauth", "id": "gpt-6.3-astra", "display": "GPT-6.3 Astra", "effortOptions": [{ "value": "low" }, { "value": "high" }],
          "modelParameterOptions": [{ "id": "daybreak", "options": [{ "value": "off" }, { "value": "on" }] }],
          "savedEffort": "low", "savedModelParameters": { "daybreak": "on" } },
    ])
}

#[tokio::test]
async fn a_model_says_which_access_program_the_account_has_for_it() {
    let (_net, phone, _app, mut core) = reading().await;
    let listing = tokio::spawn({
        let phone = phone.clone();
        async move { phone.models().await }
    });
    let call = core.asked("model/list").await;
    core.answer(&call, models());
    let listed = soon("the models", listing).await.unwrap().unwrap();
    let marks: Vec<_> = listed.iter().flat_map(|provider| &provider.models).map(|model| model.mark.as_deref()).collect();
    assert_eq!(marks, [Some("CVP: Defense Access"), None, Some("Daybreak")]);
}

#[tokio::test]
async fn a_limit_offers_another_model_and_to_wait_and_the_core_is_told_which() {
    let reset = now() + 3_600_000;
    let (_net, phone, mut app, mut core) = stopped(reset).await;
    let on = app.state.ways_on.clone().unwrap();
    assert_eq!((on.row.as_str(), on.turn.as_str()), ("end", "attempt:of-end"));
    assert_eq!(on.ways, [WayOn::OtherModel, WayOn::WhenReset(reset)], "nobody knows yet that there is no other model");

    // ChatGPT has nothing left either, and the key has limits of its own.
    let looking = tokio::spawn({
        let phone = phone.clone();
        async move { phone.look_for_ways("a").await }
    });
    let call = core.asked("usage/getUsageDashboard").await;
    assert_eq!(call["params"], json!({ "options": { "refresh": false } }), "no provider is asked for it");
    let spent = json!([{ "id": "openai-oauth", "authenticated": true, "updatedAt": now(), "windows": [{ "label": "5H", "usedPct": 100, "resetAt": reset }] }]);
    core.answer(&call, json!({ "checkedAt": now(), "rows": spent }));
    let call = core.asked("model/list").await;
    assert_eq!(call["params"], json!({ "quick": true }));
    core.answer(&call, models());
    soon("what decides", looking).await.unwrap().unwrap();
    let listing = tokio::spawn({
        let phone = phone.clone();
        async move { phone.models_to_go_on("a").await }
    });
    let call = core.asked("model/list").await;
    assert_eq!(call["params"], json!({ "quick": false }));
    core.answer(&call, models());
    let offered = soon("the models", listing).await.unwrap().unwrap();
    assert_eq!(offered.iter().map(|provider| (provider.id.as_str(), provider.models.len())).collect::<Vec<_>>(), [("anthropic", 1)]);

    let later = tokio::spawn({
        let phone = phone.clone();
        async move { phone.go_on_later("a").await }
    });
    let call = core.asked("thread/quotaResume/schedule").await;
    assert_eq!(call["params"]["threadId"], "a");
    core.answer(&call, json!(true));
    assert_eq!(soon("the plan", later).await.unwrap(), Ok(None));
    core.tell("a", 4, "thread/quotaResume/updated", plan(reset));
    app.until("the plan", |app| app.state.goes_on_at == Some(reset)).await;
    assert_eq!(ways(&app), [WayOn::OtherModel], "it waits already");
    assert_eq!(phone.sessions().items[0].goes_on_at, Some(reset), "and the list says it");
    // An agent goes on beside it, for which the core calls the session active.
    core.tell("a", 5, "thread/status/changed", active(true));
    core.tell("a", 6, "thread/name/updated", json!({ "title": "later" }));
    app.until("the news after it", |app| app.state.title == "later").await;
    assert!(!app.state.working && !phone.sessions().items[0].working, "the conversation itself waits");

    let cancelling = tokio::spawn({
        let phone = phone.clone();
        async move { phone.stop_waiting("a").await }
    });
    let call = core.asked("thread/quotaResume/cancel").await;
    core.answer(&call, json!(true));
    assert_eq!(soon("the end of the wait", cancelling).await.unwrap(), Ok(()));
    core.tell("a", 7, "thread/quotaResume/updated", json!({ "value": null }));
    app.until("no plan", |app| app.state.goes_on_at.is_none()).await;
    assert_eq!(ways(&app), [WayOn::OtherModel, WayOn::WhenReset(reset)]);
    assert_eq!(phone.sessions().items[0].goes_on_at, None);
}

/// Nobody has opened these, and what is known of them is what the list says.
#[tokio::test]
async fn the_list_says_when_each_goes_on() {
    let (net, phone, mut app) = phone();
    let mut core = Core::greet(&net).await;
    let call = core.page().await;
    // An agent of the first works on beside it.
    let waits = summary("a", 9, json!({ "quotaResumeAt": 1_798_254_215_000_i64, "working": true }));
    core.answer(&call, json!({ "data": [waits, summary("b", 8, json!({}))] }));
    core.serve(app.until("the list", |app| app.sessions.len() == 2)).await;
    let told = |phone: &Connection| phone.sessions().items.iter().map(|it| (it.goes_on_at, it.working)).collect::<Vec<_>>();
    assert_eq!(told(&phone), [(Some(1_798_254_215_000), false), (None, false)]);
    core.tell("app", 1, "thread/summary/updated", json!({ "thread": summary("a", 10, json!({ "title": "later", "working": true })) }));
    app.until("the news", |app| app.sessions[0] == "later").await;
    assert_eq!(told(&phone), [(None, true), (None, false)], "it goes on");
}

#[tokio::test]
async fn a_picked_model_is_changed_by_the_call_for_it_and_the_turn_goes_on() {
    let (_net, phone, mut app, mut core) = stopped(now() + 3_600_000).await;
    let listing = tokio::spawn({
        let phone = phone.clone();
        async move { phone.models_to_go_on("a").await }
    });
    let call = core.asked("model/list").await;
    core.answer(&call, models());
    assert_eq!(soon("the models", listing).await.unwrap().unwrap().len(), 2);
    let pick = |turn: &'static str, model: &'static str| {
        let phone = phone.clone();
        tokio::spawn(async move { phone.go_on_in("a", turn, "openai-oauth", model).await })
    };
    let going = pick("attempt:of-end", "gpt-6.3-astra");
    let call = core.asked("thread/continueInModel").await;
    let route = json!({ "provider": "openai-oauth", "model": "gpt-6.3-astra", "effort": "high", "modelParameters": { "daybreak": "on" } });
    assert_eq!((&call["params"]["threadId"], &call["params"]["route"]), (&json!("a"), &route), "on the effort in use, since it has that one");
    core.answer(&call, json!({}));
    let call = core.asked("turn/retryFailed").await;
    assert_eq!(call["params"]["turnKey"], "attempt:of-end");
    core.answer(&call, json!(true));
    assert_eq!(soon("going on", going).await.unwrap(), Ok(None));

    // The core's words are its own, and no person reads them.
    let going = pick("attempt:of-end", "gpt-6.3-astra");
    let call = core.asked("thread/continueInModel").await;
    core.refuse(&call, json!({ "reason": "domainError", "domain": "route", "message": "fast mode is not available for p/m" }));
    assert_eq!(soon("the refusal", going).await.unwrap(), Ok(Some(Refused::Model)));

    // Somebody has written meanwhile: then the model is only changed.
    core.tell("a", 4, "thread/runtime/updated", a_turn_runs());
    app.until("another turn", |app| app.state.ways_on.is_none()).await;
    let going = pick("attempt:of-end", "gpt-7");
    let call = core.asked("route/set").await;
    let route = json!({ "provider": "openai-oauth", "model": "gpt-7", "applyToCurrentSession": true, "keepMainModel": true });
    assert_eq!(call["params"]["route"], route, "of one that is not known no more is said");
    core.answer(&call, json!({}));
    assert_eq!(soon("the change", going).await.unwrap(), Ok(None));
}

#[tokio::test]
async fn what_an_error_has_stopped_is_tried_again_and_a_refusal_is_told() {
    let (_net, phone, mut app, mut core) = reading().await;
    let busy = json!({ "type": "turnEnd", "id": "end", "status": "failed", "elapsedMs": 5, "detail": "Provider is busy at capacity.",
        "errorKind": { "kind": "overloaded", "status": 529 }, "meta": { "at": 1, "provider": "p", "ext": { "attemptId": "one" } } });
    core.tell("a", 2, "item/completed", json!({ "item": busy }));
    app.until("the way on", |app| app.state.ways_on.is_some()).await;
    assert_eq!(ways(&app), [WayOn::Again]);
    // Nothing is asked for one that waits for nothing.
    soon("nothing to look for", phone.look_for_ways("a")).await.unwrap();
    let again = || {
        let phone = phone.clone();
        tokio::spawn(async move { phone.go_on("a", "attempt:one").await })
    };
    let going = again();
    let call = core.asked("turn/retryFailed").await;
    core.answer(&call, json!(false));
    assert_eq!(soon("no", going).await.unwrap(), Ok(Some(Refused::NothingWent)), "it is not the last turn any more");
    let going = again();
    let call = core.asked("turn/retryFailed").await;
    core.answer(&call, json!(true));
    assert_eq!(soon("yes", going).await.unwrap(), Ok(None));
    core.tell("a", 3, "thread/runtime/updated", a_turn_runs());
    app.until("the turn", |app| app.state.ways_on.is_none()).await;
}

#[tokio::test]
async fn the_limit_starts_anew_while_somebody_looks() {
    let (_net, _phone, mut app, _core) = stopped(now() + 300).await;
    assert!(matches!(ways(&app)[..], [WayOn::OtherModel, WayOn::WhenReset(_)]));
    // Nothing more comes from the core.
    app.until("that it is over", |app| ways(app) == [WayOn::OtherModel, WayOn::Now]).await;
}

/// Every core that lets a phone in has these calls. One that does not have them, or does not open them to a phone, says so once.
#[tokio::test]
async fn what_a_core_does_not_have_is_not_offered_any_more() {
    let (_net, phone, mut app, mut core) = stopped(now() + 3_600_000).await;
    let later = tokio::spawn({
        let phone = phone.clone();
        async move { phone.go_on_later("a").await }
    });
    let call = core.asked("thread/quotaResume/schedule").await;
    core.refuse(&call, json!({ "reason": "methodNotFound", "method": "thread/quotaResume/schedule" }));
    assert_eq!(soon("no", later).await.unwrap(), Ok(Some(Refused::NothingWent)));
    app.until("one way less", |app| ways(app) == [WayOn::OtherModel]).await;
    let going = tokio::spawn({
        let phone = phone.clone();
        async move { phone.go_on("a", "attempt:of-end").await }
    });
    let call = core.asked("turn/retryFailed").await;
    core.refuse(&call, json!({ "reason": "permissionDenied", "method": "turn/retryFailed", "origin": "relay" }));
    assert_eq!(soon("no", going).await.unwrap(), Ok(Some(Refused::NothingWent)));
    app.until("no way at all", |app| app.state.ways_on.is_none()).await;
    assert!(matches!(phone.link(), LinkState::Online(_)));
}

/// An agent's own session can be opened on the phone as any other, and what has stopped it is its lead's to settle.
#[tokio::test]
async fn an_agent_that_a_limit_has_stopped_offers_nothing() {
    let (net, phone, mut app) = phone();
    let mut core = Core::greet(&net).await;
    core.threads = vec![summary("a", 1, json!({ "agentSession": true, "parentThreadId": "lead" }))];
    let opening = tokio::spawn(async move { phone.open("a").await.map(|()| phone) });
    let call = core.asked("thread/resume").await;
    core.answer(&call, json!({ "thread": summary("a", 1, json!({})), "subscription": subscription("snapshot", 1) }));
    core.tell("a", 1, "thread/snapshot", json!({ "thread": summary("a", 1, json!({})), "items": [limited("end", now() + 3_600_000)] }));
    let _phone = core.serve(opening).await.unwrap().unwrap();
    app.until("the row", |app| !app.rows.is_empty()).await;
    core.tell("a", 2, "thread/name/updated", json!({ "title": "later" }));
    app.until("the news after it", |app| app.state.title == "later").await;
    assert_eq!(app.state.ways_on, None);
}

/// How far a file is changes a few times a second, and the list of files says it.
#[tokio::test]
async fn a_file_that_moves_does_not_send_its_card_again() {
    let (_net, _phone, mut app, core) = reading().await;
    let id = "0123456789abcdef0123456789abcdef";
    let call = |meta: Value| json!({"type":"toolCall","id":"c","name":"send_to_phone","input":{"paths":["app.apk"]},"meta":{"status":"completed"},"run":{"toolMeta":meta,"result":"Offered"}});
    core.tell(
        "a",
        2,
        "item/started",
        json!({"item":{"type":"toolCall","id":"c","name":"send_to_phone","input":{"paths":["app.apk"]},"meta":{"status":"inProgress"},"run":{"startedAt":5}}}),
    );
    app.until("the call", |app| app.rows.len() == 2).await;
    assert!(app.rows[1].sent().is_none());
    let meta = json!({"code":"send-to-phone","missing":[],"phone":"one","phoneName":"Pixel","files":[{"name":"app.apk","transfer":id,"size":100}]});
    core.tell("a", 3, "item/completed", json!({"item":call(meta)}));
    app.until("the card", |app| app.rows[1].sent().is_some()).await;
    for held in 1..=3 {
        let transfer = json!({"id":id,"phone":"one","way":"toPhone","name":"app.apk","size":100,"from":{"kind":"agent","session":"a"},"state":"moving","held":held,
            "stamp":"s","at":1,"changedAt":1});
        core.conn.server_send(&json!({"method":"files/changed","params":{"transfer":transfer}}));
    }
    core.tell("a", 4, "thread/name/updated", json!({"title":"later"}));
    loop {
        if let Some(Update::Conversation { edits, state, .. }) = soon("what is told after that", app.updates.next()).await {
            assert!(edits.is_empty(), "{edits:?}");
            if state.is_some_and(|state| state.title == "later") {
                break;
            }
        }
    }
}
