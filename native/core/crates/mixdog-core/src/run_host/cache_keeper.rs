//! The prompt cache of the process's conversations, as Coy shows and keeps it (ADR 0026): what each one last sent, the one
//! answer to "until when" ([`CacheKeeper::status`]), the person's settings as the warmer's rule ([`KeepPolicy`]), and the
//! status sent to clients when it changes. The decisions are `mixdog_ai::cache_keep`'s and pure; this module only knows where
//! their facts are.
//!
//! Nothing here enters a request: the status goes to clients with the context section and to the head in the answer of
//! `session` `status`, which it asks for.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use async_trait::async_trait;
use mixdog_agent::env::Clock;
use mixdog_agent::response::ModelResponse;
use mixdog_ai::cache_keep::settings::auto_compact;
use mixdog_ai::cache_keep::{
    Before, Choice, Entry, Facts, GoneWhy, Lifetime, Moment, PromptCache, Proof, Rule, State, Status, Stopped, acts_at, choose, entry_status, most_refreshes,
};
use mixdog_ai::service::routes::{canonical_route_provider, tail_cache_lifetime_ms};
use mixdog_ai::warmer::Warmer;
use mixdog_ai::warmer::chain::WarmRequest;
use mixdog_ai::warmer::keep::{KeepPolicy, Terms};
use mixdog_ai::warmer::plan::Prices;
use mixdog_ai::warmer::stores::TouchStore;
use mixdog_app_protocol::v2::cache::{CacheGoneWhy, CacheKeep, CacheKeepAction, CacheKeepStopped, CacheProof, CacheState, CacheStatus};
use mixdog_app_protocol::v2::thread::ThreadContext;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_config::config::Config;
use mixdog_core_ports::ports::threads::Section;
use mixdog_core_session::session::cache_gone::{Gone, WhenGone};
use mixdog_core_session::session::context_edit::PUT_BACK_AT;
use mixdog_store::agent_mode::{is_agent_owner, session_mode_of};
use mixdog_store::schema::record::Header;
use serde_json::{Value, json};
use tokio::sync::mpsc;

mod front;
mod hold;

use super::compose_parts::LateDirectory;
use super::side_question_store::{SendWarmth, SideMaterial, SideQuestionStore};
use super::warm_ports::{StoredSend, WarmStore};

/// The prices of a refresh of a request and of the write it saves (`ProcessWarmDeps::prices_now`).
pub type PricesOf = Arc<dyn Fn(&dyn WarmRequest, f64, f64) -> Prices + Send + Sync>;

pub struct KeeperParts {
    pub warmer: Arc<Warmer>,
    pub touches: Arc<TouchStore>,
    pub config: Config,
    pub prices: PricesOf,
    pub store: Arc<SideQuestionStore>,
    pub directory: Arc<LateDirectory>,
    pub clock: Arc<dyn Clock>,
}

pub struct CacheKeeper {
    parts: KeeperParts,
    /// The threads whose status may have changed, for the one task that sends it: two changes never overtake each other.
    changes: mpsc::UnboundedSender<ThreadId>,
    /// What clients were last told of each thread.
    told: Mutex<HashMap<String, CacheStatus>>,
    front_ends: Arc<Mutex<HashMap<String, i64>>>,
    /// The quarter gate requires the transcript. Only the answer, keyed by the send, stays in memory.
    removable: Mutex<HashMap<String, (i64, bool)>>,
    cannot_compact: Mutex<HashMap<String, i64>>,
}

/// What a conversation's last answered request was, as its next one is compared with it.
#[derive(Clone, Debug, PartialEq)]
struct Sent {
    at: i64,
    provider: String,
    model: String,
    account: String,
    /// The conversation is a head's or a plain chat's: it is kept.
    kept: bool,
    /// The history was rewritten since.
    rewritten: bool,
    context_tokens: u64,
    front: Option<front::Front>,
    attempted: bool,
    unkept: bool,
}

