//! Coy's rule on upstream's chain (ADR 0026, decisions 2 to 4). Upstream refreshes a minute before the end, as far as a
//! session's own returns say it pays, and never while a turn runs. With a [`KeepPolicy`] the head of a session and a plain
//! chat are kept by the person's settings instead: [`crate::cache_keep::choose`] says when and how often, the count lives in
//! the durable touch so that a restart goes on with it, and a turn that waits for a tool, an approval or an answer counts as
//! idle. The chain itself, the account gate and the send stay upstream's.
//!
//! A request of the turn and a refresh are never under way at once: each request that leaves ends the chain first
//! (`Warmer::note_activity`), which aborts a refresh in flight, and a refresh that finds its chain ended is not sent.

use std::sync::{Arc, PoisonError};

use super::chain::{Chain, WarmRequest, Warmer};
use crate::cache_keep::choose::{last_choice, stopped};
use crate::cache_keep::{Before, Choice, Moment, PromptCache, Stopped, acts_at, choose};

/// What decides about the chain of one conversation.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Terms {
    pub settings: PromptCache,
    pub auto_compact: bool,
}

/// The person's settings, and who is told when what is done about an entry changed.
pub trait KeepPolicy: Send + Sync {
    /// The terms of `request`'s conversation; `None` where upstream's rule stays (a delegated agent, or a person who has only
    /// that rule's switch on), or nothing is kept.
    fn terms(&self, request: &dyn WarmRequest) -> Option<Terms>;
    fn archived(&self, _session_id: &str) -> bool {
        false
    }
    /// Whether conversations are kept at all.
    fn keeps(&self) -> bool;
    /// How many refreshes of `request` pay, from the prices of its route.
    fn most(&self, request: &dyn WarmRequest, ttl_ms: f64, prompt_tokens: f64) -> u32;
    fn attempted(&self, _session_id: &str) -> bool {
        false
    }
    fn refreshed(&self, _session_id: &str, _at: f64) {}
    /// The entry was used, or what is done about it changed.
    fn changed(&self, session_id: &str);
    /// The settings changed, for the conversations without a chain too.
    fn settings_changed(&self) {}
}

/// What is done about a conversation's entry, for the status.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Keeping {
    /// When something is done next; `None` once nothing is.
    pub acts_at: Option<f64>,
    pub summary: bool,
    pub done: u32,
    pub most: u32,
    pub stopped: Option<Stopped>,
}

/// How long a chain waits for the summary that its moment calls for before it asks again.
const SUMMARY_WAIT_MS: f64 = 8_000.0;

/// What the chain does at its refresh point.
pub(super) enum Step {
    Refresh,
    /// Not yet: the timer rings again at this time.
    Wait(f64),
    Stop(Stopped),
    /// Check quota early enough for the final action.
    Check(f64),
}

/// The reason a stop of the chain has in the status. `None`: nothing to tell (a turn or a newer request took over).
pub(super) fn stopped_for(reason: &str) -> Option<Stopped> {
    match reason {
        "cache warming off" => Some(Stopped::Off),
        "warm missed the cache" => Some(Stopped::Missed),
        "entry expired before dispatch" | "late timer" => Some(Stopped::Late),
        "turn in flight" => None,
        other if other.starts_with("warm failed: cache warm skipped") => Some(Stopped::Quota),
        other => Stopped::ALL.into_iter().find(|stopped| stopped.name() == other).or(Some(Stopped::Failed)),
    }
}

impl Stopped {
    const ALL: [Self; 7] = [Self::Off, Self::Provider, Self::Most, Self::Quota, Self::Late, Self::Missed, Self::Failed];
}

impl Warmer {
    /// Conversations are kept by `policy` from here on. Set once, by the composition.
    pub fn keep_by(&self, policy: Arc<dyn KeepPolicy>) {
        let _ = self.policy.set(policy);
    }

    pub(super) fn terms(&self, request: &dyn WarmRequest) -> Option<Terms> {
        self.policy.get()?.terms(request).filter(|terms| terms.settings.keep)
    }

    pub(super) fn keeps(&self) -> bool {
        self.policy.get().is_some_and(|policy| policy.keeps())
    }

    pub(super) fn tell(&self, session_id: &str) {
        if let Some(policy) = self.policy.get() {
            policy.changed(session_id);
        }
    }

    /// Whether anything keeps the conversation of `request`: this rule or upstream's.
    pub fn enabled_for(&self, request: &dyn WarmRequest) -> bool {
        self.terms(request).is_some() || self.enabled()
    }

    fn moment(&self, chain: &Chain, terms: &Terms, now: f64) -> Moment {
        let (touched_at, ttl_ms, latency_ms, context_tokens, done) = {
            let c = chain.inner();
            (c.touch_at, c.ttl_ms, c.latency_ms, c.prompt_tokens, c.done)
        };
        let most = self.policy.get().map_or(0, |policy| policy.most(chain.request.as_ref(), ttl_ms, context_tokens));
        Moment { now, touched_at, ttl_ms, latency_ms, context_tokens, done, most, refreshes: true, refused: false, auto_compact: terms.auto_compact }
    }

    pub fn turn_waits(&self, id: &str) -> bool {
        self.deps.turn_in_flight(id)
    }

