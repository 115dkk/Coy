#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::{sync::Arc, time::Duration};

use coy_presentation::asking::{self, CommandReply, ShellPromptOutcome};
use coy_presentation::{
    Activity, Agent, ApprovalKind, ChangeReceiver, ChangeSet, DiffScope, GoalState, HandedBack, Job, JobState, NullReducer, Older, Pace, PresentationModel,
    Queued, Remedy, Route, Row, RunPart, RunState, SentCard, StepCount, Tone, ToolCard,
};
use mixdog_app_protocol::v2::thread::PendingUndoPhase;
use mixdog_app_server_client::{
    ClientError, ConnectOptions, Json, ProtocolClient, Target, connect,
    engine::Client,
    mock::{MockConn, MockNetwork},
};
use mixdog_protocol::{ApprovalRemember, TurnEndChangeState};
use serde_json::{Value, json};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

fn options() -> Json {
    serde_json::from_str(include_str!("../../../../../packages/protocol-client/conformance/options.json")).unwrap()
}

fn summary(title: &str) -> Json {
    json!({"id":"t", "title":title,"preview":"", "updatedAt":1,"messageCount":0,"cwd":"/w","classification":{},"projectPath":null})
}

fn subscription() -> Json {
    json!({"id":"s", "mode":"snapshot", "epoch":"e", "startSeq":1})
}

async fn next(conn: &MockConn) -> Json {
    serde_json::from_str(&timeout(WAIT, conn.next_sent()).await.expect("outgoing frame")).unwrap()
}

async fn reply(conn: &MockConn, method: &str, result: Json) -> Json {
    let call = next(conn).await;
    assert_eq!(call["method"], method);
    conn.server_send(&json!({"id":call["id"],"result":result}));
    call["params"].clone()
}

async fn handshake(net: &MockNetwork) -> MockConn {
    let conn = timeout(WAIT, net.accept()).await.unwrap();
    let mut result = options()["initializeResult"].clone();
    result["serverInstanceId"] = json!("core");
    reply(&conn, "initialize", result).await;
    assert_eq!(next(&conn).await["method"], "initialized");
    conn
}

async fn connect_mock() -> (Arc<MockNetwork>, MockConn, Arc<Client>) {
    let net = Arc::new(MockNetwork::default());
    let mut opts = ConnectOptions::new(Target { id: "local".into() }, net.clone(), serde_json::from_value(options()["clientInfo"].clone()).unwrap());
    opts.thread_reducer = Some(Arc::new(NullReducer));
    let connecting = tokio::spawn(connect(opts));
    let conn = handshake(&net).await;
    (net, conn, Arc::new(connecting.await.unwrap().unwrap()))
}

struct Peer {
    net: Arc<MockNetwork>,
    conn: MockConn,
    client: Arc<Client>,
    model: Arc<PresentationModel>,
    changes: ChangeReceiver,
}

impl Peer {
    async fn open() -> Self {
        let (net, conn, client) = connect_mock().await;
        let (model, changes) = PresentationModel::new();
        client.set_thread_observer(Some(model.clone()));
        model.attach(client.clone());
        reply(&conn, "app/subscribe", json!({"subscription":subscription()})).await;
        reply(&conn, "thread/list", json!({"data":[]})).await;
        let (opened, _) = tokio::join!(model.open("t"), reply(&conn, "thread/resume", json!({"thread":summary("Title"),"subscription":subscription()})));
        opened.unwrap();
        let mut peer = Self { net, conn, client, model, changes };
        assert!(peer.change().await.lanes_changed);
        peer
    }

    fn send(&self, id: &str, seq: u64, method: &str, params: Json) {
        self.conn.server_send(&json!({"method":method, "feed":{"id":id,"epoch":"e","seq":seq}, "params":params}));
    }

    async fn change(&mut self) -> ChangeSet {
        let change = timeout(WAIT, self.changes.recv()).await.expect("change").unwrap();
        assert_eq!(change.thread_id.as_deref(), Some("t"));
        change
    }

    async fn snapshot(&mut self, items: Json) -> ChangeSet {
        self.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"items":items}));
        let change = self.change().await;
        assert!(change.reset);
        assert_eq!(self.client.store().thread("t").unwrap().state, Json::Null);
        change
    }
}

fn agent(id: &str, text: &str) -> Json {
    json!({"type":"agentMessage", "id":id, "text":text})
}

#[tokio::test]
async fn a_finished_shell_card_never_counts_from_an_unpaired_start() {
    let mut peer = Peer::open().await;
    let shell = |id: &str, run: Json| json!({"type":"toolCall","id":id,"name":"bash","input":{"command":"ls"},"run":run});
    peer.snapshot(json!([
        shell("finished", json!({"startedAt":1000, "completedAt":6000, "result":"a.txt"})),
        shell("legacy", json!({"startedAt":1000, "result":"a.txt"})),
        shell("untimed", json!({"result":"a.txt"})),
        shell("active", json!({"startedAt":1000, "completedCount":0})),
        shell("batch", json!({"startedAt":1000, "completedAt":6000, "aggregate":{"callIds":["a","b"], "completedCount":2}})),
        shell("partial", json!({"startedAt":1000, "aggregate":{"callIds":["a","b"], "completedCount":1}})),
        {"type":"toolCall", "id":"stopped", "name":"bash", "input":{}, "meta":{"status":"interrupted"}, "run":{"startedAt":1000}},
        shell("empty", json!({"startedAt":1000, "completedAt":6000})),
    ]))
    .await;
    let card = |id: &str| {
        let row = peer.model.row("t", id).expect("card");
        let Row::ToolCall { card, .. } = row.as_ref() else { panic!("tool") };
        card.clone()
    };
    assert!(card("finished").detail_line.ends_with("5s"));
    assert_eq!(card("legacy"), card("untimed"));
    assert!(!card("legacy").pending);
    assert_eq!(card("finished").running_elapsed(900_000), None);
    assert_eq!(card("active").running_elapsed(3000).as_deref(), Some("2s"));
    assert_eq!(card("active").running_elapsed(4000).as_deref(), Some("3s"));
    assert!(card("batch").detail_line.ends_with("5s"));
    assert_eq!(card("partial").running_elapsed(4000).as_deref(), Some("3s"));
    assert!(!card("stopped").pending);
    assert!(!card("empty").pending);
}

#[tokio::test]
async fn an_edit_shows_the_file_and_not_its_arguments() {
    let mut peer = Peer::open().await;
    let call = |id: &str, name: &str, input: Json| json!({"type":"toolCall","id":id,"name":name,"input":input,"run":{"result":"x"}});
    peer.snapshot(json!([
        call("edit", "edit", json!({"file_path":"src/a.rs", "old_string":"a", "new_string":"b", "replace_all":true})),
        call("read", "read", json!({"path":"src/a.rs", "offset":10, "limit":20})),
    ]))
    .await;
    let summary = |id: &str| match peer.model.row("t", id).as_deref() {
        Some(Row::ToolCall { card, .. }) => card.summary_text.clone(),
        _ => panic!("tool"),
    };
    assert_eq!((summary("edit").as_str(), summary("read").as_str()), ("a.rs", "a.rs \u{b7} lines 10-29"));
}

#[tokio::test]
async fn a_summary_says_whether_it_is_words_for_a_reader() {
    let mut peer = Peer::open().await;
    let call = |id: &str, name: &str, input: Json| json!({"type":"toolCall","id":id,"name":name,"input":input,"run":{"result":"x"}});
    peer.snapshot(json!([
        call("question", "ask_user", json!({"questions":[{"header":"어느 쪽으로 할까요?","question":"q"}]})),
        call("search", "web_search", json!({"query":"gpui line breaking"})),
        call("described", "shell", json!({"command":"cargo test", "description":"Run the tests"})),
        call("command", "shell", json!({"command":"cargo test"})),
        call("read", "read", json!({"path":"src/a.rs"})),
    ]))
    .await;
    let summary = |id: &str| match peer.model.row("t", id).as_deref() {
        Some(Row::ToolCall { card, .. }) => (card.summary_text.clone(), card.summary_is_prose),
        _ => panic!("tool"),
    };
    assert_eq!(summary("question"), ("어느 쪽으로 할까요?".to_owned(), true));
    assert!(summary("search").1);
    assert_eq!(summary("described"), ("Run the tests".to_owned(), true));
    assert_eq!(summary("command"), ("cargo test".to_owned(), false));
    assert_eq!(summary("read"), ("a.rs".to_owned(), false));
}

#[tokio::test]
async fn a_notice_and_a_failed_turn_say_what_happened() {
    let mut peer = Peer::open().await;
    let kind = |kind: &str, status: u32| json!({"kind":kind,"code":"","status":status,"retryAfterMs":null,"resetAt":null,"providerName":"p"});
    let end = |id: &str, more: Json| {
        let mut end = json!({"type":"turnEnd","id":id,"status":"failed","elapsedMs":4,"meta":{"at":1_797_922_592_507_i64}});
        end.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        end
    };
    peer.snapshot(json!([
        {"type":"statusRow","id":"notice","kind":"notice","meta":{"ext":{"text":"Opus unavailable","tone":"warn","code":"route-switched","params":{"from":"Opus","count":3}}}},
        {"type":"statusRow","id":"empty","kind":"notice","meta":{"ext":{"tone":"warn"}}},
        end("auth", json!({"detail":"Provider authentication failed.","errorDetails":"401 Incorrect API key provided.","errorKind":kind("auth", 401)})),
        end("busy", json!({"detail":"Provider is busy at capacity.","errorDetails":"529 overloaded","errorKind":kind("overloaded", 529)})),
        end("unknown", json!({"detail":"No first response within 30s.","errorDetails":"No first response within 30s."})),
        end("spent", json!({"detail":"Provider quota/rate limit hit.","errorDetails":"No applicable account has quota for this model.",
            "errorKind":{"kind":"quota_exhausted","code":"","status":0,"retryAfterMs":null,"resetAt":1_798_321_984_000_i64,"providerName":"OpenAI OAuth"}})),
        end("cyber", json!({"detail":"Blocked.","errorDetails":"This request has been flagged.","errorKind":{"kind":"policy","code":"cyber_policy","status":400}})),
        end("bio", json!({"detail":"Blocked.","errorDetails":"This request has been flagged.","errorKind":{"kind":"policy","code":"bio_policy","status":400}})),
        end("policy", json!({"detail":"Blocked.","errorDetails":"Blocked.","errorKind":{"kind":"policy","code":"content_filter","status":400}})),
        end("silent", json!({})),
        end("stopped", json!({"status":"cancelled","detail":"Stopped."})),
    ]))
    .await;
    let row = |id: &str| peer.model.row("t", id).unwrap();
    let Row::Notice { notice, .. } = row("notice").as_ref().clone() else { panic!("notice") };
    assert_eq!((notice.tone, notice.text.as_str(), notice.code.as_deref()), (Tone::Warning, "Opus unavailable", Some("route-switched")));
    assert_eq!(notice.params.into_iter().collect::<Vec<_>>(), [("from".to_owned(), "Opus".to_owned())]);
    assert!(peer.model.row("t", "empty").is_none(), "a notice without words is no row");
    let failure = |id: &str| match row(id).as_ref() {
        Row::TurnEnd { failure, .. } => failure.as_deref().map(|it| (it.summary.clone(), it.recovery.clone(), it.details.clone())),
        _ => panic!("turn end"),
    };
    let said = |summary: &str, recovery: &str, details: &str| Some((summary.to_owned(), recovery.to_owned(), details.to_owned()));
    assert_eq!(failure("auth"), said("Provider authentication failed.", "Check your sign-in or API key, then try again.", "401 Incorrect API key provided."));
    assert_eq!(failure("busy"), said("The provider is busy right now.", "Try again in a moment, or switch to another model.", ""));
    let refused = |id: &str| failure(id).map(|(summary, ..)| summary).unwrap();
    assert_eq!(refused("cyber"), "The provider took this for cybersecurity work and refused it.");
    assert_eq!(refused("bio"), "The provider took this for biology work and refused it.");
    assert_eq!(refused("policy"), "The provider refused this request under its safety policy.", "it says no more than that");
    assert_eq!(failure("unknown"), said("No first response within 30s.", "", ""));
    assert_eq!((failure("silent"), failure("stopped")), (None, None));
    let remedy = |id: &str| match row(id).as_ref() {
        Row::TurnEnd { failure: Some(failure), .. } => failure.remedy,
        _ => panic!("a failure"),
    };
    assert_eq!(["spent", "cyber", "policy", "auth", "unknown"].map(remedy), [Some(Remedy::Usage), Some(Remedy::Daybreak), None, None, None]);
}

