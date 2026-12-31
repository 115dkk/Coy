use std::collections::VecDeque;
use std::sync::Mutex;

use mixdog_ai::catalog::CatalogPricing;
use mixdog_ai::registry::accounted::{AccountedAdapter, AccountingDeps};
use mixdog_ai::registry::accounting::{UsageRow, UsageSink};
use mixdog_ai::warmer::Warmer;
use mixdog_ai::warmer::chain::{WarmDeps, WarmRequest, WarmTarget, WarmTimers};
use mixdog_ai::warmer::plan::Prices;
use mixdog_ai::warmer::process::TokioTimers;
use mixdog_ai::warmer::stores::{GapRules, GapStore, TouchStore};
use mixdog_ai::warmer::stream::{WarmFailure, WarmUsage};
use mixdog_core_api::domain::keepalive::KeepaliveSchedule;
use mixdog_core_api::domain::mock::MockProvider;
use mixdog_core_api::domain::provider::{Content, DeliveryState, Message, ModelStream, ProviderAdapter, ProviderError, StopReason, StreamEvent, Usage};
use mixdog_core_api::domain::retry::RetryPolicy;
use mixdog_core_session::session::SessionDirectory;
use mixdog_core_session::session::testing::offload_replay::item;
use mixdog_core_session::session::testing::{PinnedClock, Rig};
use mixdog_protocol::ProviderId;
use mixdog_store::schema::blob::Slot;

use crate::run_host::cache_keeper::KeeperParts;
use crate::run_host::compaction_world::tests::services;
use crate::run_host::compose_parts::LateDirectory;
use crate::run_host::side_question_store::SideMaterial;

use super::*;

async fn resting() -> (Rig, Arc<SessionDirectory>, ThreadId) {
    let rig = Rig::new();
    let thread = ThreadId::from("sess_edit");
    let header = json!({"cwd":"/ws", "provider":"anthropic", "model":"claude-opus-4-7"});
    let creator = SessionDirectory::new(rig.deps());
    creator.create_with_id(thread.clone(), header.as_object().unwrap().clone(), json!({})).await.unwrap();
    rig.store.seed(&thread, conversation().iter().map(|(id, row)| item(id.as_str().to_owned(), row)).collect());
    let directory = Arc::new(SessionDirectory::new(rig.deps()));
    (rig, directory, thread)
}

#[tokio::test]
async fn a_quarter_of_the_whole_context_must_be_recoverable() {
    let (_rig, directory, thread) = resting().await;
    let mut rows = directory.model_context(&thread).read().await.unwrap();
    let list = listed_of(&rows);
    let at = list.removable() * 4;
    assert_eq!(idle_outline(&directory, &thread, &rows, at).await, Some(list));
    assert_eq!(idle_outline(&directory, &thread, &rows, at + 1).await, None, "instructions and tools count too");
    rows[2].1["content"] = json!("different output".repeat(4_000));
    assert_eq!(idle_outline(&directory, &thread, &rows, 1).await, None, "the large result has no matching original and the rows outweigh the last send");
}

struct NoRefresh;

#[async_trait]
impl WarmDeps for NoRefresh {
    fn now(&self) -> f64 {
        1_000.0
    }
    fn timers(&self) -> &dyn WarmTimers {
        &TokioTimers
    }
    async fn enabled(&self) -> bool {
        false
    }
    fn read_config_enabled(&self) -> bool {
        false
    }
    fn turn_in_flight(&self, _: &str) -> bool {
        false
    }
    async fn last_sent_request(&self, _: &str) -> Result<Option<Arc<dyn WarmRequest>>, String> {
        Ok(None)
    }
    async fn providers_ready(&self) {}
    async fn provider_current(&self, _: &dyn WarmRequest) -> bool {
        false
    }
    async fn prices(&self, _: &dyn WarmRequest, _: f64, _: f64) -> Result<Prices, String> {
        Ok(Prices::default())
    }
    async fn send(
        &self,
        _: &dyn WarmRequest,
        _: &WarmTarget,
        _: &CancellationToken,
        _: &mut (dyn for<'u> FnMut(&'u WarmUsage) + Send),
    ) -> Result<WarmUsage, WarmFailure> {
        panic!("no refresh")
    }
    async fn record_usage(&self, _: &dyn WarmRequest, _: &WarmUsage, _: f64, _: &str) -> Result<(), String> {
        panic!("no refresh")
    }
    fn log(&self, _: &str) {}
}

