use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use mixdog_core_api::FeedSource;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_api::mock::MockConnection;
use mixdog_core_api::mock::MockFeed;
use mixdog_core_api::mock::MockLimits;
use mixdog_core_base::state::SectionFeedState;
use mixdog_protocol::ThreadSummary;
use mixdog_store::sqlite::DirtyMark;
use mixdog_store::sqlite::RowEdge;
use mixdog_store::sqlite::SqliteStore;
use mixdog_store::sqlite::StoredRow;
use mixdog_store::summary::CatalogHead;
use serde_json::Value;
use serde_json::json;

use super::LiveRows;
use super::ThreadDeletions;
use super::ThreadEdgePublisher;
use crate::session::thread_list::ListOverlay;
use crate::session::thread_list::ListRooms;
use crate::session::thread_list::LiveListOverlay;
use crate::session::thread_list::RowOverlay;
use crate::session::thread_list::ThreadListService;

struct NoOverlay;
impl ListOverlay for NoOverlay {
    fn of(&self, _: &ThreadId) -> RowOverlay {
        RowOverlay::default()
    }
}

/// The rooms of no room: every row passes.
struct TestRooms;
#[async_trait]
impl ListRooms for TestRooms {
    async fn with_rooms(&self, rows: Vec<ThreadSummary>) -> Result<Vec<ThreadSummary>, String> {
        Ok(rows)
    }
    async fn room_threads(&self) -> Result<Vec<ThreadId>, String> {
        Ok(Vec::new())
    }
}

/// The edge publisher and the delete publisher over one app feed and one index, with what the feed sends and what the gone hook
/// is told.
struct Rig {
    publisher: ThreadEdgePublisher,
    deletions: Arc<ThreadDeletions>,
    list: Arc<ThreadListService>,
    section: Arc<SectionFeedState>,
    store: Arc<SqliteStore>,
    app: MockConnection,
    gone: Arc<Mutex<Vec<String>>>,
    _data: crate::session::testing::DataDir,
}

async fn rig() -> Rig {
    rig_with_overlay(Arc::new(NoOverlay)).await
}

async fn rig_with_overlay(overlay: Arc<dyn ListOverlay>) -> Rig {
    let data = crate::session::testing::DataDir::default();
    let tokens = mixdog_rt::testing::tokens();
    let root = data.path().to_path_buf();
    let index = mixdog_rt::LaneToken::submit(tokens.maintenance_io, &mixdog_rt::CancellationToken::new(), move |lane| {
        SqliteStore::open(lane, tokens.sqlite_writer_thread, tokens.interactive_io, &root)
    })
    .expect("lane")
    .await
    .expect("job ran")
    .expect("index");
    let store = Arc::new(data.index(index));
    let workspace = Arc::new(crate::session::testing::FixedTaskWorkspace("/tasks"));
    let list = Arc::new(ThreadListService::new(store.clone(), overlay, Arc::new(TestRooms), workspace.clone()));
    let limits = MockLimits::default();
    let feed = Arc::new(MockFeed::new("app".into(), mixdog_core_api::mock::epoch(1), Arc::new(mixdog_core_api::mock::EchoView), limits));
    let app = MockConnection::new(ConnectionId(1), limits);
    let source: Arc<dyn FeedSource> = feed.clone();
    let attached = mixdog_core_api::feed::subscribe(&source, "app".into(), mixdog_core_api::feed::Window::Fixed, None, &app).unwrap();
    mixdog_core_api::sink::ConnectionSink::send_control_release(&app, bytes::Bytes::from_static(b"{}"), attached.release).unwrap();
    let section = Arc::new(SectionFeedState::new(feed));
    let deletions = ThreadDeletions::new(section.clone());
    let gone = Arc::new(Mutex::new(Vec::new()));
    let told = gone.clone();
    deletions.on_gone(Arc::new(move |id: &str| told.lock().unwrap().push(id.to_owned()))).expect("the hook is set once");
    Rig {
        publisher: ThreadEdgePublisher::new(list.clone(), section.clone(), deletions.clone(), workspace),
        deletions,
        list,
        section,
        store,
        app,
        gone,
        _data: data,
    }
}

