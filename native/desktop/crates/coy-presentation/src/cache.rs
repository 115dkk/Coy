//! A conversation's prompt cache (ADR 0026). The core names moments, not durations: a client can keep counting while disconnected.

pub use mixdog_app_protocol::v2::cache::{CacheFront, CacheGoneWhy, CacheKeepStopped, CacheStatus, PromptCacheSettings};
use mixdog_app_protocol::v2::cache::{CacheKeepAction, CacheProof, CacheState, CacheWhenGone};

/// Below this many tokens the conversation goes out as it is (`cache_keep::choose::WORTH_TOKENS`).
pub const WORTH_TOKENS: i64 = 20_000;
const SECONDS: i64 = 120_000;

/// What the core last said, without consulting a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cache {
    pub ends_at: Option<i64>,
    pub about: bool,
    pub gone: Option<CacheGoneWhy>,
    pub front: Option<CacheFront>,
    pub open: bool,
    pub keeps: Option<Keeps>,
    /// Renewal may have stopped even though a rewrite is due.
    pub stopped: Option<CacheKeepStopped>,
    pub held: bool,
    can_stop: bool,
    /// How often Coy has refreshed it in this conversation.
    pub refreshed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    Live { left_ms: i64, about: bool },
    Ended { at: Option<i64> },
    Lost { why: CacheGoneWhy },
    Open,
}

/// What Coy does before the end. At or after `at` the work is under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keeps {
    Refresh {
        at: i64,
    },
    /// Compaction. Older cores write a summary for later at this time.
    Summary {
        at: i64,
    },
    HeadEdits {
        at: i64,
    },
    /// An older core holds a prepared summary.
    Ready,
    /// The person has stopped it for this conversation. `resumes`: what comes again once it is taken up.
    Held {
        resumes: Work,
    },
    Stopped(CacheKeepStopped),
}

/// What Coy does with an entry before its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    Refresh,
    Compact,
    /// The model takes out of its context what it needs no longer.
    Tidy,
}

impl Keeps {
    /// When a scheduled action is due the core may still be doing it.
    pub fn at(self) -> Option<i64> {
        match self {
            Self::Refresh { at } | Self::Summary { at } | Self::HeadEdits { at } => Some(at),
            Self::Ready | Self::Held { .. } | Self::Stopped(_) => None,
        }
    }

    /// What this is about: what is due, or what was stopped.
    pub fn work(self) -> Work {
        match self {
            Self::Summary { .. } => Work::Compact,
            Self::HeadEdits { .. } => Work::Tidy,
            Self::Held { resumes } => resumes,
            Self::Refresh { .. } | Self::Ready | Self::Stopped(_) => Work::Refresh,
        }
    }
}

/// What comes before the end of a live entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Due {
    pub work: Work,
    /// `None` from the moment on at which the core is at it.
    pub wait_ms: Option<i64>,
}

/// What the next message meets once the cache is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    HeadEdits,
    Summary,
    Held,
    Whole,
}

/// What a person can do about the renewal now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepAct {
    Stop,
    Resume,
}

impl Cache {
    pub fn act(self, now: i64) -> Option<KeepAct> {
        if !matches!(self.stand(now), Stand::Live { .. }) {
            return None;
        }
        self.renewal()
    }

    /// For a phone that counts down on its own clock. Hide this once `ends_at` has passed.
    pub fn renewal(self) -> Option<KeepAct> {
        if self.gone.is_some() || self.open {
            return None;
        }
        if self.can_stop { Some(KeepAct::Stop) } else { self.held.then_some(KeepAct::Resume) }
    }

