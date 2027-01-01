//! The cache warmer over the product's own ports and the real thread store: sessions written by the product's writer, their
//! main-loop sends arming the chain through the side-question store, warms fired by the warmer's own timer and sent through
//! [`ProvidersWarm::send`], the request of a session that is not loaded rebuilt by [`NextRequestSource`]'s stored reads. Only
//! the clock, the timers and the provider's wire are the test's.

use std::sync::Mutex;

use futures::future::BoxFuture;
use mixdog_ai::accounts::AccountStore;
use mixdog_ai::accounts::rotation::{AccountRotation, UsageProbe};
use mixdog_ai::admission::{Admission, LaneKey, LaneSettings};
use mixdog_ai::providers::anthropic::{AnthropicCodec, AnthropicConfig, Flavor, ModelCaps};
use mixdog_ai::warmer::Warmer;
use mixdog_ai::warmer::chain::{TimerHandle, WarmDeps, WarmRequest, WarmTarget, WarmTimers};
use mixdog_ai::warmer::gate::{AccountGate, OwnServices, ProviderSwitch, QuotaResumes, UsageSnapshots};
use mixdog_ai::warmer::plan::{IDLE_RETURN_LOOKBACK_MS, IDLE_RETURN_WINDOW_MS, Prices, warm_delay_ms};
use mixdog_ai::warmer::process::{WarmProviders, WarmSessions};
use mixdog_ai::warmer::send::Deadlines;
use mixdog_ai::warmer::stores::{GapRules, GapStore, Log, Now, Touch, TouchStore};
use mixdog_ai::warmer::stream::{WarmFailure, WarmUsage};
use mixdog_core_api::domain::cache_warm::{CacheWarmSend, WarmContext};
use mixdog_core_api::domain::provider::{AccountRouting, ProviderAdapter, Usage};
use mixdog_core_ports::ports::route::RouteSession as _;
use mixdog_core_session::session::turn_ops::SideEnd;
use tokio_util::sync::CancellationToken;

use super::super::super::builder_env::CatalogCaps;
use super::super::super::warm_ports::{ProvidersWarm, SessionWarmth, SessionsWarm};
use super::*;

const MINUTE: f64 = 60_000.0;
const HOUR: f64 = 60.0 * MINUTE;
/// The world's fixed clock: every send of a session goes out at it.
const SENT: f64 = 1_700_000_000_000.0;
const STRATEGY: &str = r#"{ "tools": "none", "system": "1h", "tier3": "1h", "messages": "1h" }"#;
const ACCOUNT: &str = "00000000-0000-4000-8000-000000000001";
const OTHER_ACCOUNT: &str = "00000000-0000-4000-8000-000000000002";

fn caps(_: &str) -> Option<ModelCaps> {
    Some(ModelCaps {
        adaptive_thinking: true,
        manual_thinking: false,
        effort_levels: ["low", "medium", "high", "xhigh", "max"].iter().map(|s| (*s).to_owned()).collect(),
        ladder_stated: true,
        max_output_tokens: Some(65536),
        fast_mode: false,
        context_window: Some(500_000),
    })
}

/// A Claude route on Anthropic's own codec: it hands each turn's request to `sent` and answers from `replies` (else a plain
/// answer), and its cache-warm mode keeps each warm's request and reads the whole cached prefix.
struct ClaudeEcho {
    id: ProviderId,
    policy: RetryPolicy,
    keepalive: KeepaliveSchedule,
    codec: Arc<dyn WireCodec>,
    sent: tokio::sync::mpsc::UnboundedSender<Arc<ModelRequest>>,
    replies: Mutex<VecDeque<Vec<StreamEvent>>>,
    warms: Mutex<Vec<ModelRequest>>,
}

/// A send that wrote a 70k-token prefix at the hour's lifetime, served by `account`, with `thinking` before its answer.
fn answered(account: Option<&str>, thinking: bool) -> Vec<StreamEvent> {
    let mut events = Vec::new();
    if let Some(account) = account {
        events.push(StreamEvent::AccountRouting(AccountRouting { provider: "anthropic-oauth".into(), account_id: account.into(), session_account_id: None }));
    }
    if thinking {
        events.push(StreamEvent::ThinkingBlocks(json!([{ "type": "thinking", "thinking": "weighing the log", "signature": "sig-1" }])));
    }
    events.push(StreamEvent::Usage(Usage { input_tokens: 10, cache_write_tokens: 70_000, cache_write_1h_tokens: 70_000, ..Usage::default() }));
    events.push(StreamEvent::TextDelta("ok".into()));
    events.push(StreamEvent::Completed { stop: Some(StopReason::EndTurn), pricing_model: None, request_ms: None });
    events
}

fn claude(id: &str, replies: Vec<Vec<StreamEvent>>) -> (Arc<ClaudeEcho>, tokio::sync::mpsc::UnboundedReceiver<Arc<ModelRequest>>) {
    let (sent, heard) = tokio::sync::mpsc::unbounded_channel();
    let provider = Arc::new(ClaudeEcho {
        id: ProviderId::from(id),
        policy: RetryPolicy::codex_default(),
        keepalive: KeepaliveSchedule::SPEC,
        codec: Arc::new(AnthropicCodec::new(Flavor::OAuth, AnthropicConfig::new(Arc::new(caps)))),
        sent,
        replies: Mutex::new(replies.into()),
        warms: Mutex::default(),
    });
    (provider, heard)
}

#[async_trait]
impl ProviderAdapter for ClaudeEcho {
    fn release_send(&self, _group: &str) {}
    fn id(&self) -> &ProviderId {
        &self.id
    }
    fn codec(&self) -> &dyn WireCodec {
        &*self.codec
    }
    fn retry_policy(&self) -> &RetryPolicy {
        &self.policy
    }
    fn keepalive(&self) -> &KeepaliveSchedule {
        &self.keepalive
    }
    async fn attempt(&self, request: Arc<ModelRequest>) -> Result<Box<dyn ModelStream>, ProviderError> {
        let _ = self.sent.send(request);
        let steps = lock(&self.replies).pop_front().unwrap_or_else(|| answered(None, false));
        Ok(Box::new(Steps(VecDeque::from(steps))))
    }
    fn cache_warm(&self) -> Option<&dyn CacheWarmSend> {
        Some(self)
    }
}

#[async_trait]
impl CacheWarmSend for ClaudeEcho {
    async fn send_cache_warm(
        &self,
        request: &ModelRequest,
        _: &WarmContext<'_>,
        _: &CancellationToken,
        on_usage: &mut (dyn for<'u> FnMut(&'u WarmUsage) + Send),
    ) -> Result<WarmUsage, WarmFailure> {
        lock(&self.warms).push(request.clone());
        let usage = WarmUsage { input: 5.0, output: 1.0, output_known: true, cached: 70_000.0, ..WarmUsage::default() };
        on_usage(&usage);
        Ok(usage)
    }
}

/// The bytes of `request` on the route's wire, without the tail reminder (each send carries the one of its moment).
fn body(provider: &ClaudeEcho, request: &ModelRequest) -> Vec<u8> {
    provider.codec.encode(&mixdog_agent::without_tail_reminder(request)).expect("encodes").body.to_vec()
}

// the account gate the warm passes

struct NoProbe;

#[async_trait]
impl UsageProbe for NoProbe {
    async fn measure(&self, _: &str, _: &str, _: bool) {}
}

struct On;

impl ProviderSwitch for On {
    fn available(&self, _: &str) -> bool {
        true
    }
}

struct NotPaused;

impl QuotaResumes for NotPaused {
    fn paused(&self, _: &str) -> bool {
        false
    }
}

struct NoSnapshot;

#[async_trait]
impl UsageSnapshots for NoSnapshot {
    async fn cached(&self, _: &str) -> Option<(Vec<mixdog_ai::accounts::Window>, i64)> {
        None
    }
}

fn account_gate(dir: &std::path::Path) -> AccountGate {
    let tokens = mixdog_rt::testing::tokens();
    let store = AccountStore::new(dir.join("accounts"), mixdog_ai::oauth::CredentialIo { read: tokens.interactive_io, write: tokens.durability_io });
    let rotation = Arc::new(AccountRotation::new(store.clone(), Arc::new(NoProbe), Arc::new(mixdog_ai::oauth::SystemPace)));
    AccountGate {
        admission: Arc::new(Admission::new()),
        lane_settings: Arc::new(|_: &LaneKey| LaneSettings { adaptive: true, ..LaneSettings::default() }),
        store,
        rotation,
        switch: Arc::new(On),
        resumes: Arc::new(NotPaused),
        snapshots: Arc::new(NoSnapshot),
        scope: Arc::new(OwnServices),
        now_ms: Arc::new(|| 1_700_000_000_000),
    }
}

// the warmer's clock and timers