/// A running Lead's list row, listed.
fn lead_row() -> serde_json::Value {
    json!({
        "id": "sess_lead", "owner": "cli", "agent": "lead", "sourceType": "lead", "cwd": "/tasks", "updatedAt": 1000,
        "title": "Lead", "preview": "hello", "messageCount": 3, "realTurnCount": 1,
    })
}

/// `sess_lead`'s row written so that it is no longer listed (no title, preview or message, as a cleared bot home).
fn unlisted_lead() -> serde_json::Value {
    let mut unlisted = lead_row();
    for key in ["title", "preview"] {
        unlisted[key] = json!("");
    }
    unlisted["messageCount"] = json!(0);
    unlisted
}

fn stored(row: &serde_json::Value, deleted: bool) -> StoredRow {
    StoredRow { summary: row.to_string(), archived: false, deleted, user_name: None }
}

impl Rig {
    /// The row frames the feed has sent (`thread/started`, `thread/summary/updated`, `thread/unlisted`, `thread/deleted`), as
    /// (method, id) in order, up to and including the `thread/deleted` of `sentinel`, published last as a real delete: every frame
    /// sent before it is on the connection before it.
    async fn frames_through(&self, sentinel: &str) -> Vec<(String, String)> {
        self.deletions.publish(&ThreadId::from(sentinel));
        let marker = format!(r#""method":"thread/deleted","params":{{"threadId":"{sentinel}"}}"#);
        let texts = self.app.drain_text_until(|texts| texts.iter().any(|text| text.contains(&marker))).await;
        texts
            .iter()
            .filter_map(|text| serde_json::from_str::<serde_json::Value>(&text[text.find('{')?..]).ok())
            .filter_map(|frame| {
                let method = frame["method"].as_str()?;
                let id = match method {
                    "thread/deleted" | "thread/unlisted" => frame["params"]["threadId"].as_str()?,
                    "thread/started" | "thread/summary/updated" => frame["params"]["thread"]["id"].as_str()?,
                    _ => return None,
                };
                Some((method.to_owned(), id.to_owned()))
            })
            .collect()
    }

    /// A session's row in the index, as its log's header projects it (no message).
    async fn index_header(&self, header: serde_json::Value) {
        let session = header["id"].as_str().expect("id").to_owned();
        let head = CatalogHead { session, log_id: "L".into(), base_session: None, header: header.as_object().expect("object").clone().into() };
        self.store.upsert(head, DirtyMark::Clear).await.expect("upsert");
    }

    /// `sess_lead`'s row written so that it is no longer listed, the session still there.
    async fn unlist_the_lead(&self) {
        self.publisher.publish(RowEdge { id: "sess_lead".into(), before: Some(stored(&lead_row(), false)), after: stored(&unlisted_lead(), false) }).await;
    }
}

fn frame_of(method: &str, id: &str) -> (String, String) {
    (method.to_owned(), id.to_owned())
}

/// A row that stops being listed is told to the clients as `thread/unlisted`, so they drop its roster row, and never as
/// `thread/deleted`: the session still exists.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_row_that_stops_being_listed_is_announced_unlisted_not_deleted() {
    let rig = rig().await;
    rig.unlist_the_lead().await;
    assert_eq!(
        rig.frames_through("sess_sentinel").await,
        [frame_of("thread/unlisted", "sess_lead"), frame_of("thread/deleted", "sess_sentinel")],
        "the unlisted row is announced unlisted; only the real delete is announced deleted"
    );
}

/// A row that stops being listed runs what ends with a conversation's presence in the catalog: the gone hook, which ends a paired
/// phone's downloads (`workspace.session_removed`) and the notifier's state for the row (`row_gone`), is told before the
/// notification leaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_row_that_stops_being_listed_tells_the_gone_hook() {
    let rig = rig().await;
    rig.unlist_the_lead().await;
    assert_eq!(*rig.gone.lock().unwrap(), ["sess_lead"]);
}

