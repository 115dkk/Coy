//! The open, closed and ended states of stored calls.

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_finished_tool_keeps_its_live_times_on_reopen_and_on_older_pages() {
    use std::sync::atomic::Ordering::SeqCst;

    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    let clock = rig.clock.clone();
    rig.set_script(Arc::new(move |run| {
        let clock = clock.clone();
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let call = json!({ "id": "c1", "name": "shell", "arguments": { "command": "ls" } });
            let asked = json!({ "role": "assistant", "content": "", "toolCalls": [call], "meta": { "transcript": { "at": 1000 } } });
            run.port.commit_item(visible_row("a1", "assistant", asked)).await.expect("call");
            // An older page ending before this row cannot see the result in its own records.
            run.port.commit_item(visible_row("note", "assistant", json!({ "role": "assistant", "content": "working" }))).await.expect("note");
            // The batch publishes in call order, later than the tool actually returned.
            clock.0.store(8000, SeqCst);
            let answer = json!({ "role": "tool", "toolCallId": "c1", "content": "a.txt", "toolTiming": {
                "dispatchStartedAt": 1100, "executionStartedAt": 1200, "executionCompletedAt": 5800,
                "postprocessStartedAt": 5900, "resultCompletedAt": 6000
            } });
            run.port.commit_item(visible_row("t1", "tool", answer)).await.expect("result");
            run.port.commit_item(visible_row("a2", "assistant", json!({ "role": "assistant", "content": "done" }))).await.expect("reply");
            RunOutcome::Completed(Default::default())
        })
    }));
    let times = |items: &Value| {
        let item = items.as_array().expect("items").iter().find(|item| item["run"]["callId"] == "c1").expect("shell card");
        (item["run"]["startedAt"].as_i64(), item["run"]["completedAt"].as_i64(), item["run"]["result"].clone())
    };
    let first = record_directory(&rig, store.clone());
    let handle = start_thread(&first).await;
    let id = handle.id.clone();
    turn(&handle, "list", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    caught_up(&handle).await;
    let live = times(&json!(handle.cell.view.load_full().items));
    assert_eq!(live, (Some(1000), Some(6000), json!("a.txt")));
    drop(handle);
    first.shutdown().await;

    rig.clock.0.store(900_000, SeqCst);
    let reopened = record_directory(&rig, store);
    let handle = reopened.open_handle(&id, &CallContext::internal("test")).await.expect("reopen");
    caught_up(&handle).await;
    let conn = subscribed(&reopened, &id, 2, "resume", false).await;
    let frames = lane_frames(&conn.drain_text());
    let snapshot = frames.iter().find(|frame| frame["method"] == "thread/snapshot").expect("resume snapshot");
    let Reply::Value(read) = handle.request(request("thread/read", json!({ "threadId": id }), "read")).await.expect("read") else { panic!("value") };
    let page = |params| async {
        let Reply::Value(page) = reopened.request(request("thread/items/list", params, "page")).await.expect("page") else { panic!("value") };
        page
    };
    let older = page(json!({ "threadId": id, "cursor": "h1:0:note", "limit": 10 })).await;
    let by_id = request("thread/items/read", json!({ "threadId": id, "itemIds": ["a1"] }), "by-id");
    let Reply::Value(item) = reopened.request(by_id).await.expect("item") else { panic!("value") };
    let turns = request("thread/turns/list", json!({ "threadId": id, "itemsView": true }), "turns");
    let Reply::Value(turns) = reopened.request(turns).await.expect("turns") else { panic!("value") };
    for items in [&snapshot["params"]["items"], &read["items"], &older["data"], &item["items"], &turns["data"][0]["items"]] {
        assert_eq!(times(items), live, "{items}");
    }

    let fork = request("thread/fork", json!({ "threadId": id, "opId": "fork" }), "fork");
    let Reply::Value(heir) = handle.request(fork).await.expect("fork") else { panic!("value") };
    let fork_id = ThreadId::from(heir["thread"]["id"].as_str().expect("fork id"));
    let fork = reopened.open_handle(&fork_id, &CallContext::internal("test")).await.expect("fork opens");
    assert_eq!(times(&json!(fork.cell.view.load_full().items)), live);

    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let summary = json!({ "role": "user", "content": "[summary] earlier work" });
            let compaction = super::super::run::Compaction { replacement: vec![(ItemId::from("sum1"), summary)], at: 900_000, dropped_count: 5, dropped: None };
            run.port.compacted(compaction).await.expect("compacted");
            RunOutcome::Completed(Default::default())
        })
    }));
    turn(&handle, "compact", "op-2").await;
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    let archived = page(json!({ "threadId": id, "limit": 10 })).await;
    assert_eq!(times(&archived["data"]), live);
    assert!(archived["data"].as_array().unwrap().iter().any(|item| item["run"]["callId"] == "c1" && item["meta"]["ext"]["archived"] == true));
}