#[derive(Default)]
struct Mocked {
    now: Mutex<f64>,
    timers: Mutex<Vec<(f64, BoxFuture<'static, ()>)>>,
}

struct Noop;

impl TimerHandle for Noop {
    fn cancel(&self) {}
}

struct Timers(Arc<Mocked>);

impl WarmTimers for Timers {
    fn schedule(&self, delay_ms: f64, task: BoxFuture<'static, ()>) -> Box<dyn TimerHandle> {
        let at = *lock(&self.0.now) + delay_ms.max(0.0);
        lock(&self.0.timers).push((at, task));
        Box::new(Noop)
    }
}

/// The process's warm deps with the test's clock and timers: the sessions and the providers are the product's ports.
struct Deps {
    mocked: Arc<Mocked>,
    timers: Timers,
    sessions: Arc<SessionsWarm>,
    providers: Arc<ProvidersWarm>,
}

#[async_trait]
impl WarmDeps for Deps {
    fn now(&self) -> f64 {
        *lock(&self.mocked.now)
    }
    fn timers(&self) -> &dyn WarmTimers {
        &self.timers
    }
    async fn enabled(&self) -> bool {
        true
    }
    fn read_config_enabled(&self) -> bool {
        true
    }
    fn turn_in_flight(&self, session_id: &str) -> bool {
        self.sessions.turn_in_flight(session_id)
    }
    async fn last_sent_request(&self, session_id: &str) -> Result<Option<Arc<dyn WarmRequest>>, String> {
        self.sessions.last_sent_request(session_id).await
    }
    async fn providers_ready(&self) {}
    async fn provider_current(&self, request: &dyn WarmRequest) -> bool {
        self.providers.current(request).await
    }
    async fn prices(&self, _: &dyn WarmRequest, _: f64, _: f64) -> Result<Prices, String> {
        Ok(Prices { read: Some(0.5e-6), write: Some(6.25e-6), output: Some(25e-6) })
    }
    async fn send(
        &self,
        request: &dyn WarmRequest,
        target: &WarmTarget,
        cancel: &CancellationToken,
        on_usage: &mut (dyn for<'u> FnMut(&'u WarmUsage) + Send),
    ) -> Result<WarmUsage, WarmFailure> {
        self.providers.send(request, target, cancel, on_usage).await
    }
    async fn record_usage(&self, _: &dyn WarmRequest, _: &WarmUsage, _: f64, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn log(&self, _: &str) {}
}

async fn real_store(data: &std::path::Path) -> Arc<dyn mixdog_core_session::session::ThreadStore> {
    use mixdog_core_api::domain::mock::MockOwnership;
    use mixdog_core_session::session::StoreThreads;
    use mixdog_store::sqlite::SqliteStore;

    let tokens = mixdog_rt::testing::tokens();
    let root = data.to_path_buf();
    let index = mixdog_rt::LaneToken::submit(tokens.maintenance_io, &mixdog_rt::CancellationToken::new(), move |lane| {
        SqliteStore::open(lane, tokens.sqlite_writer_thread, tokens.interactive_io, &root)
    })
    .expect("lane")
    .await
    .expect("job ran")
    .expect("index");
    Arc::new(StoreThreads::over_data_dir(data, index, Arc::new(MockOwnership::default()), tokens.maintenance_io).await.expect("the thread store"))
}

/// One process: a turn world over the store, and the warmer over its ports and the warm files of `dir`, bound to the world's
/// side-question store as the composition binds it.
struct Process {
    world: World,
    mocked: Arc<Mocked>,
    warmer: Arc<Warmer>,
    touches: Arc<TouchStore>,
    gaps: Arc<GapStore>,
    sessions: Arc<SessionsWarm>,
    providers: Arc<ProvidersWarm>,
    accounts: AccountStore,
}

async fn process(provider: &Arc<ClaudeEcho>, store: &Arc<dyn mixdog_core_session::session::ThreadStore>, dir: &std::path::Path) -> Process {
    process_with(provider, store, dir, None, None).await.0
}

/// [`process`] whose sessions are offered the builtin tools of `pool` (their header's `tools` names them), with the prompt
/// cache's keeper over the agent config `kept` where one is given.
async fn process_with(
    provider: &Arc<ClaudeEcho>,
    store: &Arc<dyn mixdog_core_session::session::ThreadStore>,
    dir: &std::path::Path,
    pool: Option<Vec<Arc<dyn Tool>>>,
    kept: Option<Value>,
) -> (Process, Option<Arc<super::super::super::cache_keeper::CacheKeeper>>) {
    let surfaces = pool.is_some();
    let world =
        turn_world_full(provider.clone(), Arc::new(NoMcp), Vec::new(), false, Some(store.clone()), pool, Arc::new(MockFileService::default()), surfaces).await;
    let tokens = mixdog_rt::testing::tokens();
    let mocked = Arc::new(Mocked::default());
    *lock(&mocked.now) = SENT + 1000.0;
    let log: Log = Arc::new(|_| {});
    let clock = mocked.clone();
    let now: Now = Arc::new(move || *lock(&clock.now));
    let touches = Arc::new(TouchStore::open(dir.join("touches.json"), tokens.durability_io, log.clone(), now.clone()).await.unwrap());
    let rules = GapRules { lookback_ms: IDLE_RETURN_LOOKBACK_MS, window_ms: IDLE_RETURN_WINDOW_MS, min_ms: warm_delay_ms(5.0 * MINUTE) };
    let gaps = Arc::new(GapStore::open(dir.join("gaps.json"), tokens.durability_io, rules, log.clone(), now).await.unwrap());
    let io = mixdog_ai::oauth::CredentialIo { read: tokens.interactive_io, write: tokens.durability_io };
    let metadata = mixdog_ai::catalog::ModelsDevSource::new(Arc::new(Offline), dir.join("catalog"), io);
    let catalog = Arc::new(mixdog_ai::catalog::CatalogService::cold_start(mixdog_ai::catalog::CatalogSnapshot::default(), Vec::new(), metadata).await);
    let sessions = Arc::new(SessionsWarm::new(world.next.clone(), world.registry.clone(), CatalogCaps::with_flag(catalog.clone(), None), world.next.clone()));
    let gate = account_gate(dir);
    let accounts = gate.store.clone();
    let providers = Arc::new(ProvidersWarm::new(world.registry.clone(), catalog, Arc::new(gate), Deadlines::DEFAULT, log));
    let deps = Deps { mocked: mocked.clone(), timers: Timers(mocked.clone()), sessions: sessions.clone(), providers: providers.clone() };
    let warmer = Warmer::new(Arc::new(deps), touches.clone(), gaps.clone());
    let sends: Arc<dyn super::super::super::side_question_store::SendWarmth> = Arc::new(SessionWarmth::new(warmer.clone(), sessions.clone()));
    let Some(agent) = kept else {
        world.store.bind_warm(sends);
        return (Process { world, mocked, warmer, touches, gaps, sessions, providers, accounts }, None);
    };
    let path = dir.join("mixdog-config.json");
    #[allow(clippy::disallowed_methods, reason = "the test seeds the config file on its own thread")]
    std::fs::write(&path, json!({ "agent": agent }).to_string()).unwrap();
    let lanes = mixdog_core_config::config::ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let (config, _) = mixdog_core_config::config::Config::open(path, Arc::new(mixdog_core_api::mock::MockStatePublisher::default()), lanes).await.unwrap();
    let directory = Arc::new(super::super::super::compose_parts::LateDirectory::default());
    directory.bind(&world.directory);
    let keeper = super::super::super::cache_keeper::CacheKeeper::new(super::super::super::cache_keeper::KeeperParts {
        warmer: warmer.clone(),
        touches: touches.clone(),
        config,
        prices: Arc::new(|_, _, _| Prices { read: Some(0.5e-6), write: Some(10e-6), output: Some(25e-6) }),
        store: world.store.clone(),
        directory,
        clock: mocked.clone(),
    });
    world.store.bind_warm(Arc::new(super::super::super::cache_keeper::KeptSends::new(sends, keeper.clone())));
    (Process { world, mocked, warmer, touches, gaps, sessions, providers, accounts }, Some(keeper))
}

impl Clock for Mocked {
    fn now_ms(&self) -> i64 {
        *lock(&self.now) as i64
    }
}

impl Process {
    /// A session that came back after 2.5 hours idle, twenty times: a warm bridges its next wait.
    fn returns(&self, id: &ThreadId) {
        for i in 0..20 {
            let at = SENT - 6.0 * HOUR * f64::from(i + 1);
            self.gaps.open_gap(id.as_str(), at);
            self.gaps.close(id.as_str(), at + 2.5 * HOUR);
        }
    }