impl Sent {
    fn json(&self) -> Value {
        json!({
            "at": self.at, "provider": self.provider, "model": self.model, "account": self.account,
            "kept": self.kept, "rewritten": self.rewritten, "contextTokens": self.context_tokens, "front":self.front, "attempted":self.attempted, "unkept":self.unkept,
        })
    }

    fn of(value: &Value) -> Option<Self> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let flag = |key: &str| value.get(key) == Some(&Value::Bool(true));
        Some(Self {
            at: value.get("at")?.as_i64().filter(|at| *at > 0)?,
            provider: text("provider"),
            model: text("model"),
            account: text("account"),
            kept: flag("kept"),
            front: value.get("front").and_then(|v| serde_json::from_value(v.clone()).ok()),
            attempted: flag("attempted"),
            unkept: flag("unkept"),
            rewritten: flag("rewritten"),
            context_tokens: value.get("contextTokens").and_then(Value::as_u64).unwrap_or(0),
        })
    }
}

fn text_of<'a>(header: &'a Header, key: &str) -> &'a str {
    header.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Whether the conversation of `header` is one a person comes back to: the head of a session or a plain chat. A delegated agent,
/// a bot and a run with a fixed list of tools (headless, a heartbeat) keep upstream's rules.
pub fn is_kept(header: &Header) -> bool {
    !is_agent_owner(header)
        && header.get("visibility").and_then(Value::as_str) != Some("agent-only")
        && session_mode_of(header) != "agent"
        && !matches!(header.get("toolProfile").and_then(Value::as_str), Some("headless" | "heartbeat"))
}

/// The provider, the model and the pinned account (empty for none) of the conversation's next request: those of a pick held for
/// the next turn, else the header's own.
pub(super) fn next_route(header: &Header) -> (String, String, String) {
    let header = &*mixdog_agent::lent_turn::header::own(header);
    let pick = header.get("pendingRoute").and_then(Value::as_object).filter(|pick| !text_of(pick, "model").is_empty());
    let own = |key: &str| text_of(header, key).to_owned();
    let picked = |key: &str| pick.map(|pick| text_of(pick, key).to_owned()).filter(|text| !text.is_empty()).unwrap_or_else(|| own(key));
    let account = pick.map_or_else(|| own("account"), |pick| text_of(pick, "account").to_owned());
    (canonical_route_provider(&picked("provider")), picked("model"), account)
}

/// When the conversation last sent a request that was answered.
fn last_send(sent: Option<&Sent>, header: &Header) -> Option<i64> {
    let recorded = header.get("lastProviderSendAt").and_then(Value::as_f64).filter(|at| at.is_finite() && *at > 0.0).map(|at| at as i64);
    sent.map(|sent| sent.at).into_iter().chain(recorded).max()
}

/// Whether somebody put an edit of the context back after that send.
fn put_back_since(sent: Option<&Sent>, header: &Header) -> bool {
    header.get(PUT_BACK_AT).and_then(Value::as_i64).is_some_and(|at| last_send(sent, header).is_none_or(|sent| sent <= at))
}

fn declared_lifetime(header: &Header) -> Lifetime {
    let strategy = header.get("providerCacheOpts").and_then(|opts| opts.get("cacheStrategy"));
    tail_cache_lifetime_ms(text_of(header, "provider"), strategy).map_or(Lifetime::Unnamed, Lifetime::Named)
}

impl CacheKeeper {
    /// The keeper over the process's warmer, whose rule it becomes. Sending the status starts with the runtime.
    pub fn new(parts: KeeperParts) -> Arc<Self> {
        let (changes, mut heard) = mpsc::unbounded_channel::<ThreadId>();
        let keeper = Arc::new(Self {
            parts,
            changes,
            told: Mutex::default(),
            front_ends: Default::default(),
            removable: Default::default(),
            cannot_compact: Default::default(),
        });
        let weak = Arc::downgrade(&keeper);
        drop(mixdog_rt::spawn("cache-status", mixdog_rt::TaskClass::Work, async move {
            while let Some(thread) = heard.recv().await {
                let Some(keeper) = weak.upgrade() else { return };
                keeper.send_status(&thread).await;
            }
        }));
        keeper.parts.warmer.keep_by(Arc::new(Keeps(Arc::downgrade(&keeper))));
        keeper
    }

