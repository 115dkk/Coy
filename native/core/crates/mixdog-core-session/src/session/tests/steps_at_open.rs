//! Coy: the steps that a session keeps are in its state from the first moment in which somebody can read it (ADR 0036).

use super::*;

/// Whoever waits for a session comes in at the end of its recovery, on another thread, and reads the view that is there. Without the list in it
/// the steps stayed away: nothing tells of a list that has not changed. They were missing in about every fourth opening, hence so many of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_that_is_opened_shows_its_steps_at_once() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let rig = Rig::new();
    let first = Arc::new(SessionDirectory::new(rig.deps_on(store.clone())));
    let handle = start_thread(&first).await;
    let todo = json!({ "phases": [{ "name": "Tasks", "tasks": [{ "content": "Write it", "status": "in_progress" }] }], "updatedAt": 1 });
    let threads = crate::session::thread_state::SessionThreads::new(first.clone());
    let list = json!({ "todo": todo }).as_object().cloned().unwrap();
    mixdog_core_ports::ports::threads::ThreadState::patch_header(&threads, &handle.id, list, Vec::new()).await.expect("the list");

    for opening in 0..60 {
        let directory = SessionDirectory::new(rig.deps_on(store.clone()));
        let opened = directory.open_handle(&handle.id, &CallContext::internal("test")).await.expect("open");
        let state = serde_json::to_value(&opened.cell.view.load_full().state).unwrap();
        assert_eq!(state["todo"]["phases"][0]["tasks"][0]["content"], "Write it", "opening {opening}");
        eventually_on!(&[&opened.cell.stepped], || settled_idle(&opened).then_some(())).await;
    }
}
