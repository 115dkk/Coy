//! Compaction records: dividers, stats pairing and model switches after a reopen.

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_compaction_divider_and_estimate_survive_a_restart_until_the_next_measurement() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    let directory = SessionDirectory::new(rig.deps_on(store.clone()));
    let handle = start_thread(&directory).await;
    give_conversation(&handle).await;
    let snapshot = directory.model_context(&handle.id).read().await.expect("context").into_iter().map(|(id, _)| id).collect();
    // The provider counted fewer tokens than the local meter. Comparing that reading to the raw estimate would show growth.
    let header: super::super::turn_ops::CompactionHeader = Box::new(|_, _| {
        let set = json!({
            "lastContextTokens": 0,
            "contextEstimateRatio": {"ratio": 0.5, "provider":"a", "model":"m"},
            "compaction": {"lastBeforeTokens": 40_000, "lastAfterTokens": 51_635, "lastBeforeMessageTokens": 60_000, "lastAfterMessageTokens": 48_000},
            "contextUsageSnapshot": {"source": "post_compact", "usedTokens": 51_635, "shownTokens": 33_171}
        });
        mixdog_store::schema::record::HeaderChange { set: set.as_object().unwrap().clone(), ..Default::default() }
    });
    directory.commit_compaction(&handle.id, snapshot, compaction_record("sum", 50, 0), Some(header)).await.expect("commit");
    let reopened = SessionDirectory::new(rig.deps_on(store.clone()));
    let again = reopened.open_handle(&handle.id, &CallContext::internal("test")).await.expect("open");
    for session in [&handle, &again] {
        let view = session.cell.view.load_full();
        let row = view.items.iter().find(|item| matches!(item.as_ref(), ThreadItem::ContextCompaction { .. })).expect("divider");
        let row = json!(row.as_ref());
        assert_eq!((&row["tokensBefore"], &row["tokensAfter"]), (&json!(60_000), &json!(48_000)));
        let context = json!(view.state.context);
        assert_eq!(context["contextEstimate"], json!({"tokens": 33_171}));
        assert_eq!(context["stats"]["currentContextTokens"], Value::Null);
    }
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("durable");
            run.port
                .usage(crate::session::UsageReport {
                    iteration: 1,
                    usage: mixdog_core_api::domain::provider::Usage { input_tokens: 32_206, output_tokens: 5, ..Default::default() },
                    model: "m".into(),
                    requested_model: "m".into(),
                    delta_tool_calls: 0,
                    request_ms: 100,
                    delta_prompt: 32_206,
                    send_tools: Default::default(),
                    reasoning_tokens: None,
                    reasoning_tokens_complete: false,
                    outgoing: Vec::new().into(),
                    sent_at_ms: 10_000,
                    input_excludes_cache: false,
                    tail_book: None,
                })
                .await
                .expect("usage");
            RunOutcome::Completed(Default::default())
        })
    }));
    turn(&again, "continue", "next").await;
    eventually_on!(&[&again.cell.stepped], || settled_idle(&again).then_some(())).await;
    let context = json!(again.cell.view.load_full().state.context);
    assert_eq!(context["stats"]["currentContextTokens"], 32_206);
    assert!(context.get("contextEstimate").is_none());
    let last = SessionDirectory::new(rig.deps_on(store));
    let last = last.open_handle(&handle.id, &CallContext::internal("test")).await.expect("reopen after usage");
    assert!(json!(last.cell.view.load_full().state.context).get("contextEstimate").is_none());
    assert!(!last.header_snapshot().contains_key("contextEstimateRatio"));
    // From a count of the provider to the same gauge's next figure: the divider names both, and not the size of the conversation alone.
    let snapshot = reopened.model_context(&handle.id).read().await.expect("context").into_iter().map(|(id, _)| id).collect();
    let header: super::super::turn_ops::CompactionHeader = Box::new(|_, _| {
        let set = json!({
            "compaction": {"lastBeforeMessageTokens": 60_000, "lastAfterMessageTokens": 8_000},
            "contextUsageSnapshot": {"source": "post_compact", "usedTokens": 14_000, "shownTokens": 9_000}
        });
        mixdog_store::schema::record::HeaderChange { set: set.as_object().unwrap().clone(), ..Default::default() }
    });
    reopened.commit_compaction(&handle.id, snapshot, compaction_record("sum-2", 60, 0), Some(header)).await.expect("commit");
    let view = again.cell.view.load_full();
    let row = view.items.iter().rfind(|item| matches!(item.as_ref(), ThreadItem::ContextCompaction { .. })).expect("divider");
    let row = json!(row.as_ref());
    assert_eq!((&row["tokensBefore"], &row["tokensAfter"]), (&json!(32_206), &json!(9_000)));
    assert_eq!(json!(view.state.context)["contextEstimate"], json!({"tokens": 9_000}));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_real_store_reopens_a_thread_and_appends_after_it() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    rig.set_script(echo());

    let first = SessionDirectory::new(rig.deps_on(store.clone()));
    let handle = start_thread(&first).await;
    turn(&handle, "hello", "op-1").await;
    eventually_on!(&[&handle.cell.stepped], || (idle(&handle) && rows(&handle).len() == 2).then_some(())).await;
    turn(&handle, "again", "op-2").await;
    eventually_on!(&[&handle.cell.stepped], || (idle(&handle) && rows(&handle).len() == 4).then_some(())).await;
    let id = handle.id.clone();
    handle.request(request("thread/name/set", json!({ "threadId": id, "opId": "op-name", "title": "  Haiku  " }), "op-name")).await.expect("name/set");
    // The index answers the metadata with the stored (normalized) title, without loading anything.
    // Reading a row waits for the index to hold every barrier acked so far.
    first.history_row(&id, handle.cell.view.load_full().items[0].id().as_str()).await.expect("read");
    let meta = first.session_meta(&id).await.expect("meta").expect("listed");
    assert_eq!(meta.title.as_deref(), Some("Haiku"), "the index answers the stored title");
    assert_eq!(meta.agent, Value::Null);
    assert_eq!(meta.owner_session_id, Value::Null);
    assert_eq!(first.session_meta(&ThreadId::from("missing")).await.expect("meta"), None);

    // A fresh directory opens the thread from its log and the index.
    let second = SessionDirectory::new(rig.deps_on(store));
    let reopened = second.open_handle(&id, &CallContext::internal("test")).await.expect("open");
    assert_eq!(rows(&reopened), rows(&handle));
    assert_eq!(prompt_list(&reopened), ["again", "hello"]);

    // The first write after the open appends to the same log.
    let again = reopened.cell.view.load_full().items[2].id().clone();
    let reply = reopened.request(request("thread/rewind", json!({ "threadId": id, "opId": "op-3", "itemId": again }), "op-3")).await.expect("rewind");
    let Reply::Value(value) = reply else { panic!() };
    assert_eq!(value["text"], "again");
    eventually_on!(&[&reopened.cell.stepped], || (rows(&reopened).len() == 2).then_some(())).await;
    eventually_on!(&[&reopened.cell.stepped], || (prompt_list(&reopened) == ["hello"]).then_some(())).await;
}