    pub fn of(status: &CacheStatus) -> Self {
        let gone = (status.state == CacheState::Gone).then(|| status.gone_why.unwrap_or(CacheGoneWhy::Expired));
        let open = gone.is_none() && (status.state != CacheState::Live || status.expires_at.is_none());
        let keep = status.keep.as_ref();
        let held = keep.is_some_and(|keep| keep.held == Some(true));
        let stopped = keep.and_then(|keep| keep.stopped);
        let keeps = keep.and_then(|keep| match keep.acts_at {
            Some(at) if keep.edits == Some(true) => Some(Keeps::HeadEdits { at }),
            Some(at) if keep.action == CacheKeepAction::Summary => Some(Keeps::Summary { at }),
            Some(at) => Some(Keeps::Refresh { at }),
            None if held => Some(Keeps::Held {
                resumes: match keep.action {
                    CacheKeepAction::Refresh => Work::Refresh,
                    CacheKeepAction::Summary if keep.edits == Some(true) => Work::Tidy,
                    CacheKeepAction::Summary => Work::Compact,
                },
            }),
            None if stopped.is_some() => stopped.map(Keeps::Stopped),
            None if keep.action == CacheKeepAction::Summary => Some(Keeps::Ready),
            None => None,
        });
        // Before canStop, a scheduled action with held: false meant the core could stop it.
        let can_stop = keep.is_some_and(|keep| keep.can_stop.unwrap_or(keep.held == Some(false) && keep.acts_at.is_some()));
        // A core that keeps no count of its own knows those since the last message.
        let refreshed = status.refreshed.unwrap_or(0).max(status.keep.as_ref().map_or(0, |keep| keep.done));
        Self {
            ends_at: status.expires_at,
            about: status.proof == CacheProof::Declared,
            gone,
            front: status.front,
            open,
            keeps,
            stopped,
            held,
            can_stop,
            refreshed,
        }
    }

    /// The cached tools and system prompt can outlive the conversation's entry.
    pub fn front_at(self, now: i64) -> Option<CacheFront> {
        self.front.filter(|front| front.expires_at > now)
    }

    pub fn stand(self, now: i64) -> Stand {
        match (self.gone, self.ends_at) {
            (Some(CacheGoneWhy::Expired), at) => Stand::Ended { at },
            (Some(why), _) => Stand::Lost { why },
            (None, Some(end)) if !self.open && end > now => Stand::Live { left_ms: end.saturating_sub(now), about: self.about },
            (None, Some(end)) if !self.open => Stand::Ended { at: Some(end) },
            _ => Stand::Open,
        }
    }

    pub fn due(self, now: i64) -> Option<Due> {
        let keeps = self.keeps.filter(|_| matches!(self.stand(now), Stand::Live { .. }))?;
        let wait = keeps.at()?.saturating_sub(now);
        Some(Due { work: keeps.work(), wait_ms: (wait > 0).then_some(wait) })
    }

    /// An already held summary settles this even before the settings are read. A context that was rewritten goes out as it is.
    pub fn next(self, settings: Option<&PromptCacheSettings>, used: i64) -> Option<Next> {
        match self.gone {
            Some(CacheGoneWhy::Rewritten) => None,
            None | Some(CacheGoneWhy::Expired) if self.keeps == Some(Keeps::Ready) => Some(Next::Held),
            _ => settings.map(|settings| Next::by(settings, used)),
        }
    }
}

impl Next {
    pub fn by(settings: &PromptCacheSettings, used: i64) -> Self {
        match settings.when_gone {
            CacheWhenGone::HeadEdits if used >= WORTH_TOKENS => Self::HeadEdits,
            CacheWhenGone::Summarise if used >= WORTH_TOKENS && settings.when_gone_applies => Self::Summary,
            CacheWhenGone::HeadEdits | CacheWhenGone::Summarise | CacheWhenGone::Leave => Self::Whole,
        }
    }
}

/// Whole minutes, then seconds rounded up through the last one.
pub fn shown_ms(left_ms: i64) -> i64 {
    if left_ms <= SECONDS { (left_ms + 999) / 1_000 * 1_000 } else { left_ms / 60_000 * 60_000 }
}