#[tokio::test]
async fn a_call_that_auto_mode_denied_carries_its_verdict() {
    let mut peer = Peer::open().await;
    let verdict = json!({ "decision": "softDeny", "rule": "no pushes", "reason": "[Publishing] pushes to main" });
    let denied = json!({"type":"toolCall","id":"d","name":"shell","input":{"command":"git push"},
        "run":{"result":"Error: denied","isError":true,"toolMeta":{"code":"auto-mode","missing":[],"verdict":verdict}}});
    let other = json!({"type":"toolCall","id":"o","name":"shell","input":{"command":"ls"},"run":{"result":"x","toolMeta":{"code":"other","missing":[]}}});
    peer.snapshot(json!([denied, other])).await;
    let of = |id: &str| match peer.model.row("t", id).unwrap().as_ref() {
        Row::ToolCall { verdict, .. } => verdict.clone(),
        _ => panic!("a tool row"),
    };
    let read = of("d").expect("the verdict");
    assert_eq!((read.decision, read.reason.as_deref()), (mixdog_protocol::AutoModeDecision::SoftDeny, Some("[Publishing] pushes to main")));
    assert_eq!(of("o"), None);
}

#[tokio::test]
async fn a_command_that_a_list_forbids_carries_the_rule_and_the_message() {
    let mut peer = Peer::open().await;
    let call = |id: &str, meta: Value| {
        json!({"type":"toolCall","id":id,"name":"shell","input":{"command":"git push -f"},
            "run":{"result":"Error: this command is forbidden","isError":true,"toolMeta":meta}})
    };
    let told = call("told", json!({"code":"command-rule","missing":[],"rule":"git push --force","message":"Ask me."}));
    let bare = call("bare", json!({"code":"command-rule","missing":[],"rule":"dd"}));
    let other = call("other", json!({"code":"other","missing":[],"rule":"dd"}));
    peer.snapshot(json!([told, bare, other])).await;
    let of = |id: &str| match peer.model.row("t", id).unwrap().as_ref() {
        Row::ToolCall { card, verdict: None, .. } => card.forbidden.as_ref().map(|hit| (hit.rule.clone(), hit.message.clone())),
        _ => panic!("a tool row without a verdict"),
    };
    assert_eq!(of("told"), Some(("git push --force".into(), Some("Ask me.".into()))));
    assert_eq!((of("bare"), of("other")), (Some(("dd".into(), None)), None));
}

#[tokio::test]
async fn snapshots_streaming_completion_and_history_reset_share_unchanged_rows() {
    let mut peer = Peer::open().await;
    let tool = json!({"type":"toolCall","id":"c","name":"bash","input":{"command":"ls"},"run":{"result":"[exit code: 0]\nx"}});
    let first = peer.snapshot(json!([agent("z", "prior"), tool, agent("a", "he")])).await;
    assert_eq!(first.inserted, ["z", "c", "a"]);
    let rows = peer.model.rows("t");
    assert_eq!(rows.iter().map(|row| row.id()).collect::<Vec<_>>(), ["z", "c", "a"]);
    assert!(matches!(rows[1].as_ref(),Row::ToolCall { card, verdict:None, .. } if !card.label_text.is_empty() && !card.pending));
    peer.send("t", 2, "item/agentMessage/delta", json!({"itemId":"a","delta":"llo"}));
    let update = peer.change().await;
    assert_eq!(update, ChangeSet { thread_id: Some("t".into()), updated: vec!["a".into()], ..Default::default() });
    assert!(matches!(&*rows[2],Row::AgentMessage {text,..} if text=="he"));
    assert!(matches!(&*peer.model.row("t","a").unwrap(),Row::AgentMessage {text,..} if text=="hello"));
    for old in &rows[..2] {
        assert!(Arc::ptr_eq(old, &peer.model.row("t", old.id()).unwrap()));
    }
    peer.send("t", 3, "item/completed", json!({"item":agent("a","authoritative")}));
    assert_eq!(peer.change().await, update);
    assert!(matches!(&*peer.model.row("t","a").unwrap(),Row::AgentMessage {text,..} if text=="authoritative"));
    peer.send("t", 4, "thread/historyReset", json!({"fromItemId":"z"}));
    assert_eq!(peer.change().await.removed, ["c", "a"]);
    assert_eq!(peer.model.rows("t").len(), 1);
    assert_eq!(peer.client.store().thread("t").unwrap().state, Json::Null);
}

/// The core keeps the times of a loop in a status row, when its last work beside the turn ends between turns.
#[tokio::test]
async fn a_status_row_without_words_is_not_shown_and_keeps_its_place() {
    let mut peer = Peer::open().await;
    let done = |id: &str| json!({"type":"statusRow","id":id,"kind":"loopdone","meta":{"ext":{"loopStartedAt":1000,"loopSettledAt":4000,"loopTurnId":"1"}}});
    let said = json!({"type":"statusRow","id":"said","kind":"statusdone","meta":{"label":"Auto-clear complete"}});
    let first = peer.snapshot(json!([done("d0"), agent("a", "one"), said, done("d1"), agent("b", "two")])).await;
    let shown = |peer: &Peer| peer.model.rows("t").iter().map(|row| row.id().to_owned()).collect::<Vec<_>>();
    assert_eq!((first.inserted, shown(&peer)), (vec!["a".into(), "said".into(), "b".into()], vec!["a".to_owned(), "said".into(), "b".into()]));
    // One that comes while the session is open is told of as little.
    peer.send("t", 2, "item/completed", json!({"item":done("d2")}));
    peer.send("t", 3, "item/completed", json!({"item":agent("c", "three")}));
    assert_eq!(peer.change().await.inserted, ["c"]);
    // Going back to the message after it names it as the last row that stays.
    peer.send("t", 4, "thread/historyReset", json!({"fromItemId":"d2"}));
    assert_eq!(peer.change().await.removed, ["c"]);
    peer.send("t", 5, "thread/historyReset", json!({"fromItemId":"d1"}));
    assert_eq!(peer.change().await.removed, ["b"]);
    assert_eq!(shown(&peer), ["a", "said"]);
    peer.send("t", 6, "thread/historyReset", json!({"fromItemId":"d0"}));
    assert_eq!(peer.change().await.removed, ["a", "said"]);
}

#[tokio::test]
async fn reasoning_parts_are_independent_and_close_removes_the_lane_and_rows() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([])).await;
    peer.send("t", 2, "item/started", json!({"item":{"type":"reasoning","id":"r","summary":["one"]}}));
    assert_eq!(peer.change().await.inserted, ["r"]);
    peer.send("t", 3, "item/reasoning/textDelta", json!({"itemId":"r","delta":"body"}));
    peer.send("t", 4, "item/reasoning/summaryTextDelta", json!({"itemId":"r","index":1,"delta":"two"}));
    for _ in 0..2 {
        assert_eq!(peer.change().await.updated, ["r"]);
    }
    assert!(matches!(&*peer.model.row("t","r").unwrap(),Row::Reasoning{content,summary,..} if content==&["body"] && summary==&["one","two"]));
    let (closed, _) = tokio::join!(peer.model.close("t"), reply(&peer.conn, "thread/unsubscribe", json!({})));
    closed.unwrap();
    let change = peer.change().await;
    assert!(change.lanes_changed && peer.model.lanes().is_empty());
    assert_eq!(change.removed, ["r"]);
    assert!(peer.changes.try_recv().is_none());
}

#[tokio::test]
async fn restored_snapshot_replaces_instead_of_appending() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([agent("a", "old"), agent("b", "gone"), agent("c", "same")])).await;
    peer.conn.server_close(1006, "lost");
    peer.conn = handshake(&peer.net).await;
    for _ in 0..3 {
        let call = next(&peer.conn).await;
        let result = match call["method"].as_str().unwrap() {
            "app/subscribe" => json!({"subscription":subscription()}),
            "thread/resume" => {
                assert_eq!(call["params"]["resumeFrom"]["seq"], 1);
                json!({"subscription":subscription(),"thread":summary("Title")})
            }
            "thread/list" => json!({"data":[]}),
            other => panic!("unexpected {other}"),
        };
        peer.conn.server_send(&json!({"id":call["id"],"result":result}));
    }
    let reset = peer.snapshot(json!([agent("c", "same"), agent("a", "new"), agent("z", "last")])).await;
    assert_eq!(reset.inserted, ["z"]);
    assert_eq!(reset.updated, ["a"]);
    assert_eq!(reset.removed, ["b"]);
    assert_eq!(peer.model.rows("t").iter().map(|r| r.id()).collect::<Vec<_>>(), ["c", "a", "z"]);
}

