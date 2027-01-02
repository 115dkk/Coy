//! The face against a scripted core: what the app's observer is told, on which thread, and what becomes of one that throws.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Instant;

use mixdog_app_server_client::mock::{MockConn, MockNetwork};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::*;

mod computer_update;

/// No wait is this long: one that is hangs.
const WAIT: Duration = Duration::from_secs(10);

struct Told {
    updates: Mutex<Sender<(String, PhoneUpdate)>>,
    /// How many it takes before it throws.
    takes: Mutex<usize>,
}

impl PhoneObserver for Told {
    fn updated(&self, update: PhoneUpdate) -> Result<(), ObserverFailure> {
        let mut takes = self.takes.lock().unwrap();
        *takes = takes.checked_sub(1).ok_or(ObserverFailure::Failed { why: "enough".into() })?;
        let _ = self.updates.lock().unwrap().send((std::thread::current().name().unwrap_or_default().to_owned(), update));
        Ok(())
    }
}

fn phone(net: &Arc<MockNetwork>, takes: usize) -> (Arc<CoreConnection>, Receiver<(String, PhoneUpdate)>) {
    let (updates, told) = channel();
    let core = CoreRef { id: "one".into(), name: "At home".into() };
    let settings = PhoneSettings { device: "Pixel".into(), app_version: "1".into(), locale: "ko-KR".into() };
    let observer = Told { updates: Mutex::new(updates), takes: Mutex::new(takes) };
    (CoreConnection::start(core, net.clone(), settings, Arc::new(observer)), told)
}

fn session() -> Value {
    json!({ "id": "a", "title": "One", "preview": "", "updatedAt": 5, "messageCount": 0, "cwd": "/w", "classification": "task", "projectPath": "/w/app" })
}

fn frame(seq: u64, method: &str, params: Value) -> Value {
    json!({ "method": method, "feed": { "id": "a", "epoch": "e", "seq": seq }, "params": params })
}

/// The core's end, with a session that has these rows. It answers what the phone asks, in whatever order, until it is ended.
async fn core(net: &MockNetwork, items: Value) -> (Arc<MockConn>, JoinHandle<()>) {
    scripted_core(net, items, |call| panic!("unexpected call: {call}")).await
}

async fn scripted_core(net: &MockNetwork, items: Value, mut extra: impl FnMut(&Value) -> Value + Send + 'static) -> (Arc<MockConn>, JoinHandle<()>) {
    let conn = Arc::new(tokio::time::timeout(WAIT, net.accept()).await.expect("a connection"));
    let answering = tokio::spawn({
        let conn = conn.clone();
        async move {
            loop {
                let call: Value = serde_json::from_str(&conn.next_sent().await).unwrap();
                let subscription = json!({ "id": "s", "mode": "snapshot", "epoch": "e", "startSeq": 1 });
                let method = call["method"].as_str().unwrap();
                let answer = match method {
                    "initialize" => {
                        let known: Value = serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap();
                        let mut welcome = known["initializeResult"].clone();
                        welcome["serverInstanceId"] = json!("core");
                        welcome
                    }
                    "initialized" => continue,
                    "app/subscribe" => json!({ "subscription": subscription }),
                    "model/list" => json!([{"provider":"p","id":"m","display":"Moon"}]),
                    "hooks/list" => json!({
                        "allOff":false, "problems":[{"file":"mine","text":"bad"}], "folder":{"path":"/work","answer":"none","hooks":1},
                        "hooks":[{"name":"key", "source":{"kind":"project","path":"/work"}, "event":"PreToolUse", "matcher":"read|write",
                        "kind":"command", "runs":"node /work/check.js", "on":true, "silent":"folder", "agents":null, "models":false, "isNew":false}]
                    }),
                    "sideChat/read" => json!({
                        "threadId":"a", "model":null, "answers":{"provider":"p","model":"m"}, "next":{"tokens":52300,"again":30000},
                        "exchanges":[{"id":"x", "asked":"why?", "askedAt":9, "answer":"half", "state":"failed", "error":"The answer was cut off.",
                            "provider":"p", "model":"m", "usage":null}]
                    }),
                    "config/getPromptCacheSettings" => Value::Null,
                    "ultracode/list" => json!({"runs":[]}),
                    "thread/list" => json!({ "data": [session()] }),
                    "git/status" => json!({"repository":true, "branch":"main", "files":[{"path":"a.txt", "untracked":true, "additions":1}]}),
                    "git/diff" => json!("@@ -0,0 +1 @@\n+first\n"),
                    "review/diff/get" if call["params"]["patch"] == true => json!({"patch":"@@ -7 +7 @@\n-old\n+new\n"}),
                    "review/diff/get" => json!({"status":"ready", "revision":1, "canReapply":true}),
                    "thread/reapplyTurnChanges" => json!({"undoResult":{"status":"unchanged", "outcomes":[
                        {"path":"a.txt", "status":"left_untouched_changed_after_turn"}
                    ]}}),
                    "thread/undo/preview" => json!({
                        "position":"h", "previewToken":"confirmed", "removedTurns":1, "removedMessages":2, "turns":[], "files":[],
                        "stoppedWork":{"agentTasks":[], "shellJobs":[]}, "fixedLimitations":[], "choices":[{"mode":"conversationOnly", "available":true}]
                    }),
                    "thread/undo" => {
                        assert_eq!(call["params"]["previewToken"], "confirmed");
                        let offer = json!({"opId":call["params"]["opId"], "device":"Pixel", "text":"Go"});
                        json!({"outcome":{"kind":"committed"}, "removedTurns":1, "removedMessages":2, "restoredPrompt":offer})
                    }
                    "thread/resume" => json!({ "thread": session(), "subscription": subscription }),
                    _ => extra(&call),
                };
                conn.server_send(&json!({ "id": call["id"], "result": answer }));
                if method == "thread/resume" {
                    conn.server_send(&frame(1, "thread/snapshot", json!({ "thread": session(), "items": items })));
                }
            }
        }
    });
    (conn, answering)
}