    fn told(&self) -> std::sync::MutexGuard<'_, HashMap<String, CacheStatus>> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sent(&self, thread: &str) -> Option<Sent> {
        Sent::of(&self.parts.touches.entry(thread)?)
    }

    /// Somebody put the conversation away: nothing is spent on it until they write in it again.
    fn archived(&self, thread: &str) -> bool {
        self.directory().is_some_and(|directory| directory.deps().archive.resolve(thread, None).archived())
    }

    fn settings(&self) -> PromptCache {
        PromptCache::of(&self.parts.config.agent())
    }

    /// The status of `thread` may have changed: whoever watches it is told, once it did.
    pub fn changed(&self, thread: &ThreadId) {
        let _ = self.changes.send(thread.clone());
    }

    fn expire_front(&self, thread: &ThreadId, at: i64) {
        let ends = self.front_ends.clone();
        if ends.lock().unwrap_or_else(PoisonError::into_inner).insert(thread.as_str().to_owned(), at) == Some(at) {
            return;
        }
        let thread = thread.clone();
        let changed = self.changes.clone();
        let delay = std::time::Duration::from_millis(at.saturating_sub(self.now()).max(0) as u64);

        drop(mixdog_rt::spawn("cache-front-end", mixdog_rt::TaskClass::Work, async move {
            mixdog_rt::time::sleep_unrefed(delay).await;
            let mut ends = ends.lock().unwrap_or_else(PoisonError::into_inner);
            if ends.get(thread.as_str()) == Some(&at) {
                ends.remove(thread.as_str());
                let _ = changed.send(thread);
            }
        }));
    }

    async fn send_status(&self, thread: &ThreadId) {
        let Some(directory) = self.directory() else { return };
        let handle = match directory.handle(thread) {
            Some(handle) => handle,
            None => {
                self.told().remove(thread.as_str());
                // A restart loses actor timers. Open only a living head with an actual rewrite to schedule.
                let settings = self.settings();
                if settings.before == Before::Refresh && mixdog_ai::cache_keep::choose::last_choice(settings.when_stopped).is_none() {
                    return;
                }
                if !self.sent(thread.as_str()).is_some_and(|s| s.kept && !s.attempted && !s.rewritten && s.context_tokens >= WORTH_TOKENS) {
                    return;
                }
                let Some(header) = directory.stored_header(thread).await else { return };
                if self.idle_action(thread, &header).is_none() {
                    return;
                }
                let ctx = mixdog_core_api::call::CallContext::internal("cache-end");
                let Ok(handle) = directory.open_handle(thread, &ctx).await else { return };
                handle
            }
        };
        let header = handle.live_header().header();
        if !is_kept(&header) {
            return;
        }
        self.check_removable(thread, &header).await;
        let status = self.shown(thread, &header);
        if self.told().get(thread.as_str()) == Some(&status) {
            return;
        }
        let section = Section::Context(ThreadContext { cache: Some(status.clone()), ..ThreadContext::default() });
        if handle.set_section(section).await.is_ok() {
            self.told().insert(thread.as_str().to_owned(), status);
        }
    }

    /// Until when the provider holds the conversation of `header`, from what is on record.
    pub fn status(&self, thread: &ThreadId, header: &Header) -> Status {
        let now = self.parts.clock.now_ms();
        let sent = self.sent(thread.as_str());
        let books = self.parts.directory.directory().map(|directory| directory.deps().cache_tail.clone());
        let proven = books.and_then(|books| books.proven(thread.as_str(), header.get("cacheTailBook"), now));
        // The warmer's touch is the same proof, kept across a restart while the thread is not loaded.
        let touched = self.parts.touches.get(thread.as_str()).map(|touch| Entry { touched_at: touch.touch_at as i64, ttl_ms: touch.ttl_ms as u64 });
        let proven = proven.into_iter().chain(touched).max_by_key(|entry| entry.touched_at);
        entry_status(&Facts {
            now,
            last_send: last_send(sent.as_ref(), header),
            lifetime: declared_lifetime(header),
            proven,
            broken: sent.as_ref().and_then(|sent| broken(sent, header)),
        })
    }

    /// The size of `thread`'s context at its last send; 0 where none is on record.
    pub fn last_size(&self, thread: &ThreadId) -> u64 {
        self.sent(thread.as_str()).map_or(0, |sent| sent.context_tokens)
    }

    /// Whether the head of `thread` edits its own context before the turn that waits: the person left it to the head, and the
    /// entry its request would read is gone.
    pub fn head_edits(&self, thread: &ThreadId, header: &Header) -> bool {
        if self.settings().when_gone != mixdog_ai::cache_keep::WhenGone::HeadEdits || !is_kept(header) {
            return false;
        }
        // Whoever put everything back meant it for the message after that, also when it comes a day later.
        if put_back_since(self.sent(thread.as_str()).as_ref(), header) {
            return false;
        }
        let status = self.status(thread, header);
        lost(status.state, self.rested(header, status.touched_at))
    }

    pub fn directory(&self) -> Option<Arc<mixdog_core_session::session::SessionDirectory>> {
        self.parts.directory.directory()
    }

    pub fn now(&self) -> i64 {
        self.parts.clock.now_ms()
    }

    /// [`Self::status`] as clients read it, with what the core does about the entry.
    pub fn shown(&self, thread: &ThreadId, header: &Header) -> CacheStatus {
        let status = self.status(thread, header);
        let refreshed = Some(self.parts.touches.refreshed(thread.as_str())).filter(|count| *count > 0);
        let front = self.front(thread, header, &status);
        if let Some(front) = &front {
            self.expire_front(thread, front.expires_at);
        }
        CacheStatus { keep: self.keep(thread, header, &status), refreshed, front, ..wire(&status) }
    }

    /// [`Self::shown`] for a caller that sends it to the thread's clients itself; `None` for a conversation this is not told of.
    pub fn shown_now(&self, thread: &ThreadId, header: &Header) -> Option<CacheStatus> {
        if !is_kept(header) {
            return None;
        }
        let status = self.shown(thread, header);
        self.told().insert(thread.as_str().to_owned(), status.clone());
        Some(status)
    }

    /// `thread`'s main loop had `side` answered.
    fn answered(&self, thread: &ThreadId, provider_name: &str, side: &SideMaterial, sent_at: u64, reply: &ModelResponse) {
        // The names the session goes by, not the wire's: the next request is compared with the header.
        let header = self.parts.directory.live_header(thread.as_str());
        let own = |key: &str, or: &str| header.as_deref().map(|header| text_of(header, key)).filter(|text| !text.is_empty()).unwrap_or(or).to_owned();
        let usage = &reply.usage;
        let excludes = mixdog_ai::registry::accounted::adapter_input_excludes_cache(&*side.provider);
        let at = i64::try_from(sent_at).unwrap_or(i64::MAX);
        let context_tokens = usage.input_tokens + if excludes { usage.cache_read_tokens + usage.cache_write_tokens } else { 0 };
        let sent = Sent {
            at,
            attempted: false,
            unkept: side.provider.cache_warm().is_none(),
            front: front::measure(side, reply, header.as_deref(), at, context_tokens),
            provider: canonical_route_provider(&own("provider", provider_name)),
            model: own("model", &side.request.model),
            account: reply.account_routing.as_ref().map(|routing| routing.account_id.clone()).unwrap_or_default(),
            kept: header.as_deref().is_some_and(is_kept),
            rewritten: false,
            context_tokens,
        };
        self.removable.lock().unwrap_or_else(PoisonError::into_inner).remove(thread.as_str());
        self.cannot_compact.lock().unwrap_or_else(PoisonError::into_inner).remove(thread.as_str());
        self.parts.touches.record_entry(thread.as_str(), Some(sent.json()));
    }

    /// `thread`'s history was rewritten: nothing it sent is read again.
    fn rewritten(&self, thread: &ThreadId) {
        self.removable.lock().unwrap_or_else(PoisonError::into_inner).remove(thread.as_str());
        self.cannot_compact.lock().unwrap_or_else(PoisonError::into_inner).remove(thread.as_str());
        if let Some(sent) = self.sent(thread.as_str()) {
            self.parts.touches.record_entry(thread.as_str(), Some(Sent { rewritten: true, ..sent }.json()));
        }
        self.changed(thread);
    }

    /// The status as the head reads it in the answer of `session` `status`: when, and how many minutes are left.
    pub fn told_head(&self, thread: &ThreadId, header: &Header) -> Value {
        let status = self.shown(thread, header);
        let now = self.parts.clock.now_ms();
        let time = |at: i64| mixdog_js::time::iso_from_ms(at);
        let mut out = json!({ "state": status.state, "proof": status.proof });
        if let Some(end) = status.expires_at {
            out[if status.state == CacheState::Live { "expiresAt" } else { "endedAt" }] = json!(time(end));
        }
        if status.state == CacheState::Live
            && let Some(end) = status.expires_at
        {
            out["minutesLeft"] = json!((end - now).max(0) / 60_000);
        }
        if let Some(why) = status.gone_why {
            out["goneWhy"] = json!(why);
        }
        if let Some(front) = status.front {
            out["front"] = json!({"tokens":front.tokens,"expiresAt":time(front.expires_at)});
        }
        if let Some(keep) = status.keep {
            out["keep"] = json!({ "action": keep.action, "at": keep.acts_at.map(time), "done": keep.done, "most": keep.most, "stopped": keep.stopped });
            if let Some(edits) = keep.edits {
                out["keep"]["edits"] = json!(edits);
            }
            if let Some(stop) = keep.can_stop {
                out["keep"]["canStop"] = json!(stop);
            }
            if let Some(held) = keep.held {
                out["keep"]["held"] = json!(held);
            }
        }
        out
    }
}