    /// One turn of `id`, settled; the request it sent.
    async fn turn(
        &self,
        heard: &mut tokio::sync::mpsc::UnboundedReceiver<Arc<ModelRequest>>,
        id: &ThreadId,
        handle: &Arc<mixdog_core_session::session::SessionHandle>,
        op: &str,
    ) -> Arc<ModelRequest> {
        let covered = handle.header_snapshot().get("turnCoverage").cloned();
        handle.request(request("turn/start", json!({ "threadId": id, "opId": op, "input": { "prompt": op } }), op)).await.expect("turn/start");
        let handed = mixdog_rt::time::timeout(Duration::from_secs(30), heard.recv()).await.expect("the turn's request within 30 s").expect("alive");
        eventually_on_awaiting(
            || format!("turn {op} settled"),
            &[handle.stepped()],
            || {
                (handle.header_snapshot().get("turnCoverage").cloned() != covered && !handle.turn_busy() && !self.sessions.turn_in_flight(id.as_str()))
                    .then_some(())
            },
        )
        .await;
        handed
    }

    /// The session leaves memory at its idle decision, as the idle clock unloads it.
    async fn unload(&self, id: &ThreadId) {
        let handle = self.world.directory.handle(id).expect("loaded");
        loop {
            let mut stepped = Box::pin(handle.stepped().notified());
            stepped.as_mut().enable();
            self.world.directory.release(id).await;
            if self.world.directory.handle(id).is_none() {
                break;
            }
            mixdog_rt::time::timeout(Duration::from_secs(30), stepped).await.expect("the thread became idle within 30 s");
        }
    }

    /// Runs every timer due by `to`, in due order, with the clock at each.
    async fn advance(&self, to: f64) {
        loop {
            let due = {
                let mut timers = lock(&self.mocked.timers);
                let first = timers.iter().enumerate().filter(|(_, t)| t.0 <= to).min_by(|a, b| a.1.0.total_cmp(&b.1.0)).map(|(i, _)| i);
                first.map(|i| timers.remove(i))
            };
            let Some((at, task)) = due else { break };
            {
                let mut now = lock(&self.mocked.now);
                *now = now.max(at);
            }
            task.await;
        }
        let mut now = lock(&self.mocked.now);
        *now = now.max(to);
    }

    fn close(&self) -> mixdog_core_session::session::close::SessionClose {
        mixdog_core_session::session::close::SessionClose::new(
            self.world.directory.clone(),
            self.world.registry.clone(),
            Arc::new(mixdog_core_session::session::testing::NoShells),
            Arc::new(mixdog_tools::fs::ReadState::new(None)),
        )
    }
}

fn strategy() -> Value {
    serde_json::from_str(STRATEGY).unwrap()
}

/// A session of `header` (with the hour strategy) sent once and armed: the process, the session, the request it sent.
async fn armed(
    provider: &Arc<ClaudeEcho>,
    heard: &mut tokio::sync::mpsc::UnboundedReceiver<Arc<ModelRequest>>,
    store: &Arc<dyn mixdog_core_session::session::ThreadStore>,
    dir: &std::path::Path,
    mut header: Value,
) -> (Process, ThreadId, Arc<ModelRequest>) {
    header["providerCacheOpts"] = json!({ "cacheStrategy": strategy() });
    let p = process(provider, store, dir).await;
    let (id, handle) = started_thread(&p.world, header).await;
    p.returns(&id);
    let handed = p.turn(heard, &id, &handle, "op-1").await;
    let chain = p.warmer.chain_state(id.as_str()).expect("the settled send armed the chain");
    assert_eq!((chain.ttl_ms, chain.touch_at), (HOUR, SENT), "the hour the send wrote, from its send");
    (p, id, handed)
}

fn anthropic() -> Value {
    json!({ "provider": "anthropic", "model": "claude-opus-5-5" })
}

/// The request a session's stored rebuild warms is the request its next send would be, through the one assembly path the
/// turn takes: the header's deferred and MCP tools the request boundary adds, the thinking of the answered turn and the
/// session's own effort are all in the warm's body, which equals the body the session last sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stored_warm_sends_the_body_the_session_last_sent_with_its_deferred_tools_thinking_and_effort() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", vec![answered(None, true), answered(None, false)]);
    // The request boundary adds the deferred catalog's tools beside the session's own, never to a request that has none.
    let p = process_with(&provider, &store, data.path(), Some(vec![Arc::new(Says(named_spec("grep"), "found".into()))]), None).await.0;
    let mcp = mixdog_core_api::domain::tool::StoredTool::mcp(
        json!({ "name": "mcp__alpha__list", "description": "Lists alpha.", "inputSchema": { "type": "object", "properties": {} } }),
        "alpha",
        Some("n"),
    )
    .encode();
    let native = json!({ "name": "office", "description": "Office files.", "inputSchema": { "type": "object", "properties": {} } });
    let header = json!({
        "provider": "anthropic", "model": "claude-opus-5-5", "effort": "high", "tools": [{ "name": "grep" }],
        "providerCacheOpts": { "cacheStrategy": strategy() },
        "deferredNativeTools": true, "deferredMcpToolNames": [], "deferredDiscoveredTools": ["mcp__alpha__list"],
        "deferredToolCatalog": [native, mcp],
    });
    let (id, handle) = started_thread(&p.world, header).await;
    let _first = p.turn(&mut heard, &id, &handle, "op-1").await;
    let handed = p.turn(&mut heard, &id, &handle, "op-2").await;
    let names: Vec<&str> = handed.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert!(names.contains(&"grep") && names.contains(&"mcp__alpha__list") && names.contains(&"office"), "the turn sent the boundary's tools: {names:?}");
    assert_eq!(handed.options.effort.as_deref(), Some("high"));
    assert!(handed.messages.iter().any(|message| message.thinking_blocks.is_some()), "the second request carries the first answer's thinking");
    p.unload(&id).await;

    let warm = p.sessions.last_sent_request(id.as_str()).await.expect("readable").expect("a last send is stored");
    p.providers.send(&*warm, &WarmTarget { account_id: String::new() }, &CancellationToken::new(), &mut |_| {}).await.expect("the warm goes out");
    let warms = lock(&provider.warms);
    assert_eq!(warms.len(), 1);
    assert_eq!(body(&provider, &warms[0]), body(&provider, &handed), "the warm's body is the body the session last sent");
    assert!(p.world.directory.loaded_ids().is_empty(), "the warm did not load the session");
    assert!(!p.world.directory.deps().cache_tail.loaded(id.as_str()), "the book the warm's read opened is not left open");
}

/// A loaded session at rest lets go of the request its last turn sent, the side-question slot and the warm chain on one stored
/// read: the slot reads it back from the store as it was sent, and the chain's warm still sends the body the session last sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rested_session_lets_go_of_its_sent_request_and_still_warms_the_body_it_sent() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", Vec::new());
    let (p, id, handed) = armed(&provider, &mut heard, &store, data.path(), anthropic()).await;
    let fork = p.world.store.side_material(&id).await.map(|(material, _)| (*material.request).clone()).expect("the slot holds the sent request");
    assert!(p.world.store.holds_sent(&id), "nothing is let go when the turn ends");
    // The rest hook's work, as the composition runs it.
    p.world.store.rest(&id).await;
    assert!(!p.world.store.holds_sent(&id), "the slot let go of the sent request");
    assert!(p.world.store.saved_request(&id).is_some(), "the slot's facts stay");
    let read_back = p.world.store.side_material(&id).await.map(|(material, _)| (*material.request).clone());
    assert_eq!(read_back.as_ref(), Some(&mixdog_agent::without_tail_reminder(&fork)), "a side question forks the request it was sent with");
    assert!(p.world.directory.handle(&id).is_some(), "the session is still loaded");
    p.advance(SENT + HOUR - MINUTE).await;
    let warms = lock(&provider.warms);
    assert_eq!(warms.len(), 1, "the chain warms");
    assert_eq!(body(&provider, &warms[0]), body(&provider, &handed), "the body the session last sent");
}

/// The account that holds the cache is not the one the session's sends would go to now: the warm is not sent and the chain
/// ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_whose_account_moved_is_not_sent_and_ends_the_chain() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic-oauth", vec![answered(Some(ACCOUNT), false)]);
    let header = json!({ "provider": "anthropic-oauth", "model": "claude-opus-5-5" });
    let (p, id, _) = armed(&provider, &mut heard, &store, data.path(), header).await;
    assert_eq!(p.warmer.chain_state(id.as_str()).map(|chain| chain.account_id), Some(ACCOUNT.to_owned()));
    p.accounts.register("anthropic-oauth", OTHER_ACCOUNT, "B", false).await.unwrap();
    p.advance(SENT + HOUR - MINUTE).await;
    assert!(lock(&provider.warms).is_empty(), "nothing was sent to the account that does not hold the cache");
    assert!(p.warmer.chain_state(id.as_str()).is_none(), "the chain ended");
}