fn until(told: &Receiver<(String, PhoneUpdate)>, what: &str, mut is_it: impl FnMut(&PhoneUpdate) -> bool) {
    loop {
        let (thread, update) = told.recv_timeout(WAIT).unwrap_or_else(|_| panic!("{what} was not told"));
        assert_eq!(thread, "coy-phone-updates");
        if is_it(&update) {
            return;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_observer_hears_of_everything_on_one_thread_and_of_the_end_last() {
    let net = Arc::new(MockNetwork::default());
    let (phone, told) = phone(&net, usize::MAX);
    assert_eq!(mixdog_js::default_locale_tag(), "ko-KR", "the app's locale is the one numbers and dates are written in");
    assert_eq!(phone.core().name, "At home");
    let run = json!({ "result": "a.txt", "completedAt": 7, "startedAt": 5 });
    let items = json!([
        { "type": "userMessage", "id": "u", "displayText": "Go", "content": [], "countsForPromptHistory": true, "clientSubmissionId": "mine", "details":{"attachments":[{"kind":"image","name":"pic.jpg","id":"id","attachmentRef":"abc","size":10,"mimeType":"image/jpeg"}]} },
        { "type": "toolCall", "id": "t", "name": "bash", "input": { "command": "ls" }, "run": run, "status": "completed" },
        { "type": "agentMessage", "id": "r", "text": "**Done**" },
        { "type": "turnEnd", "id": "e", "status": "failed", "elapsedMs": 1200, "detail": "Provider is busy at capacity.", "errorDetails": "529 overloaded" },
    ]);
    let (_conn, answering) = core(&net, items).await;
    phone.open_conversation("a".into()).await.unwrap();

    // The two come in the order in which the core answered.
    let (mut sessions, mut edits, mut online) = (None, None, false);
    until(&told, "the list and the rows", |update| {
        match update {
            PhoneUpdate::Link { state: LinkState::Online { core } } => online = !core.version.is_empty(),
            PhoneUpdate::Sessions { edits, more: false, known: true } if !edits.is_empty() => sessions = Some(edits.clone()),
            PhoneUpdate::Conversation { edits: rows, .. } if !rows.is_empty() => edits = Some(rows.clone()),
            _ => {}
        }
        online && sessions.is_some() && edits.is_some()
    });
    let (sessions, edits) = (sessions.unwrap(), edits.unwrap());
    assert!(matches!(&sessions[..], [SessionEdit::Splice { at: 0, remove: 0, insert }] if insert[0].folder.as_deref() == Some("/w/app")));
    let [RowEdit::Splice { at: 0, remove: 0, insert: rows }] = &edits[..] else { panic!("{edits:?}") };
    assert_eq!(
        rows[0].content,
        RowContent::Person {
            can_go_back: false,
            from: None,
            text: "Go".into(),
            sent_as: vec!["mine".into()],
            skills: vec![],
            attached: vec![Attachment { name: "pic.jpg".into(), mime: "image/jpeg".into(), thumbnail: Some("abc".into()) }]
        }
    );
    let RowContent::Tool { summary, state, body, agent: None, verdict: None, .. } = &rows[1].content else { panic!("{:?}", rows[1]) };
    assert_eq!((summary.as_str(), *state, body.as_deref()), ("ls", ToolState::Done, Some("a.txt")));
    assert_eq!(rows[2].content, RowContent::Reply { text: "**Done**".into(), linked: None, can_branch: false });
    let RowContent::TurnEnd { ending: Ending::Failed, worked_ms: 1200, failure: Some(failure), .. } = &rows[3].content else { panic!("{:?}", rows[3]) };
    assert!(!failure.summary.is_empty() && !failure.recovery.as_deref().unwrap_or_default().contains("{{"), "{failure:?}");

    answering.abort();
    phone.disconnect().await.unwrap();
    until(&told, "the end", |update| *update == PhoneUpdate::Link { state: LinkState::Closed { why: Closing::ByApp } });
    assert_eq!(told.recv_timeout(WAIT), Err(RecvTimeoutError::Disconnected), "nothing comes after it");
    assert_eq!(
        phone.send("a".into(), Message { files: vec![], name: mixdog_app_server_client::engine::new_op_id(), text: "late".into() }).await,
        Err(PhoneFailure::Closed)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_names_its_files_and_offers_both_ways_when_one_was_taken_back() {
    let net = Arc::new(MockNetwork::default());
    let (phone, told) = phone(&net, usize::MAX);
    let files = json!([
        { "path": "/w/a", "oldPath": "/w/b", "status": "R", "additions": 2, "deletions": 1, "state": "reverted" },
        { "path": "/work/c", "status": "D", "additions": 0, "deletions": 0, "binary": true }
    ]);
    let items = json!([{
        "type": "turnEnd", "id": "e", "status": "done", "elapsedMs": 42, "checkpointId": "cp", "changes": { "root": "/w", "files": files }
    }]);
    let (_conn, answering) = core(&net, items).await;
    phone.open_conversation("a".into()).await.unwrap();
    until(&told, "the turn's files", |update| {
        let PhoneUpdate::Conversation { edits, .. } = update else { return false };
        let [RowEdit::Splice { insert, .. }] = &edits[..] else { return false };
        let RowContent::TurnEnd { changes: Some(changes), .. } = &insert[0].content else { panic!("{insert:?}") };
        assert_eq!(changes.checkpoint.as_deref(), Some("cp"));
        assert!(changes.can_undo && changes.can_reapply);
        let [one, two] = &changes.files[..] else { panic!("{changes:?}") };
        assert_eq!((one.path.as_str(), one.before.as_deref(), one.became), ("a", Some("b"), Became::Renamed));
        assert_eq!((one.added, one.removed, one.undone), (2, 1, true));
        assert_eq!((two.path.as_str(), two.became, two.binary, two.undone), ("/work/c", Became::Deleted, true, false));
        true
    });
    answering.abort();
    phone.disconnect().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_binding_carries_both_patches_and_why_reapplying_left_a_file_alone() {
    let net = Arc::new(MockNetwork::default());
    let (phone, told) = phone(&net, usize::MAX);
    let (_conn, answering) = core(&net, json!([])).await;
    until(&told, "the list", |update| matches!(update, PhoneUpdate::Sessions { known: true, .. }));
    let project = phone.project_changes("a".into()).await.unwrap().unwrap();
    assert_eq!(project.branch.as_deref(), Some("main"));
    assert_eq!(project.files[0].became, Became::Added);
    let change = phone.change_of(ChangesOf::Project { session: "a".into() }, "a.txt".into()).await.unwrap().unwrap();
    assert_eq!(change.hunks[0].lines[0].text, "first");
    let turn = ChangesOf::Turn { session: "a".into(), checkpoint: "cp".into() };
    let change = phone.change_of(turn, "a.txt".into()).await.unwrap().unwrap();
    assert_eq!(change.hunks[0].lines[0].old, Some(7));
    let result = phone.undo_changes("a".into(), "cp".into(), true).await.unwrap();
    assert!(!result.done);
    assert_eq!(result.files, ["a.txt"]);
    assert_eq!(result.reasons[0].text, "changed after the undo");
    let says = result.says.unwrap();
    assert_eq!(says.text, "Nothing was reapplied, and {{count}} files were left as they are");
    assert_eq!(says.given["count"], "1");
    answering.abort();
    phone.disconnect().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_observer_that_throws_ends_the_connection() {
    let (phone, told) = phone(&Arc::default(), 1);
    assert!(told.recv_timeout(WAIT).is_ok());
    assert_eq!(told.recv_timeout(WAIT), Err(RecvTimeoutError::Disconnected), "it is told nothing more");
    assert_eq!(
        tokio::time::timeout(
            WAIT,
            phone.send("a".into(), Message { files: vec![], name: mixdog_app_server_client::engine::new_op_id(), text: "hello".into() })
        )
        .await,
        Ok(Err(PhoneFailure::Closed))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_streams_comes_in_no_more_updates_than_a_screen_shows() {
    let net = Arc::new(MockNetwork::default());
    let (phone, told) = phone(&net, usize::MAX);
    let (conn, answering) = core(&net, json!([{ "type": "agentMessage", "id": "r", "text": "" }])).await;
    phone.open_conversation("a".into()).await.unwrap();
    until(&told, "the row", |update| matches!(update, PhoneUpdate::Conversation { edits, .. } if !edits.is_empty()));

    let began = Instant::now();
    for piece in 0..100 {
        conn.server_send(&frame(2 + piece, "item/agentMessage/delta", json!({ "itemId": "r", "delta": "x" })));
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    let whole = "x".repeat(100);
    let mut count = 0;
    until(&told, "all of it", |update| {
        let PhoneUpdate::Conversation { edits, .. } = update else { return false };
        count += 1;
        matches!(&edits[..], [RowEdit::Replace { at: 0, item }] if item.content == RowContent::Reply { text: whole.clone(), linked: None, can_branch: false })
    });
    // The first comes at once, and one that was told before the count began may still have been on its way.
    let most = began.elapsed().as_millis() / BEAT.as_millis() + 2;
    assert!(count <= most, "{count} updates in {:?}", began.elapsed());
    answering.abort();
}

#[tokio::test]
async fn a_keystore_error_is_typed_and_does_not_run_on_the_callers_thread() {
    struct Locked(std::thread::ThreadId);
    impl KeystoreSigner for Locked {
        fn public_key(&self) -> Result<Vec<u8>, KeyFailure> {
            assert_ne!(self.0, std::thread::current().id());
            Err(KeyFailure::Failed { why: "locked".to_owned() })
        }
        fn sign(&self, _: Vec<u8>) -> Result<Vec<u8>, KeyFailure> {
            panic!("no public key")
        }
    }
    let signer = Arc::new(Locked(std::thread::current().id()));
    let result = PhonePairing::begin(String::new(), signer, "Pocket".into(), String::new()).await;
    assert!(matches!(result, Err(ReachFailure::Key { why }) if why == "locked"));
}

#[test]
fn a_runs_progress_reaches_the_strip() {
    let run = Run::from(coy_phone_core::Run {
        id: "r".into(),
        name: "Check".into(),
        state: coy_phone_core::RunState::Running,
        phase: Some("Read".into()),
        done: 1,
        failed: 2,
        all: 5,
        since: 7,
    });
    assert_eq!((run.state, run.phase, run.done, run.failed, run.all, run.since), (RunState::Running, Some("Read".into()), 1, 2, 5, 7));
}

#[test]
fn the_preview_keeps_the_side_and_number_of_each_line() {
    use coy_phone_core as core;
    let line = core::ChangeLine { kind: core::LineKind::Removed, old: Some(9), new: None, text: "old".into() };
    let change = Change::from(core::Change { path: "x".into(), cut: true, hunks: vec![core::Hunk { path: "x".into(), relative: false, lines: vec![line] }] });
    assert!(change.cut);
    assert_eq!(change.hunks[0].lines[0], ChangeLine { kind: LineKind::Removed, old: Some(9), new: None, text: "old".into() });
}

/// `adb reverse` lays one port, and the bytes of a file need a door that knows the phone.
#[test]
fn a_connection_for_development_has_no_files() {
    struct Nothing;
    impl FilesObserver for Nothing {
        fn updated(&self, _: Vec<FileEdit>, _: bool) -> Result<(), ObserverFailure> {
            Ok(())
        }
    }
    impl FileDrawer for Nothing {
        fn create(&self, _: String) -> Result<String, DrawerFailure> {
            Err(DrawerFailure::Gone)
        }
        fn open(&self, _: String) -> Result<i32, DrawerFailure> {
            Err(DrawerFailure::Gone)
        }
        fn land(&self, _: String, _: String) -> Result<Option<LandedFile>, DrawerFailure> {
            Err(DrawerFailure::Gone)
        }
        fn discard(&self, _: String) -> Result<(), DrawerFailure> {
            Ok(())
        }
        fn keep(&self, _: Vec<String>) -> Result<(), DrawerFailure> {
            Ok(())
        }
        fn source(&self, _: String) -> Result<i32, DrawerFailure> {
            Err(DrawerFailure::Gone)
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let desk = FileDesk::open(folder.path().to_string_lossy().into_owned(), Arc::new(Nothing)).unwrap();
    let (phone, _told) = phone(&Arc::new(MockNetwork::default()), usize::MAX);
    let refused = phone.files(desk, Arc::new(Nothing));
    assert!(matches!(refused, Err(PhoneFailure::Refused { code: Some(code), .. }) if code == "notDirect"));
}

/// The core tells a phone of its own files alone, so an app has to know whose they are.
#[test]
fn a_card_of_files_says_whether_they_are_for_this_phone_and_why_one_was_kept_back() {
    let meta = json!({"code":"send-to-phone","missing":[],"phone":"ph1","phoneName":"Pixel","files":[
        {"name":"app.apk","transfer":"t1","size":2_834_112},{"name":"notes","why":"folder"}]});
    let call = json!({"type":"toolCall","id":"c","name":"send_to_phone","input":{},"run":{"toolMeta":meta,"result":"Offered 1 of 2 files"}});
    let row = coy_phone_core::Row::read(&call).unwrap();
    let file = |name: &str, size, transfer: Option<&str>, kept: Option<&str>| SentFile {
        name: name.into(),
        size,
        transfer: transfer.map(Into::into),
        kept: kept.map(Into::into),
    };
    let files = vec![file("app.apk", Some(2_834_112), Some("t1"), None), file("notes", None, None, Some("folder"))];
    for (phone, here) in [("ph1", true), ("ph2", false)] {
        let content = RowItem::of(&row, phone, &|_| None).content;
        assert_eq!(content, RowContent::Sent { here, phone: Some("Pixel".into()), files: files.clone() });
    }
}

#[test]
fn a_compaction_keeps_the_sizes_if_the_core_sent_them() {
    let mut item = json!({"type":"contextCompaction","id":"c","status":"compacted"});
    for (before, after) in [(None, None), (Some("38.4k".to_owned()), Some("246".to_owned()))] {
        let row = coy_phone_core::Row::read(&item).unwrap();
        let expected = RowContent::Compacted { running: false, failed: false, before, after };
        assert_eq!(RowItem::of(&row, "ph1", &|_| None).content, expected);
        item["tokensBefore"] = json!(38_413);
        item["tokensAfter"] = json!(246);
    }
}

/// The core writes several facts into one line. The app shows them beside each other, so it is given each.
#[test]
fn a_quiet_line_comes_by_its_facts() {
    let facts = |item: Value| match RowItem::of(&coy_phone_core::Row::read(&item).unwrap(), "ph1", &|_| None).content {
        RowContent::Line { facts } => facts,
        other => panic!("{other:?}"),
    };
    let status = |label: &str, detail: Option<&str>| json!({"type":"statusRow","id":"s","kind":"statusdone","meta":{"label":label,"detail":detail}});
    assert_eq!(facts(status("Reviewing", Some("3 files \u{b7} 12s"))), ["Reviewing", "3 files", "12s"]);
    assert_eq!(facts(status("Read \"a \u{b7} b\"", None)), ["Read \"a \u{b7} b\""], "a name in quotes is one of them");
    let edit = json!({"type":"contextEdit","id":"e","tokensBefore":38_413,"tokensAfter":246,"state":"done","entries":[],"meta":{}});
    assert_eq!(facts(edit), ["Context tidied", "38.4k \u{2192} 246 tokens"]);
    let room = json!({"type":"roomRow","id":"r","room":{"kind":"speech"},"text":"tea \u{b7} or coffee","meta":{}});
    assert_eq!(facts(room), ["tea \u{b7} or coffee"], "somebody wrote it so");
}

/// The app draws the steps in the order in which they come, and knows each again by its id.
#[test]
fn the_steps_come_in_the_order_in_which_they_are_shown() {
    use crate::types::{HowFar, StepHeading, StepItem, StepState, Steps, StepsPace};
    use coy_phone_core::StepsNow;
    use coy_phone_core::presentation::{Pace, StepState as State, Steps as Told};
    let told = [("Read", State::Done), ("Move", State::Dropped), ("Explain", State::Open), ("Test", State::InHand)];
    let steps = |pace, is_still| Steps::from(StepsNow { steps: Told::for_test(&told, pace), is_still });
    let now = steps(Pace::GoesOn, false);
    assert_eq!(now.how_far, HowFar { done: 1, of: 3, in_hand: Some("Test".into()) });
    let words = |steps: &[StepItem]| steps.iter().map(|step| (step.words.clone(), step.state)).collect::<Vec<_>>();
    let [left] = &now.left[..] else { panic!("one group: {:?}", now.left) };
    assert_eq!((&left.heading, words(&left.steps)), (&StepHeading::None, vec![("Test".into(), StepState::InHand), ("Explain".into(), StepState::Open)]));
    assert_eq!((words(&now.dropped), words(&now.done)), (vec![("Move".into(), StepState::Dropped)], vec![("Read".into(), StepState::Done)]));
    let paces = [(Pace::GoesOn, false), (Pace::Waits, false), (Pace::Stopped, false), (Pace::Stopped, true), (Pace::Finished, false)];
    let shown = [StepsPace::GoesOn, StepsPace::Rests, StepsPace::Rests, StepsPace::Stopped, StepsPace::Finished];
    assert_eq!(paces.map(|(pace, is_still)| steps(pace, is_still).pace), shown);
}

#[test]
fn numbers_of_tokens_come_as_they_are_written() {
    use coy_phone_core as core;
    use coy_phone_core::presentation::ContextUse as Used;
    let used = Used { used: 310_000, estimated: true, window: 380_000, size: 400_000 };
    let sizes = vec![core::ContextSize { tokens: 1_000_000, is_default: true, is_chosen: false, is_tight: false }];
    let context = ContextUse::from(core::Context { used, sizes, next: Some(272_000), is_by_plan: true, compacts: None });
    assert_eq!([&context.used, &context.window, &context.sizes[0].said, context.next.as_ref().unwrap()], ["310k", "380k", "1M", "272k"]);
    assert!(context.estimated);
    assert!(context.nearly_full && context.compacts, "until it is known the person is warned of the summary");
}

fn cache_view(status: Value, when: Option<&str>, applies: bool, used: i64) -> CacheView {
    use coy_phone_core as core;
    let used = core::ContextUse { used, estimated: false, window: 500_000, size: 500_000 };
    let state = core::ConversationState {
        context: Some(core::Context { used, sizes: vec![], next: None, is_by_plan: true, compacts: None }),
        cache: Some(serde_json::from_value(status).unwrap()),
        cache_settings: when.map(|when| {
            serde_json::from_value(
                json!({"keep":true,"share":10,"before":"refresh","whenGone":when,"rule":"share","beforeApplies":true,"whenGoneApplies":applies}),
            )
            .unwrap()
        }),
        ..Default::default()
    };
    ConversationState::from(Box::new(state)).cache.unwrap()
}

#[test]
fn the_phone_counts_time_itself_and_knows_what_the_next_message_meets() {
    assert_eq!(ConversationState::from(Box::<coy_phone_core::ConversationState>::default()).cache, None);
    let open = cache_view(json!({"state":"unknown","proof":"declared"}), None, true, 0);
    assert!(open.open && open.ends_at.is_none() && open.next.is_none());
    let live = |when, applies, used| cache_view(json!({"state":"live","expiresAt":12,"proof":"declared"}), when, applies, used);
    let cache = live(None, true, 310_000);
    assert_eq!((cache.ends_at, cache.about, cache.gone, cache.open), (Some(12), true, None, false));
    assert_eq!((cache.again.as_deref(), cache.next), (Some("310k"), None));
    let small = live(Some("headEdits"), true, 19_999);
    assert_eq!((small.again, small.next), (None, Some(CacheNext::Whole)));
    let large = live(Some("headEdits"), true, 20_000);
    assert_eq!((large.again.as_deref(), large.next), (Some("20k"), Some(CacheNext::HeadEdits)));
    assert_eq!(live(Some("summarise"), true, 20_000).next, Some(CacheNext::Summary));
    assert_eq!(live(Some("summarise"), false, 20_000).next, Some(CacheNext::Whole));
    for (why, gone) in [
        ("expired", CacheGone::Expired),
        ("rewritten", CacheGone::Rewritten),
        ("provider", CacheGone::Provider),
        ("model", CacheGone::Model),
        ("account", CacheGone::Account),
    ] {
        let status = json!({"state":"gone","proof":"usage","goneWhy":why});
        let cache = cache_view(status, Some("leave"), true, 310_000);
        assert_eq!((cache.gone, cache.about, cache.open), (Some(gone), false, false));
        assert_eq!(cache.next, (gone != CacheGone::Rewritten).then_some(CacheNext::Whole));
    }
}

#[test]
fn the_phone_knows_about_the_cached_front_before_settings_arrive() {
    let status = json!({"state":"gone","goneWhy":"rewritten","proof":"usage","front":{"tokens":3500,"expiresAt":5150}});
    let view = cache_view(status, None, true, 35_000);
    assert_eq!(view.next, None);
    assert_eq!(view.front, Some(CacheFront { tokens: "3.5k".into(), expires_at: 5150 }));
}

#[test]
fn the_phone_can_stop_the_tidy_that_follows_a_stop() {
    let keep = json!({"action":"summary","edits":true,"actsAt":80,"stopped":"off","held":true,"canStop":true,"done":7,"most":19});
    let view = cache_view(json!({"state":"live","expiresAt":100,"proof":"usage","keep":keep}), None, true, 50_000);
    assert_eq!((view.keeps, view.act), (Some(CacheKeeps::HeadEdits { at: 80 }), Some(CacheAct::Stop)));
    assert_eq!((view.held, view.stopped), (true, Some(CacheStopped::Off)));
}

#[test]
fn what_the_phone_knows_of_the_work_before_the_end() {
    let view = |action: &str, at: Option<i64>, why: Option<&str>| {
        let keep = json!({"action":action,"actsAt":at,"stopped":why,"held":at.map(|_| false),"done":7,"most":19});
        cache_view(json!({"state":"live","expiresAt":100,"proof":"usage","keep":keep,"refreshed":12}), Some("leave"), true, 50_000)
    };
    assert_eq!(view("refresh", Some(90), None).keeps, Some(CacheKeeps::Refresh { at: 90 }));
    assert_eq!(view("refresh", None, None).keeps, None);
    assert_eq!(view("summary", Some(80), None).keeps, Some(CacheKeeps::Summary { at: 80 }));
    assert_eq!(view("refresh", Some(90), None).act, Some(CacheAct::Stop));
    assert_eq!(view("summary", Some(80), None).act, Some(CacheAct::Stop));
    assert_eq!(view("refresh", None, Some("off")).act, None);
    let keep = json!({"action":"refresh","stopped":"off","held":true,"done":1,"most":19});
    let held = |state| cache_view(json!({"state":state,"expiresAt":100,"proof":"usage","keep":keep}), None, true, 0);
    assert_eq!((held("live").keeps, held("live").act), (Some(CacheKeeps::Held { resumes: CacheWork::Refresh }), Some(CacheAct::Resume)));
    assert_eq!(held("gone").act, None);
    let ready = view("summary", None, None);
    assert_eq!(ready.act, None);
    assert_eq!((ready.keeps, ready.next), (Some(CacheKeeps::Ready), Some(CacheNext::Held)));
    for (name, why) in [
        ("off", CacheStopped::Off),
        ("provider", CacheStopped::Provider),
        ("most", CacheStopped::Most),
        ("quota", CacheStopped::Quota),
        ("late", CacheStopped::Late),
        ("missed", CacheStopped::Missed),
        ("failed", CacheStopped::Failed),
    ] {
        let stopped = view("summary", None, Some(name));
        assert_eq!(stopped.keeps, Some(CacheKeeps::Stopped { why }));
        assert_eq!((stopped.next, stopped.refreshed), (Some(CacheNext::Whole), 12));
    }
    let older = json!({"state":"live","expiresAt":100,"proof":"usage","keep":{"action":"refresh","done":7,"most":19}});
    assert_eq!(cache_view(older, None, true, 0).refreshed, 7, "a core without a count of its own");
}

/// How a conversation can go on, and when it does by itself, as the core of the phone tells it.
#[test]
fn the_ways_on_come_as_buttons_in_their_order() {
    use coy_phone_core as core;
    let ways = vec![core::WayOn::OtherModel, core::WayOn::WhenReset(9), core::WayOn::Now, core::WayOn::Again];
    let on = core::WaysOn { row: "end".into(), turn: "attempt:a".into(), ways };
    let state = ConversationState::from(Box::new(core::ConversationState { ways_on: Some(on), goes_on_at: Some(9), ..Default::default() }));
    let ways = vec![WayOn::OtherModel, WayOn::WhenReset { at: 9 }, WayOn::Now, WayOn::Again];
    assert_eq!(state.ways_on, Some(WaysOn { row: "end".into(), turn: "attempt:a".into(), ways }));
    assert_eq!(state.goes_on_at, Some(9));
    let refused = [core::Refused::NothingWent, core::Refused::CannotBePlanned, core::Refused::Model].map(NoWay::from);
    assert_eq!(refused, [NoWay::NothingWent, NoWay::NotPlanned, NoWay::Model]);
}

/// What a button offers is not told to do beside it, and a limit is said with its provider and its time.
#[test]
fn a_turn_that_can_go_on_says_why_it_stopped_and_no_more() {
    let failure = |kind: Value, detail: &str, quota: Value| {
        let end = json!({"type":"turnEnd","id":"e","status":"failed","elapsedMs":1,"detail":detail,"errorDetails":detail,"errorKind":kind,"quota":quota,
            "meta":{"at":1,"provider":"anthropic-oauth","ext":{"attemptId":"a"}}});
        let names = |id: &str| (id == "anthropic-oauth").then(|| "Claude".to_owned());
        match RowItem::of(&coy_phone_core::Row::read(&end).unwrap(), "ph1", &names).content {
            RowContent::TurnEnd { failure: Some(failure), .. } => failure,
            other => panic!("{other:?}"),
        }
    };
    let reset = 1_798_254_215_000_i64;
    let quota = |provider: &str| json!({"provider":provider,"model":"m","resetAt":reset,"scope":{"kind":"account"}});
    let spent = json!({"kind":"quota_exhausted","status":429,"resetAt":reset});
    let limit = failure(spent.clone(), "Provider usage limit reached.", quota("anthropic-oauth"));
    assert_eq!((limit.limit, limit.recovery), (Some(UsedUp { provider: Some("Claude".into()), until: Some(reset) }), None));
    assert_eq!(failure(spent, "Provider usage limit reached.", quota("new")).limit, Some(UsedUp { provider: None, until: Some(reset) }));
    // An account without credits starts anew at no time, and what to do about it is said.
    let billing = failure(json!({"kind":"billing","code":"insufficient_quota","status":429}), "You exceeded your current quota", quota("anthropic-oauth"));
    assert!(billing.limit.is_none() && billing.recovery.is_some(), "{billing:?}");
    let busy = failure(json!({"kind":"overloaded","status":529}), "Provider is busy at capacity.", Value::Null);
    assert_eq!((busy.summary.as_str(), busy.recovery, busy.limit), ("The provider is busy right now.", None, None));
}

#[test]
fn the_binding_keeps_a_commands_choices_but_does_not_print_the_answer() {
    use coy_phone_core as core;
    let request = Request::from(core::Request {
        id: "command:1".into(),
        session: "s".into(),
        reason: None,
        folder: None,
        asked_at: 1,
        expires_at: None,
        kind: core::RequestKind::Command(core::CommandQuestion {
            command: "install".into(),
            said: None,
            sure: true,
            question: "Continue? [Y/n]".into(),
            before: vec!["ready".into()],
            kind: core::ShellPromptKind::YesNo,
            yes_no: Some(("Y".into(), "n".into())),
            takes_answer: true,
            can_run_again: false,
        }),
    });
    let RequestKind::Command { kind, yes, no, before, takes_answer, can_run_again, .. } = request.kind else { panic!() };
    assert_eq!((kind, yes.as_deref(), no.as_deref()), (Asks::YesNo, Some("Y"), Some("n")));
    assert!(takes_answer && !can_run_again && before == ["ready"]);
    for (answer, expected) in [
        (Answer::Type { text: "private".into() }, core::Answer::Type("private".into())),
        (Answer::TypeSecret { text: "private".into() }, core::Answer::TypeSecret("private".into())),
        (Answer::RunAgain, core::Answer::RunAgain),
        (Answer::Stop, core::Answer::Stop),
        (Answer::Dismiss, core::Answer::Dismiss),
    ] {
        assert!(!format!("{answer:?}").contains("private"));
        assert_eq!(core::Answer::from(answer), expected);
    }
}

#[test]
fn only_a_message_that_began_a_turn_or_came_with_the_copy_offers_a_way_back() {
    for (position, turn, steered, expected) in [(true, true, false, true), (true, false, false, true), (true, true, true, false), (false, true, false, false)] {
        let meta = json!({"ext": {"historyPosition": position.then_some("p")}, "turnId": turn.then_some("t")});
        let row = coy_phone_core::Row::read(&json!({
            "type":"userMessage", "id":"u", "displayText":"go", "content":[], "countsForPromptHistory":true, "meta":meta, "details":{"steered":steered}
        }))
        .unwrap();
        let RowContent::Person { can_go_back, .. } = RowItem::of(&row, "phone", &|_| None).content else { panic!() };
        assert_eq!(can_go_back, expected);
    }
}

#[test]
fn only_a_saved_reply_offers_a_way_on() {
    for position in [Some("p"), None] {
        let reply = json!({"type":"agentMessage", "id":"a", "text":"Done", "meta":{"ext":{"historyPosition":position}}});
        let content = RowItem::of(&coy_phone_core::Row::read(&reply).unwrap(), "phone", &|_| None).content;
        assert_eq!(content, RowContent::Reply { text: "Done".into(), linked: None, can_branch: position.is_some() });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_binding_carries_the_choice_back_and_the_goal_and_undo_to_the_observer() {
    let net = Arc::new(MockNetwork::default());
    let (phone, told) = phone(&net, usize::MAX);
    let items = json!([{
        "type":"userMessage", "id":"u", "displayText":"Go", "content":[], "countsForPromptHistory":true, "meta":{"turnId":"t", "ext":{"historyPosition":"h"}}
    }]);
    let (conn, answering) = core(&net, items).await;
    phone.open_conversation("a".into()).await.unwrap();
    until(&told, "a message", |update| matches!(update, PhoneUpdate::Conversation {edits,..} if !edits.is_empty()));
    let GoingBack::Ask { asked, .. } = phone.outlook("a".into(), "u".into()).await.unwrap() else { panic!() };
    assert_eq!(asked.ways[0].label.text, "Undo the conversation");
    let went = phone.go_back("a".into(), asked.ways[0].back.clone()).await.unwrap();
    assert_eq!(went.prompt.unwrap().text, "Go");
    let goal = json!({"id":"g", "objective":"Done", "status":"blocked", "blocker":"why", "timeUsedMs":9});
    conn.server_send(&frame(2, "thread/goal/updated", json!({"threadId":"a", "value":goal})));
    let undo = json!({"opId":"op", "position":"h", "mode":"conversationOnly", "phase":"needsAttention"});
    conn.server_send(&frame(3, "thread/pendingUndo/updated", json!({"threadId":"a", "value":undo})));
    until(&told, "both", |update| {
        let PhoneUpdate::Conversation { state: Some(state), .. } = update else { return false };
        let (Some(goal), Some(undo)) = (&state.goal, &state.undo) else { return false };
        assert_eq!(goal.state, GoalState::Blocked { why: "why".into() });
        assert_eq!(goal.used_ms, 9);
        assert!(matches!(undo.kept, Some(Left::Stuck { .. })) && undo.operation == "op");
        true
    });
    answering.abort();
    phone.disconnect().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_side_chat_has_its_own_edits_with_names_trouble_and_a_short_cost() {
    let net = Arc::new(MockNetwork::default());
    let (phone, told) = phone(&net, usize::MAX);
    let (_conn, answering) = core(&net, json!([])).await;
    phone.open_conversation("a".into()).await.unwrap();
    phone.watch_side_chat("a".into());
    until(&told, "the side chat", |update| {
        let PhoneUpdate::SideChat { session, edits, info, .. } = update else { return false };
        if info.answers.as_ref().is_none_or(|who| who.name != "Moon") {
            return false;
        }
        assert_eq!(session, "a");
        assert!(info.is_read && info.supported && info.cached);
        assert_eq!(info.tokens.as_deref(), Some("52.3k"));
        let item = match &edits[0] {
            SideEdit::Splice { insert, .. } => &insert[0],
            SideEdit::Replace { item, .. } => item,
        };
        assert_eq!((item.model.as_str(), item.question.as_str(), item.asked_at), ("Moon", "why?", 9));
        assert_eq!(item.state, SideState::Failed);
        assert_eq!(item.trouble, Some(SideTrouble { why: SideWhy::CutOff, detail: None }));
        true
    });
    phone.unwatch_side_chat("a".into());
    answering.abort();
    phone.disconnect().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watch_before_connection_brings_the_shared_hook_page_to_the_observer() {
    let net = Arc::new(MockNetwork::default());
    let (phone, told) = phone(&net, 100);
    let target = HookTarget::Page { project: Some("/work".into()) };
    phone.watch_hooks(target.clone());
    let (_conn, serving) = core(&net, json!([])).await;
    until(&told, "the page", |update| {
        let PhoneUpdate::Hooks { target: seen, view } = update else { return false };
        assert_eq!(seen, &target);
        let HookView::Page { page } = view.as_ref() else { panic!("{view:?}") };
        assert_eq!(page.problems[0].text, "bad");
        assert_eq!(page.folder.as_ref().unwrap().answer, FolderAnswer::None);
        let row = &page.groups[0].rows[0];
        assert_eq!(row.quiet, Some(HookQuiet::Unanswered));
        assert_eq!(row.moment, HookMoment::BeforeTool);
        assert_eq!(row.matcher.as_deref(), Some("read, write"));
        assert_eq!(row.runs, HookRuns::Program { line: "node /work/check.js".into(), name: "check.js".into() });
        true
    });
    phone.unwatch_hooks(target);
    serving.abort();
    phone.disconnect().await.unwrap();
}