/// A new result without execution marks (e.g. refused before dispatch) can be timed at commit.
/// A carried conversation has already ended: only the times in its messages are known.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untimed_tool_results_are_stamped_only_by_the_turn_that_produced_them() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    let clock = rig.clock.clone();
    rig.set_script(Arc::new(move |run| {
        let clock = clock.clone();
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let call = json!({ "role": "assistant", "content": "", "toolCalls": [{ "id": "new", "name": "shell", "arguments": {} }] });
            run.port.commit_item(visible_row("a1", "assistant", call)).await.expect("call");
            clock.0.store(4000, std::sync::atomic::Ordering::SeqCst);
            let answer = json!({ "role": "tool", "toolCallId": "new", "content": "refused", "toolKind": "error" });
            run.port.commit_item(visible_row("t1", "tool", answer)).await.expect("result");
            RunOutcome::Completed(Default::default())
        })
    }));
    let first = record_directory(&rig, store.clone());
    let handle = start_thread(&first).await;
    let id = handle.id.clone();
    let messages = json!([
        { "role": "assistant", "content": "", "meta": { "transcript": { "at": 100 } }, "toolCalls": [
            { "id": "old", "name": "shell", "arguments": {} }, { "id": "dated", "name": "shell", "arguments": {} }
        ] },
        { "role": "tool", "toolCallId": "old", "content": "done" },
        { "role": "tool", "toolCallId": "dated", "content": "done", "meta": { "transcript": { "at": 500 } } }
    ]);
    let append =
        CoreRequest { method: Method("thread/inheritedRows/append"), params: json!({ "messages": messages }), op: None, ctx: CallContext::internal("test") };
    handle.request(append).await.expect("inherit");
    turn(&handle, "list", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    let cards = |handle: &SessionHandle| {
        handle
            .cell
            .view
            .load_full()
            .items
            .iter()
            .filter_map(|item| match item.as_ref() {
                ThreadItem::ToolCall { run, meta, .. } => Some((run.started_at, run.completed_at, meta.status)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    use mixdog_protocol::ItemStatus::{Completed, Failed};
    let expected = [(Some(100), None, Some(Completed)), (Some(100), Some(500), Some(Completed)), (Some(1000), Some(4000), Some(Failed))];
    let live = cards(&handle);
    drop(handle);
    first.shutdown().await;
    let reopened = record_directory(&rig, store);
    let handle = reopened.open_handle(&id, &CallContext::internal("test")).await.expect("open");
    assert_eq!((live, cards(&handle)), (expected.to_vec(), expected.to_vec()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_tools_cancellation_time_survives_reopen() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let call = json!({ "role": "assistant", "content": "", "toolCalls": [{ "id": "c1", "name": "shell", "arguments": {} }] });
            run.port.commit_item(visible_row("a1", "assistant", call)).await.expect("call");
            run.cancel.cancelled().await;
            let stopped = json!({ "role": "tool", "toolCallId": "c1", "content": "Cancelled", "isError": true });
            run.port.closing().commit_item(visible_row("t1", "tool", stopped)).await.expect("cancelled");
            RunOutcome::Interrupted
        })
    }));
    let first = record_directory(&rig, store.clone());
    let handle = start_thread(&first).await;
    let id = handle.id.clone();
    turn(&handle, "run", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || tail_call(&handle, "c1")).await;
    rig.clock.0.store(7000, std::sync::atomic::Ordering::SeqCst);
    handle.stop(mixdog_core_api::thread::Stop { turn: None, restore_prompt: None, submission_id: None, ctx: connection() }).await.expect("stop");
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    let times = |handle: &SessionHandle| {
        handle.cell.view.load_full().items.iter().find_map(|item| match item.as_ref() {
            ThreadItem::ToolCall { run, .. } if run.result.is_some() => Some((run.started_at, run.completed_at)),
            _ => None,
        })
    };
    let live = times(&handle);
    assert_eq!(live, Some((Some(1000), Some(7000))));
    drop(handle);
    first.shutdown().await;
    rig.clock.0.store(8000, std::sync::atomic::Ordering::SeqCst);
    let reopened = record_directory(&rig, store);
    let handle = reopened.open_handle(&id, &CallContext::internal("test")).await.expect("open");
    assert_eq!(times(&handle), live);
}

/// A question still waiting for the person: the unit of its stored record (what a positioned snapshot or window holds once
/// the record is stored) shows its call open, as the live card does, not finished without a result, which a client draws
/// as a question closed unanswered. The stored answer finishes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_waiting_questions_stored_call_stays_open_until_its_answer_is_stored() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let questions = json!([{ "question": "Which one?", "header": "Pick", "options": [
                { "label": "A", "description": "a" }, { "label": "B", "description": "b" }] }]);
            let call = json!({ "id": "c1", "name": "ask_user", "arguments": { "questions": questions.clone() } });
            let commit = |iid: &str, role: &str, body: Value| ItemCommit {
                iid: ItemId::from(iid.to_owned()),
                role: Some(role.into()),
                model: true,
                visible: true,
                body,
                prompt: None,
            };
            run.port.commit_item(commit("a1", "assistant", json!({ "role": "assistant", "content": "", "toolCalls": [call] }))).await.expect("call");
            let ask = ApprovalAsk {
                kind: ApprovalKind::UserInput,
                call_id: Some("c1".into()),
                tool: Some("ask_user".into()),
                action_kind: None,
                reason: None,
                payload: json!({ "questions": questions }),
                remember: Vec::new(),
                expires_after: None,
            };
            assert!(matches!(run.port.request(ask).await, ApprovalResolution::Decided { .. }));
            let answer = json!({ "role": "tool", "toolCallId": "c1", "content": "User replied in chat: \"the other one\". You can now continue with these answers in mind." });
            run.port.commit_item(commit("t1", "tool", answer)).await.expect("answer");
            RunOutcome::Completed(Default::default())
        })
    }));
    let directory = record_directory(&rig, store);
    let handle = start_thread(&directory).await;
    turn(&handle, "post it on the other one", "op-1").await;
    let stored_call = |handle: &SessionHandle| tail_call(handle, "c1");
    let published = eventually_on!(&[&handle.cell.stepped], || {
        rig.sink.events().into_iter().find_map(|event| match event {
            ServerRequestEvent::Published(request) => Some(request),
            _ => None,
        })
    })
    .await;
    let waiting = eventually_on!(&[&handle.cell.stepped], || stored_call(&handle)).await;
    assert_eq!(waiting, (false, Some(0), None), "the waiting question's stored call reads open");

    handle
        .decide(Decision {
            request: published.id.clone(),
            connection: ConnectionId(1),
            device: "desktop-1".into(),
            connection_kind: ConnectionKind::Desktop,
            origin: mixdog_protocol::Origin::Local,
            result: json!({ "approved": true, "reply": "the other one" }),
        })
        .expect("routed");
    let answered = eventually_on!(&[&handle.cell.stepped], || stored_call(&handle).filter(|(result, ..)| *result)).await;
    assert_eq!(answered.2, Some(mixdog_protocol::ItemStatus::Completed), "the stored answer finishes the call");
}