/// A conversation whose turns A, then B, then A served: its next turn takes the front for lost only while its sends would go
/// to an account that did not serve the newest answer, and each turn goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_that_changed_accounts_stays_with_the_one_that_served_it_last() {
    use super::super::super::sent_list::{SentPrefix as _, WrittenPrefix};
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let served = [ACCOUNT, OTHER_ACCOUNT, ACCOUNT].map(|account| answered(Some(account), true));
    let (provider, mut heard) = claude("anthropic-oauth", served.to_vec());
    let p = process(&provider, &store, data.path()).await;
    let (id, handle) = started_thread(&p.world, json!({ "provider": "anthropic-oauth", "model": "claude-opus-5-5" })).await;
    p.accounts.register("anthropic-oauth", ACCOUNT, "A", false).await.unwrap();
    p.accounts.register("anthropic-oauth", OTHER_ACCOUNT, "B", false).await.unwrap();
    let gate = Arc::new(AccountGate { store: p.accounts.clone(), ..account_gate(data.path()) });
    let prefix = WrittenPrefix {
        clock: Arc::new(Fixed),
        warmer: p.warmer.clone(),
        messages: Arc::new(mixdog_core_session::session::thread_state::SessionThreads::new(p.world.directory.clone())),
        accounts: gate,
        uncached: Arc::new(|_, _| false),
    };
    for (turn, serves) in [ACCOUNT, OTHER_ACCOUNT, ACCOUNT].into_iter().enumerate() {
        let select = mixdog_ai::accounts::AccountChange { selected_id: Some(serves.into()), ..Default::default() };
        p.accounts.change("anthropic-oauth", select).await.unwrap();
        let header = handle.live_header().header();
        assert_eq!(prefix.account_moved(&id, &header).await, turn > 0, "turn {turn}: about to go to another account");
        p.turn(&mut heard, &id, &handle, &format!("op-{turn}")).await;
        let header = handle.live_header().header();
        assert!(!prefix.account_moved(&id, &header).await, "turn {turn}: the account that served it");
    }
}

/// A route pinned to an account other than the provider's selected one: its sends stay on the pin, so its warm does too and
/// the chain goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pinned_sessions_warm_goes_to_its_pinned_account_not_the_selected_one() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic-oauth", vec![answered(Some(OTHER_ACCOUNT), false)]);
    let header = json!({ "provider": "anthropic-oauth", "model": "claude-opus-5-5", "account": OTHER_ACCOUNT });
    let (p, id, handed) = armed(&provider, &mut heard, &store, data.path(), header).await;
    assert_eq!(handed.options.account_pin.as_deref(), Some(OTHER_ACCOUNT), "the send carries the route's pin");
    p.accounts.register("anthropic-oauth", ACCOUNT, "A", false).await.unwrap();
    p.accounts.register("anthropic-oauth", OTHER_ACCOUNT, "B", false).await.unwrap();
    let manual_on_a =
        mixdog_ai::accounts::AccountChange { selected_id: Some(ACCOUNT.into()), policy: Some(mixdog_ai::accounts::Policy::Manual), ..Default::default() };
    p.accounts.change("anthropic-oauth", manual_on_a).await.unwrap();
    p.advance(SENT + HOUR - MINUTE).await;
    assert_eq!(lock(&provider.warms).len(), 1, "the warm went out on the pinned account that holds the cache");
    assert_eq!(p.warmer.chain_state(id.as_str()).map(|chain| chain.account_id), Some(OTHER_ACCOUNT.to_owned()), "the chain goes on");
}

/// A route change ends the chain and its touch: the cached prefix is the old route's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_route_change_leaves_no_chain_and_no_touch() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", Vec::new());
    let (p, id, _) = armed(&provider, &mut heard, &store, data.path(), anthropic()).await;
    let run_clock: Arc<dyn Clock> = Arc::new(Fixed);
    let change = Arc::new(super::super::super::route_change::RunHostRouteChange::new(Arc::new(NoRouteFacts), run_clock));
    let threads = Arc::new(mixdog_core_session::session::thread_state::SessionThreads::new(p.world.directory.clone()));
    let routes = Arc::new(HopRouteConfig(serde_json::Map::new()));
    let adapter = mixdog_core_session::session::route_session::SessionRouteAdapter::new(
        p.world.directory.clone(),
        threads,
        change,
        routes.clone(),
        routes.clone(),
        routes,
        p.world.rig.clock.clone(),
    );
    let route = json!({ "provider": "anthropic", "model": "claude-opus-5-4" }).as_object().unwrap().clone();
    assert!(adapter.update_route(&id, route.into_iter().collect(), false).await.expect("written"));
    assert!(p.warmer.chain_state(id.as_str()).is_none() && p.touches.get(id.as_str()).is_none());
    p.advance(SENT + HOUR).await;
    assert!(lock(&provider.warms).is_empty());
}

/// A session closed while it is not loaded: its chain ends with its touch, and nothing is warmed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_close_while_unloaded_leaves_no_chain_and_no_touch() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", Vec::new());
    let (p, id, _) = armed(&provider, &mut heard, &store, data.path(), anthropic()).await;
    p.unload(&id).await;
    assert!(p.warmer.chain_state(id.as_str()).is_some(), "the unload keeps the chain");
    assert!(p.close().close(id.as_str(), "manual").await, "the tombstone landed");
    assert!(p.warmer.chain_state(id.as_str()).is_none() && p.touches.get(id.as_str()).is_none());
    p.advance(SENT + HOUR).await;
    assert!(lock(&provider.warms).is_empty());
}

/// An agent's session unloaded the way the agent registry unloads it keeps its chain, and its warm is the stored request.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_sessions_unload_keeps_its_chain_and_warms_the_stored_request() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", Vec::new());
    let header = json!({ "provider": "anthropic", "model": "claude-opus-5-5", "owner": "agent" });
    let (p, id, handed) = armed(&provider, &mut heard, &store, data.path(), header).await;
    // `unloadSessionRuntime`: the side request goes as an unload's, then the runtime is released.
    p.world.directory.deps().side.forget(&id, SideEnd::Unload);
    p.unload(&id).await;
    assert!(p.warmer.chain_state(id.as_str()).is_some(), "the agent unload keeps the chain");
    p.advance(SENT + HOUR - MINUTE).await;
    let warms = lock(&provider.warms);
    assert_eq!(warms.len(), 1, "the chain warms");
    assert_eq!(body(&provider, &warms[0]), body(&provider, &handed), "the stored request's body");
    assert!(p.world.directory.loaded_ids().is_empty(), "the warm did not load the session");
}

/// After a restart nothing is loaded: the warmer re-arms an open session from its touch file and warms the stored request;
/// a session closed meanwhile has nothing to repeat, so it gets no chain and its touch goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_restart_an_open_session_is_rearmed_and_a_closed_one_leaves_no_chain_and_no_touch() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", Vec::new());
    let (p, open, handed) = armed(&provider, &mut heard, &store, data.path(), anthropic()).await;
    let mut header = anthropic();
    header["providerCacheOpts"] = json!({ "cacheStrategy": strategy() });
    let (closed, handle) = started_thread(&p.world, header).await;
    let _ = p.turn(&mut heard, &closed, &handle, "op-1").await;
    assert!(p.close().close(closed.as_str(), "manual").await);
    // A touch the close did not reach (a process that ended between the tombstone and the warmer).
    p.touches.record(closed.as_str(), Touch { touch_at: SENT, ttl_ms: HOUR, prompt_tokens: 70_000.0, account_id: None, refreshes: 0 });
    p.touches.flush().await;
    p.gaps.flush().await;
    drop(p);

    let next = process(&provider, &store, data.path()).await;
    *lock(&next.mocked.now) = SENT + 10.0 * MINUTE;
    assert_eq!(next.warmer.rearm_after_restart().await, 1, "the open session alone is re-armed");
    assert!(next.warmer.chain_state(closed.as_str()).is_none() && next.touches.get(closed.as_str()).is_none(), "the closed one has neither");
    next.advance(SENT + HOUR - MINUTE).await;
    let warms = lock(&provider.warms);
    assert_eq!(warms.len(), 1, "the re-armed chain warms");
    assert_eq!(body(&provider, &warms[0]), body(&provider, &handed), "the stored request's body");
    assert!(next.world.directory.loaded_ids().is_empty(), "the restarted process loaded nothing for it");
    assert!(next.warmer.chain_state(open.as_str()).is_some());
}