/// In how many milliseconds the line says something else; `None` when time alone changes nothing any more.
pub fn changes_in(cache: &CacheStatus, now: i64) -> Option<u64> {
    let cache = Cache::of(cache);
    let left = match cache.stand(now) {
        // What is under way ends with word from the core, or with the entry.
        Stand::Live { left_ms, .. } => match cache.due(now) {
            Some(due) => due.wait_ms.unwrap_or(left_ms),
            None => left_ms,
        },
        _ => cache.front_at(now)?.expires_at.saturating_sub(now),
    };
    let step = if left <= SECONDS {
        (left - 1) % 1_000 + 1
    } else if left < SECONDS + 60_000 {
        // Two minutes say the same as so many seconds.
        left - SECONDS + 1_000
    } else {
        left % 60_000 + 1
    };
    Some(step.unsigned_abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn after_stopping_renewal_the_announced_work_can_be_stopped_too() {
        let view = |keep| Cache::of(&serde_json::from_value(json!({"state":"live","expiresAt":100,"proof":"usage","keep":keep})).unwrap());
        let mut keep = json!({"action":"summary","actsAt":80,"canStop":true,"stopped":"off","held":true,"done":1,"most":19});
        let scheduled = view(keep.clone());
        assert_eq!(scheduled.keeps.and_then(Keeps::at), Some(80));
        assert_eq!(scheduled.act(70), Some(KeepAct::Stop));
        keep["actsAt"] = json!(null);
        keep["canStop"] = json!(false);
        assert_eq!(view(keep.clone()).keeps, Some(Keeps::Held { resumes: Work::Compact }));
        assert_eq!(view(keep.clone()).act(70), Some(KeepAct::Resume));
        keep["edits"] = json!(true);
        assert_eq!(view(keep).keeps.map(Keeps::work), Some(Work::Tidy));
        let quota = json!({"action":"summary","edits":true,"actsAt":80,"canStop":true,"stopped":"quota","done":1,"most":19});
        let tidy = view(quota);
        assert_eq!((tidy.keeps, tidy.stopped, tidy.held), (Some(Keeps::HeadEdits { at: 80 }), Some(CacheKeepStopped::Quota), false));
        assert_eq!(tidy.act(70), Some(KeepAct::Stop));
        assert!(scheduled.held);
        assert_eq!(scheduled.keeps, Some(Keeps::Summary { at: 80 }));
        let busy = json!({"action":"refresh","actsAt":80,"canStop":false,"held":false,"done":1,"most":19});
        assert_eq!(view(busy).act(70), None);
    }

    #[test]
    fn what_is_due_is_counted_down_and_not_the_end_behind_it() {
        let view = |acts: i64| {
            let keep = json!({"action":"summary","edits":true,"actsAt":acts,"done":0,"most":19});
            serde_json::from_value::<CacheStatus>(json!({"state":"live","expiresAt":1_000_000,"proof":"usage","keep":keep})).unwrap()
        };
        let due = |acts, now| Cache::of(&view(acts)).due(now);
        assert_eq!(due(600_000, 0), Some(Due { work: Work::Tidy, wait_ms: Some(600_000) }));
        assert_eq!(due(600_000, 600_000), Some(Due { work: Work::Tidy, wait_ms: None }));
        assert_eq!(due(600_000, 1_000_000), None, "the entry is over");
        assert_eq!(changes_in(&view(600_000), 0), Some(1));
        assert_eq!(changes_in(&view(650_000), 0), Some(50_001));
        assert_eq!(changes_in(&view(600_000), 690_000), Some(10_001), "under way: only the end is left to wait for");
    }

    #[test]
    fn a_rewritten_context_counts_down_only_the_front() {
        let status = serde_json::from_value(json!({"state":"gone","goneWhy":"rewritten","proof":"usage","front":{"tokens":3500,"expiresAt":5150}})).unwrap();
        assert_eq!(changes_in(&status, 4000), Some(150));
        assert_eq!(changes_in(&status, 5150), None);
        let cache = Cache::of(&status);
        assert_eq!(cache.front_at(4000).map(|front| front.tokens), Some(3500));
        assert_eq!(cache.front_at(5150), None);
        assert_eq!(cache.stand(4000), Stand::Lost { why: CacheGoneWhy::Rewritten });
        assert_eq!(cache.act(4000), None);
        assert_eq!(cache.next(None, 35_000), None);
    }

    #[test]
    fn only_a_live_entry_offers_a_change() {
        let view = |keep| Cache::of(&serde_json::from_value(json!({"state":"live","expiresAt":100,"proof":"usage","keep":keep})).unwrap());
        for action in ["refresh", "summary"] {
            let scheduled = view(json!({"action":action,"actsAt":90,"held":false,"done":1,"most":19}));
            assert_eq!(scheduled.act(95), Some(KeepAct::Stop));
            assert_eq!(scheduled.act(100), None);
            let held = view(json!({"action":action,"held":true,"stopped":"off","done":1,"most":19}));
            assert_eq!(held.act(99), Some(KeepAct::Resume));
            assert_eq!(held.act(100), None);
            assert_eq!(view(json!({"action":action,"stopped":"off","done":0,"most":0})).act(1), None);
            assert_eq!(view(json!({"action":action,"done":0,"most":0})).act(1), None);
            let older = view(json!({"action":action,"actsAt":90,"done":1,"most":19}));
            assert_eq!(older.act(1), None, "an older core cannot do it");
        }
    }
}