/// A call whose record was stored but whose result never was (its turn ended without it), in an idle thread opened at its
/// tail: nothing in the session runs it, so it reads as ended without a result, never as running.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_abandoned_call_reads_ended_in_an_idle_thread() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let call = json!({ "id": "c1", "name": "shell", "arguments": { "command": "ls" } });
            run.port.commit_item(visible_row("a1", "assistant", json!({ "role": "assistant", "content": "", "toolCalls": [call] }))).await.expect("call");
            RunOutcome::Completed(Default::default())
        })
    }));
    let directory = record_directory(&rig, store);
    let handle = start_thread(&directory).await;
    turn(&handle, "list", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || (settled_idle(&handle) && tail_call(&handle, "c1").is_some()).then_some(())).await;
    let (_conn, _feed, _sub, snapshot) = positioned_subscriber(&directory, &handle.id, 1, "a").await;
    let opened = units_call(&snapshot["params"]["window"]["added"][0]["units"], "c1").expect("the call in the snapshot");
    assert_eq!(opened, (false, Some(1), Some(mixdog_protocol::ItemStatus::Interrupted)), "the abandoned call reads ended, not answered");
}

/// A thought and a later text of a stored reply, which are no record's id, are found by the ids they were shown under once the
/// thread is no longer loaded, from their record and not through the whole history, which on a long conversation takes longer
/// than any reader waits. So they are in a thread whose rows an earlier build indexed without those names, which are completed once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replys_later_parts_are_read_by_the_ids_they_were_shown_under() {
    let data = tempfile::tempdir().expect("data dir");
    let (stored, index) = real_store_and_index(data.path()).await;
    let store = crate::session::testing::CallCounted::paging(stored);
    let rig = Rig::new();
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            let thought = json!({ "kind": "reasoning", "id": "itm_thought", "content": ["hm"], "at": 6, "startedAt": 5 });
            let segments = json!([
                { "id": "a1", "len": 5, "after": 0 },
                { "id": "itm_thought", "len": 0, "after": 0, "thought": thought },
                { "id": "itm_later", "len": 6, "after": 0 },
            ]);
            let body = json!({ "role": "assistant", "content": "firstsecond", "meta": { "segments": segments } });
            run.port.commit_item(visible_row("a1", "assistant", body)).await.expect("reply");
            RunOutcome::Completed(Default::default())
        })
    }));
    let directory = record_directory(&rig, store.clone());
    let handle = start_thread(&directory).await;
    let thread = handle.id.clone();
    turn(&handle, "think", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    drop((handle, directory));

    let rig = Rig::new();
    let directory = record_directory(&rig, store.clone());
    let ids = json!({ "threadId": thread, "itemIds": ["itm_thought", "itm_later"] });
    for indexed in ["as now", "by an earlier build", "completed"] {
        if indexed == "by an earlier build" {
            index.forget_names(thread.as_str()).await.expect("the index forgets");
        }
        let Reply::Value(read) = directory.request(request("thread/items/read", ids.clone(), indexed)).await.expect(indexed) else { panic!("a value") };
        assert_eq!((&read["items"][0]["content"], &read["items"][1]["text"]), (&json!(["hm"]), &json!("second")), "{indexed}: {read}");
    }
    let names = store.calls().iter().filter(|call| **call == "missing_names").count();
    assert_eq!(names, 2, "read once, and once more to find none left");
    assert!(!store.calls().contains(&"history_tail_decor"), "no whole history was read");
}