#[tokio::test]
async fn a_message_has_every_name_it_was_sent_under() {
    let mut peer = Peer::open().await;
    let message = |id: &str, more: Json| {
        let mut item = json!({"type":"userMessage","id":id,"displayText":"hi","content":[],"countsForPromptHistory":true});
        item.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        item
    };
    let merged = json!({"clientSubmissionId":"one","details":{"submissionIds":["one","two"]}});
    peer.snapshot(json!([message("a", json!({"clientSubmissionId":"one"})), message("b", merged), message("c", json!({}))])).await;
    let names = |id: &str| match &*peer.model.row("t", id).unwrap() {
        Row::UserMessage { sent_as, .. } => sent_as.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!((names("a"), names("b"), names("c")), (vec!["one".to_owned()], vec!["one".to_owned(), "two".to_owned()], vec![]));
}

fn approval() -> Json {
    json!({"method":"item/tool/requestApproval","id":"req","params":{"threadId":"t","kind":"shell","tool":"bash","order":2,"requestedAt":1,"request":{"reason":"check"}}})
}

#[tokio::test]
async fn answers_keep_the_original_address_and_only_resolution_removes_the_card() {
    let mut peer = Peer::open().await;
    peer.conn.server_send(&approval());
    let change = peer.change().await;
    assert!(change.approvals_changed && change.lanes_changed);
    assert!(peer.model.lanes()[0].awaiting_approval);
    let id = peer.model.approvals()[0].id.clone();
    let decision = json!({"approved":false,"reason":"no"});
    peer.model.answer(&id, serde_json::from_value(decision.clone()).unwrap()).await.unwrap();
    assert_eq!(next(&peer.conn).await, json!({"id":"req","result":decision}));
    assert_eq!(peer.model.approvals().len(), 1);
    peer.conn.server_send(&json!({"method":"item/tool/requestUserInput","id":"ask","params":{"threadId":"child","surfaceThreadId":"t","order":1,"requestedAt":2,"questions":[{"question":"Which?"}]}}));
    assert!(peer.change().await.approvals_changed);
    assert!(matches!(&peer.model.approvals()[0].kind, ApprovalKind::Question(questions) if questions[0].question=="Which?"));
    peer.conn.server_send(&json!({"method":"serverRequest/resolved","params":{"threadId":"t","requestId":"req","resolution":{"kind":"cancelled","at":3}}}));
    assert!(peer.change().await.approvals_changed);
    let lane = &peer.model.lanes()[0];
    assert!(lane.awaiting_question && !lane.awaiting_approval);
    assert!(matches!(peer.model.answer(&id, serde_json::from_value(decision).unwrap()).await, Err(ClientError::StaleAttachment)));
}

#[tokio::test]
async fn held_requests_are_seeded_and_the_concrete_client_keeps_their_addresses() {
    let (_net, conn, client) = connect_mock().await;
    let mut events = client.events();
    conn.server_send(&approval());
    timeout(WAIT, events.recv()).await.unwrap().unwrap();
    let (model, _changes) = PresentationModel::new();
    model.attach_client(client.clone());
    let pending = model.approvals();
    assert!(pending[0].can_answer);
    reply(&conn, "app/subscribe", json!({"subscription":subscription()})).await;
    reply(&conn, "thread/list", json!({"data":[]})).await;
    model.answer(&pending[0].id, serde_json::from_value(json!({"approved":true})).unwrap()).await.unwrap();
    assert_eq!(next(&conn).await, json!({"id":"req","result":{"approved":true}}));
}

#[tokio::test]
async fn open_lanes_follow_list_and_app_events() {
    let mut peer = Peer::open().await;
    // The open thread is on the first page, so the rest of the list is not read: nobody answers a second call here.
    let page = json!({"data":[summary("Listed")],"nextCursor":"page-2"});
    let (listed, _) = tokio::join!(timeout(WAIT, peer.model.refresh_lanes()), reply(&peer.conn, "thread/list", page));
    listed.unwrap().unwrap();
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.lanes()[0].title, "Listed");
    peer.send("app", 1, "thread/started", json!({"thread":summary("Started")}));
    assert!(peer.change().await.lanes_changed);
    let mut updated = summary("Running");
    updated["status"] = json!({"type":"active","activeFlags":["waitingOnUserInput"]});
    peer.send("app", 2, "thread/summary/updated", json!({"thread":updated}));
    assert!(peer.change().await.lanes_changed);
    let lane = &peer.model.lanes()[0];
    assert!(lane.working && lane.awaiting_question && lane.title == "Running");
    peer.send("app", 3, "thread/archived", json!({"threadId":"t"}));
    assert!(peer.change().await.lanes_changed && peer.model.lanes().is_empty());
}

/// A conversation without a message is in no list, though it is still there: so the core tells of one whose only prompt was given back.
#[tokio::test]
async fn a_lane_says_when_it_went_because_nothing_is_left_in_it() {
    for (method, left) in [("thread/unlisted", true), ("thread/archived", false), ("thread/deleted", false)] {
        let mut peer = Peer::open().await;
        assert!(!peer.model.take_unlisted("t"), "it is open");
        peer.send("app", 1, method, json!({"threadId":"t"}));
        assert!(peer.change().await.lanes_changed && peer.model.lanes().is_empty());
        assert_eq!(peer.model.take_unlisted("t"), left, "{method}");
        assert!(!peer.model.take_unlisted("t"), "it is told once");
    }
}

#[tokio::test]
async fn overflow_still_wakes_the_reader_after_the_last_delta() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([agent("a", "")])).await;
    for seq in 2..=201 {
        peer.send("t", seq, "item/agentMessage/delta", json!({"itemId":"a","delta":"x"}));
    }
    timeout(WAIT, async {
        while peer.client.store().thread("t").unwrap().feed.seq != 201 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let change = peer.change().await;
    assert!(change.reset && change.updated.is_empty());
    assert!(peer.changes.try_recv().is_none());
    assert!(matches!(&*peer.model.row("t","a").unwrap(), Row::AgentMessage {text,..} if text.len()==200));
}

#[tokio::test]
async fn turn_review_requests_a_summary_and_parses_renames() {
    let peer = Peer::open().await;
    let files = json!({"files":[{"path":"new","oldPath":"old","status":"R","additions":2,"deletions":1,"state":"reverted"}]});
    let (result, params) =
        tokio::join!(peer.model.diff("t", DiffScope::Turn { checkpoint_id: Some("cp".into()) }), reply(&peer.conn, "review/diff/get", files));
    assert_eq!(params, json!({"scope":"turn","checkpointId":"cp","threadId":"t","summary":true}));
    let file = &result.unwrap()[0];
    assert_eq!(file.old_path.as_deref(), Some("old"));
    assert_eq!(file.state, Some(TurnEndChangeState::Reverted));
    assert!(!file.binary);
}

#[tokio::test]
async fn a_slow_list_does_not_delay_requests_or_overwrite_a_newer_app_event() {
    let (_net, conn, client) = connect_mock().await;
    let (model, mut changes) = PresentationModel::new();
    model.attach_client(client.clone());
    // Open while the app subscription is in flight, so this lane is part of the initial listing.
    let subscribe = next(&conn).await;
    assert_eq!(subscribe["method"], "app/subscribe");
    let (opened, _) = tokio::join!(model.open("t"), reply(&conn, "thread/resume", json!({"thread":summary("Title"),"subscription":subscription()})));
    opened.unwrap();
    assert!(changes.try_recv().unwrap().lanes_changed);
    conn.server_send(&json!({"id":subscribe["id"],"result":{"subscription":subscription()}}));
    let list = next(&conn).await;
    assert_eq!(list["method"], "thread/list");
    conn.server_send(&approval());
    assert!(timeout(WAIT, changes.recv()).await.unwrap().unwrap().approvals_changed);
    conn.server_send(&json!({"method":"thread/summary/updated","feed":{"id":"app","epoch":"e","seq":1},"params":{"thread":summary("Latest")}}));
    assert!(timeout(WAIT, changes.recv()).await.unwrap().unwrap().lanes_changed);
    let mut other = summary("Other");
    other["id"] = json!("u");
    conn.server_send(&json!({"id":list["id"],"result":{"data":[other],"nextCursor":"page-2"}}));
    assert_eq!(reply(&conn, "thread/list", json!({"data":[summary("Old")]})).await["cursor"], "page-2");
    assert_eq!(model.lanes()[0].title, "Latest");
    assert!(model.lanes()[0].awaiting_approval);
}

#[tokio::test]
async fn an_approval_lists_the_remember_scopes_it_offers_and_its_folder() {
    let mut peer = Peer::open().await;
    let mut request = approval();
    request["params"]["request"] = json!({"reason":"check","remember":["once","session","always","later"],"args":{"command":"ls","cwd":"/w"}});
    peer.conn.server_send(&request);
    assert!(peer.change().await.approvals_changed);
    let approval = &peer.model.approvals()[0];
    assert_eq!(approval.remember, [ApprovalRemember::Session, ApprovalRemember::Always]);
    assert_eq!(approval.folder.as_deref(), Some("/w"));
    assert_eq!(approval.target.as_deref(), Some("ls"));
}

/// The core names a target for what it asks about by itself, and not for what a hook asks about.
#[tokio::test]
async fn what_a_hook_asks_about_says_which_files_it_is() {
    let mut peer = Peer::open().await;
    let calls = [
        (json!({ "args": { "path": "notes.md" } }), Some("notes.md")),
        (json!({ "args": { "paths": ["a.apk", "", "dist/b.zip"] } }), Some("a.apk\ndist/b.zip")),
        (json!({ "args": { "path": "notes.md" }, "target": "/w/notes.md" }), Some("/w/notes.md")),
        (json!({ "args": { "paths": [] } }), None),
    ];
    for (index, (body, target)) in calls.into_iter().enumerate() {
        let mut request = approval();
        request["id"] = json!(format!("call-{index}"));
        request["params"]["order"] = json!(index);
        request["params"]["request"] = body;
        peer.conn.server_send(&request);
        assert!(peer.change().await.approvals_changed);
        let targets: Vec<_> = peer.model.approvals().into_iter().map(|approval| approval.target).collect();
        assert_eq!(targets.len(), index + 1);
        assert_eq!(targets[index].as_deref(), target);
    }
}

#[tokio::test]
async fn the_route_follows_the_snapshot_and_its_updates() {
    let mut peer = Peer::open().await;
    assert_eq!(peer.model.route("t"), None);
    let route = json!({"sessionProvider":"p","sessionModel":"m","provider":"p","model":"m","effort":"high","turnEffort":null});
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"state":{"route":route},"items":[]}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(
        peer.model.route("t"),
        Some(Route { provider: Some("p".into()), model: Some("m".into()), effort: Some("high".into()), parameters: Default::default() })
    );
    peer.send("t", 2, "thread/route/updated", json!({"threadId":"t","value":{"sessionProvider":"p","sessionModel":"m2","model":"m2","effort":null}}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.route("t"), Some(Route { provider: Some("p".into()), model: Some("m2".into()), effort: None, parameters: Default::default() }));
    let (closed, _) = tokio::join!(peer.model.close("t"), reply(&peer.conn, "thread/unsubscribe", json!({})));
    closed.unwrap();
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.route("t"), None);
}

