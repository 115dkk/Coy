//! Coy: a session whose turn another model finished for a stopped one is on its own model again when the turn is over (ADR 0037).

use super::super::testing::awaiting;
use super::*;

use mixdog_agent::agent_tool::flow::seams::{Refused, TurnResult};
use mixdog_agent::lent_turn::header::{KEY, lend, own};
use mixdog_agent::lent_turn::{Stop, tell};
use mixdog_agent::response::Termination;
use mixdog_store::schema::blob::Slot;
use mixdog_store::schema::record::{Header, HeaderChange, MetaRecord, Record};

fn obj(value: Value) -> Header {
    value.as_object().cloned().unwrap()
}

/// What the hop onto the picked model writes, over the header that the run was started with.
fn hop(header: &Header) -> HeaderChange {
    let mut change = HeaderChange { set: obj(json!({ "provider": "local", "model": "fixture", "tools": ["load_tool"] })), ..HeaderChange::default() };
    lend(header, &mut change, "turn", 5);
    change
}

fn notices(handle: &SessionHandle) -> Vec<String> {
    let view = handle.cell.view.load_full();
    let code = |item: &Arc<ThreadItem>| match item.as_ref() {
        ThreadItem::StatusRow { kind, meta, .. } if kind == "notice" => meta.ext.get("code").and_then(Value::as_str).map(str::to_owned),
        _ => None,
    };
    view.items.iter().filter_map(code).collect()
}

async fn on_claude(directory: &Arc<SessionDirectory>) -> Arc<SessionHandle> {
    let handle = start_thread(directory).await;
    let route = obj(json!({ "provider": "anthropic", "model": "claude-opus-5-1", "tools": ["read"] }));
    let threads = crate::session::thread_state::SessionThreads::new(directory.clone());
    mixdog_core_ports::ports::threads::ThreadState::patch_header(&threads, &handle.id, route, Vec::new()).await.expect("the route");
    handle
}

/// How a turn ends that was lent: as an answer, as a failure, or stopped by the person.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn however_a_lent_turn_ends_the_session_has_its_own_model_and_tools_again() {
    for end in ["answered", "failed", "stopped"] {
        let rig = Rig::new();
        let seen = Arc::new(tokio::sync::Notify::new());
        let told = seen.clone();
        rig.set_script(Arc::new(move |run| {
            let told = told.clone();
            Box::pin(async move {
                run.port.input_durable().await.expect("input durable");
                run.port.save_header(hop(&run.header)).await.expect("the hop");
                told.notify_one();
                match end {
                    "answered" => RunOutcome::Completed(Box::default()),
                    "failed" => RunOutcome::Failed(mixdog_protocol::TurnError { message: "broken".into(), data: json!({}), provider_error: None }),
                    _ => {
                        run.cancel.cancelled().await;
                        RunOutcome::Interrupted
                    }
                }
            })
        }));
        let directory = Arc::new(SessionDirectory::new(rig.deps_on(rig.store.clone())));
        let handle = on_claude(&directory).await;
        let started = turn(&handle, "go", "op-lent").await;
        awaiting(|| "the hop".to_owned(), seen.notified()).await;
        if end == "stopped" {
            let header = handle.cell.header.load_full();
            assert_eq!((&header["model"], &own(&header)["model"]), (&json!("fixture"), &json!("claude-opus-5-1")), "while it is lent");
            // The person sees who runs, and picks from the session's own model.
            let Reply::Value(read) = handle.request(request("thread/read", json!({ "threadId": handle.id }), "op-read")).await.expect("read") else {
                panic!("a value")
            };
            let route = &read["state"]["route"];
            assert_eq!((&route["model"], &route["sessionModel"]), (&json!("claude-opus-5-1"), &json!("fixture")));
            handle.interrupt(&TurnId::from(started["turnId"].as_str().expect("a turn")), None).expect("stopped");
        }
        eventually_on!(&[&rig.store.committed, &handle.cell.stepped], || settled_idle(&handle).then_some(())).await;
        let header = handle.cell.header.load_full();
        assert_eq!((&header["provider"], &header["model"], &header["tools"]), (&json!("anthropic"), &json!("claude-opus-5-1"), &json!(["read"])), "{end}");
        assert!(!header.contains_key(KEY), "{end}");
    }
}

/// The core died while the other model had the turn. The session is on its own model before anybody reads it or starts a turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_whose_core_died_in_a_lent_turn_opens_on_its_own_model() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    let lent = Arc::new(tokio::sync::Notify::new());
    let told = lent.clone();
    rig.set_script(Arc::new(move |run| {
        let told = told.clone();
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            run.port.save_header(hop(&run.header)).await.expect("the hop");
            told.notify_one();
            std::future::pending::<RunOutcome>().await
        })
    }));
    let first = Arc::new(SessionDirectory::new(rig.deps_on(store.clone())));
    let handle = on_claude(&first).await;
    turn(&handle, "go", "op-1").await;
    awaiting(|| "the hop".to_owned(), lent.notified()).await;

    let second = SessionDirectory::new(rig.deps_on(store));
    let reopened = second.open_handle(&handle.id, &CallContext::internal("test")).await.expect("open");
    eventually_on!(&[&reopened.cell.stepped], || settled_idle(&reopened).then_some(())).await;
    let header = reopened.cell.header.load_full();
    assert_eq!((&header["model"], &header["tools"], header.contains_key(KEY)), (&json!("claude-opus-5-1"), &json!(["read"]), false));
}