/// A context below this many tokens is sent as it is: there is little to save (`mixdog_ai::cache_keep::choose`).
const WORTH_TOKENS: u64 = 20_000;

/// What a conversation is before its next turn, as [`before`] judges it.
#[derive(Clone, Copy, Debug)]
struct Return {
    settings: PromptCache,
    auto_compact: bool,
    state: State,
    /// The idle rule's window has passed since the last use, for an entry whose lifetime nobody names.
    rested: bool,
    /// The size of the context at the last send, when it is on record.
    context_tokens: Option<u64>,
}

/// Whether the conversation lost its entry, so that sending it whole costs the full price whatever is done (ADR 0026, decision 5).
/// Not so where somebody just shaped the context (a compaction, a rewind, an edit undone): that context is the one they want. And
/// not so where nothing was sent: a copy may read the entry of the conversation it was made from.
fn lost(state: State, rested: bool) -> bool {
    match state {
        State::Live | State::None | State::Gone(GoneWhy::Rewritten) => false,
        State::Gone(_) => true,
        State::Unknown => rested,
    }
}

/// What happens before the turn. In doubt the conversation stays whole.
fn before(back: &Return) -> Gone {
    let summarises = back.settings.when_gone == mixdog_ai::cache_keep::WhenGone::Summarise;
    let gone = lost(back.state, back.rested);
    let worth = back.context_tokens.is_none_or(|tokens| tokens >= WORTH_TOKENS);
    if summarises && back.auto_compact && gone && worth { Gone::Summarise } else { Gone::Leave }
}