#[tokio::test]
async fn what_a_running_turn_does_follows_its_live_state() {
    let mut peer = Peer::open().await;
    let runtime = |busy: bool, spinner: Value| json!({"threadId":"t","value":{"busy":busy,"spinner":spinner}});
    let spinner = |mode: &str, words: u64| json!({"active":true,"verb":"Baking","startedAt":5_000,"outputTokens":words,"mode":mode,"quiet":null});
    let state = json!({"runtime":{"busy":true,"spinner":spinner("requesting", 0)}});
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"state":state,"items":[]}));
    peer.change().await;
    let first = Activity { mode: "requesting".into(), since: 5_000, paused_since: None, quiet: false, retry: None, waits_for: None };
    assert_eq!(peer.model.activity("t"), Some(first.clone()));
    assert_eq!((first.worked_ms(65_000), first.worked_ms(4_000)), (60_000, 0));

    // The counts that move with every word change nothing here: the next change is the phase's.
    peer.send("t", 2, "thread/runtime/updated", runtime(true, spinner("requesting", 7)));
    peer.send("t", 3, "thread/runtime/updated", runtime(true, spinner("tool-use", 9)));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.activity("t").unwrap().mode, "tool-use");

    let mut waits = spinner("tool-use", 9);
    (waits["pausedMs"], waits["pausedSince"], waits["quiet"]) = (json!(2_000), json!(20_000), json!({"quietMs":30_000}));
    peer.send("t", 4, "thread/runtime/updated", runtime(true, waits));
    assert!(peer.change().await.lanes_changed);
    let waiting = peer.model.activity("t").unwrap();
    assert_eq!((waiting.worked_ms(99_000), waiting.quiet), (13_000, true), "neither the wait that is over nor the open one counts");

    let mut retry = spinner("reconnecting", 9);
    (retry["reasonClass"], retry["attempt"]) = (json!("overloaded"), json!(1));
    peer.send("t", 5, "thread/runtime/updated", runtime(true, retry.clone()));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.activity("t").unwrap().retry, None, "one blip is no news");
    retry["attempt"] = json!(2);
    peer.send("t", 6, "thread/runtime/updated", runtime(true, retry));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.activity("t").unwrap().retry.as_deref(), Some("overloaded"));

    for (seq, mode, reason, expected) in
        [(7, "local-model", "measurement", Some("measurement")), (8, "local-model", "load", Some("load")), (9, "requesting", "load", None)]
    {
        let mut stage = spinner(mode, 9);
        stage["waitsFor"] = json!(reason);
        peer.send("t", seq, "thread/runtime/updated", runtime(true, stage));
        assert!(peer.change().await.lanes_changed);
        assert_eq!(peer.model.activity("t").unwrap().waits_for.as_deref(), expected);
    }
    peer.send("t", 10, "thread/runtime/updated", runtime(false, Value::Null));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.activity("t"), None);
}

#[tokio::test]
async fn the_prompts_that_wait_follow_the_queue() {
    let mut peer = Peer::open().await;
    let entry = |id: &str, text: &str| json!({"id":id,"text":text,"mode":"prompt","priority":"next","device":"d","enqueuedAt":1});
    let queued = |id: &str, text: &str| Queued { id: id.into(), text: text.into() };
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"state":{"queued":[entry("a", "one")]},"items":[]}));
    peer.change().await;
    assert_eq!(peer.model.queued("t"), [queued("a", "one")]);
    peer.send("t", 2, "thread/queue/changed", json!({"threadId":"t","queued":[entry("a", "one"), entry("b", "two")]}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.queued("t"), [queued("a", "one"), queued("b", "two")]);
    let mut named = entry("b", "two");
    named["clientSubmissionId"] = json!("desktop-1");
    peer.send("t", 3, "thread/queue/changed", json!({"threadId":"t","queued":[named]}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.queued("t"), [queued("desktop-1", "two")], "by the name its sender gave it");
    peer.send("t", 4, "thread/queue/changed", json!({"threadId":"t","queued":[]}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.queued("t"), []);
}

#[tokio::test]
async fn an_undo_is_followed_until_the_next_turn_and_a_message_says_where_it_stands() {
    let mut peer = Peer::open().await;
    let undo = |phase: &str| json!({"opId":"o1","position":"h1:0:u1","mode":"conversationOnly","phase":phase,"startedAt":1});
    let asked =
        json!({"type":"userMessage","id":"u1","content":[],"displayText":"hello","countsForPromptHistory":true,"meta":{"ext":{"historyPosition":"h1:0:u1"}}});
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"state":{"pendingUndo":undo("stopping")},"items":[asked]}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.undo("t").unwrap().phase, PendingUndoPhase::Stopping);
    let row = peer.model.row("t", "u1").unwrap();
    assert!(matches!(row.as_ref(), Row::UserMessage { position: Some(position), .. } if position == "h1:0:u1"), "{row:?}");

    let mut done = undo("installing");
    done["receipt"] = json!({"outcome":{"kind":"committed"},"removedTurns":1,"removedMessages":2});
    peer.send("t", 2, "thread/pendingUndo/updated", json!({"threadId":"t","value":done}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.undo("t").unwrap().receipt.as_ref().unwrap().removed_turns, 1);
    peer.send("t", 3, "thread/pendingUndo/updated", json!({"threadId":"t","value":null}));
    assert!(peer.change().await.lanes_changed);
    assert!(peer.model.undo("t").is_none());
}

#[tokio::test]
async fn every_prompt_the_core_gives_back_is_told_once() {
    let mut peer = Peer::open().await;
    let restore = |id: &str, text: &str| json!({"id":format!("restore-1-{id}"),"ids":[id],"text":text,"device":"Coy","at":1});
    let back = |id: &str, text: &str| HandedBack { id: format!("restore-1-{id}"), ids: vec![id.into()], text: text.into(), device: "Coy".into() };
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"state":{"promptRestore":restore("a", "one")},"items":[]}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.take_handed_back("t"), [back("a", "one")]);
    assert_eq!(peer.model.take_handed_back("t"), []);
    // The thread holds the last one alone: both are here still when the window asks late.
    peer.send("t", 2, "thread/promptRestore", json!({"threadId":"t","value":restore("b", "two")}));
    peer.send("t", 3, "thread/promptRestore", json!({"threadId":"t","value":restore("c", "three")}));
    assert!(peer.change().await.lanes_changed);
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.take_handed_back("t"), [back("b", "two"), back("c", "three")]);
}

#[tokio::test]
async fn a_rewritten_context_has_an_estimate_until_the_provider_counts_it() {
    let mut peer = Peer::open().await;
    let mut context = json!({"displayContextWindow":128_000,"contextEstimate":{"tokens":33_171},"stats":{"currentContextTokens":null}});
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"state":{"context":context},"items":[]}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.context("t").map(|it| (it.used, it.percent(), it.estimated)), Some((33_171, 26, true)));
    context["stats"]["currentContextTokens"] = json!(32_206);
    peer.send("t", 2, "thread/context/updated", json!({"threadId":"t","value":context}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.context("t").map(|it| (it.used, it.estimated)), Some((32_206, false)));
    let cleared = json!({"displayContextWindow":128_000,"contextEstimate":{"tokens":0},"stats":{"currentEstimatedContextTokens":33_171}});
    peer.send("t", 3, "thread/context/updated", json!({"threadId":"t","value":cleared}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.context("t").map(|it| (it.used, it.percent(), it.estimated)), Some((0, 0, true)));
}

#[tokio::test]
async fn an_open_session_says_how_full_its_context_is_and_that_it_is_compacted() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([])).await;
    let context = |counted: Json| {
        let stats = json!({"currentContextTokens":counted,"currentEstimatedContextTokens":13_502});
        json!({"threadId":"t","value":{"displayContextWindow":128_000,"contextWindow":null,"stats":stats}})
    };
    assert_eq!(peer.model.context("t"), None, "nothing was said yet");
    peer.send("t", 2, "thread/context/updated", context(Json::Null));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.context("t").map(|it| (it.used, it.window, it.percent())), Some((13_502, 128_000, 11)));
    peer.send("t", 3, "thread/context/updated", context(json!(64_000)));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.context("t").map(|it| it.percent()), Some(50), "the provider's own count comes first");
    let use_of = peer.model.context("t").unwrap();
    assert_eq!([64_001, 64_000].map(|size| use_of.exceeds(size)), [false, true]);
    let part = coy_presentation::ContextUse { used: 95_000, estimated: false, window: 190_000, size: 200_000 };
    assert_eq!([100_001, 100_000].map(|size| part.exceeds(size)), [false, true], "of 100k, too, the model keeps a twentieth to itself");

    // The person's own compaction is no turn, and it is shown like the one inside a turn.
    let runtime = |status: Json| json!({"threadId":"t","value":{"busy":false,"spinner":null,"commandBusy":true,"commandStatus":status}});
    peer.send("t", 4, "thread/runtime/updated", runtime(json!({"active":true,"mode":"compacting","verb":"Compacting conversation","startedAt":7})));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.activity("t").map(|it| (it.mode, it.since)), Some(("compacting".to_owned(), 7)));
    peer.send("t", 5, "thread/runtime/updated", runtime(Json::Null));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.activity("t"), None);
}

/// The core takes another size with the next turn, and says at once which one that will be.
#[tokio::test]
async fn an_open_session_says_which_size_of_the_context_it_goes_on_with() {
    let mut peer = Peer::open().await;
    let route = |window: Json| json!({"provider":"p","model":"m","selectedContextWindow":window});
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"state":{"route":route(json!(500_000))},"items":[]}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.chosen_window("t"), Some(500_000));
    peer.send("t", 2, "thread/route/updated", json!({"threadId":"t","value":route(json!(1_000_000))}));
    assert!(peer.change().await.lanes_changed, "though its provider and its model are the same");
    assert_eq!(peer.model.chosen_window("t"), Some(1_000_000));
    peer.send("t", 3, "thread/route/updated", json!({"threadId":"t","value":route(Json::Null)}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.chosen_window("t"), None);
}