/// A head's conversation pinned to an account, kept by the share of its lifetime: the status is the entry's from the send on, the
/// refresh is the body last sent and moves the end, and a process that starts later knows both, whoever looked meanwhile. A pin
/// on another account has no entry.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kept_conversation_says_until_when_and_is_refreshed_across_a_restart() {
    use mixdog_app_protocol::v2::cache::{CacheGoneWhy, CacheProof, CacheState};

    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic-oauth", vec![answered(Some(OTHER_ACCOUNT), false)]);
    let agent = json!({ "compaction": { "auto": false } });
    let (p, keeper) = process_with(&provider, &store, data.path(), None, Some(agent.clone())).await;
    let keeper = keeper.expect("kept");
    for (account, label) in [(ACCOUNT, "A"), (OTHER_ACCOUNT, "B")] {
        p.accounts.register("anthropic-oauth", account, label, false).await.unwrap();
    }
    let header = json!({
        "provider": "anthropic-oauth", "model": "claude-opus-5-5", "account": OTHER_ACCOUNT,
        "providerCacheOpts": { "cacheStrategy": strategy() },
    });
    let (id, handle) = started_thread(&p.world, header).await;
    let none = keeper.shown(&id, &handle.header_snapshot());
    assert_eq!((none.state, none.keep), (CacheState::None, None));
    let handed = p.turn(&mut heard, &id, &handle, "op-1").await;

    let shown = keeper.shown(&id, &handle.header_snapshot());
    assert_eq!((shown.state, shown.proof, shown.expires_at), (CacheState::Live, CacheProof::Usage, Some((SENT + HOUR) as i64)), "the pin is the entry's");
    let keep = shown.keep.expect("what is done about it");
    assert_eq!((keep.acts_at, keep.done, keep.most), (Some((SENT + 54.0 * MINUTE) as i64), 0, 19));

    p.advance(SENT + 55.0 * MINUTE).await;
    assert_eq!(lock(&provider.warms).len(), 1);
    assert_eq!(body(&provider, &lock(&provider.warms)[0]), body(&provider, &handed), "the body the session last sent");
    let refreshed = keeper.shown(&id, &handle.header_snapshot());
    assert_eq!((refreshed.expires_at, refreshed.keep.map(|keep| keep.done)), (Some((SENT + 114.0 * MINUTE) as i64), Some(1)));

    keeper.check_hold(&id, &handle.header_snapshot()).await;

    let mut repinned = (*handle.header_snapshot()).clone();
    repinned.insert("account".into(), json!(ACCOUNT));
    let moved = keeper.shown(&id, &repinned);
    assert_eq!((moved.state, moved.gone_why, moved.expires_at), (CacheState::Gone, Some(CacheGoneWhy::Account), None));
    drop(handle);
    p.unload(&id).await;
    p.touches.flush().await;
    drop((keeper, p));

    // An hour after the send only the refresh keeps the entry: the next process knows it, and goes on with the count.
    let (next, keeper) = process_with(&provider, &store, data.path(), None, Some(agent)).await;
    let keeper = keeper.expect("kept");
    *lock(&next.mocked.now) = SENT + 70.0 * MINUTE;
    assert_eq!(next.warmer.rearm_after_restart().await, 1);
    let stored = next.world.directory.stored_header(&id).await.expect("stored");
    let shown = keeper.shown(&id, &stored);
    assert_eq!((shown.state, shown.expires_at), (CacheState::Live, Some((SENT + 114.0 * MINUTE) as i64)));
    assert_eq!(shown.keep.map(|keep| (keep.acts_at, keep.done)), Some((Some((SENT + 108.0 * MINUTE) as i64), 1)));
    next.advance(SENT + 109.0 * MINUTE).await;
    assert_eq!(lock(&provider.warms).len(), 2, "the refresh of an entry that lives by a refresh is not refused");
    assert_eq!(keeper.shown(&id, &stored).keep.map(|keep| keep.done), Some(2));
}

/// A conversation somebody archives is refreshed no more, in this process and in the next.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_archived_conversation_is_not_refreshed() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", vec![answered(None, false), answered(None, false)]);
    let (p, _keeper) = process_with(&provider, &store, data.path(), None, Some(json!({}))).await;
    let header = || json!({ "provider": "anthropic", "model": "claude-opus-5-5", "providerCacheOpts": { "cacheStrategy": strategy() } });
    let mut opened = Vec::new();
    for op in ["op-1", "op-2"] {
        let (id, handle) = started_thread(&p.world, header()).await;
        let _ = p.turn(&mut heard, &id, &handle, op).await;
        opened.push((id, handle));
    }
    let away = opened[0].0.as_str().to_owned();
    let entry = (away.clone(), mixdog_store::archive_state::ArchiveEntry::Archived(SENT));
    p.world.directory.deps().archive.commit(move |_, _| Ok(((), vec![entry]))).await.expect("archived");
    p.warmer.renewal_changed(&away).await;
    assert!(p.warmer.chain_state(&away).is_none() && p.touches.get(&away).is_some());
    assert_eq!(p.warmer.rearm_after_restart().await, 0);
    for held in [false, true] {
        if held {
            p.warmer.set_keep(&away, false).await;
        }
        let entry = (away.clone(), mixdog_store::archive_state::ArchiveEntry::Restored(SENT));
        p.world.directory.deps().archive.commit(move |_, _| Ok(((), vec![entry]))).await.unwrap();
        p.warmer.renewal_changed(&away).await;
        assert_eq!(p.warmer.chain_state(&away).is_some(), !held);
        let entry = (away.clone(), mixdog_store::archive_state::ArchiveEntry::Archived(SENT));
        p.world.directory.deps().archive.commit(move |_, _| Ok(((), vec![entry]))).await.unwrap();
        p.warmer.renewal_changed(&away).await;
    }
    p.warmer.set_keep(&away, true).await;
    p.advance(SENT + 55.0 * MINUTE).await;
    assert_eq!(lock(&provider.warms).len(), 1, "only the one that is still there");
    assert!(p.warmer.chain_state(&away).is_none() && p.warmer.chain_state(opened[1].0.as_str()).is_some());
}

thread_local! {
    /// The editor of the next world built on this thread.
    pub(super) static EDITOR: std::cell::RefCell<Option<Arc<super::super::super::context_edit::ContextEditor>>> = const { std::cell::RefCell::new(None) };
}

/// A warmer that keeps nothing: only what the keeper has on record counts.
struct Inert(Arc<Mocked>, Timers);

#[async_trait]
impl WarmDeps for Inert {
    fn now(&self) -> f64 {
        *lock(&self.0.now)
    }
    fn timers(&self) -> &dyn WarmTimers {
        &self.1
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
        Err(WarmFailure::new("nothing is kept"))
    }
    async fn record_usage(&self, _: &dyn WarmRequest, _: &WarmUsage, _: f64, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn log(&self, _: &str) {}
}

fn says(text: &str) -> Vec<StreamEvent> {
    let mut events = answered(None, false);
    events.retain(|event| !matches!(event, StreamEvent::TextDelta(_)));
    events.insert(1, StreamEvent::TextDelta(text.into()));
    events
}

/// A world whose head edits its own context once the cache is gone, and the clock the cache is judged by.
async fn editing(
    provider: Arc<dyn ProviderAdapter>,
    store: Arc<dyn mixdog_core_session::session::ThreadStore>,
    data: &std::path::Path,
) -> (World, Arc<Mocked>) {
    use super::super::super::cache_keeper::{CacheKeeper, KeeperParts};
    use super::super::super::compaction_world::tests::services_over;

    let tokens = mixdog_rt::testing::tokens();
    let mocked = Arc::new(Mocked::default());
    *lock(&mocked.now) = SENT + 1000.0;
    let (log, clock): (Log, _) = (Arc::new(|_| {}), mocked.clone());
    let now: Now = Arc::new(move || *lock(&clock.now));
    let touches = Arc::new(TouchStore::open(data.join("touches.json"), tokens.durability_io, log.clone(), now.clone()).await.unwrap());
    let rules = GapRules { lookback_ms: IDLE_RETURN_LOOKBACK_MS, window_ms: IDLE_RETURN_WINDOW_MS, min_ms: MINUTE };
    let gaps = Arc::new(GapStore::open(data.join("gaps.json"), tokens.durability_io, rules, log, now).await.unwrap());
    let registry = Arc::new(mixdog_ai::registry::providers::ProviderRegistry::new(Arc::new(OneProvider(provider.clone()))));
    registry.init_providers(json!({ "anthropic": { "enabled": true } }).as_object().unwrap()).await.unwrap();
    let agent = json!({ "compaction": { "auto": false }, "promptCache": { "whenGone": "headEdits" } });
    let services = services_over(data, agent, Arc::default(), Arc::default(), registry, serde_json::Map::new()).await;
    let directory = Arc::new(super::super::super::compose_parts::LateDirectory::default());
    let keeper = CacheKeeper::new(KeeperParts {
        warmer: Warmer::new(Arc::new(Inert(mocked.clone(), Timers(mocked.clone()))), touches.clone(), gaps),
        touches,
        config: services.config.clone(),
        prices: Arc::new(|_, _, _| Prices::default()),
        store: Arc::default(),
        directory: directory.clone(),
        clock: mocked.clone(),
    });
    EDITOR.with(|slot| *slot.borrow_mut() = Some(Arc::new(services.summaries.context_editor(keeper.clone(), Arc::default()))));
    let world = turn_world_full(provider.clone(), Arc::new(NoMcp), Vec::new(), false, Some(store), None, Arc::new(MockFileService::default()), false).await;
    directory.bind(&world.directory);
    (world, mocked)
}

/// The whole way through a turn of the real run host: hours after the last request the head is asked beside the conversation,
/// without tools and cache markers, and the turn's own request goes out edited, once. While the entry lives nobody is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_head_whose_cache_is_gone_edits_its_context_before_the_turn() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let long = "a sentence of a long answer. ".repeat(6_000);
    let pass = "{\"do\":\"note\",\"id\":\"1\",\"text\":\"it is about parsers\"}\n{\"do\":\"finish\"}";
    let (provider, mut heard) = claude("anthropic", vec![says(&long), says("short"), says("still warm"), says(pass), says("on we go"), says("and on")]);