#[async_trait]
impl WhenGone for CacheKeeper {
    async fn before_turn(&self, thread: &ThreadId) -> Gone {
        let Some(directory) = self.parts.directory.directory() else { return Gone::Leave };
        let Some(header) = directory.handle(thread).map(|handle| handle.live_header().header()) else { return Gone::Leave };
        let status = self.status(thread, &header);
        before(&Return {
            settings: self.settings(),
            auto_compact: auto_compact(&self.parts.config.agent()),
            state: status.state,
            rested: self.rested(&header, status.touched_at),
            // A provider that reports no usage leaves the size open.
            context_tokens: Some(self.last_size(thread)).filter(|tokens| *tokens > 0),
        })
    }
}

impl CacheKeeper {
    /// The idle rule's window for the route of `header` has passed since `touched_at`.
    fn rested(&self, header: &Header, touched_at: Option<i64>) -> bool {
        use mixdog_core_session::session::idle_auto_clear::{idle_config_of, idle_window_elapsed};
        let rule = mixdog_agent::compact::settings::get_auto_clear(&self.parts.config.agent(), header.get("provider").and_then(Value::as_str));
        let Some((rule, touched_at)) = idle_config_of(&Value::Object(rule)).zip(touched_at) else { return false };
        idle_window_elapsed(&rule, touched_at as f64, self.parts.clock.now_ms() as f64)
    }
}