#[tokio::test]
async fn an_open_session_tells_its_goal_until_it_is_put_away() {
    let goal = |status: &str| json!({"id":"g","objective":"All tests pass","status":status,"turnCount":2,"timeLimitMs":0,"timeUsedMs":4_000});
    let mut peer = Peer::open().await;
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"items":[],"state":{"goal":goal("active")}}));
    assert!(peer.change().await.lanes_changed);
    let held = peer.model.goal("t").unwrap();
    assert_eq!((held.words.as_str(), held.state, held.turns), ("All tests pass", GoalState::Active, 2));

    peer.send("t", 2, "thread/goal/updated", json!({"threadId":"t","value":goal("complete")}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.goal("t").map(|goal| goal.state), Some(GoalState::Reached));
    peer.send("t", 3, "thread/goal/cleared", json!({"threadId":"t"}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.goal("t"), None);
}

#[tokio::test]
async fn an_open_session_says_how_far_it_is_with_its_steps_and_what_changes_nothing_draws_nothing() {
    let steps = |first: &str, second: &str| json!({"phases":[{"name":"Tasks","tasks":[{"content":"a","status":first},{"content":"b","status":second}]}]});
    let worker = |stage: &str, done: u64| json!({"agentWorkers":[{"tag":"i18n","agent":"worker","status":"running","worker_stage":stage,"todo":{"completed":done,"total":3,"current":"c"}}]});
    let mut peer = Peer::open().await;
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"items":[],"state":{"todo":steps("in_progress", "pending")}}));
    assert!(peer.change().await.lanes_changed);
    let told = |peer: &Peer| peer.model.steps("t").map(|steps| (steps.list.count(), steps.agents.len(), steps.pace));
    let count = |done| StepCount { done, of: 2 };
    assert_eq!(told(&peer), Some((count(0), 0, Pace::Stopped)), "no turn runs");
    peer.send("t", 2, "thread/status/changed", json!({"threadId":"t","status":{"type":"active","activeFlags":[]}}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(told(&peer), Some((count(0), 0, Pace::GoesOn)));
    peer.send("t", 3, "thread/todo/updated", json!({"threadId":"t","value":steps("completed", "in_progress")}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(told(&peer), Some((count(1), 0, Pace::GoesOn)));
    peer.send("t", 4, "thread/agents/updated", json!({"threadId":"t","value":worker("requesting", 0)}));
    assert!(peer.change().await.lanes_changed);
    // The same list again, and an agent that does something else at the same step.
    peer.send("t", 5, "thread/todo/updated", json!({"threadId":"t","value":steps("completed", "in_progress")}));
    peer.send("t", 6, "thread/agents/updated", json!({"threadId":"t","value":worker("streaming", 0)}));
    peer.send("t", 7, "thread/status/changed", json!({"threadId":"t","status":{"type":"idle"}}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(told(&peer), Some((count(1), 1, Pace::GoesOn)), "the turn has ended, and its agent works on");
    assert!(peer.changes.try_recv().is_none());
    peer.send("t", 8, "thread/agents/updated", json!({"threadId":"t","value":{"agentWorkers":[]}}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(told(&peer), Some((count(1), 0, Pace::Stopped)));
    peer.send("t", 9, "thread/todo/updated", json!({"threadId":"t","value":steps("completed", "completed")}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(told(&peer), Some((count(2), 0, Pace::Finished)));
    // As the core tells it with the next prompt.
    peer.send("t", 10, "thread/todo/updated", json!({"threadId":"t","value":null}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(told(&peer), None);
}

#[tokio::test]
async fn an_open_session_says_until_when_its_cache_holds() {
    let mut peer = Peer::open().await;
    let live =
        json!({"state":"live","expiresAt":9_000,"ttlMs":5_000,"touchedAt":4_000,"proof":"usage","keep":{"actsAt":8_000,"action":"refresh","done":1,"most":19}});
    // Also before the first figures of how full the context is.
    let snapshot = json!({"thread":summary("Title"),"items":[],"state":{"context":{"cache":live}}});
    peer.send("t", 1, "thread/snapshot", snapshot);
    assert!(peer.change().await.lanes_changed);
    let cache = peer.model.cache("t").unwrap();
    assert_eq!((cache.expires_at, cache.keep.and_then(|keep| keep.acts_at)), (Some(9_000), Some(8_000)));
    assert_eq!(peer.model.context("t"), None);
    let mut seq = 1;
    for (cache, known) in [
        (json!({"state":"gone","ttlMs":5_000,"touchedAt":4_000,"proof":"usage","goneWhy":"model"}), true),
        (json!({"state":"none","proof":"declared"}), false),
        (json!({"state":"unknown","touchedAt":4_000,"proof":"declared"}), true),
        (json!({"state":"what a newer core says","proof":"usage"}), false),
        (json!({"state":"unknown","touchedAt":4_000,"proof":"declared"}), true),
        (Json::Null, false),
    ] {
        seq += 1;
        peer.send("t", seq, "thread/context/updated", json!({"threadId":"t","value":{"cache":cache}}));
        assert!(peer.change().await.lanes_changed);
        assert_eq!(peer.model.cache("t").is_some(), known, "{cache}");
    }
}

#[tokio::test]
async fn clearing_context_keeps_the_transcript_and_marks_its_previous_size() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([agent("a", "hello")])).await;
    let marker = json!({"type":"contextCleared","id":"c","tokensBefore":38_413,"meta":{"at":7000}});
    peer.send("t", 2, "item/completed", json!({"threadId":"t","item":marker}));
    assert_eq!(peer.change().await.inserted, ["c"]);
    let rows = peer.model.rows("t");
    assert_eq!(rows.iter().map(|row| row.id()).collect::<Vec<_>>(), ["a", "c"]);
    assert!(matches!(rows[1].as_ref(), Row::ContextCleared { tokens_before: 38_413, meta } if meta.at == Some(7000)));
}

#[tokio::test]
async fn the_heads_edit_of_its_context_is_one_row_from_its_start_to_its_undo() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([agent("a", "hello")])).await;
    let edit = |state: &str, entries: Json| json!({"threadId":"t","item":{"type":"contextEdit","id":"e","tokensBefore":38_413,"tokensAfter":246,"state":state,"entries":entries,"meta":{}}});
    peer.send("t", 2, "item/started", edit("running", json!([])));
    assert_eq!(peer.change().await.inserted, ["e"]);
    let parts = json!([
        {"id":"x","kind":"result","title":"read \"small.txt\"","tokens":20},
        {"id":"y","kind":"result","title":"read \"large.txt\"","tokens":9_000,"note":"nothing in it"},
    ]);
    for (seq, state) in [(3, "done"), (4, "undone")] {
        peer.send("t", seq, "item/completed", edit(state, parts.clone()));
        assert_eq!(peer.change().await.updated, ["e"]);
        let rows = peer.model.rows("t");
        let Row::ContextEdit { edit, .. } = rows[1].as_ref() else { panic!("{:?}", rows[1]) };
        assert_eq!(json!(edit.state), json!(state));
        assert_eq!(edit.parts.iter().map(|part| part.about.as_str()).collect::<Vec<_>>(), ["large.txt", "small.txt"]);
    }
}

#[tokio::test]
async fn an_open_session_says_that_its_record_is_damaged_until_it_is_whole_again() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([])).await;
    assert_eq!(peer.model.damage("t"), None);
    let state = json!({"damage":{"repairable":true,"keptUntil":1_700_000_000_000_i64}});
    peer.send("t", 2, "thread/snapshot", json!({"thread":summary("Title"),"items":[],"state":state}));
    assert!(peer.change().await.lanes_changed);
    let damage = peer.model.damage("t").unwrap();
    assert_eq!((damage.repairable, damage.kept_until), (true, Some(1_700_000_000_000)));
    peer.send("t", 3, "thread/damage/updated", json!({"threadId":"t","value":null}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.damage("t"), None);
    peer.send("t", 4, "thread/damage/updated", json!({"threadId":"t","value":{"repairable":false,"keptUntil":null}}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.damage("t").map(|damage| damage.repairable), Some(false));
}

#[tokio::test]
async fn an_open_session_says_whether_ultracode_is_on_and_one_without_the_switch_says_nothing() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([])).await;
    assert_eq!(peer.model.ultracode("t"), None, "a sub-agent's session cannot have it");
    let stands = |on: bool| json!({"thread":summary("Title"),"items":[],"state":{"ultracode":on}});
    peer.send("t", 2, "thread/snapshot", stands(false));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.ultracode("t"), Some(false));
    // The word in a message turned it on.
    peer.send("t", 3, "thread/ultracode/updated", json!({"threadId":"t","value":true}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.ultracode("t"), Some(true));
    peer.send("t", 4, "thread/ultracode/updated", json!({"threadId":"t","value":true}));
    peer.send("t", 5, "thread/ultracode/updated", json!({"threadId":"t","value":false}));
    assert!(peer.change().await.lanes_changed);
    assert_eq!(peer.model.ultracode("t"), Some(false), "what changes nothing is no change");
}

/// The calls and cards of work beside the turn, as a core sends them.
mod work {
    use super::*;

    pub const SPAWNED: &str =
        "agent task: task_1\nstatus: running\ntype: spawn\ntarget: settings-page\nnotification: completion will be delivered automatically.";
    pub const BEGUN: &str =
        "background task\ntask_id: task-2\nlabel: cargo build\nstatus: running\nstarted: 2026-12-22T22:49:01.533Z\nstarted in the background; still running.";

    pub fn call(id: &str, tool: &str, input: Json, result: &str, at: i64) -> Json {
        let mut run = json!({"startedAt":at,"count":1,"completedCount":0,"live":true});
        if !result.is_empty() {
            (run["result"], run["completedAt"], run["completedCount"]) = (json!(result), json!(at + 30), json!(1));
        }
        json!({"type":"toolCall","id":id,"name":tool,"input":input,"run":run})
    }

    pub fn spawn(result: &str) -> Json {
        let input = json!({"action":"spawn","agent":"front-worker","tag":"settings-page","prompt":"# Draw the page again\n\nKeep the **spacing**."});
        call("spawn", "agent", input, result, 1_000)
    }

    pub fn told(id: &str, surface: &str, task: &str, status: &str, result: &str, more: Json) -> Json {
        let mut input = json!({"type":"result","status":status,"task_id":task,"surface":surface});
        input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"type":"toolCall","id":id,"name":surface,"input":input,"run":{"result":result,"isError":status == "failed","startedAt":9_000,"completedAt":9_000,"count":1,"completedCount":1}})
    }

    pub fn agents(status: &str, more: Json) -> Json {
        let mut job = json!({"task_id":"task_1","type":"spawn","status":status,"tag":"settings-page","sessionId":"sess_9","agent":"front-worker",
            "startedAt":"1970-01-01T00:00:01.000Z","finishedAt":null,"error":null,"worker_stage":"requesting"});
        job.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({"agentWorkers":[],"agentJobs":[job],"agentScope":{"sessionId":"t"}})
    }
}

impl Peer {
    fn card(&self, id: &str) -> Box<ToolCard> {
        match self.model.row("t", id).as_deref() {
            Some(Row::ToolCall { card, .. }) => card.clone(),
            other => panic!("{id}: {other:?}"),
        }
    }

    fn job(&self, id: &str) -> Job {
        *self.card(id).job.expect("work beside the turn")
    }
}

#[tokio::test]
async fn an_agents_card_follows_its_work_from_the_call_to_the_answer() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([])).await;
    peer.send("t", 2, "item/started", json!({"item":work::spawn("")}));
    assert_eq!(peer.change().await.inserted, ["spawn"]);
    let card = peer.card("spawn");
    assert_eq!((card.summary_text.as_str(), card.summary_is_prose), ("Draw the page again Keep the spacing.", true));
    assert_eq!(peer.job("spawn").state, Some(JobState::Running));

    // The agent has a session before the call has its answer, and the answer names the job.
    peer.send("t", 3, "item/completed", json!({"item":work::spawn(work::SPAWNED)}));
    assert_eq!(peer.change().await.updated, ["spawn"]);
    peer.send("t", 4, "thread/agents/updated", json!({"threadId":"t","value":work::agents("running", json!({}))}));
    assert_eq!(peer.change().await.updated, ["spawn"]);
    let job = peer.job("spawn");
    let agent = Agent { name: "Front Worker".into(), tag: "settings-page".into(), session: Some("sess_9".into()) };
    assert_eq!((job.id.as_str(), job.state, job.agent.clone()), ("task_1", Some(JobState::Running), Some(agent.clone())));
    assert_eq!(job.elapsed_ms(4_000), Some(3_000));

    // A step of the agent changes nothing that the card shows: the next change is the approval it waits for.
    peer.send("t", 5, "thread/agents/updated", json!({"threadId":"t","value":work::agents("running", json!({"worker_stage":"tool_running"}))}));
    peer.send("t", 6, "thread/agents/updated", json!({"threadId":"t","value":work::agents("running", json!({"awaitingUser":"approval"}))}));
    assert_eq!(peer.change().await.updated, ["spawn"]);
    assert!(peer.job("spawn").waits);

    // Its model has nothing left, and the core names the one that it goes on with while it works.
    assert_eq!(peer.job("spawn").fallback, None);
    let hopped = json!({"model":"own","fallback":{"provider":"openai-oauth","model":"astra"}});
    peer.send("t", 7, "thread/agents/updated", json!({"threadId":"t","value":work::agents("running", hopped)}));
    assert_eq!(peer.change().await.updated, ["spawn"]);

    let over = json!({"finishedAt":"1970-01-01T00:00:06.500Z"});
    peer.send("t", 8, "thread/agents/updated", json!({"threadId":"t","value":work::agents("completed", over)}));
    peer.change().await;
    let job = peer.job("spawn");
    assert_eq!((job.state, job.waits, job.elapsed_ms(99_000)), (Some(JobState::Done), false, Some(5_500)));

    peer.send("t", 9, "item/completed", json!({"item":work::told("report", "agent", "task_1", "completed", "Done.\n\n- one", json!({"tag":"settings-page"}))}));
    assert_eq!(peer.change().await.inserted, ["report"]);
    let (card, job) = (peer.card("report"), peer.job("report"));
    assert_eq!((card.summary_text.as_str(), card.displayed_result_body_text.as_str()), ("Done. one", "Done.\n\n- one"));
    assert_eq!((job.report, job.elapsed_ms(0), job.agent), (true, Some(5_500), Some(agent)), "the report knows whose it is and how long it took");
    assert_eq!((job.fallback.as_deref(), peer.job("spawn").fallback.as_deref()), (Some("astra"), Some("astra")), "and what answered");
}

/// The lead closes an agent and gives its tag to a new one, which the core says the session of a moment later.
#[tokio::test]
async fn a_tag_used_again_does_not_lead_to_the_session_of_the_agent_before() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([])).await;
    let session = |peer: &Peer, id: &str| peer.job(id).agent.unwrap().session;
    let (first, second) = (Some("sess_9".to_owned()), Some("sess_10".to_owned()));
    peer.send("t", 2, "item/completed", json!({"item":work::spawn(work::SPAWNED)}));
    peer.change().await;
    peer.send("t", 3, "thread/agents/updated", json!({"threadId":"t","value":work::agents("completed", json!({}))}));
    peer.change().await;
    assert_eq!(session(&peer, "spawn"), first);

    let again = |result: &str| {
        let input = json!({"action":"spawn","agent":"front-worker","tag":"settings-page","prompt":"Start anew"});
        work::call("again", "agent", input, result, 10_000)
    };
    peer.send("t", 4, "item/started", json!({"item":again("")}));
    peer.change().await;
    assert_eq!(session(&peer, "again"), None);
    peer.send("t", 5, "item/completed", json!({"item":again("agent task: task_5\nstatus: running\ntype: spawn\ntarget: settings-page")}));
    peer.change().await;
    let listed = |more: Json| {
        let mut value = work::agents("completed", json!({}));
        let mut job = work::agents("running", json!({"task_id":"task_5"}))["agentJobs"][0].clone();
        job.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        value["agentJobs"].as_array_mut().unwrap().push(job);
        json!({"threadId":"t","value":value})
    };
    peer.send("t", 6, "thread/agents/updated", listed(json!({"sessionId":null,"awaitingUser":"approval"})));
    peer.change().await;
    assert_eq!(session(&peer, "again"), None, "listed, and without a session yet");
    peer.send("t", 7, "thread/agents/updated", listed(json!({"sessionId":"sess_10"})));
    peer.change().await;
    assert_eq!((session(&peer, "spawn"), session(&peer, "again")), (first.clone(), second.clone()));

    // A message goes to the agent that has the tag now, and one that names its session is believed before the tag.
    let message =
        |id: &str, result: &str| json!({"item":work::call(id, "agent", json!({"action":"send","tag":"settings-page","message":"And this"}), result, 20_000)});
    peer.send("t", 8, "item/completed", message("send", ""));
    peer.change().await;
    assert_eq!((session(&peer, "send"), peer.job("send").guessed), (second, true));
    peer.send("t", 9, "item/completed", message("send", "agent message queued\ntarget: settings-page sess_9"));
    peer.change().await;
    assert_eq!((session(&peer, "send"), peer.job("send").guessed), (first, false));

    let refused = "Error: agent spawn: tag \"settings-page\" is in use by agent \"worker\" in \"/work\"; use another tag";
    let mut call = work::call("refused", "agent", json!({"action":"spawn","agent":"worker","tag":"settings-page","prompt":"Go"}), refused, 30_000);
    call["run"]["isError"] = json!(true);
    peer.send("t", 10, "item/completed", json!({"item":call}));
    peer.change().await;
    assert_eq!((session(&peer, "refused"), peer.job("refused").state), (None, Some(JobState::Failed)));
    assert_eq!(peer.card("refused").displayed_result_body_text, refused, "why it was refused can be read in full");
}