#[test]
fn detached_call_stays_open_past_turn_end_until_settled_or_released() {
    let record = |result: bool| {
        let stored = json!({
            "type": "toolCall", "id": "a1", "name": "ask_user", "input": {},
            "run": { "callId": "c1", "count": 1, "completedCount": 1 }, "meta": { "status": "interrupted" },
        });
        let mut item: ThreadItem = serde_json::from_value(stored).expect("an item");
        if result && let ThreadItem::ToolCall { run, meta, .. } = &mut item {
            run.result = Some(mixdog_protocol::MaybeBlob::Inline(mixdog_protocol::SharedText::from("{\"answers\":{}}")));
            meta.status = Some(mixdog_protocol::ItemStatus::Completed);
        }
        super::super::reads::StoredUnit::unmeasured(6, super::super::reads::record_position("a1"), vec![Arc::new(item)])
    };
    let (unread, read) = (record(false), record(true));
    let detached = std::collections::HashSet::from(["c1".to_owned()]);

    // Released without settling: held open across turn end, then released and re-read as ended.
    let mut calls = super::super::window::Calls::default();
    calls.opened("c1", "t1", "a1");
    calls.opened("c2", "t1", "a2");
    assert_eq!(calls.turn_ended("t1", &detached), ["a2"], "only non-detached unanswered call ends with the turn");
    let open = calls.settled(&unread).expect("detached call stays held open past turn end");
    assert_eq!(call_state(open.items.iter().map(|item| (**item).clone()), "c1"), Some((false, Some(0), None)), "detached call stays open");
    assert_eq!(calls.released("c1").as_deref(), Some("a1"), "releasing unsettled detached call re-reads its record");
    assert!(calls.is_empty());

    // Settled before release: release does not drop or re-read prematurely before the amended record is read.
    calls.opened("c1", "t2", "a1");
    assert!(calls.turn_ended("t2", &detached).is_empty());
    calls.settle_detached("c1", &read.items[0]);
    assert_eq!(calls.released("c1"), None, "settled detached call waits for the amended record read");
    let closed = calls.settled(&unread).expect("settled detached call shows final result before amend is read");
    assert_eq!(call_state(closed.items.iter().map(|item| (**item).clone()), "c1"), Some((true, Some(1), Some(mixdog_protocol::ItemStatus::Completed))));
    calls.read(&read);
    assert!(calls.is_empty(), "reading the amended record clears the settled detached call");
}