/// What parts the next request of `header` from the entry `sent` wrote.
fn broken(sent: &Sent, header: &Header) -> Option<GoneWhy> {
    let (provider, model, pinned) = next_route(header);
    if !provider.is_empty() && provider != sent.provider {
        return Some(GoneWhy::Provider);
    }
    if !model.is_empty() && model != sent.model {
        return Some(GoneWhy::Model);
    }
    if !pinned.is_empty() && !sent.account.is_empty() && pinned != sent.account {
        return Some(GoneWhy::Account);
    }
    let rewritten = header.get("contextRewrittenAt").and_then(Value::as_i64).is_some_and(|at| at >= sent.at);
    (sent.rewritten || rewritten).then_some(GoneWhy::Rewritten)
}

fn wire(status: &Status) -> CacheStatus {
    let (state, gone_why) = match status.state {
        State::Live => (CacheState::Live, None),
        State::Unknown => (CacheState::Unknown, None),
        State::None => (CacheState::None, None),
        State::Gone(why) => (
            CacheState::Gone,
            Some(match why {
                GoneWhy::Expired => CacheGoneWhy::Expired,
                GoneWhy::Rewritten => CacheGoneWhy::Rewritten,
                GoneWhy::Provider => CacheGoneWhy::Provider,
                GoneWhy::Model => CacheGoneWhy::Model,
                GoneWhy::Account => CacheGoneWhy::Account,
            }),
        ),
    };
    // Since when an entry is gone is known only where its lifetime ran out.
    let ended = matches!(status.state, State::Live | State::Gone(GoneWhy::Expired));
    CacheStatus {
        state,
        expires_at: status.expires_at.filter(|_| ended),
        ttl_ms: status.ttl_ms,
        touched_at: status.touched_at,
        proof: match status.proof {
            Proof::Usage => CacheProof::Usage,
            Proof::Declared => CacheProof::Declared,
        },
        gone_why,
        keep: None,
        refreshed: None,
        front: None,
    }
}

fn stopped(stopped: Stopped) -> CacheKeepStopped {
    match stopped {
        Stopped::Off => CacheKeepStopped::Off,
        Stopped::Provider => CacheKeepStopped::Provider,
        Stopped::Most => CacheKeepStopped::Most,
        Stopped::Quota => CacheKeepStopped::Quota,
        Stopped::Late => CacheKeepStopped::Late,
        Stopped::Missed => CacheKeepStopped::Missed,
        Stopped::Failed => CacheKeepStopped::Failed,
    }
}

/// The person's settings as the warmer's rule. Weak: the warmer outlives nothing it asks.
struct Keeps(Weak<CacheKeeper>);