#[tokio::test]
async fn work_of_a_session_that_is_opened_again_is_joined_from_its_cards() {
    let mut peer = Peer::open().await;
    let nameless = json!({"action":"spawn","agent":"reviewer","prompt":"Read the change"});
    let failed = json!({"tag":"spawn","error":"agent spawn: agent \"reviewer\" is turned off"});
    peer.snapshot(json!([
        work::spawn(work::SPAWNED),
        work::call("off", "agent", nameless, "agent task: task_3\nstatus: running\ntype: spawn", 2_000),
        work::call("send", "agent", json!({"action":"send","tag":"settings-page","message":"One more thing"}), "agent task: task_4\nstatus: running", 3_000),
        work::call(
            "queued",
            "agent",
            json!({"action":"send","tag":"settings-page","message":"And this"}),
            "agent message queued\ntarget: settings-page sess_9",
            4_000
        ),
        work::call("status", "agent", json!({"action":"list"}), "agents: 1", 5_000),
        work::told("report", "agent", "task_1", "completed", "Done.", json!({"tag":"settings-page"})),
        work::told("refused", "agent", "task_3", "failed", "agent spawn: agent \"reviewer\" is turned off", failed),
        work::call("asking", "agent", json!({"action":"spawn","agent":"worker","prompt":"Go"}), "", 6_000),
    ]))
    .await;
    let job = peer.job("spawn");
    assert_eq!((job.state, job.elapsed_ms(99_000)), (Some(JobState::Done), Some(8_000)));
    // The core that runs now does not list it, and no card says how it ended.
    assert_eq!(peer.job("send").state, None);
    assert_eq!(peer.job("asking").state, Some(JobState::Running), "a call on its way has no job yet that could be lost");
    let sent = peer.job("send").agent.unwrap();
    assert_eq!((sent.name.as_str(), sent.session.as_deref()), ("Front Worker", Some("sess_9")), "one tag is one agent in one session");
    assert_eq!((peer.job("queued").state, peer.card("status").job), (None, None));
    let refused = peer.job("refused");
    assert_eq!((refused.state, refused.agent.unwrap()), (Some(JobState::Failed), Agent { name: "Reviewer".into(), ..Agent::default() }));
    assert!(refused.failure.unwrap().summary.contains("is turned off"));
    assert_eq!(peer.card("refused").summary_text, "", "the failure is told in short beside the name");
    assert!(peer.card("refused").displayed_result_body_text.contains("is turned off"), "and in full in the opened card");
    assert_eq!(peer.job("off").failure.map(|it| it.summary), Some("agent spawn: agent \"reviewer\" is turned off".into()));
}

#[tokio::test]
async fn a_command_in_the_background_says_when_it_has_ended() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([])).await;
    let listed = |jobs: Json, finished: Json| json!({"threadId":"t","value":{"count":1,"jobs":jobs,"finished":finished}});
    let command = "cd app\r\n\tcargo build\n";
    peer.send("t", 2, "item/completed", json!({"item":work::call("build", "shell", json!({"command":command,"background":true}), work::BEGUN, 1_000)}));
    peer.change().await;
    assert_eq!((peer.job("build").state, peer.job("build").agent), (Some(JobState::Running), None));
    assert_eq!(peer.card("build").displayed_result_body_text, "", "where its log lies is for the model");
    let ended = json!({"taskId":"task-2","command":command,"startedAt":1_000,"status":"completed","exitCode":0,"finishedAt":5_000});
    peer.send("t", 3, "thread/shellJobs/updated", listed(json!([]), json!([ended])));
    assert_eq!(peer.change().await.updated, ["build"]);
    let job = peer.job("build");
    assert_eq!((job.state, job.exit, job.elapsed_ms(9_000)), (Some(JobState::Done), Some(0), Some(4_000)));
    peer.send(
        "t",
        4,
        "item/completed",
        json!({"item":work::told("output", "shell", "task-2", "completed", "exit code: 0, duration: 4.0s\n[stdout]\nbuilt", json!({}))}),
    );
    peer.change().await;
    assert_eq!(peer.card("build").summary_text, "cd app cargo build");
    assert_eq!(peer.card("output").summary_text, "cd app cargo build", "the output names its command, in one line too");
    assert_eq!(peer.job("output").exit, Some(0));
    // The same without the state: a session that is opened again.
    let output = work::told("output", "shell", "task-2", "failed", "exit code: 2, duration: 4.0s\n[stderr]\nno", json!({}));
    peer.send(
        "t",
        5,
        "thread/snapshot",
        json!({"thread":summary("Title"),"items":[work::call("build", "shell", json!({"command":"cargo build"}), work::BEGUN, 1_000), output]}),
    );
    peer.change().await;
    let job = peer.job("build");
    assert_eq!((job.state, job.exit, job.elapsed_ms(99_000)), (Some(JobState::Failed), Some(2), Some(8_000)));
}

/// The two kinds of items that the protocol has for this work and no core sends: they get the same card.
#[tokio::test]
async fn an_agents_work_as_an_item_of_its_own_is_the_same_card() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([
        {"type":"subAgentActivity","id":"a","agent":"worker","threadId":"sess_1","meta":{"status":"inProgress","label":"Reads the code"}},
        {"type":"agentJob","id":"b","tag":"docs","taskId":"task_7","meta":{"status":"completed"}},
    ]))
    .await;
    assert_eq!(peer.card("a").summary_text, "Reads the code");
    assert_eq!(peer.job("a").agent.unwrap(), Agent { name: "Worker".into(), tag: String::new(), session: Some("sess_1".into()) });
    assert_eq!((peer.job("b").state, peer.job("b").agent.unwrap().tag), (Some(JobState::Done), "docs".into()));
}