struct Answer(VecDeque<StreamEvent>);

#[async_trait]
impl ModelStream for Answer {
    async fn next(&mut self) -> Option<Result<StreamEvent, ProviderError>> {
        self.0.pop_front().map(Ok)
    }
    fn delivery(&self) -> DeliveryState {
        DeliveryState::Accepted
    }
    fn on_wire_left(&mut self, _: Arc<dyn Fn() + Send + Sync>) {}
}

struct Head {
    inner: MockProvider,
    answer: &'static str,
    stop: StopReason,
    sent: Mutex<Vec<Arc<ModelRequest>>>,
    ledger: Mutex<Vec<UsageRow>>,
}

#[async_trait]
impl UsageSink for Head {
    async fn record_queued(&self, row: UsageRow) -> Result<(), String> {
        self.ledger.lock().unwrap().push(row);
        Ok(())
    }
}

#[async_trait]
impl ProviderAdapter for Head {
    fn release_send(&self, _: &str) {}
    fn id(&self) -> &ProviderId {
        self.inner.id()
    }
    fn codec(&self) -> &dyn WireCodec {
        self.inner.codec()
    }
    fn retry_policy(&self) -> &RetryPolicy {
        self.inner.retry_policy()
    }
    fn keepalive(&self) -> &KeepaliveSchedule {
        self.inner.keepalive()
    }
    async fn attempt(&self, request: Arc<ModelRequest>) -> Result<Box<dyn ModelStream>, ProviderError> {
        self.sent.lock().unwrap().push(request);
        Ok(Box::new(Answer(VecDeque::from([
            StreamEvent::TextDelta(self.answer.into()),
            StreamEvent::Usage(Usage { input_tokens: 400, cache_read_tokens: 20_000, output_tokens: 43, ..Usage::default() }),
            StreamEvent::Completed { stop: Some(self.stop.clone()), pricing_model: None, request_ms: None },
        ]))))
    }
}

