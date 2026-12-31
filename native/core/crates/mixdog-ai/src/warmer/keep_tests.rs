//! A kept conversation on a fake clock: when a refresh goes out, how many, across a restart, while a turn waits, and that no
//! refresh is ever under way beside a request of the turn.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use futures::future::BoxFuture;
use mixdog_core_api::domain::provider::ModelRequest;
use tokio_util::sync::CancellationToken;

use super::chain::{ArmResponse, TimerHandle, WarmDeps, WarmRequest, WarmTarget, WarmTimers, Warmer};
use super::keep::{KeepPolicy, Terms};
use super::plan::{CacheStrategy, Prices, TTL_1H_MS, TurnKind};
use super::stores::{GapRules, GapStore, TouchStore};
use super::stream::{WarmFailure, WarmUsage};
use crate::cache_keep::{Before, PromptCache, Stopped};

const MINUTE: f64 = 60_000.0;
const START: f64 = 1_800_000_000_000.0;

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

type Timer = (f64, usize, BoxFuture<'static, ()>, Arc<AtomicBool>);

/// The clock, its timers and the provider: each refresh is noted, and one that is held stays under way until it is cancelled.
struct World {
    now: Mutex<f64>,
    timers: Mutex<Vec<Timer>>,
    armed: AtomicUsize,
    sent: Mutex<Vec<f64>>,
    dropped: AtomicUsize,
    hold: AtomicBool,
    in_turn: AtomicBool,
    answer: Mutex<Result<WarmUsage, String>>,
    learned: AtomicBool,
}

struct Rung(Arc<AtomicBool>);
impl TimerHandle for Rung {
    fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct Deps(Arc<World>);

impl WarmTimers for Deps {
    fn schedule(&self, delay_ms: f64, task: BoxFuture<'static, ()>) -> Box<dyn TimerHandle> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let id = self.0.armed.fetch_add(1, Ordering::SeqCst);
        let at = *lock(&self.0.now) + delay_ms;
        lock(&self.0.timers).push((at, id, task, cancelled.clone()));
        Box::new(Rung(cancelled))
    }
}

#[async_trait]
impl WarmDeps for Deps {
    fn now(&self) -> f64 {
        *lock(&self.0.now)
    }
    fn timers(&self) -> &dyn WarmTimers {
        self
    }
    async fn enabled(&self) -> bool {
        self.read_config_enabled()
    }
    fn read_config_enabled(&self) -> bool {
        self.0.learned.load(Ordering::SeqCst)
    }
    fn turn_in_flight(&self, _: &str) -> bool {
        self.0.in_turn.load(Ordering::SeqCst)
    }
    async fn last_sent_request(&self, _: &str) -> Result<Option<Arc<dyn WarmRequest>>, String> {
        Ok(Some(Sent::new(None)))
    }
    async fn providers_ready(&self) {}
    async fn provider_current(&self, _: &dyn WarmRequest) -> bool {
        true
    }
    async fn prices(&self, _: &dyn WarmRequest, _: f64, _: f64) -> Result<Prices, String> {
        Ok(Prices::default())
    }
    async fn refused(&self, _: &dyn WarmRequest, _: &WarmTarget) -> bool {
        lock(&self.0.answer).as_ref().is_err_and(|error| error.starts_with("cache warm skipped"))
    }
    async fn send(
        &self,
        _: &dyn WarmRequest,
        _: &WarmTarget,
        cancel: &CancellationToken,
        _: &mut (dyn for<'u> FnMut(&'u WarmUsage) + Send),
    ) -> Result<WarmUsage, WarmFailure> {
        lock(&self.0.sent).push(self.now());
        if self.0.hold.load(Ordering::SeqCst) {
            cancel.cancelled().await;
            self.0.dropped.fetch_add(1, Ordering::SeqCst);
            return Err(WarmFailure::new("aborted"));
        }
        lock(&self.0.answer).clone().map_err(WarmFailure::new)
    }
    async fn record_usage(&self, _: &dyn WarmRequest, _: &WarmUsage, _: f64, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn log(&self, _: &str) {}
}

struct Sent {
    owner: Option<&'static str>,
    provider: &'static str,
}
impl Sent {
    fn new(owner: Option<&'static str>) -> Arc<Self> {
        Arc::new(Self { owner, provider: "anthropic" })
    }
}
#[async_trait]
impl WarmRequest for Sent {
    fn provider_name(&self) -> &str {
        self.provider
    }
    fn model(&self) -> &str {
        "claude"
    }
    fn session_id(&self) -> &str {
        "s"
    }
    fn sent_at(&self) -> f64 {
        START
    }
    fn request_kind(&self) -> Option<&str> {
        None
    }
    fn cache_strategy(&self) -> Option<CacheStrategy> {
        Some(CacheStrategy { messages: Some("1h".into()), ..CacheStrategy::default() })
    }
    fn thinking_budget_tokens(&self) -> f64 {
        0.0
    }
    fn has_effort(&self) -> bool {
        false
    }
    fn effort_levels_empty(&self) -> bool {
        false
    }
    fn has_warm_mode(&self) -> bool {
        self.provider == "anthropic"
    }
    fn fast(&self) -> bool {
        false
    }
    fn owner_session_id(&self) -> Option<&str> {
        self.owner
    }
    async fn warm_request(&self) -> Result<ModelRequest, String> {
        Err("not built here".into())
    }
    fn provider_generation(&self) -> Option<u64> {
        Some(1)
    }
}

struct Policy {
    settings: Mutex<PromptCache>,
    most: u32,
    told: AtomicUsize,
}
impl KeepPolicy for Policy {
    fn terms(&self, request: &dyn WarmRequest) -> Option<Terms> {
        request.owner_session_id().is_none().then(|| Terms { settings: *lock(&self.settings), auto_compact: true })
    }
    fn keeps(&self) -> bool {
        lock(&self.settings).keep
    }
    fn most(&self, _: &dyn WarmRequest, _: f64, _: f64) -> u32 {
        self.most
    }
    fn changed(&self, _: &str) {
        self.told.fetch_add(1, Ordering::SeqCst);
    }
}

struct Rig {
    world: Arc<World>,
    warmer: Arc<Warmer>,
    policy: Arc<Policy>,
    dir: tempfile::TempDir,
}

fn read_all() -> Result<WarmUsage, String> {
    Ok(WarmUsage { cached: 300_000.0, ..WarmUsage::default() })
}

async fn warmer(world: &Arc<World>, dir: &std::path::Path, policy: &Arc<Policy>) -> Arc<Warmer> {
    let io = mixdog_rt::testing::tokens().durability_io;
    let clock = world.clone();
    let now: super::stores::Now = Arc::new(move || *lock(&clock.now));
    let log: super::stores::Log = Arc::new(|_: &str| {});
    let touches = Arc::new(TouchStore::open(dir.join("touches.json"), io, log.clone(), now.clone()).await.unwrap());
    let rules = GapRules { lookback_ms: 1e9, window_ms: 1e9, min_ms: 1.0 };
    let gaps = Arc::new(GapStore::open(dir.join("gaps.json"), io, rules, log, now).await.unwrap());
    let warmer = Warmer::new(Arc::new(Deps(world.clone())), touches, gaps);
    warmer.keep_by(policy.clone());
    warmer
}

async fn rig(settings: PromptCache, most: u32) -> Rig {
    let world = Arc::new(World {
        now: Mutex::new(START),
        timers: Mutex::default(),
        armed: AtomicUsize::new(0),
        sent: Mutex::default(),
        dropped: AtomicUsize::new(0),
        hold: AtomicBool::new(false),
        in_turn: AtomicBool::new(false),
        answer: Mutex::new(read_all()),
        learned: AtomicBool::new(false),
    });
    let policy = Arc::new(Policy { settings: Mutex::new(settings), most, told: AtomicUsize::new(0) });
    let dir = tempfile::tempdir().unwrap();
    let warmer = warmer(&world, dir.path(), &policy).await;
    Rig { world, warmer, policy, dir }
}

fn proved() -> ArmResponse {
    ArmResponse { input: 5.0, cached: 0.0, cache_write: 300_000.0, tail_ttl_ms: Some(TTL_1H_MS), prompt_tokens: None, account_id: None }
}

impl Rig {
    fn arm(&self) {
        self.warmer.arm("s", Some(Sent::new(None)), &proved());
    }

    /// The clock moves to `minutes` after the start; each timer due on the way rings at its own time.
    async fn to(&self, minutes: f64) {
        let until = START + minutes * MINUTE;
        loop {
            let due = {
                let mut timers = lock(&self.world.timers);
                timers.retain(|timer| !timer.3.load(Ordering::SeqCst));
                let next = timers.iter().enumerate().filter(|(_, t)| t.0 <= until).min_by(|a, b| a.1.0.total_cmp(&b.1.0).then(a.1.1.cmp(&b.1.1)));
                next.map(|(index, _)| index).map(|index| timers.remove(index))
            };
            let Some((at, _, task, _)) = due else { break };
            {
                let mut now = lock(&self.world.now);
                *now = now.max(at);
            }
            task.await;
        }
        *lock(&self.world.now) = until;
    }

    fn sent(&self) -> Vec<f64> {
        lock(&self.world.sent).iter().map(|at| (at - START) / MINUTE).collect()
    }
}

#[tokio::test]
async fn a_resting_conversation_is_refreshed_at_its_share_until_that_costs_what_a_loss_costs() {
    let rig = rig(PromptCache::default(), 3).await;
    rig.arm();
    let first = rig.warmer.keeping("s").expect("kept");
    assert_eq!((first.acts_at, first.done, first.most, first.stopped), (Some(START + 54.0 * MINUTE), 0, 3, None));
    rig.to(10.0 * 60.0).await;
    assert_eq!(rig.sent(), [54.0, 108.0, 162.0], "each refresh starts the hour anew");
    let last = rig.warmer.keeping("s").expect("the end is known");
    assert_eq!((last.acts_at, last.done, last.most, last.stopped), (None, 3, 3, Some(Stopped::Most)));
    rig.arm();
    assert_eq!(rig.warmer.keeping("s").map(|k| (k.done, k.stopped)), Some((0, None)), "a real request begins the count again");
    assert_eq!(rig.warmer.touches.refreshed("s"), 3, "and the person is told of all that the conversation had");
    rig.warmer.forget("s");
    assert_eq!(rig.warmer.touches.refreshed("s"), 3, "also after a compaction");
    rig.warmer.purge_session("s");
    assert_eq!(rig.warmer.touches.refreshed("s"), 0);
}

#[tokio::test]
async fn a_restart_goes_on_with_the_count() {
    let rig = rig(PromptCache::default(), 3).await;
    rig.arm();
    rig.to(120.0).await;
    assert_eq!(rig.sent().len(), 2);
    rig.warmer.touches.flush().await;
    let world = rig.world.clone();
    lock(&world.timers).clear();
    let next = Rig { warmer: warmer(&world, rig.dir.path(), &rig.policy).await, ..rig };
    assert_eq!(next.warmer.rearm_after_restart().await, 1);
    assert_eq!((next.warmer.keeping("s").map(|k| k.done), next.warmer.touches.refreshed("s")), (Some(2), 2));
    next.to(600.0).await;
    assert_eq!(next.warmer.touches.refreshed("s"), 3);
    assert_eq!(next.sent(), [54.0, 108.0, 162.0], "one was left");
    assert_eq!(next.warmer.keeping("s").and_then(|k| k.stopped), Some(Stopped::Most));
}

#[tokio::test]
async fn a_conversation_missed_by_the_restart_for_less_than_the_lead_is_still_refreshed() {
    let rig = rig(PromptCache::default(), 19).await;
    rig.arm();
    rig.warmer.touches.flush().await;
    let world = rig.world.clone();
    lock(&world.timers).clear();
    *lock(&world.now) = START + 59.3 * MINUTE;
    let next = Rig { warmer: warmer(&world, rig.dir.path(), &rig.policy).await, ..rig };
    assert_eq!(next.warmer.rearm_after_restart().await, 1);
    next.to(59.5).await;
    assert_eq!(next.sent().len(), 1, "forty seconds are enough");
}

/// A command that runs for an hour sends nothing: the entry is refreshed although a turn is in flight. The turn's next
/// request ends the chain first, and a refresh under way is dropped, not waited for.
#[tokio::test]
async fn a_waiting_turn_keeps_its_entry_and_its_next_request_drops_a_refresh_under_way() {
    let rig = rig(PromptCache::default(), 19).await;
    let turn = rig.warmer.note_turn("s", TurnKind::Return).expect("a turn");
    rig.world.in_turn.store(true, Ordering::SeqCst);
    rig.warmer.note_activity("s", Some(Sent::new(None).as_ref()));
    rig.arm();
    rig.to(100.0).await;
    assert_eq!(rig.sent(), [54.0], "the tool still runs");

    rig.world.hold.store(true, Ordering::SeqCst);
    let (world, warmer) = (rig.world.clone(), rig.warmer.clone());
    let refreshing = tokio::spawn(async move { rig.to(109.0).await });
    while lock(&world.sent).len() < 2 {
        tokio::task::yield_now().await;
    }
    assert_eq!(world.dropped.load(Ordering::SeqCst), 0, "a refresh is under way");
    // The tool ended: the request leaves at once.
    warmer.note_activity("s", Some(Sent::new(None).as_ref()));
    refreshing.await.expect("the refresh ended");
    assert_eq!(world.dropped.load(Ordering::SeqCst), 1);
    assert!(warmer.keeping("s").is_none(), "nothing keeps an entry a request is using");
    warmer.end_turn("s", &turn);
}

/// Upstream's rule stays for a delegated agent and for who has only its switch on: nothing goes out while a turn runs.
#[tokio::test]
async fn a_delegated_agent_is_not_kept() {
    let rig = rig(PromptCache::default(), 19).await;
    rig.warmer.arm("s", Some(Sent::new(Some("lead"))), &proved());
    rig.to(600.0).await;
    assert!(rig.sent().is_empty() && rig.warmer.keeping("s").is_none(), "nothing is kept for it");
    rig.world.learned.store(true, Ordering::SeqCst);
    rig.warmer.reset();
    rig.world.in_turn.store(true, Ordering::SeqCst);
    *lock(&rig.world.now) = START;
    rig.warmer.arm("s", Some(Sent::new(Some("lead"))), &proved());
    assert!(rig.warmer.chain_state("s").is_some(), "upstream's switch arms it");
    rig.to(600.0).await;
    assert!(rig.sent().is_empty(), "and its rule sends nothing beside a turn");
}

#[tokio::test]
async fn why_keeping_ended_is_told() {
    for (answer, expected) in [
        (Err("cache warm skipped: account blocked or quota exhausted".to_owned()), Stopped::Quota),
        (Err("connection reset".to_owned()), Stopped::Failed),
        (Ok(WarmUsage { cached: 0.0, cache_write: 300_000.0, ..WarmUsage::default() }), Stopped::Missed),
    ] {
        let rig = rig(PromptCache::default(), 19).await;
        *lock(&rig.world.answer) = answer;
        rig.arm();
        rig.to(600.0).await;
        assert_eq!((rig.sent().len(), rig.warmer.keeping("s").and_then(|k| k.stopped)), (1, Some(expected)));
        assert!(rig.policy.told.load(Ordering::SeqCst) >= 2, "armed and ended");
    }
    let rig = rig(PromptCache::default(), 19).await;
    rig.warmer.arm("s", Some(Arc::new(Sent { owner: None, provider: "openai" })), &proved());
    assert_eq!(rig.warmer.keeping("s").and_then(|k| k.stopped), Some(Stopped::Provider));
}

/// A summary written for the end lets the entry end; one that does not come leaves it to a refresh.
#[tokio::test]
async fn a_chosen_summary_takes_the_refreshs_place_only_when_it_is_written() {
    let summary = PromptCache { before: Before::Compact, ..PromptCache::default() };
    let written = rig(summary, 19).await;
    written.arm();
    assert_eq!(written.warmer.keeping("s").map(|k| k.summary), Some(true));
    written.to(50.0).await;
    written.warmer.cancel("s"); // The session claimed the fork.
    written.to(600.0).await;
    assert!(written.sent().is_empty(), "nothing is sent besides the summary");

    let missing = rig(summary, 19).await;
    missing.arm();
    missing.to(52.0).await;
    assert_eq!(missing.sent().len(), 1, "no summary was begun: the entry is refreshed");
    // While a turn waits there is no summary to write.
    let waiting = rig(summary, 19).await;
    waiting.world.in_turn.store(true, Ordering::SeqCst);
    waiting.arm();
    waiting.to(54.0).await;
    assert_eq!(waiting.sent(), [54.0]);
}

#[tokio::test]
async fn the_chains_follow_a_changed_setting() {
    let rig = rig(PromptCache::default(), 19).await;
    rig.arm();
    lock(&rig.policy.settings).share = 20;
    rig.warmer.note_keep_changed();
    rig.to(49.0).await;
    assert_eq!(rig.sent(), [48.0]);
    // Upstream's switch going off is none of this one's.
    rig.warmer.note_enabled(false);
    assert!(rig.warmer.chain_state("s").is_some() && rig.warmer.touches.get("s").is_some());
    lock(&rig.policy.settings).keep = false;
    rig.warmer.note_keep_changed();
    rig.to(97.0).await;
    assert_eq!(rig.sent().len(), 1, "switched off: nothing more goes out");
    // Switched on again while the entry of the last refresh still lives: it goes on from there, with its count.
    lock(&rig.policy.settings).keep = true;
    rig.to(98.0).await;
    assert_eq!(rig.warmer.rearm_after_restart().await, 1);
    rig.to(99.0).await;
    assert_eq!(rig.sent(), [48.0, 98.0]);
    assert_eq!(rig.warmer.touches.get("s").map(|touch| touch.refreshes), Some(2));
}

#[tokio::test]
async fn a_stop_survives_a_restart_and_the_end_of_the_entry_but_not_deletion() {
    let rig = rig(PromptCache::default(), 19).await;
    rig.arm();
    rig.warmer.set_keep("s", false).await;
    assert!(!rig.warmer.touches.final_held("s"));
    rig.warmer.stop_final("s").await;
    assert!(rig.warmer.chain_state("s").is_none());
    assert_eq!(rig.warmer.touches.get("s").unwrap().touch_at, START);
    rig.to(55.0).await;
    assert!(rig.sent().is_empty());
    rig.warmer.touches.flush().await;
    let next = Rig { warmer: warmer(&rig.world, rig.dir.path(), &rig.policy).await, ..rig };
    assert!(next.warmer.touches.held("s") && next.warmer.touches.final_held("s"));
    assert_eq!(next.warmer.rearm_after_restart().await, 0);
    next.to(61.0).await;
    assert!(next.sent().is_empty());
    next.warmer.set_keep("s", true).await;
    assert!(!next.warmer.touches.held("s") && !next.warmer.touches.final_held("s"));
    assert!(next.warmer.chain_state("s").is_none());
    next.warmer.set_keep("s", false).await;
    next.warmer.purge_session("s");
    next.warmer.touches.flush().await;
    assert!(!warmer(&next.world, next.dir.path(), &next.policy).await.touches.held("s"));
}

#[tokio::test]
async fn resuming_before_and_after_the_moment_keeps_the_touch_and_count() {
    let rig = rig(PromptCache::default(), 2).await;
    rig.arm();
    rig.to(55.0).await;
    rig.warmer.set_keep("s", false).await;
    rig.to(90.0).await;
    rig.warmer.set_keep("s", true).await;
    rig.warmer.set_keep("s", true).await;
    let next = rig.warmer.keeping("s").unwrap();
    assert_eq!((next.acts_at, next.done), (Some(START + 108.0 * MINUTE), 1));
    rig.warmer.set_keep("s", false).await;
    rig.to(110.0).await;
    assert_eq!(rig.sent(), [54.0]);
    rig.warmer.set_keep("s", true).await;
    rig.to(200.0).await;
    assert_eq!(rig.sent(), [54.0, 110.0]);
    assert_eq!(rig.warmer.keeping("s").unwrap().stopped, Some(Stopped::Most));
}

#[tokio::test]
async fn stopping_aborts_a_refresh_in_flight() {
    let rig = rig(PromptCache::default(), 19).await;
    rig.arm();
    rig.world.hold.store(true, Ordering::SeqCst);
    let (world, warmer) = (rig.world.clone(), rig.warmer.clone());
    let task = tokio::spawn(async move { rig.to(60.0).await });
    while lock(&world.sent).is_empty() {
        tokio::task::yield_now().await;
    }
    warmer.set_keep("s", false).await;
    task.await.unwrap();
    assert_eq!(world.dropped.load(Ordering::SeqCst), 1);
    assert_eq!(warmer.touches.get("s").unwrap().touch_at, START);
}

#[tokio::test]
async fn only_a_new_message_from_a_person_lifts_a_stop() {
    let rig = rig(PromptCache { before: Before::Compact, ..PromptCache::default() }, 19).await;
    let running = rig.warmer.note_turn("s", TurnKind::Return).unwrap();
    rig.warmer.set_keep("s", false).await;
    rig.arm();
    rig.warmer.end_turn("s", &running);
    for kind in [TurnKind::System, TurnKind::Return, TurnKind::Continuation] {
        let turn = rig.warmer.note_turn("s", kind).unwrap();
        rig.arm();
        rig.warmer.end_turn("s", &turn);
        assert!(rig.warmer.rests("s") && rig.warmer.chain_state("s").is_none());
        assert!(rig.warmer.keeping("s").is_none());
    }
    rig.warmer.stop_final("s").await;
    rig.warmer.person_typed("s");
    assert!(!rig.warmer.touches.final_held("s"));
    rig.arm();
    assert!(rig.warmer.keeping("s").unwrap().summary);
    rig.warmer.set_keep("s", false).await;
    assert_eq!(rig.warmer.keeping("s").unwrap().acts_at, None);
    rig.to(61.0).await;
    assert!(rig.sent().is_empty());
}

#[tokio::test]
async fn a_stop_holds_for_the_learned_rule_too() {
    let rig = rig(PromptCache { keep: false, ..PromptCache::default() }, 19).await;
    rig.world.learned.store(true, Ordering::SeqCst);
    rig.arm();
    assert!(rig.warmer.chain_state("s").is_some());
    rig.warmer.set_keep("s", false).await;
    rig.arm();
    assert!(rig.warmer.chain_state("s").is_none());
    assert_eq!(rig.warmer.rearm_after_restart().await, 0);
    rig.to(60.0).await;
    assert!(rig.sent().is_empty());
}

#[tokio::test]
async fn too_late_to_resume_is_not_a_refresh() {
    let rig = rig(PromptCache::default(), 19).await;
    rig.arm();
    rig.warmer.set_keep("s", false).await;
    rig.to(59.95).await;
    rig.warmer.set_keep("s", true).await;
    assert_eq!(rig.warmer.keeping("s").unwrap().stopped, Some(Stopped::Late));
    rig.to(61.0).await;
    assert!(rig.sent().is_empty());
}

#[tokio::test]
async fn quota_is_checked_in_time_for_the_last_action_without_an_early_refresh() {
    use crate::cache_keep::WhenStopped;
    let settings = PromptCache { when_stopped: WhenStopped::HeadEdits, ..Default::default() };
    let refused = rig(settings, 3).await;
    *lock(&refused.world.answer) = Err("cache warm skipped: exhausted".into());
    refused.arm();
    refused.to(50.0).await;
    assert!(refused.warmer.keeping("s").unwrap().stopped.is_none());
    refused.to(51.0).await;
    assert_eq!(refused.warmer.keeping("s").unwrap().stopped, Some(Stopped::Quota));
    assert!(refused.sent().is_empty());
    let allowed = rig(settings, 1).await;
    allowed.arm();
    allowed.to(55.0).await;
    assert_eq!(allowed.sent(), [54.0]);
    assert_eq!(allowed.warmer.keeping("s").unwrap().stopped, Some(Stopped::Most));
}