    let (world, mocked) = editing(provider.clone(), store, data.path()).await;

    let mut header = anthropic();
    header["providerCacheOpts"] = json!({ "cacheStrategy": strategy() });
    let (id, handle) = started_thread(&world, header).await;
    let mut sent = Vec::new();
    for (op, requests) in [("op-1", 1), ("op-2", 1), ("op-3", 1), ("op-4", 2), ("op-5", 1)] {
        if op == "op-4" {
            *lock(&mocked.now) = SENT + 3.0 * HOUR;
        }
        let covered = handle.header_snapshot().get("turnCoverage").cloned();
        handle
            .request(request("turn/start", json!({ "threadId": id, "opId": op, "input": { "prompt": format!("prompt {op}") } }), op))
            .await
            .expect("turn/start");
        for _ in 0..requests {
            sent.push(mixdog_rt::time::timeout(Duration::from_secs(30), heard.recv()).await.expect("a request within 30 s").expect("alive"));
        }
        let settled = || (handle.header_snapshot().get("turnCoverage").cloned() != covered && !handle.turn_busy()).then_some(());
        eventually_on_awaiting(|| format!("turn {op} settled"), &[handle.stepped()], settled).await;
        if op == "op-4" {
            // The turn wrote a new entry: the next message finds it.
            *lock(&mocked.now) = SENT + 1000.0;
        }
    }
    assert!(heard.try_recv().is_err(), "nothing else was sent");
    let bodies: Vec<String> = sent.iter().map(|request| String::from_utf8(provider.codec.encode(request).expect("encodes").body.to_vec()).unwrap()).collect();
    assert!(bodies[2].contains(&long) && bodies[2].contains("prompt op-3"), "while the entry lives the conversation is whole");
    assert!(bodies[3].contains("You are about to go on with a conversation") && bodies[3].contains("prompt op-4"), "{}", bodies[3]);
    assert!(!bodies[3].contains("cache_control") && sent[3].tools.is_empty() && !bodies[3].contains(&long), "beside the conversation: {}", bodies[3]);
    for body in &bodies[4..] {
        assert!(!body.contains(&long) && body.contains("Your note: it is about parsers") && body.contains("prompt op-1"), "{body}");
    }
    assert!(bodies[4].contains("prompt op-4") && bodies[4].contains("still warm"));
}

/// The old prefix is still warm. The first send after a clear must not continue it or ask the head to edit it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn context_clear_starts_a_new_request_while_the_cache_is_warm() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", vec![says("old answer"), says("new answer")]);
    let (world, _clock) = editing(provider.clone(), store, data.path()).await;
    let mut header = anthropic();
    header["providerCacheOpts"] = json!({ "cacheStrategy": strategy() });
    let (id, handle) = started_thread(&world, header).await;
    for (op, prompt) in [("op-1", "old request"), ("op-2", "fresh request")] {
        let covered = handle.header_snapshot().get("turnCoverage").cloned();
        handle.request(request("turn/start", json!({"threadId":id, "opId":op, "input":{"prompt":prompt}}), op)).await.expect("start");
        let sent = mixdog_rt::time::timeout(Duration::from_secs(30), heard.recv()).await.expect("a request").expect("alive");
        let body = String::from_utf8(provider.codec.encode(&sent).expect("encodes").body.to_vec()).unwrap();
        let settled = || (handle.header_snapshot().get("turnCoverage").cloned() != covered && !handle.turn_busy()).then_some(());
        eventually_on_awaiting(|| format!("turn {op} settled"), &[handle.stepped()], settled).await;
        assert!(body.contains(prompt), "{body}");
        if op == "op-1" {
            handle.request(request("thread/contextClear", json!({"threadId":id,"opId":"clear"}), "clear")).await.expect("clear");
            assert_eq!(handle.header_snapshot()["title"], "old request");
        } else {
            assert!(!body.contains("old request") && !body.contains("old answer"), "{body}");
            assert_eq!(handle.header_snapshot()["title"], "fresh request");
        }
    }
    assert!(heard.try_recv().is_err());
}

/// Somebody puts back what the head took out and writes again hours later, when the cache is gone for its age too: the message goes
/// out with the whole conversation, and the head is not asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_context_that_was_put_back_goes_out_whole_however_late() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let long = "a sentence of a long answer. ".repeat(6_000);
    let pass = "{\"do\":\"remove\",\"ids\":[\"1\"]}\n{\"do\":\"finish\"}";
    let (provider, mut heard) = claude("anthropic", vec![says(&long), says("short"), says(pass), says("on we go"), says("whole again")]);
    let (world, mocked) = editing(provider.clone(), store, data.path()).await;
    let mut header = anthropic();
    header["providerCacheOpts"] = json!({ "cacheStrategy": strategy() });
    let (id, handle) = started_thread(&world, header).await;
    let mut asked: Vec<String> = Vec::new();
    // Every request is sent at `SENT`; the time each message comes at, and how many requests it makes.
    for (op, hours, requests) in [("op-1", 0.0, 1), ("op-2", 0.0, 1), ("op-3", 3.0, 2), ("op-4", 90.0, 1)] {
        *lock(&mocked.now) = SENT + hours * HOUR + 1000.0;
        let covered = handle.header_snapshot().get("turnCoverage").cloned();
        handle
            .request(request("turn/start", json!({ "threadId": id, "opId": op, "input": { "prompt": format!("prompt {op}") } }), op))
            .await
            .expect("turn/start");
        for _ in 0..requests {
            let sent = mixdog_rt::time::timeout(Duration::from_secs(30), heard.recv()).await.unwrap_or_else(|_| panic!("{op}: a request within 30 s"));
            asked.push(String::from_utf8(provider.codec.encode(&sent.expect("alive")).expect("encodes").body.to_vec()).unwrap());
        }
        let settled = || (handle.header_snapshot().get("turnCoverage").cloned() != covered && !handle.turn_busy()).then_some(());
        eventually_on_awaiting(|| format!("turn {op} settled"), &[handle.stepped()], settled).await;
        assert!(heard.try_recv().is_err(), "{op}: nothing else was sent");
        if op == "op-3" {
            assert!(!asked.last().unwrap().contains(&long), "the head took it out");
            world.rig.clock.0.store((SENT + 4.0 * HOUR) as u64, std::sync::atomic::Ordering::SeqCst);
            let edit = world.directory.history_records(&id).await.expect("history").into_iter().rev().find_map(|row| {
                let mixdog_store::schema::blob::Slot::Inline(body) = &row.body else { return None };
                let listed = body["entries"].as_array().map_or(0, Vec::len) as u64;
                (body["kind"] == "contextEdit").then(|| (mixdog_core_api::ids::ItemId::from(row.iid.as_str().to_owned()), listed))
            });
            let (edit, listed) = edit.expect("the edit");
            let answer = world.directory.undo_context_edit(&id, &edit).await.expect("undone");
            assert_eq!((answer.undone, answer.restored, listed), (true, 1, 1), "a part that went back is one that the row lists");
        }
    }
    assert!(asked.last().unwrap().contains(&long), "the person put it back");
}

/// [`ClaudeEcho`], while whose third answer a call in the background ends: its provisional row takes the final result.
struct MeanwhileEnds {
    inner: Arc<ClaudeEcho>,
    session: std::sync::OnceLock<Arc<mixdog_core_session::session::SessionHandle>>,
    attempts: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl ProviderAdapter for MeanwhileEnds {
    fn release_send(&self, _group: &str) {}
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
        if self.attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 2 {
            let handle = self.session.get().expect("the session");
            let items = handle.view_items();
            let mut answers = items.iter().filter(|item| matches!(item.as_ref(), mixdog_protocol::ThreadItem::AgentMessage { .. }));
            let second = answers.nth(1).expect("the second answer").id().clone();
            let body = json!({ "role": "assistant", "content": "the final result" });
            let amend = json!({ "threadId": handle.id(), "iid": second, "refs": [], "body": body, "turn": "", "items": [] });
            let ctx = mixdog_core_api::call::CallContext::internal("test");
            handle.request(mixdog_core_api::CoreRequest { method: Method("thread/reactions/apply"), params: amend, op: None, ctx }).await.expect("amended");
        }
        self.inner.attempt(request).await
    }
}