fn run(state: &str, agent: &str) -> Json {
    let running = u32::from(agent == "running");
    json!({
        "id":"ultra_1", "name":"review", "description":"Review files", "state":state, "startedAt":1000, "outputTokens":0, "log":[],
        "phases":[{"title":"Read", "agents":[{"index":0, "label":"a.rs", "state":agent, "sessionId":"sess_a"}]}],
        "agents":{"queued":0, "running":running, "done":1 - running, "failed":0, "kept":0},
    })
}

#[tokio::test]
async fn a_run_is_joined_to_the_call_that_started_it_and_keeps_the_session_working() {
    let mut peer = Peer::open().await;
    let meta = json!({"code":"ultracode", "missing":[], "runId":"ultra_1"});
    let call = |id: &str, action: &str| json!({"type":"toolCall", "id":id, "name":"ultracode", "input":{"action":action}, "meta":{"status":"completed"}, "run":{"toolMeta":meta, "result":"Started run ultra_1 (\"review\")."}});
    peer.snapshot(json!([agent("a", "I start a run."), call("c", "run"), call("s", "status")])).await;
    let held = |peer: &Peer, id: &str| peer.model.row("t", id).unwrap().run().unwrap().clone();
    assert_eq!((held(&peer, "c").name(), held(&peer, "c").part, held(&peer, "c").run), ("review", RunPart::Begun, None));
    assert!(!peer.model.lanes()[0].working);

    let (listed, params) = tokio::join!(peer.model.list_runs("t"), reply(&peer.conn, "ultracode/list", json!({"runs":[run("running", "queued")]})));
    listed.unwrap();
    assert_eq!(params, json!({"threadId":"t"}));
    let change = peer.change().await;
    assert!(change.runs_changed && change.lanes_changed, "the session works from now on");
    assert_eq!((change.updated, change.reset), (vec!["c".to_owned(), "s".to_owned()], false));
    assert!(peer.model.lanes()[0].working, "no turn runs, and the run does");
    assert_eq!(peer.model.run_of("sess_a").map(|(thread, run)| (thread, run.id.clone())), Some(("t".into(), "ultra_1".into())));
    assert!(peer.model.run_of("sess_b").is_none());

    let still = peer.model.row("t", "a").unwrap();
    peer.send("t", 2, "ultracode/run/updated", json!({"threadId":"t", "run":run("running", "running")}));
    let change = peer.change().await;
    assert!(change.runs_changed && !change.lanes_changed, "one step of many");
    assert_eq!(change.updated, ["c"], "nothing but the run's own card is drawn anew");
    assert!(Arc::ptr_eq(&still, &peer.model.row("t", "a").unwrap()));

    peer.send("t", 3, "ultracode/run/updated", json!({"threadId":"t", "run":run("done", "done")}));
    let change = peer.change().await;
    assert!(change.runs_changed && change.lanes_changed && !peer.model.lanes()[0].working);
    assert_eq!(peer.model.runs("t")[0].state, RunState::Done);
    let message = json!({"type":"toolCall", "id":"e", "name":"task", "input":{"type":"result", "status":"completed", "task_id":"ultra_1", "surface":"ultracode"}, "run":{"result":"[]"}});
    peer.send("t", 4, "item/completed", json!({"item":message}));
    peer.change().await;
    let ended = held(&peer, "e");
    assert_eq!((ended.part, ended.name()), (RunPart::Ended(RunState::Done), "review"));
    assert!(peer.model.row("t", "e").unwrap().job().is_none(), "it is no command's report");

    peer.snapshot(json!([call("c", "run")])).await;
    assert_eq!(held(&peer, "c").run.unwrap().state, RunState::Done, "a snapshot does not carry the runs, and they are still known");
}

#[tokio::test]
async fn a_call_of_ultracode_that_was_refused_says_what_it_was_to_run() {
    let mut peer = Peer::open().await;
    let script = "export const meta = { name: 'review', description: '' }\nreturn x(";
    let call = json!({"type":"toolCall", "id":"c", "name":"ultracode", "input":{"action":"run", "script":script}, "meta":{"status":"failed"},
        "run":{"isError":true, "result":"Error: ultracode: line 2: unexpected end"}});
    peer.snapshot(json!([call])).await;
    let row = peer.model.row("t", "c").unwrap();
    let Row::ToolCall { card, .. } = row.as_ref() else { panic!("tool") };
    assert!(card.run.is_none() && card.summary_is_prose);
    assert_eq!(card.summary_text, "review");
    assert!(card.displayed_result_body_text.contains("line 2"), "{card:?}");
}

fn sent(id: &str, files: Json) -> Json {
    let meta = json!({"code":"send-to-phone", "missing":[], "phone":"ph1", "phoneName":"Old name", "files":files});
    json!({"type":"toolCall", "id":id, "name":"send_to_phone", "input":{"paths":["out/app.apk"]}, "meta":{"status":"completed"},
        "run":{"toolMeta":meta, "result":"Offered 1 file.", "completedAt":1_000, "startedAt":1_000}})
}

fn transfer(id: &str, state: &str, held: u64) -> Json {
    json!({"id":id, "phone":"ph1", "way":"toPhone", "name":"app.apk", "size":100, "from":{"kind":"person"}, "state":state, "held":held, "at":1, "changedAt":1})
}

fn reach(connected: bool) -> Json {
    let phone = json!({"id":"ph1", "name":"Pixel", "model":"", "pairedAt":1, "connected":connected});
    json!({"enabled":true, "port":1, "listener":{"state":"listening", "addresses":[]}, "phones":[phone]})
}

impl Peer {
    /// What the core tells of no thread.
    fn tell(&self, method: &str, params: Json) {
        self.conn.server_send(&json!({"method":method, "params":params}));
    }

    fn sent(&self, id: &str) -> SentCard {
        *self.card(id).sent.expect("a card of files")
    }

    /// How the first file of a card stands, long after everything.
    fn stands(&self, id: &str) -> String {
        let card = self.sent(id);
        format!("{:?} {}", card.standing(&card.files[0], 1_000_000), card.files[0].held())
    }

    async fn list_files(&self, transfers: Json) {
        let answers = async {
            assert_eq!(reply(&self.conn, "reach/read", reach(false)).await, json!({}));
            assert_eq!(reply(&self.conn, "files/list", json!({"transfers":transfers})).await, json!({}));
        };
        tokio::join!(self.model.list_files(), answers).0.unwrap();
    }
}

#[tokio::test]
async fn a_sent_file_follows_its_transfer_and_one_that_no_card_shows_draws_nothing() {
    let mut peer = Peer::open().await;
    let card = |id: &str, transfer: &str| sent(id, json!([{"name":"app.apk", "transfer":transfer}]));
    peer.snapshot(json!([agent("a", "I send it."), card("c", "t1"), card("old", "t0"), sent("no", json!([{"name":"x", "why":"folder"}]))])).await;
    assert_eq!((peer.stands("c"), peer.stands("no")), ("Unsaid 0".into(), "NotSent(\"folder\") 0".into()));
    assert_eq!(peer.sent("c").name(), Some("Old name"));

    // One question for all the cards.
    peer.list_files(json!([transfer("t9", "moving", 1), transfer("t1", "offered", 0)])).await;
    let phones = peer.change().await;
    assert_eq!((phones.updated.len(), phones.reset, phones.lanes_changed), (3, false, false), "each names the phone");
    assert_eq!(peer.change().await.updated, ["c", "old"]);
    assert_eq!((peer.stands("c"), peer.stands("old")), ("Waits(Phone) 0".into(), "Forgotten 0".into()));
    assert_eq!(peer.sent("c").name(), Some("Pixel"));

    let still = peer.model.row("t", "a").unwrap();
    peer.tell("files/changed", json!({"transfer":transfer("t9", "moving", 50)}));
    peer.tell("files/changed", json!({"transfer":transfer("t1", "moving", 40)}));
    assert_eq!(peer.change().await.updated, ["c"], "the other file is on no card");
    assert_eq!(peer.stands("c"), "Moving 40");
    peer.tell("files/changed", json!({"transfer":transfer("t1", "moving", 40)}));
    peer.tell("reach/updated", reach(false));
    peer.tell("reach/updated", reach(true));
    assert_eq!(peer.change().await.updated, ["c", "old", "no"], "nothing was new before");
    assert!(peer.changes.try_recv().is_none());
    assert!(Arc::ptr_eq(&still, &peer.model.row("t", "a").unwrap()));

    // A card that comes later knows at once what the others know, also from a snapshot.
    peer.send("t", 2, "item/completed", json!({"item":card("again", "t9")}));
    assert_eq!(peer.change().await.inserted, ["again"]);
    assert_eq!(peer.stands("again"), "Moving 50");
    peer.snapshot(json!([card("c", "t1")])).await;
    assert_eq!(peer.stands("c"), "Moving 40");
}

#[tokio::test]
async fn a_call_that_sent_nothing_names_its_files_and_says_why() {
    let mut peer = Peer::open().await;
    let call = json!({"type":"toolCall", "id":"c", "name":"send_to_phone", "input":{"paths":["out/app.apk", "b.txt"]}, "meta":{"status":"failed"},
        "run":{"isError":true, "result":"Error: No phone is paired with this computer, so nothing was sent."}});
    let kept = sent("k", json!([{"name":"b.txt", "why":"declined"}]));
    peer.snapshot(json!([call, kept])).await;
    let card = peer.card("c");
    assert!(card.sent.is_none());
    assert_eq!(card.summary_text, "app.apk, b.txt");
    assert!(card.detail_line.contains("No phone is paired"), "{card:?}");
    assert_eq!(peer.stands("k"), "NotSent(\"declined\") 0");
}