impl KeepPolicy for Keeps {
    fn archived(&self, id: &str) -> bool {
        self.0.upgrade().is_some_and(|keeper| keeper.archived(id))
    }

    fn terms(&self, request: &dyn WarmRequest) -> Option<Terms> {
        let keeper = self.0.upgrade()?;
        let agent = keeper.parts.config.agent();
        let Rule::Share(mut settings) = PromptCache::rule(&agent) else { return None };
        let id = request.session_id();
        let sent = keeper.sent(id)?;
        if request.owner_session_id().is_some() || !sent.kept {
            return None;
        }
        if !keeper.eligible(id, sent.at, settings.before) {
            settings.before = Before::Refresh;
        }
        Some(Terms { settings, auto_compact: auto_compact(&agent) })
    }

    fn keeps(&self) -> bool {
        self.0.upgrade().is_some_and(|keeper| matches!(PromptCache::rule(&keeper.parts.config.agent()), Rule::Share(_)))
    }

    fn most(&self, request: &dyn WarmRequest, ttl_ms: f64, prompt_tokens: f64) -> u32 {
        let prices = self.0.upgrade().map_or_else(Prices::default, |keeper| (keeper.parts.prices)(request, ttl_ms, prompt_tokens));
        most_refreshes(&prices, ttl_ms)
    }

    fn refreshed(&self, id: &str, at: f64) {
        if let Some(keeper) = self.0.upgrade() {
            keeper.touch_front(&ThreadId::from(id), at as i64);
        }
    }

    fn attempted(&self, id: &str) -> bool {
        self.0.upgrade().and_then(|keeper| keeper.sent(id)).is_some_and(|sent| sent.attempted)
    }

    fn changed(&self, session_id: &str) {
        if let Some(keeper) = self.0.upgrade() {
            keeper.changed(&ThreadId::from(session_id));
        }
    }

    fn settings_changed(&self) {
        let Some(keeper) = self.0.upgrade() else { return };
        let mut told: std::collections::HashSet<String> = keeper.told().keys().cloned().collect();
        let settings = keeper.settings();
        if settings.before != Before::Refresh || mixdog_ai::cache_keep::choose::last_choice(settings.when_stopped).is_some() {
            told.extend(keeper.parts.touches.entry_ids());
        }
        told.into_iter().for_each(|id| keeper.changed(&ThreadId::from(id)));
    }
}

/// The warmth of the main loop's sends ([`SendWarmth`]), with what each conversation last sent recorded first: the warmer's rule
/// asks for it as it arms.
pub struct KeptSends {
    inner: Arc<dyn SendWarmth>,
    keeper: Arc<CacheKeeper>,
}

impl KeptSends {
    pub fn new(inner: Arc<dyn SendWarmth>, keeper: Arc<CacheKeeper>) -> Self {
        Self { inner, keeper }
    }
}