    /// When the timer of a kept chain rings.
    pub(super) fn kept_at(&self, chain: &Chain) -> Option<f64> {
        let terms = self.terms(chain.request.as_ref())?;
        let settings = terms.settings.applied(terms.auto_compact);
        let c = chain.inner();
        Some(c.asks_again.unwrap_or_else(|| {
            let at = |settings: &PromptCache| acts_at(settings, c.touch_at, c.ttl_ms, c.latency_ms);
            let next = at(&settings);
            last_choice(&settings, Stopped::Most).map_or(next, |before| next.min(at(&PromptCache { before, ..settings })))
        }))
    }

    /// What a kept chain does now; `None` for a chain upstream's rule decides about.
    pub(super) fn step(&self, session_id: &str, chain: &Chain, now: f64) -> Option<Step> {
        let mut terms = self.terms(chain.request.as_ref())?;
        let moment = self.moment(chain, &terms, now);
        if let Some(reason) = stopped(&terms.settings, &moment) {
            return Some(Step::Stop(reason));
        }
        let waiting = self.deps.turn_in_flight(session_id);
        if waiting {
            terms.settings.before = Before::Refresh;
        }
        let applied = terms.settings.applied(terms.auto_compact);
        // A rewrite that needs no refresh does not depend on whether one would be refused.
        let asks = !waiting && applied.before == Before::Refresh && last_choice(&applied, Stopped::Quota).is_some();
        Some(match choose(&terms.settings, &moment) {
            Choice::Wait(at) if asks => Step::Check(at),
            Choice::Wait(at) => Step::Wait(at),
            Choice::Refresh => Step::Refresh,
            Choice::Stop(stopped) => Step::Stop(stopped),
            // The actor claims the entry by cancelling the chain. If it could not, fall back to a refresh.
            Choice::Compact | Choice::HeadEdits => Step::Wait(now + SUMMARY_WAIT_MS),
        })
    }

    /// What is done about the entry of `session_id`: its chain's next step, or why there is none any more.
    pub fn keeping(&self, session_id: &str) -> Option<Keeping> {
        let (chain, ended) = {
            let state = self.state();
            (state.chains.get(session_id).cloned(), state.ended.get(session_id).copied())
        };
        let Some(chain) = chain else { return ended };
        let mut terms = self.terms(chain.request.as_ref())?;
        if self.turn_waits(session_id) {
            terms.settings.before = Before::Refresh;
        }
        // One look at the chain: its lock is taken once per statement.
        let now = self.moment(&chain, &terms, self.deps.now());
        let at = acts_at(&terms.settings.applied(terms.auto_compact), now.touched_at, now.ttl_ms, now.latency_ms);
        let moment = Moment { now: at, ..now };
        let choice = choose(&terms.settings, &moment);
        let stopped = stopped(&terms.settings, &moment).or_else(|| match choice {
            Choice::Stop(why) => Some(why),
            _ => None,
        });
        Some(Keeping {
            acts_at: stopped.is_none().then_some(at),
            summary: stopped.is_none() && matches!(choice, Choice::Compact | Choice::HeadEdits),
            done: moment.done,
            most: moment.most,
            stopped,
        })
    }

    /// Remembers why the chain of `session_id` ended, until the conversation sends again.
    pub(super) fn note_ended(&self, session_id: &str, chain: &Chain, reason: &str) {
        let Some(terms) = self.terms(chain.request.as_ref()) else { return };
        let Some(stopped) = stopped_for(reason) else { return };
        let moment = self.moment(chain, &terms, self.deps.now());
        self.state()
            .ended
            .insert(session_id.to_owned(), Keeping { acts_at: None, summary: false, done: moment.done, most: moment.most, stopped: Some(stopped) });
        self.tell(session_id);
    }

    /// A conversation that is kept, on a route with nothing that refreshes: the status says so.
    pub(super) fn note_unkept(&self, session_id: &str) {
        self.state().ended.insert(session_id.to_owned(), Keeping { acts_at: None, summary: false, done: 0, most: 0, stopped: Some(Stopped::Provider) });
        self.tell(session_id);
    }

    /// The settings changed: every chain follows them from its last touch, and one that is no longer kept ends.
    pub fn note_keep_changed(self: &Arc<Self>) {
        let chains: Vec<(String, Arc<Chain>)> = self.state().chains.iter().map(|(id, chain)| (id.clone(), chain.clone())).collect();
        for (id, chain) in chains {
            if !self.enabled_for(chain.request.as_ref()) {
                // The touch stays: the entry lives on, and whoever switches it on again goes on from there.
                self.stop_chain(&id, &chain, "cache warming off", true);
            } else if chain.inner().controller.is_none() {
                self.reschedule(&id, &chain);
            }
            self.tell(&id);
        }
        if let Some(policy) = self.policy.get() {
            policy.settings_changed();
        }
    }

    /// The timer of `chain` anew, from its touch.
    pub(super) fn reschedule(self: &Arc<Self>, session_id: &str, chain: &Arc<Chain>) {
        let timer = chain.inner().timer.take();
        if let Some(timer) = timer {
            timer.cancel();
        }
        if self.state.lock().unwrap_or_else(PoisonError::into_inner).chains.get(session_id).is_some_and(|held| Arc::ptr_eq(held, chain)) {
            self.schedule(session_id, chain);
        }
    }
}