#[tokio::test]
async fn a_command_that_asks_marks_its_conversation_until_it_has_its_answer() {
    let mut peer = Peer::open().await;
    let prompt = json!({ "promptId": "p1", "threadId": "t", "originThreadId": "a", "taskId": "b1", "command": "sudo make install", "cwd": "/w",
        "question": "[sudo] password for me:", "kind": "password", "certainty": "asked", "interactive": true, "canRunInteractively": false, "askedAt": 5 });
    let section = |revision: u64, prompts: Json| json!({ "section": "shellPrompts", "revision": revision, "value": { "prompts": prompts } });
    peer.send("app", 1, "app/snapshot", json!({ "sections": [section(1, json!([]))] }));
    peer.send("app", 2, "shell/prompts/updated", section(2, json!([prompt])));
    // The agent's own session is told as well, in either order.
    let mut told = [timeout(WAIT, peer.changes.recv()).await.unwrap().unwrap(), timeout(WAIT, peer.changes.recv()).await.unwrap().unwrap()];
    told.sort_by_key(|change| change.thread_id.clone());
    assert_eq!(
        told.each_ref().map(|change| (change.thread_id.as_deref(), change.approvals_changed, change.lanes_changed)),
        [(Some("a"), true, false), (Some("t"), true, true)]
    );
    assert!(peer.model.lanes()[0].awaiting_question);
    let asking = peer.model.asking();
    assert_eq!((asking.len(), asking[0].question.as_str()), (1, "[sudo] password for me:"));

    let before = async { asking::lines_before(&*peer.client, &asking[0]).await };
    let (lines, _) = tokio::join!(before, async {
        let ends = |next: u64, text: &str| json!({ "found": true, "running": true, "status": "running", "text": text, "offset": 0, "nextOffset": next, "truncated": true });
        // It is asked again while there is nothing yet.
        reply(&peer.conn, "thread/backgroundTerminals/output", ends(0, "")).await;
        let end = reply(&peer.conn, "thread/backgroundTerminals/output", ends(5_000, "")).await;
        assert_eq!((end["threadId"].as_str(), end["taskId"].as_str()), (Some("a"), Some("b1")));
        let tail = reply(&peer.conn, "thread/backgroundTerminals/output", ends(5_000, "install -m 755 coy /usr/bin\n[sudo] password for me: ")).await;
        assert_eq!(tail["offset"], 904);
    });
    assert_eq!(lines, ["install -m 755 coy /usr/bin"]);

    let secret = CommandReply::Secret("hunter2".into());
    let (taken, sent) = tokio::join!(
        peer.model.reply_to_command("p1", &secret),
        reply(&peer.conn, "shell/prompt/provideSecret", json!({ "outcome": "accepted", "ended": { "promptId": "p1", "reason": "answered" } }))
    );
    assert_eq!((taken.unwrap().outcome, sent), (ShellPromptOutcome::Accepted, json!({ "promptId": "p1", "secret": "hunter2" })));
    peer.send("app", 3, "shell/prompts/updated", section(3, json!([])));
    timeout(WAIT, async {
        while !peer.model.asking().is_empty() {
            peer.changes.recv().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(!peer.model.lanes()[0].awaiting_question);
}

fn beside(id: &str, state: &str, answer: &str) -> Json {
    json!({"id":id, "asked":"Why?", "askedAt":1, "answer":answer, "state":state, "error":null, "provider":"p", "model":"small", "usage":null})
}

#[tokio::test]
async fn a_side_chat_follows_the_feed_and_costs_the_conversation_no_drawing() {
    let mut peer = Peer::open().await;
    peer.snapshot(json!([agent("a", "I work.")])).await;
    let said = |peer: &Peer| peer.model.side_chat("t").unwrap().exchanges.iter().map(|it| it.answer.clone()).collect::<Vec<_>>();

    let asking = peer.model.ask_beside("t", "Why?".into());
    assert_eq!(peer.model.side_chat("t").unwrap().sending.as_deref(), Some("Why?"), "before the core has heard of it");
    let core = async {
        let call = next(&peer.conn).await;
        assert_eq!((&call["method"], &call["params"]["text"]), (&json!("sideChat/send"), &json!("Why?")));
        peer.send("t", 2, "sideChat/updated", json!({"threadId":"t", "exchange":beside("x", "running", "")}));
        peer.conn.server_send(&json!({"id":call["id"], "result":{"exchangeId":"x"}}));
    };
    tokio::join!(asking, core);
    peer.send("t", 3, "sideChat/updated", json!({"threadId":"t", "exchange":beside("x", "running", "Because")}));
    timeout(WAIT, async {
        while said(&peer) != ["Because"] {
            let change = peer.change().await;
            assert!(change.side_chat_changed && !change.lanes_changed && change.updated.is_empty());
            let batch = coy_presentation::mirror::coalesce([change]);
            assert!(batch.side_chats.contains("t") && batch.delta("t").is_none());
        }
    })
    .await
    .unwrap();

    // What was answered to a question from before the end of it.
    let (read, _) = tokio::join!(peer.model.read_side_chat("t"), async {
        let call = next(&peer.conn).await;
        assert_eq!((&call["method"], &call["params"]), (&json!("sideChat/read"), &json!({"threadId":"t"})));
        peer.send("t", 4, "sideChat/updated", json!({"threadId":"t", "exchange":beside("x", "done", "Because so.")}));
        timeout(WAIT, async {
            while said(&peer) != ["Because so."] {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let chat = json!({"threadId":"t", "exchanges":[beside("w", "done", "Before."), beside("x", "running", "Bec")], "model":null,
            "answers":{"provider":"p","model":"small"}, "next":{"tokens":30_000,"again":0}});
        peer.conn.server_send(&json!({"id":call["id"], "result":chat}));
    });
    read.unwrap();
    let chat = peer.model.side_chat("t").unwrap();
    assert_eq!(said(&peer), ["Before.", "Because so."]);
    assert_eq!((chat.next(), chat.is_stale, chat.is_answering()), (Some((30_000, false)), true, false));

    // What the core refuses comes back, and once.
    let refused = json!({"code":-32_000, "message":"domainError", "data":{"reason":"domainError", "message":"Wait for the answer, or stop it."}});
    tokio::join!(peer.model.ask_beside("t", "And?".into()), async {
        let call = next(&peer.conn).await;
        peer.conn.server_send(&json!({"id":call["id"], "error":refused}));
    });
    let back = peer.model.take_refused("t");
    assert_eq!((back[0].question.as_str(), back[0].trouble.why), ("And?", coy_presentation::side_chat::SideWhy::Busy));
    assert!(peer.model.take_refused("t").is_empty() && peer.model.side_chat("t").unwrap().sending.is_none());

    // It goes with the conversation, and what is asked of one that is closed is heard of only by asking again.
    assert!(peer.model.is_heard("t"));
    let (closed, _) = tokio::join!(peer.model.close("t"), reply(&peer.conn, "thread/unsubscribe", json!({})));
    closed.unwrap();
    assert!(peer.model.side_chat("t").is_none() && !peer.model.is_heard("t"));
}

/// A conversation that goes on before the messages that the core has sent.
async fn with_older(items: Json) -> Peer {
    let mut peer = Peer::open().await;
    peer.send("t", 1, "thread/snapshot", json!({"thread":summary("Title"),"items":items,"hasOlder":true}));
    peer.change().await;
    peer
}

fn ids(peer: &Peer) -> Vec<String> {
    peer.model.rows("t").iter().map(|row| row.id().to_owned()).collect()
}

#[tokio::test]
async fn older_messages_come_before_those_that_are_here() {
    let mut peer = with_older(json!([agent("c", "3"), agent("d", "4")])).await;
    assert_eq!(peer.model.older("t"), Older::More);
    let page = json!({"data":[{"type":"notice","id":"unseen"}, agent("b", "2")], "hasOlder":true, "hasNewer":true, "nextCursor":"place-b"});
    let (read, asked, again) = tokio::join!(peer.model.read_older("t", 9), reply(&peer.conn, "thread/items/list", page), async {
        tokio::task::yield_now().await;
        assert_eq!(peer.model.older("t"), Older::Reading);
        peer.model.read_older("t", 9).await
    });
    read.unwrap();
    again.unwrap();
    assert_eq!((&asked["cursor"], &asked["sortDirection"], &asked["limit"]), (&json!("c"), &json!("desc"), &json!(9)));
    assert!(peer.change().await.reset);
    assert_eq!(ids(&peer), ["b", "c", "d"]);
    assert_eq!(peer.model.older("t"), Older::More);

    let page = json!({"data":[agent("a", "1")], "hasOlder":false, "hasNewer":true});
    let (read, asked) = tokio::join!(peer.model.read_older("t", 9), reply(&peer.conn, "thread/items/list", page));
    read.unwrap();
    assert_eq!(asked["cursor"], "place-b");
    assert_eq!((ids(&peer), peer.model.older("t")), (["a", "b", "c", "d"].map(str::to_owned).into(), Older::None));
    peer.model.read_older("t", 9).await.unwrap();

    // What was read stays when the core sends the end of the conversation anew, and a rewind takes away what came after.
    peer.send("t", 2, "thread/snapshot", json!({"thread":summary("Title"),"items":[agent("d", "4"), agent("e", "5")],"hasOlder":true}));
    timeout(WAIT, async {
        while ids(&peer).len() < 5 {
            peer.changes.recv().await;
        }
    })
    .await
    .unwrap();
    assert_eq!((ids(&peer), peer.model.older("t")), (["a", "b", "c", "d", "e"].map(str::to_owned).into(), Older::None));
    peer.send("t", 3, "thread/historyReset", json!({"fromItemId":"b"}));
    timeout(WAIT, async {
        while ids(&peer).len() > 2 {
            peer.changes.recv().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(ids(&peer), ["a", "b"]);

    // Another end does not meet what is here, so there is something between the two.
    peer.send("t", 4, "thread/snapshot", json!({"thread":summary("Title"),"items":[agent("y", ""), agent("z", "")],"hasOlder":true}));
    timeout(WAIT, async {
        while ids(&peer)[0] != "y" {
            peer.changes.recv().await;
        }
    })
    .await
    .unwrap();
    assert_eq!((ids(&peer).len(), peer.model.older("t")), (2, Older::More));
}

#[tokio::test]
async fn older_messages_are_found_where_the_first_one_here_has_gone_from_the_record() {
    let peer = with_older(json!([agent("live", ""), agent("d", "4")])).await;
    let (read, _) = tokio::join!(peer.model.read_older("t", 9), async {
        let call = next(&peer.conn).await;
        let gone = json!({"code":-32000, "message":"gone", "data":{"reason":"cursorInvalidated","threadId":"t","historyRev":2}});
        peer.conn.server_send(&json!({"id":call["id"],"error":gone}));
        let page = json!({"data":[agent("b", "2"), agent("c", "3"), agent("d", "4")], "hasOlder":true, "hasNewer":false, "nextCursor":"b"});
        let asked = reply(&peer.conn, "thread/items/list", page).await;
        assert!(asked.get("cursor").is_none());
    });
    read.unwrap();
    assert_eq!(ids(&peer), ["b", "c", "live", "d"]);
}

#[tokio::test]
async fn an_answer_that_comes_too_late_has_no_place() {
    let peer = with_older(json!([agent("c", "3")])).await;
    let (read, _) = tokio::join!(peer.model.read_older("t", 9), async {
        let call = next(&peer.conn).await;
        peer.send("t", 2, "thread/snapshot", json!({"thread":summary("Title"),"items":[agent("z", "")],"hasOlder":true}));
        timeout(WAIT, async {
            while ids(&peer) != ["z"] {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        peer.conn.server_send(&json!({"id":call["id"],"result":{"data":[agent("b", "2")], "hasOlder":false, "hasNewer":true}}));
    });
    read.unwrap();
    assert_eq!((ids(&peer), peer.model.older("t")), (vec!["z".to_owned()], Older::More));

    let (read, _) = tokio::join!(peer.model.read_older("t", 9), async {
        let call = next(&peer.conn).await;
        peer.conn.server_send(&json!({"id":call["id"],"error":{"code":-32603, "message":"no"}}));
    });
    assert!(read.is_err());
    assert_eq!(peer.model.older("t"), Older::Failed);
}