/// Where the run has said why nobody goes on, with the reasons of both models, the end of the turn does not say one of them again.
#[tokio::test]
async fn a_turn_that_ends_with_both_reasons_is_not_told_a_third_time() {
    let stop = Stop { topic: Some("cyber".into()) };
    let went_on = tell::goes_on("Opus", "Fixture", &stop);
    for (told, codes) in [
        (vec![went_on.clone(), tell::stopped_too("Opus", "Fixture", &stop, None)], vec!["safeguard-fallback", "safeguard-fallback-stopped"]),
        (vec![tell::cannot("Opus", "Fixture", &stop, &tell::Why::new("auth"))], vec!["safeguard-fallback-unavailable"]),
        (vec![went_on], vec!["safeguard-fallback", "safety-refusal"]),
        (Vec::new(), vec!["safety-refusal"]),
    ] {
        let rig = Rig::new();
        rig.set_script(Arc::new(move |run| {
            let told = told.clone();
            Box::pin(async move {
                run.port.input_durable().await.expect("input durable");
                for line in told {
                    run.port.coded_notice(line.message, mixdog_agent::env::Tone::Warn, line.notice).await.expect("told");
                }
                RunOutcome::Completed(Box::new(TurnResult { termination: Some(Termination::Refusal), ..TurnResult::default() }))
            })
        }));
        let directory = SessionDirectory::new(rig.deps_on(rig.store.clone()));
        let handle = start_thread(&directory).await;
        turn(&handle, "go", "op-told").await;
        eventually_on!(&[&rig.store.committed, &handle.cell.stepped], || idle(&handle).then_some(())).await;
        assert_eq!(notices(&handle), codes);
    }
}

/// Whoever has access to Anthropic's Cyber Verification Program is told that it was not enough, and not that others are let through.
#[tokio::test]
async fn a_refusal_names_the_access_that_the_account_has() {
    for access in [None, Some("CVP: Defense Access")] {
        let rig = Rig::new();
        rig.set_script(Arc::new(move |run| {
            Box::pin(async move {
                run.port.input_durable().await.expect("input durable");
                let refusal = Some(Refused { category: "cyber".into(), access: access.map(str::to_owned) });
                RunOutcome::Completed(Box::new(TurnResult { termination: Some(Termination::Refusal), refusal, ..TurnResult::default() }))
            })
        }));
        let directory = SessionDirectory::new(rig.deps_on(rig.store.clone()));
        let handle = start_thread(&directory).await;
        turn(&handle, "go", "op-access").await;
        eventually_on!(&[&rig.store.committed, &handle.cell.stepped], || idle(&handle).then_some(())).await;
        let view = handle.cell.view.load_full();
        let params = view.items.iter().find_map(|item| match item.as_ref() {
            ThreadItem::StatusRow { kind, meta, .. } if kind == "notice" => meta.ext.get("params").cloned(),
            _ => None,
        });
        let told = match access {
            Some(access) => json!({ "category": "cyber", "access": access }),
            None => json!({ "category": "cyber" }),
        };
        assert_eq!(params, Some(told));
    }
}

/// The window that the meter shows is the session's own after the turn, also where the store takes its time with the way back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_window_shown_after_a_lent_turn_is_the_sessions_own() {
    use super::super::thread_context::ContextStatusHost;
    use mixdog_core_api::error::CoreError;

    /// Reads the header that is stored, as the live one does.
    #[derive(Default)]
    struct Stored {
        of: std::sync::OnceLock<Arc<SessionHandle>>,
        read: tokio::sync::Notify,
        /// It was read while the picked model stood there.
        of_the_picked: std::sync::atomic::AtomicBool,
    }
    #[async_trait::async_trait]
    impl ContextStatusHost for Stored {
        async fn context_status(&self, _: Option<ThreadId>, _: Option<Value>) -> Result<Value, CoreError> {
            Ok(Value::Null)
        }
        async fn header_status(&self, _: ThreadId) -> Result<Value, CoreError> {
            let Some(handle) = self.of.get() else { return Ok(Value::Null) };
            let picked = handle.cell.header.load()["model"] == "fixture";
            self.of_the_picked.fetch_or(picked, std::sync::atomic::Ordering::SeqCst);
            self.read.notify_waiters();
            Ok(json!({ "contextWindow": if picked { 200_000 } else { 500_000 } }))
        }
    }

    let rig = Rig::new();
    rig.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            run.port.save_header(hop(&run.header)).await.expect("the hop");
            RunOutcome::Completed(Box::default())
        })
    }));
    let status = Arc::new(Stored::default());
    let mut deps = rig.deps_parts(rig.store.clone());
    deps.context_status = status.clone();
    let directory = Arc::new(SessionDirectory::new(Arc::new(deps)));
    let handle = on_claude(&directory).await;
    assert!(status.of.set(handle.clone()).is_ok());
    let way_back =
        |record: &Record| matches!(record, Record::Meta(MetaRecord { change: Slot::Inline(change), .. }) if change.unset.iter().any(|key| key == KEY));
    let (held, go) = rig.store.hold_record(way_back);
    turn(&handle, "go", "op-lent").await;
    awaiting(|| "the way back to reach the store".to_owned(), held.notified()).await;
    eventually_on!(&[&status.read], || status.of_the_picked.load(std::sync::atomic::Ordering::SeqCst).then_some(())).await;
    go.send(()).expect("the store waits");
    let shown = || handle.cell.view.load_full().state.context.clone().and_then(|context| context.display_context_window);
    eventually_on!(&[&rig.store.committed, &handle.cell.stepped, &status.read], || (settled_idle(&handle) && shown() == Some(500_000)).then_some(())).await;
}
