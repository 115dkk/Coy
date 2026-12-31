use super::*;

async fn clear(handle: &SessionHandle, op: &str) -> Result<Value, CoreError> {
    let req = request("thread/contextClear", json!({"threadId": handle.id, "opId": op}), op);
    let Reply::Value(answer) = handle.request(req).await? else { panic!("a value") };
    Ok(answer)
}

async fn say(handle: &SessionHandle, prompt: &str) {
    turn(handle, prompt, prompt).await;
    eventually_on!(&[&handle.cell.stepped], || settled_idle(handle).then_some(())).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_next_exchange_reaches_the_model_but_both_stay_in_history() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("durable");
            run.port
                .commit_item(visible_row(&format!("answer-{}", run.turn), "assistant", json!({"role":"assistant", "content":"reply"})))
                .await
                .expect("reply");
            RunOutcome::Completed(Default::default())
        })
    }));
    let deps = || {
        let mut deps = rig.deps_parts(store.clone());
        deps.transcript = Arc::new(super::super::transcript::RecordTranscript::new());
        Arc::new(deps)
    };
    let directory = SessionDirectory::new(deps());
    let handle = start_thread(&directory).await;
    say(&handle, "yesterday").await;
    let before = handle.cell.view.load_full().items.len();
    let answer = clear(&handle, "empty").await.expect("clear");
    assert_eq!(answer["cleared"], true);
    assert!(answer["tokensBefore"].as_u64().expect("estimate") > 0);
    let shown = || json!(handle.cell.view.load_full().state.context);
    assert!(shown().get("contextEstimate").is_none(), "what is left is read, and is not said to be nothing");
    assert_eq!(clear(&handle, "empty").await.expect("retry"), answer);
    assert_eq!(clear(&handle, "again").await.expect("already empty"), json!({"cleared":false,"tokensBefore":0}));
    let reopened = SessionDirectory::new(deps());
    let handle = reopened.open_handle(&handle.id, &CallContext::internal("test")).await.expect("open");
    let view = handle.cell.view.load_full();
    assert_eq!(view.items.len(), before + 1);
    assert_eq!(json!(view.items.last().expect("marker").as_ref())["type"], "contextCleared");
    assert!(json!(view.state.context).get("contextEstimate").is_none());
    let model = reopened.model_context(&handle.id);
    assert!(model.read().await.expect("context").is_empty());
    say(&handle, "today").await;
    assert_eq!(clear(&handle, "empty").await.expect("retry after restart"), answer);
    let after = model.read().await.expect("context");
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].1["content"], "today");
    assert_eq!(after[1].1["content"], "reply");
    let users: Vec<_> = rows(&handle).into_iter().filter(|(role, _)| *role == "user").map(|(_, text)| text).collect();
    assert_eq!(users, ["yesterday", "today"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn running_and_held_messages_both_refuse_a_clear() {
    let (rig, _directory, handle) = echo_thread().await;
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("durable");
            run.cancel.cancelled().await;
            RunOutcome::Interrupted
        })
    }));
    turn(&handle, "work", "start").await;
    let busy =
        |answer: Result<Value, CoreError>| assert!(matches!(answer, Err(CoreError::DomainError {code:Some(code),..}) if code.as_ref() == "CONTEXT_BUSY"));
    busy(clear(&handle, "running").await);
    let params = json!({ "threadId": handle.id, "opId": "next", "input": { "prompt": "wait", "options": { "priority": "later" } } });
    handle.request(request("turn/start", params, "next")).await.expect("queued");
    handle.stop(mixdog_core_api::thread::Stop { turn: None, restore_prompt: None, submission_id: None, ctx: connection() }).await.expect("stop");
    eventually_on!(&[&handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
    assert_eq!(handle.cell.queue.load().len(), 1);
    busy(clear(&handle, "held").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_save_keeps_context_and_header_and_writes_no_marker() {
    let (rig, directory, handle) = echo_thread().await;
    give_conversation(&handle).await;
    let model = directory.model_context(&handle.id);
    let before = model.read().await.expect("context");
    let history = rows(&handle);
    rig.store.fail_next.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(clear(&handle, "failed").await.is_err());
    assert_eq!(model.read().await.expect("context"), before);
    assert!(json!(handle.cell.view.load_full().state.context).get("contextEstimate").is_none());
    assert_eq!(rows(&handle), history);
    assert!(!handle.cell.header.load().contains_key("titleGeneration"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_goal_and_todo_list_belong_to_the_old_context() {
    use mixdog_core_goal::goal::hooks::GoalViewHooks;
    let (rig, _directory, handle) = echo_thread().await;
    give_conversation(&handle).await;
    let params = json!({"threadId":handle.id,"set":{"todo":{"phases":[{"title":"past"}]},"model":"stay"},"unset":[]});
    handle.request(CoreRequest { method: Method("thread/header/patch"), params, op: None, ctx: CallContext::internal("test") }).await.expect("todo");
    // Set and pause it inside a turn, before a continuation can be queued.
    let goals = rig.goals.clone();
    rig.set_script(Arc::new(move |run| {
        let goals = goals.clone();
        Box::pin(async move {
            run.port.input_durable().await.expect("durable");
            goals.goal_control(&run.thread, json!({"action":"create","objective":"an objective"})).await.expect("goal");
            goals.goal_control(&run.thread, json!({"action":"pause"})).await.expect("pause");
            RunOutcome::Completed(Default::default())
        })
    }));
    say(&handle, "pause the goal").await;
    assert!(rig.goals.stored_goal(&handle.id).await.unwrap().is_some());
    clear(&handle, "clear").await.expect("clear");
    assert!(rig.goals.stored_goal(&handle.id).await.unwrap().is_none());
    assert!(!handle.cell.header.load().contains_key("todo"));
    assert_eq!(handle.cell.header.load()["model"], "stay");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fork_and_rewind_before_the_clear_see_the_earlier_context() {
    let data = tempfile::tempdir().expect("data dir");
    let rig = Rig::new();
    rig.set_script(echo());
    let directory = SessionDirectory::new(rig.deps_on(real_store(data.path()).await));
    let handle = start_thread(&directory).await;
    say(&handle, "first").await;
    let model = directory.model_context(&handle.id);
    let first = model.read().await.expect("first exchange");
    say(&handle, "second").await;
    let second = model.read().await.expect("second exchange")[first.len()].0.clone();
    clear(&handle, "clear").await.expect("clear");
    let params = json!({"threadId":handle.id,"opId":"copy","beforePosition":super::super::reads::record_position(second.as_str())});
    let Reply::Value(copy) = handle.request(request("thread/fork", params, "copy")).await.expect("fork") else { panic!("a value") };
    let id = ThreadId::from(copy["thread"]["id"].as_str().expect("copy"));
    let fork = directory.model_context(&id).read().await.expect("fork context");
    assert_eq!(fork.len(), first.len());
    assert_eq!(fork[0].1["content"], first[0].1["content"]);
    let params = json!({"threadId":handle.id,"opId":"back","itemId":second});
    handle.request(request("thread/rewind", params, "back")).await.expect("rewind");
    assert_eq!(model.read().await.expect("rewound"), first);
    assert!(json!(handle.cell.view.load_full().state.context).get("contextEstimate").is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completion_after_a_clear_only_adds_the_new_notification() {
    let (rig, directory, handle) = echo_thread().await;
    give_conversation(&handle).await;
    clear(&handle, "clear").await.expect("clear");
    let got = Arc::new(tokio::sync::Notify::new());
    let signal = got.clone();
    rig.set_script(Arc::new(move |run| {
        let signal = signal.clone();
        Box::pin(async move {
            run.port.input_durable().await.expect("durable");
            signal.notify_one();
            RunOutcome::Completed(Default::default())
        })
    }));
    directory.queue_completion_durably(&handle.id, "shell", "job-1", "completed", "job-1 finished".into()).await.expect("completion");
    mixdog_rt::time::timeout(Duration::from_secs(10), got.notified()).await.expect("wake");
    let rows = directory.model_context(&handle.id).read().await.expect("context");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].1["content"].as_str().unwrap().contains("job-1 finished"));
}

/// The journal survived but the process stopped before it could retire the goal in its separate file.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opening_finishes_only_the_goal_named_by_a_clear() {
    use mixdog_core_goal::goal::hooks::GoalViewHooks;
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    let directory = SessionDirectory::new(rig.deps_on(store.clone()));
    let handle = start_thread(&directory).await;
    let id = handle.id.clone();
    let goals = rig.goals.clone();
    rig.set_script(Arc::new(move |run| {
        let goals = goals.clone();
        Box::pin(async move {
            run.port.input_durable().await.expect("durable");
            goals.goal_control(&run.thread, json!({"action":"create","objective":"old task"})).await.expect("goal");
            goals.goal_control(&run.thread, json!({"action":"pause"})).await.expect("pause");
            RunOutcome::Completed(Default::default())
        })
    }));
    say(&handle, "pause").await;
    let old = rig.goals.stored_goal(&id).await.unwrap().expect("old goal");
    let params = json!({"threadId":id,"set":{"contextClearedGoal":old["id"]},"unset":[]});
    handle.request(CoreRequest { method: Method("thread/header/patch"), params, op: None, ctx: CallContext::internal("test") }).await.expect("journal");
    let reopened = SessionDirectory::new(rig.deps_on(store));
    let handle = reopened.open_handle(&id, &CallContext::internal("test")).await.expect("reopen");
    let Reply::Value(status) = handle.request(request("thread/goal/control", json!({"threadId":id,"opId":"get","action":"get"}), "get")).await.expect("status")
    else {
        panic!("value")
    };
    assert!(status["goal"].is_null(), "{status}");
    assert!(rig.goals.stored_goal(&id).await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn retrying_an_empty_clear_after_restart_keeps_new_messages() {
    let data = tempfile::tempdir().unwrap();
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    rig.set_script(echo());
    let directory = SessionDirectory::new(rig.deps_on(store.clone()));
    let handle = start_thread(&directory).await;
    let answer = clear(&handle, "empty").await.unwrap();
    assert_eq!(answer, json!({"cleared":false,"tokensBefore":0}));
    say(&handle, "today").await;
    let reopened = SessionDirectory::new(rig.deps_on(store));
    let handle = reopened.open_handle(&handle.id, &CallContext::internal("test")).await.unwrap();
    assert_eq!(clear(&handle, "empty").await.unwrap(), answer);
    assert_eq!(reopened.model_context(&handle.id).read().await.unwrap()[0].1["content"], "today");
}