/// While the head decides, a call in the background ends and its row takes the final result. The edit is made of the conversation
/// as it is then: what came meanwhile is in the next requests, and what the head took out is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_ends_while_the_head_decides_is_not_overwritten() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let long = "a sentence of a long answer. ".repeat(6_000);
    let pass = "{\"do\":\"remove\",\"ids\":[\"1\"]}\n{\"do\":\"finish\"}";
    let (inner, mut heard) = claude("anthropic", vec![says(&long), says("still running"), says(pass), says("on we go"), says("and on")]);
    let provider = Arc::new(MeanwhileEnds { inner: inner.clone(), session: Default::default(), attempts: Default::default() });
    let (world, mocked) = editing(provider.clone(), store, data.path()).await;
    let mut header = anthropic();
    header["providerCacheOpts"] = json!({ "cacheStrategy": strategy() });
    let (id, handle) = started_thread(&world, header).await;
    let _ = provider.session.set(handle.clone());
    let mut last = String::new();
    for (op, hours, requests) in [("op-1", 0.0, 1), ("op-2", 0.0, 1), ("op-3", 3.0, 2), ("op-4", 0.0, 1)] {
        *lock(&mocked.now) = SENT + hours * HOUR + 1000.0;
        let covered = handle.header_snapshot().get("turnCoverage").cloned();
        handle
            .request(request("turn/start", json!({ "threadId": id, "opId": op, "input": { "prompt": format!("prompt {op}") } }), op))
            .await
            .expect("turn/start");
        for _ in 0..requests {
            let sent = mixdog_rt::time::timeout(Duration::from_secs(30), heard.recv()).await.unwrap_or_else(|_| panic!("{op}: a request within 30 s"));
            last = String::from_utf8(inner.codec.encode(&sent.expect("alive")).expect("encodes").body.to_vec()).unwrap();
        }
        let settled = || (handle.header_snapshot().get("turnCoverage").cloned() != covered && !handle.turn_busy()).then_some(());
        eventually_on_awaiting(|| format!("turn {op} settled"), &[handle.stepped()], settled).await;
        if hours > 0.0 || op == "op-4" {
            assert!(!last.contains(&long) && last.contains("the final result") && !last.contains("still running"), "{op}: {last}");
        }
    }
}

/// [`ClaudeEcho`], whose third attempt finds that somebody rewrote the history since the turn read it.
struct Overtaken {
    inner: Arc<ClaudeEcho>,
    session: std::sync::OnceLock<(Arc<SessionDirectory>, ThreadId)>,
    attempts: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl ProviderAdapter for Overtaken {
    fn release_send(&self, _group: &str) {}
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
        if self.attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 2 {
            let (directory, id) = self.session.get().expect("the session");
            directory.deps().cache_tail.rebuilt(id.as_str(), None, SENT as i64);
            return Err(ProviderError::tail_refused(mixdog_core_api::domain::cache_tail::TailRefusal::Stale));
        }
        self.inner.attempt(request).await
    }
}

/// A turn that already ran a tool reads its history again, because it was rewritten meanwhile: the request that follows has the
/// message it answers, once and in its place, and the call with its result.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_history_read_again_has_the_message_the_turn_answers() {
    let data = tempfile::tempdir().expect("data dir");
    let store = real_store(data.path()).await;
    let mut calls = says("I look.");
    calls.insert(2, StreamEvent::ToolCallDone(ToolCall { id: "c1".into(), name: "grep".into(), arguments: json!({ "pattern": "x" }), native_type: None }));
    calls.retain(|event| !matches!(event, StreamEvent::Completed { .. }));
    calls.push(StreamEvent::Completed { stop: Some(StopReason::ToolUse), pricing_model: None, request_ms: None });
    let (inner, mut heard) = claude("anthropic", vec![says("hello"), calls, says("found it")]);
    let provider = Arc::new(Overtaken { inner: inner.clone(), session: Default::default(), attempts: Default::default() });
    let pool: Vec<Arc<dyn Tool>> = vec![Arc::new(Says(named_spec("grep"), "a match".into()))];
    let world =
        turn_world_full(provider.clone(), Arc::new(NoMcp), Vec::new(), false, Some(store), Some(pool), Arc::new(MockFileService::default()), true).await;
    let mut header = anthropic();
    header["tools"] = json!([{ "name": "grep" }]);
    let (id, handle) = started_thread(&world, header).await;
    let _ = provider.session.set((world.directory.clone(), id.clone()));
    let mut sent = Vec::new();
    for (op, requests) in [("op-1", 1), ("op-2", 2)] {
        let covered = handle.header_snapshot().get("turnCoverage").cloned();
        handle
            .request(request("turn/start", json!({ "threadId": id, "opId": op, "input": { "prompt": format!("prompt {op}") } }), op))
            .await
            .expect("turn/start");
        for _ in 0..requests {
            sent.push(mixdog_rt::time::timeout(Duration::from_secs(30), heard.recv()).await.expect("a request within 30 s").expect("alive"));
        }
        let settled = || (handle.header_snapshot().get("turnCoverage").cloned() != covered && !handle.turn_busy()).then_some(());
        eventually_on_awaiting(|| format!("turn {op} settled"), &[handle.stepped()], settled).await;
    }
    assert_eq!(provider.attempts.load(std::sync::atomic::Ordering::SeqCst), 4, "one attempt was refused");
    let body = String::from_utf8(inner.codec.encode(&sent[2]).expect("encodes").body.to_vec()).unwrap();
    let at = |text: &str| {
        assert_eq!(body.matches(text).count(), 1, "{text} once in {body}");
        body.find(text).unwrap()
    };
    let order = [at("prompt op-1"), at("hello"), at("prompt op-2"), at("I look."), at("a match")];
    assert!(order.is_sorted(), "{order:?} in {body}");
}