impl SendWarmth for KeptSends {
    fn sending(&self, thread: &ThreadId, provider_name: &str, side: &SideMaterial, sent_at: u64) {
        self.inner.sending(thread, provider_name, side, sent_at);
    }
    fn settled(&self, thread: &ThreadId, provider_name: &str, side: &SideMaterial, sent_at: u64, reply: &ModelResponse) {
        self.keeper.answered(thread, provider_name, side, sent_at, reply);
        self.inner.settled(thread, provider_name, side, sent_at, reply);
        self.keeper.changed(thread);
    }
    /// A route change among them: the entry of the route that was left lives on, and who returns to it reads it.
    fn forget(&self, thread: &ThreadId) {
        self.inner.forget(thread);
        self.keeper.changed(thread);
    }
    fn rewritten(&self, thread: &ThreadId) {
        self.keeper.rewritten(thread);
        self.inner.rewritten(thread);
    }
    fn cancel(&self, thread: &ThreadId) {
        self.inner.cancel(thread);
    }
    fn stored(&self) -> Option<Arc<dyn WarmStore>> {
        self.inner.stored()
    }
    fn holds_sent(&self, thread: &ThreadId) -> bool {
        self.inner.holds_sent(thread)
    }
    fn rested(&self, thread: &ThreadId, stored: &StoredSend) {
        self.inner.rested(thread, stored);
    }
    fn touched_at(&self, thread: &ThreadId, provider_name: &str, model: &str, account_id: &str) -> Option<u64> {
        self.inner.touched_at(thread, provider_name, model, account_id).or_else(|| {
            // A stopped chain still has its last refreshed lifetime, also after the actor claimed it.
            let sent = self.keeper.sent(thread.as_str())?;
            if sent.rewritten || sent.model != model || sent.provider != canonical_route_provider(provider_name) || sent.account != account_id {
                return None;
            }
            self.keeper
                .parts
                .touches
                .get(thread.as_str())
                .filter(|t| t.touch_at >= sent.at as f64 && t.account_id.as_deref().unwrap_or_default() == account_id)
                .map(|t| t.touch_at as u64)
        })
    }
    fn fork_time(&self) -> u64 {
        self.keeper.now().max(0) as u64
    }
    fn forked_write(&self, thread: &ThreadId, provider_name: &str, model: &str, account_id: &str, at: u64) {
        if self
            .keeper
            .sent(thread.as_str())
            .is_some_and(|sent| sent.model == model && sent.account == account_id && sent.provider == canonical_route_provider(provider_name))
        {
            self.keeper.touch_front(thread, at as i64);
        }
    }
    fn forked_read(&self, thread: &ThreadId, provider_name: &str, model: &str, account_id: &str, at: u64) {
        self.forked_write(thread, provider_name, model, account_id, at);
        self.inner.forked_read(thread, provider_name, model, account_id, at);
    }
}

/// The context gauge with the status of the prompt cache in its answer: `thread/contextStatus`, and what a thread's load reads.
pub struct CacheInStatus {
    inner: Arc<dyn mixdog_core_session::session::thread_context::ContextStatusHost>,
    keeper: Arc<CacheKeeper>,
}

impl CacheInStatus {
    pub fn new(inner: Arc<dyn mixdog_core_session::session::thread_context::ContextStatusHost>, keeper: Arc<CacheKeeper>) -> Self {
        Self { inner, keeper }
    }

    async fn with_cache(&self, thread: &ThreadId, header: Option<&Header>, status: Value) -> Value {
        let Value::Object(mut status) = status else { return status };
        let stored = match (header, self.keeper.parts.directory.directory()) {
            (Some(header), _) => Some(header.clone()),
            (None, Some(directory)) => directory.stored_header(thread).await,
            (None, None) => None,
        };
        if let Some(header) = stored.filter(is_kept) {
            self.keeper.check_removable(thread, &header).await;
            status.insert("cache".into(), json!(self.keeper.shown(thread, &header)));
        }
        Value::Object(status)
    }
}

#[async_trait]
impl mixdog_core_session::session::thread_context::ContextStatusHost for CacheInStatus {
    async fn context_status(&self, thread: Option<ThreadId>, options: Option<Value>) -> Result<Value, mixdog_core_api::CoreError> {
        let status = self.inner.context_status(thread.clone(), options).await?;
        Ok(match thread {
            Some(thread) => self.with_cache(&thread, None, status).await,
            None => status,
        })
    }
    async fn context_status_for(&self, thread: ThreadId, header: Header) -> Result<Value, mixdog_core_api::CoreError> {
        let status = self.inner.context_status_for(thread.clone(), header.clone()).await?;
        Ok(self.with_cache(&thread, Some(&header), status).await)
    }
    async fn header_status(&self, thread: ThreadId) -> Result<Value, mixdog_core_api::CoreError> {
        let status = self.inner.header_status(thread.clone()).await?;
        Ok(self.with_cache(&thread, None, status).await)
    }
}

#[cfg(test)]
mod tests;