/// The delete mark's own row write announces nothing: the delete itself publishes `thread/deleted` (`purge.rs`), once, never
/// `thread/unlisted`, and that publication tells the gone hook before it leaves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_real_delete_is_announced_once_by_the_delete() {
    let rig = rig().await;
    rig.publisher.publish(RowEdge { id: "sess_lead".into(), before: Some(stored(&lead_row(), false)), after: stored(&lead_row(), true) }).await;
    assert_eq!(rig.frames_through("sess_lead").await, [frame_of("thread/deleted", "sess_lead")], "one `thread/deleted`, from the delete");
    assert_eq!(*rig.gone.lock().unwrap(), ["sess_lead"]);
}

/// A live change (a turn or an approval) of a session the catalog shows but the roster does not list (a title with no word in
/// it, no message) sends no row: the live path decides "listed" by the rule the writes do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_live_change_of_a_row_that_is_not_listed_sends_no_row() {
    let rig = rig().await;
    rig.index_header(json!({ "id": "sess_hidden", "title": "...", "cwd": "/tasks", "createdAt": 1000, "updatedAt": 1000 })).await;
    LiveRows::publish_current(&rig.list, &rig.section, &ThreadId::from("sess_hidden"), false).await;
    assert_eq!(rig.frames_through("sess_sentinel").await, [frame_of("thread/deleted", "sess_sentinel")], "the unlisted row went out");
}

async fn quota_list(directory: Arc<crate::session::SessionDirectory>, id: &ThreadId) -> Rig {
    let bots = Arc::new(mixdog_services::task_reports::host::BotWork::new(Arc::new(|_| {})));
    let rig = rig_with_overlay(Arc::new(LiveListOverlay::new(directory.clone(), bots))).await;
    rig.index_header(json!({ "id": id, "title": "Report", "cwd": "/tasks", "createdAt": 1000, "updatedAt": 1000,
        "readState": { "messageCount": 0, "revision": 0 } }))
        .await;
    let publisher = ThreadEdgePublisher::new(rig.list.clone(), rig.section.clone(), rig.deletions.clone(), rig.publisher.task_workspace.clone());
    directory.set_live_rows(LiveRows::new(rig.list.clone(), rig.section.clone(), super::ThreadEdges::start(publisher))).unwrap();
    rig
}

impl Rig {
    async fn listed_row(&self) -> Value {
        use mixdog_core_api::call::Reply;
        use mixdog_core_api::service::DomainService;
        let request = crate::session::tests::request("thread/list", json!({}), "list");
        let Reply::Value(page) = self.list.call(request).await.expect("thread/list") else { panic!("expected a page") };
        assert_eq!(page["data"].as_array().unwrap().len(), 1);
        page["data"][0].clone()
    }

    async fn next_summary(&self) -> Value {
        self.summary_when(|_| true).await
    }