/// A side answer on a conversation that has spent its cache lifetime must not trigger the cold-cache path of the older fork.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn side_chat_leaves_the_main_request_and_its_cache_keeper_alone() {
    let data = tempfile::tempdir().unwrap();
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", vec![]);
    let (p, keeper) = process_with(&provider, &store, data.path(), None, Some(json!({ "compaction": { "auto": false } }))).await;
    let keeper = keeper.unwrap();
    let mut header = anthropic();
    header["providerCacheOpts"] = json!({ "cacheStrategy": strategy() });
    let (id, handle) = started_thread(&p.world, header).await;
    p.turn(&mut heard, &id, &handle, "op-1").await;
    for now in [SENT + MINUTE, SENT + 3.0 * HOUR] {
        *lock(&p.mocked.now) = now;
        let before = p.world.next.request_snapshot(&id, Some("next")).await.unwrap();
        assert!(!before.is_null());
        let shown = keeper.shown(&id, &handle.header_snapshot());
        let size = keeper.last_size(&id);
        let rows = p.world.directory.model_context(&id).read().await.unwrap();
        crate::run_host::side_chat::tests::ask_beside(p.world.directory.clone(), &id).await;
        assert_eq!(p.world.next.request_snapshot(&id, Some("next")).await.unwrap(), before);
        assert_eq!(p.world.directory.model_context(&id).read().await.unwrap(), rows);
        assert_eq!(keeper.shown(&id, &handle.header_snapshot()), shown);
        assert_eq!(keeper.last_size(&id), size);
        assert!(heard.try_recv().is_err());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_first_send_after_restart_can_fork_the_last_request() {
    let data = tempfile::tempdir().unwrap();
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", vec![]);
    let (p, keeper) = process_with(&provider, &store, data.path(), None, Some(json!({}))).await;
    let mut header = anthropic();
    header["promptBase"] = json!("shared instructions");
    header["providerCacheOpts"] = json!({"cacheStrategy":strategy()});
    let (id, handle) = started_thread(&p.world, header).await;
    let handed = p.turn(&mut heard, &id, &handle, "first").await;
    let started = handle.header_snapshot()["lastProviderSendAt"].as_f64().unwrap() as i64;
    let keeper = keeper.unwrap();
    assert_eq!(keeper.send_time(&id), Some(started));
    let mut rewritten = (*handle.header_snapshot()).clone();
    rewritten.insert("contextRewrittenAt".into(), json!(started));
    let shown = keeper.shown(&id, &rewritten);
    assert_eq!(shown.gone_why, Some(mixdog_app_protocol::v2::cache::CacheGoneWhy::Rewritten));
    assert!(shown.front.is_some());
    drop(handle);
    p.unload(&id).await;
    p.touches.flush().await;
    drop(p);
    let (next, keeper) = process_with(&provider, &store, data.path(), None, Some(json!({}))).await;
    let keeper = keeper.unwrap();
    assert!(keeper.restore_fork(&id).await);
    let (restored, _) = next.world.store.side_material(&id).await.unwrap();
    assert_eq!(body(&provider, &restored.request), body(&provider, &handed));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claim_is_on_disk_before_the_fork_can_start() {
    use mixdog_ai::cache_keep::Before;
    let data = tempfile::tempdir().unwrap();
    let store = real_store(data.path()).await;
    let (provider, mut heard) = claude("anthropic", vec![]);
    let agent = json!({"promptCache":{"before":"compact"}, "compaction":{"auto":true}});
    let (p, keeper) = process_with(&provider, &store, data.path(), None, Some(agent)).await;
    let keeper = keeper.unwrap();
    let mut header = anthropic();
    header["providerCacheOpts"] = json!({"cacheStrategy":strategy()});
    let (id, handle) = started_thread(&p.world, header).await;
    p.turn(&mut heard, &id, &handle, "first").await;
    let header = handle.header_snapshot();
    let (action, due) = keeper.idle_action(&id, &header).expect("due");
    assert_eq!(action, Before::Compact);
    *lock(&p.mocked.now) = due;
    // Read the file at the point where the provider would be called, without flushing it here.
    assert!(keeper.claim(&id, &header, action, SENT as i64).await);
    let io = mixdog_rt::testing::tokens().durability_io;
    let disk = TouchStore::open(data.path().join("touches.json"), io, Arc::new(|_| {}), Arc::new(move || due)).await.unwrap();
    assert_eq!(disk.entry(id.as_str()).unwrap()["attempted"], true);
    assert!(!keeper.claim(&id, &header, action, SENT as i64).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ineligible_compaction_keeps_the_chain_and_refreshes_at_its_time() {
    use crate::run_host::compaction_world::{ProcessCompactionWorld, tests::services_over};
    use crate::run_host::compactors::SessionCompactors;
    use crate::run_host::compose_parts::{LateDirectory, LateThreads};
    use crate::run_host::manual_compaction::{HostManualCompaction, ManualParts};
    use mixdog_app_protocol::v2::cache::CacheKeepAction;
    use mixdog_core_session::session::turn_ops::ManualCompaction;
    let data = tempfile::tempdir().unwrap();
    let store = real_store(data.path()).await;
    let mut answer = answered(None, false);
    answer[1] = StreamEvent::TextDelta("long answer. ".repeat(12_000));
    let (provider, mut heard) = claude("anthropic", vec![answer]);
    let agent = json!({"promptCache":{"before":"compact"}, "compaction":{"auto":true}});
    let (p, keeper) = process_with(&provider, &store, data.path(), None, Some(agent)).await;
    let keeper = keeper.unwrap();
    let mut header = anthropic();
    header["contextWindow"] = json!(100_000);
    header["providerCacheOpts"] = json!({"cacheStrategy":strategy()});
    let (id, handle) = started_thread(&p.world, header).await;
    p.turn(&mut heard, &id, &handle, "first").await;
    let header = handle.header_snapshot();
    let (_, due) = keeper.idle_action(&id, &header).expect("due");
    *lock(&p.mocked.now) = due;
    let config = json!({"compaction":{"summaryMode":"maintainer"}});
    let services = services_over(p.world.workspace.path(), config, Arc::default(), p.world.store.clone(), p.world.registry.clone(), Default::default()).await;
    let directory = Arc::new(LateDirectory::default());
    directory.bind(&p.world.directory);
    let threads = Arc::new(LateThreads(directory.clone()));
    let tokens = mixdog_rt::testing::tokens();
    let host = HostManualCompaction::new(ManualParts {
        world: Arc::new(ManualWorld { threads: threads.clone(), window: 100_000 }),
        threads,
        config: Arc::new(Windowed { auto: true }),
        compactors: Arc::new(SessionCompactors::new(Arc::new(ProcessCompactionWorld::new(services)), p.mocked.clone())),
        directory,
        hooks: Arc::new(ManualNoHooks),
        gauge: Arc::new(ManualGauge),
        clock: p.mocked.clone(),
        recover: Arc::new(|_| {}),
        io: ToolIo { interactive: tokens.interactive_io, durability: tokens.durability_io, maintenance: tokens.maintenance_io },
        data_dir: data.path().to_owned(),
        blobs: Arc::new(NoBlobs),
        reuses: Arc::default(),
    })
    .with_saved_requests(p.world.store.clone())
    .with_cache(keeper.clone());
    host.prepare_idle(&id, &|| true).await;
    assert!(heard.try_recv().is_err());
    assert!(keeper.idle_action(&id, &header).is_none());
    let next = keeper.shown(&id, &header).keep.unwrap();
    assert_eq!(next.action, CacheKeepAction::Refresh);
    assert_eq!(next.acts_at, Some((SENT + 54.0 * MINUTE) as i64));
    assert_eq!(p.touches.entry(id.as_str()).unwrap()["attempted"], false);
    p.advance(due).await;
    assert!(lock(&provider.warms).is_empty());
    p.advance(SENT + 54.0 * MINUTE).await;
    assert_eq!(lock(&provider.warms).len(), 1);
}

async fn compacting_world(provider: Arc<dyn ProviderAdapter>) -> World {
    let files = Arc::new(MockFileService::default());
    turn_world_at(provider, Arc::new(NoMcp), vec![], false, None, None, files, false, Arc::new(Fixed), Arc::new(Config), true).await
}

/// The line of a tidied context names what the gauge showed until then, and what it shows from there on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_line_of_a_rewritten_context_says_what_the_gauge_says() {
    use mixdog_core_session::session::context_edit::{ContextChange, ROW, parts};
    let long = "a sentence of a long answer. ".repeat(6_000);
    let (provider, mut heard) = claude("anthropic", vec![says(&long)]);
    let world = compacting_world(provider).await;
    let (id, handle) = started_thread(&world, anthropic()).await;
    let gauge = async || world.directory.deps().context_status.context_status(Some(id.clone()), None).await.expect("a status");
    let covered = handle.header_snapshot().get("turnCoverage").cloned();
    handle.request(request("turn/start", json!({ "threadId": id, "opId": "op", "input": { "prompt": "go" } }), "op")).await.expect("start");
    heard.recv().await.expect("a request");
    let settled = || (handle.header_snapshot().get("turnCoverage").cloned() != covered && !handle.turn_busy()).then_some(());
    eventually_on_awaiting(|| "the turn settled".to_owned(), &[handle.stepped()], settled).await;
    // What `says` has the provider count of the prompt.
    let counted = 70_010;
    // What the turn leaves to be stored is under way for a moment yet, and no change is taken before it is on disk.
    loop {
        let stepped = handle.stepped().notified();
        let rows = world.directory.model_context(&id).read().await.expect("the context");
        let mut replacement = rows.clone();
        let (iid, answer) = replacement.iter_mut().find(|(_, row)| row["role"] == "assistant").expect("the answer");
        parts::take_out(answer, iid.as_str(), &parts::Part::Answer, "[taken out by you]", "edit-1");
        let row = json!({ "kind": ROW, "id": "edit-1", "state": "done", "tokensBefore": 43_000, "tokensAfter": 100,
            "entries": [{ "id": "a", "kind": "answer", "title": "your answer", "tokens": 42_900 }] });
        let change = ContextChange { replacement, row, first: true, reading: None };
        if world.directory.commit_context_change(&id, rows, change, false).await.expect("an answer") {
            break;
        }
        stepped.await;
    }
    let shown = gauge().await["usedTokens"].as_u64().expect("an estimate");
    let history = world.directory.history_records(&id).await.expect("history");
    let line = history.into_iter().find_map(|row| match row.body {
        mixdog_store::schema::blob::Slot::Inline(body) => (body["kind"] == ROW).then_some(body),
        mixdog_store::schema::blob::Slot::Blob(_) => None,
    });
    let line = line.expect("the line");
    assert_eq!((line["tokensBefore"].as_u64(), line["tokensAfter"].as_u64()), (Some(counted), Some(shown)), "{line}");
    assert_eq!(line["entries"][0]["tokens"].as_u64(), counted.checked_sub(shown).filter(|taken| *taken > 0), "the parts add up");
    assert_eq!(handle.header_snapshot()["contextEstimate"], shown);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clear_without_a_window_counts_the_messages() {
    let (provider, _) = claude("anthropic", vec![]);
    let world = compacting_world(provider).await;
    let (id, handle) = started_thread(&world, json!({"provider":"custom","model":"unknown"})).await;
    assert!(!handle.header_snapshot().contains_key("contextWindow"));
    let rows = vec![(mixdog_core_api::ids::ItemId::from("m"), json!({"role":"user","content":"hello"}))];
    let (tokens, _) = world.manual.as_ref().unwrap().before_clear(&id, &rows).await.unwrap();
    assert!(tokens > 0);
}