async fn setup(
    rig: &Rig,
    directory: &Arc<SessionDirectory>,
    answer: &'static str,
    stop: StopReason,
    reminder: Option<&str>,
) -> (Arc<CacheKeeper>, SideMaterial, Arc<Head>) {
    let root = rig._data.path();
    let services = services(root, json!({}), rig.sensitive.clone()).await;
    let io = mixdog_rt::testing::tokens().durability_io;
    let touches = Arc::new(TouchStore::open(root.join("touches.json"), io, Arc::new(|_| {}), Arc::new(|| 1_000.0)).await.unwrap());
    let rules = GapRules { lookback_ms: 86_400_000.0, window_ms: 3_600_000.0, min_ms: 60_000.0 };
    let gaps = Arc::new(GapStore::open(root.join("gaps.json"), io, rules, Arc::new(|_| {}), Arc::new(|| 1_000.0)).await.unwrap());
    let late = Arc::new(LateDirectory::default());
    late.bind(directory);
    let keeper = CacheKeeper::new(KeeperParts {
        warmer: Warmer::new(Arc::new(NoRefresh), touches.clone(), gaps),
        touches,
        config: services.config,
        prices: Arc::new(|_, _, _| Prices::default()),
        store: Arc::default(),
        directory: late,
        clock: PinnedClock::new(1_000),
    });
    let head = Arc::new(Head { inner: MockProvider::new([]), answer, stop, sent: Mutex::default(), ledger: Mutex::default() });
    let sink = head.clone();
    let pricing = Arc::new(CatalogPricing(services.summaries.deps.catalog.clone()));
    let deps = AccountingDeps::new(pricing, Arc::new(move || Some(sink.clone())));
    let provider = AccountedAdapter::wrap(head.clone(), "anthropic", Arc::new(deps));
    let mut messages = vec![Message::new(Role::System, Content::Text("rules for this project".into()))];
    messages.extend(conversation().iter().take(6).map(|(_, row)| message_of(row).unwrap().message));
    let options = RequestOptions {
        source_type: Some("main".into()),
        session_id: Some("wire-session".into()),
        send_group: Some("original".into()),
        model_parameters: Some(json!({"messageThreads":false, "cacheStrategy":{"tools":"1h", "system":"1h", "tier3":"1h", "messages":"5m"}})),
        ..RequestOptions::default()
    };
    let tools = ["shell", "write"].map(|name| ToolDefinition {
        name: name.into(),
        description: name.into(),
        input_schema: json!({"type":"object"}),
        defer_loading: false,
        freeform: None,
    });
    let saved = ModelRequest { model: "claude-opus-4-7".into(), messages, tools: tools.to_vec(), options };
    let request = Arc::new(mixdog_agent::with_tail_reminder(&saved, reminder));
    (keeper, SideMaterial { request, provider }, head)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_before_the_send_spends_nothing_and_stopping_after_it_keeps_the_context() {
    let (rig, directory, thread) = resting().await;
    let (keeper, material, head) = setup(&rig, &directory, DECISION, StopReason::EndTurn, None).await;
    let rows = directory.model_context(&thread).read().await.unwrap();
    let list = idle_outline(&directory, &thread, &rows, 20_000).await.unwrap();
    assert!(!tidy_at_rest(&keeper, &thread, rows.clone(), list.clone(), material.clone(), &|| false).await);
    assert!(head.sent.lock().unwrap().is_empty());
    let idle = || head.sent.lock().unwrap().is_empty();
    assert!(!tidy_at_rest(&keeper, &thread, rows.clone(), list, material, &idle).await);
    assert_eq!(head.ledger.lock().unwrap().len(), 1);
    assert_eq!(directory.model_context(&thread).read().await.unwrap(), rows);
    assert_eq!(directory.history_records(&thread).await.unwrap().len(), rows.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_row_for_an_unfinished_empty_or_superseded_edit() {
    for (answer, stop, moved) in [
        (r#"{"do":"remove","ids":[1]}"#, StopReason::EndTurn, false),
        (r#"{"do":"finish"}"#, StopReason::EndTurn, false),
        (DECISION, StopReason::MaxTokens, false),
        (DECISION, StopReason::ContentFilter, false),
        (DECISION, StopReason::EndTurn, true),
    ] {
        let (rig, directory, thread) = resting().await;
        let (keeper, material, head) = setup(&rig, &directory, answer, stop, None).await;
        let rows = directory.model_context(&thread).read().await.unwrap();
        let list = idle_outline(&directory, &thread, &rows, 20_000).await.unwrap();
        if moved {
            rig.store.seed(&thread, vec![item("new".into(), &json!({"role":"user", "content":"go on"}))]);
        }
        let current = directory.model_context(&thread).read().await.unwrap();
        assert!(!tidy_at_rest(&keeper, &thread, rows, list, material, &|| true).await);
        assert_eq!(directory.model_context(&thread).read().await.unwrap(), current);
        assert_eq!(directory.history_records(&thread).await.unwrap().len(), current.len());
        assert_eq!(head.sent.lock().unwrap().len(), 1);
        assert_eq!(head.ledger.lock().unwrap().len(), 1);
    }
}

const DECISION: &str = "{\"do\":\"remove\",\"ids\":[2]}\n{\"do\":\"note\",\"id\":1,\"text\":\"wrote a.rs\"}\n{\"do\":\"finish\"}";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_fork_on_the_exact_saved_prefix_is_billed_and_the_edit_can_be_undone() {
    for reminder in [None, Some("This is the reminder from the saved request.")] {
        let (rig, directory, thread) = resting().await;
        let (keeper, material, head) = setup(&rig, &directory, DECISION, StopReason::EndTurn, reminder).await;
        let saved = material.request.clone();
        let whole = directory.model_context(&thread).read().await.unwrap();
        let list = idle_outline(&directory, &thread, &whole, 20_000).await.unwrap();
        assert!(tidy_at_rest(&keeper, &thread, whole.clone(), list, material, &|| true).await);
        {
            let requests = head.sent.lock().unwrap();
            let [fork] = requests.as_slice() else { panic!("one request") };
            assert_eq!(fork.options.request_kind.as_deref(), Some("context-edit"));
            assert!(fork.options.send_group.is_none());
            assert_ne!(fork.options.transport_scope, saved.options.transport_scope);
            let (prompt, prefix) = fork.messages.split_last().unwrap();
            assert_eq!(prefix, saved.messages);
            assert_eq!(prompt.role, Role::User);
            let Content::Text(text) = &prompt.content else { panic!("one instruction") };
            for expected in ["nobody waits", "\"do\":\"finish\"", "\"id\":\"2\"", "cargo test", "\"tokens\":15750"] {
                assert!(text.contains(expected), "missing {expected} in {text}");
            }
            assert!(!text.contains("\"show\"") && !text.contains("The docs."));
            for (wire, _, codec) in wires().into_iter().filter(|(name, _, _)| matches!(*name, "chat" | "anthropic")) {
                let before = codec.encode(&saved).unwrap().body;
                let sent = codec.encode(fork).unwrap().body;
                let body: Value = serde_json::from_slice(&sent).unwrap();
                let last = body["messages"].as_array().unwrap().last().unwrap();
                assert!(last.to_string().contains("nobody waits"));
                if wire == "anthropic" {
                    assert!(body["messages"].to_string().contains("cache_control"));
                    if reminder.is_some() {
                        // Anthropic lays out the uncached reminder according to its position. Compare through the last mark.
                        let mark = b"\"cache_control\":";
                        let end = |bytes: &[u8]| {
                            let start = bytes.windows(mark.len()).rposition(|part| part == mark).unwrap();
                            start + bytes[start..].iter().position(|byte| *byte == b'}').unwrap() + 1
                        };
                        assert!(sent[..end(&sent)] == before[..end(&before)]);
                        continue;
                    }
                }
                // Remove exactly the new message and its comma from the bytes, not a re-encoded copy of the prefix.
                let extra = format!(",{last}");
                let start = sent.windows(extra.len()).position(|part| part == extra.as_bytes()).unwrap();
                assert!(sent[..start] == before[..start] && sent[start + extra.len()..] == before[start..], "{wire}: the prefix changed");
            }
            let usage = head.ledger.lock().unwrap();
            let [row] = usage.as_slice() else { panic!("one ledger row") };
            assert_eq!((row.session_id.as_str(), row.source_type.as_str(), row.cache_read, row.output), (thread.as_str(), "context-edit", 20_000.0, 43.0));
        }
        let history = directory.history_records(&thread).await.unwrap();
        assert_eq!(history.len(), whole.len() + 1);
        let record = history.last().unwrap();
        let Slot::Inline(row) = &record.body else { panic!("edit row") };
        assert_eq!(row["kind"], "contextEdit");
        assert_eq!(row["state"], "done");
        assert_eq!(row["entries"][0]["note"], "wrote a.rs");
        assert_eq!(row["entries"][1]["id"], "t1");
        let edited = directory.model_context(&thread).read().await.unwrap();
        assert!(edited[2].1["content"].as_str().unwrap().contains("brings it back"));
        assert_eq!(edited.last(), whole.last());
        let undo = directory.undo_context_edit(&thread, &ItemId::from(record.iid.as_str())).await.unwrap();
        assert_eq!(undo.restored, 2);
        assert_eq!(directory.model_context(&thread).read().await.unwrap(), whole);
    }
}