    async fn summary_when(&self, wanted: impl Fn(&Value) -> bool) -> Value {
        let update = |text: &String| -> Option<Value> {
            let frame: Value = serde_json::from_str(&text[text.find('{')?..]).ok()?;
            let row = &frame["params"]["thread"];
            (frame["method"] == "thread/summary/updated" && wanted(row)).then(|| row.clone())
        };
        let received = self.app.drain_text_until(|frames| frames.iter().any(|text| update(text).is_some()));
        let frames = tokio::time::timeout(std::time::Duration::from_secs(10), received).await.expect("a summary update");
        frames.iter().find_map(update).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quota_changes_update_the_list_even_before_the_thread_is_opened() {
    use mixdog_core_base::quota_resume::QuotaResumeStore;
    let sessions = crate::session::testing::Rig::new();
    let id = ThreadId::from("sess_lead");
    let request = json!({ "sessionId": id, "turnKey": "turn:a", "provider": "test", "resetAt": 1_800_000_000_123_i64 });
    let entry = sessions.quota.schedule(&request).await.unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let store = QuotaResumeStore::open(sessions._data.path(), tokens.durability_io, mixdog_rt::CancellationToken::new()).await.unwrap();
    let store = Arc::new(store);
    let mut deps = sessions.deps_parts(sessions.store.clone());
    deps.quota.goals = mixdog_core_goal::goal::quota::GoalQuotaResume::new(store.clone(), Arc::new(sessions.goals.clone()));
    let directory = Arc::new(crate::session::SessionDirectory::new(Arc::new(deps)));
    let rig = quota_list(directory.clone(), &id).await;
    let mut row = rig.listed_row().await;
    assert_eq!(row["quotaResumeAt"], entry.public()["resetAt"]);
    store.defer(id.as_str(), Some(entry.generation), &json!({ "resetAt": 1_800_000_002_000_i64 })).await.unwrap().unwrap();
    row["quotaResumeAt"] = json!(1_800_000_002_000_i64);
    assert_eq!(rig.next_summary().await, row);
    assert_eq!(rig.listed_row().await, row);
    assert!(store.cancel(id.as_str(), None).await.unwrap());
    row.as_object_mut().unwrap().remove("quotaResumeAt");
    assert_eq!(rig.next_summary().await, row);
    assert_eq!(rig.listed_row().await, row);
    store.schedule(&request).await.unwrap();
    row["quotaResumeAt"] = request["resetAt"].clone();
    assert_eq!(rig.next_summary().await, row);
    assert_eq!(store.cancel_automatic().await.unwrap(), 1);
    row.as_object_mut().unwrap().remove("quotaResumeAt");
    assert_eq!(rig.next_summary().await, row);
    assert_eq!(rig.listed_row().await, row);
    assert!(directory.handle(&id).is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_list_loses_the_quota_time_when_the_turn_resumes() {
    use crate::session::actor::Inbox;
    use crate::session::quota_resume_scheduler::FireOutcome;
    use crate::session::seams::RunOutcome;
    use crate::session::tests::{start_routed_thread, turn};
    let sessions = crate::session::testing::Rig::new();
    sessions.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.unwrap();
            RunOutcome::Failed(crate::session::testing::quota_error(5000))
        })
    }));
    let directory = Arc::new(crate::session::SessionDirectory::new(sessions.deps()));
    let handle = start_routed_thread(&directory).await;
    let rig = quota_list(directory, &handle.id).await;
    assert!(rig.listed_row().await.get("quotaResumeAt").is_none());
    turn(&handle, "write the report", "op-1").await;
    let entry = crate::eventually_on!(&[&sessions.quota_changed, &handle.cell.stepped], || sessions.quota.entry(handle.id.as_str())).await;
    crate::eventually_on!(&[&handle.cell.stepped], || {
        let view = handle.cell.view.load_full();
        (view.summary.quota_resume_at == Some(5000) && !handle.cell.retry_blocked.load(std::sync::atomic::Ordering::SeqCst)).then_some(())
    })
    .await;
    let waiting = rig.summary_when(|row| row.get("quotaResumeAt").is_some()).await;
    assert_eq!(waiting["quotaResumeAt"], entry.public()["resetAt"]);
    assert_eq!(rig.listed_row().await["quotaResumeAt"], entry.public()["resetAt"]);
    sessions.set_script(Arc::new(|run| {
        Box::pin(async move {
            run.port.input_durable().await.unwrap();
            run.cancel.cancelled().await;
            RunOutcome::Interrupted
        })
    }));
    drop(rig.app.drain_text());
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle.inbox.send(Inbox::QuotaResumeFire { generation: entry.generation, tx }).await.unwrap();
    assert_eq!(rx.await.unwrap(), Ok(FireOutcome::Fired));
    let resumed = rig.summary_when(|row| row["working"] == true).await;
    assert!(resumed.get("quotaResumeAt").is_none());
    assert!(rig.listed_row().await.get("quotaResumeAt").is_none());
    crate::eventually_on!(&[&handle.cell.stepped], || handle.cell.view.load_full().summary.quota_resume_at.is_none().then_some(())).await;
}
