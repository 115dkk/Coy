//! A conversation's prompt cache (ADR 0026). The core names moments, not durations: a client can keep counting while disconnected.

pub use mixdog_app_protocol::v2::cache::{CacheGoneWhy, CacheKeepStopped, CacheStatus, PromptCacheSettings};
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
    pub open: bool,
    pub keeps: Option<Keeps>,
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
    Refresh { at: i64 },
    Summary { at: i64 },
    Ready,
    Stopped(CacheKeepStopped),
}

impl Keeps {
    /// When a scheduled action is due the core may still be doing it.
    pub fn at(self) -> Option<i64> {
        match self {
            Self::Refresh { at } | Self::Summary { at } => Some(at),
            Self::Ready | Self::Stopped(_) => None,
        }
    }
}

/// What the next message meets once the cache is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    HeadEdits,
    Summary,
    Held,
    Whole,
    AsIs,
}

impl Cache {
    pub fn of(status: &CacheStatus) -> Self {
        let gone = (status.state == CacheState::Gone).then(|| status.gone_why.unwrap_or(CacheGoneWhy::Expired));
        let open = gone.is_none() && (status.state != CacheState::Live || status.expires_at.is_none());
        let keeps = status.keep.as_ref().and_then(|keep| match (keep.stopped, keep.action, keep.acts_at) {
            (Some(why), _, _) => Some(Keeps::Stopped(why)),
            (_, CacheKeepAction::Refresh, at) => at.map(|at| Keeps::Refresh { at }),
            (_, CacheKeepAction::Summary, Some(at)) => Some(Keeps::Summary { at }),
            (_, CacheKeepAction::Summary, None) => Some(Keeps::Ready),
        });
        // A core that keeps no count of its own knows those since the last message.
        let refreshed = status.refreshed.unwrap_or(0).max(status.keep.as_ref().map_or(0, |keep| keep.done));
        Self { ends_at: status.expires_at, about: status.proof == CacheProof::Declared, gone, open, keeps, refreshed }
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

    /// A rewrite or an already held summary can settle this even before the settings are read.
    pub fn next(self, settings: Option<&PromptCacheSettings>, used: i64) -> Option<Next> {
        match self.gone {
            Some(CacheGoneWhy::Rewritten) => Some(Next::AsIs),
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
    let Stand::Live { left_ms: left, .. } = cache.stand(now) else { return None };
    let step = if left <= SECONDS {
        (left - 1) % 1_000 + 1
    } else if left < SECONDS + 60_000 {
        // Two minutes say the same as so many seconds.
        left - SECONDS + 1_000
    } else {
        left % 60_000 + 1
    };
    let acts = cache.keeps.and_then(Keeps::at).map(|at| at.saturating_sub(now)).filter(|wait| *wait > 0);
    Some(acts.map_or(step, |acts| acts.min(step)).unsigned_abs())
}
