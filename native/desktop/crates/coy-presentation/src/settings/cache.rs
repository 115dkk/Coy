use super::words;
use mixdog_app_protocol::v2::cache::{CacheBefore, CacheRule, CacheWhenGone, CacheWhenStopped, PromptCacheChange, PromptCacheSettings};
/// The shares of the lifetime that the core takes, in percent.
pub const SHARES: (u8, u8) = (2, 20);
/// The least share at which the core begins a rewrite (`cache_keep::choose`), and the least time before the end at which it does
/// anything.
pub const SUMMARY_SHARE: u8 = 15;
const REWRITE_MS: u64 = 60_000;
pub const MARGIN_MS: u64 = 15_000;

pub const HOUR_MS: u64 = 3_600_000;
pub const FIVE_MINUTES_MS: u64 = 300_000;

/// Some choices of which one holds.
pub struct Choices<T: 'static> {
    pub id: &'static str,
    /// Each with what its button says, and what there is to know about it, if anything.
    pub all: &'static [(T, &'static str, &'static str)],
    pub change: fn(T) -> PromptCacheChange,
}

impl<T: Copy + PartialEq> Choices<T> {
    /// What there is to know about the choice that holds; empty where its name says it.
    pub fn does(&self, held: T) -> &'static str {
        self.all.iter().find(|(choice, ..)| *choice == held).map_or("", |(.., help)| help)
    }
}

pub const BEFORE: Choices<CacheBefore> = Choices {
    id: "cache-before",
    all: &[
        (CacheBefore::Refresh, words::REFRESH_THE_CACHE, words::IT_USES_A_LITTLE_OF_YOUR_LIMIT_AT),
        (CacheBefore::Compact, words::COMPACT_THE_CONVERSATION, ""),
        (CacheBefore::HeadEdits, words::THE_MODEL_TIDIES_ITS_CONTEXT, ""),
    ],
    change: |before| PromptCacheChange { before: Some(before), ..PromptCacheChange::default() },
};
pub const WHEN_STOPPED: Choices<CacheWhenStopped> = Choices {
    id: "cache-when-stopped",
    all: &[
        (CacheWhenStopped::Leave, words::LEAVE_EVERYTHING, ""),
        (CacheWhenStopped::Compact, words::COMPACT_THE_CONVERSATION, ""),
        (CacheWhenStopped::HeadEdits, words::THE_MODEL_TIDIES_ITS_CONTEXT, ""),
    ],
    change: |when_stopped| PromptCacheChange { when_stopped: Some(when_stopped), ..PromptCacheChange::default() },
};
pub const WHEN_GONE: Choices<CacheWhenGone> = Choices {
    id: "cache-when-gone",
    all: &[
        (CacheWhenGone::HeadEdits, words::THE_MODEL_TIDIES_ITS_CONTEXT, ""),
        (CacheWhenGone::Summarise, words::COMPACT_THE_CONVERSATION, ""),
        (CacheWhenGone::Leave, words::LEAVE_EVERYTHING, words::YOUR_NEXT_MESSAGE_SENDS_THE_WHOLE_CONVERSATION),
    ],
    change: |when_gone| PromptCacheChange { when_gone: Some(when_gone), ..PromptCacheChange::default() },
};
/// What is said of a summary that was chosen while Auto-compact is off.
pub const BEFORE_IDLE: &str = words::AUTO_COMPACT_IS_OFF_SO_THE_CACHE;
pub const WHEN_STOPPED_IDLE: &str = words::AUTO_COMPACT_IS_OFF_SO_EVERYTHING_STAYS;
pub const WHEN_GONE_IDLE: &str = words::AUTO_COMPACT_IS_OFF_SO_EVERYTHING_STAYS;

/// Whether it is asked what is done once nothing refreshes the cache any more. Whoever compacts or tidies before the end has that done
/// then too, and where nothing is done before the end, there is nothing to ask.
pub fn asks_when_stopped(settings: &PromptCacheSettings) -> bool {
    settings.rule != CacheRule::Off && (settings.before == CacheBefore::Refresh || !settings.before_applies)
}

/// How long before the end the core does something, for a cache that lasts `ttl`.
pub fn lead(settings: &PromptCacheSettings, share: u8, ttl: u64) -> u64 {
    let rewrite = settings.before != CacheBefore::Refresh && settings.before_applies;
    let (share, margin) = if rewrite { (share.max(SUMMARY_SHARE), REWRITE_MS) } else { (share, MARGIN_MS) };
    (ttl * u64::from(share) / 100).max(margin).min(ttl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_whoever_has_it_refreshed_is_asked_what_follows_the_refreshes() {
        let asks = |before: &str, applies: bool| {
            let held = json!({
                "keep":true,"rule":"share","share":10,"before":before,"whenGone":"leave","beforeApplies":applies,"whenGoneApplies":true
            });
            asks_when_stopped(&serde_json::from_value(held).unwrap())
        };
        assert_eq!(["refresh", "compact", "headEdits"].map(|before| asks(before, true)), [true, false, false]);
        assert!(asks("compact", false), "without Auto-compact it is refreshed all the same");
        let off = json!({
            "keep":false,"rule":"off","share":10,"before":"refresh","whenStopped":"headEdits","whenGone":"leave","beforeApplies":true,"whenGoneApplies":true
        });
        assert!(!asks_when_stopped(&serde_json::from_value(off).unwrap()), "switched off, nothing is done before the end");
    }

    #[test]
    fn compact_and_tidy_have_time_to_finish_even_on_a_short_cache() {
        for before in ["summary", "compact", "headEdits"] {
            let mut settings: PromptCacheSettings = serde_json::from_value(json!({
                "keep":true,"rule":"share","share":2,"before":before,"whenGone":"leave","beforeApplies":true,"whenGoneApplies":true
            }))
            .unwrap();
            assert_eq!(lead(&settings, 2, FIVE_MINUTES_MS), 60_000);
            assert_eq!(lead(&settings, 2, HOUR_MS), 540_000);
            assert_eq!(lead(&settings, 20, HOUR_MS), 720_000);
            if before != "headEdits" {
                settings.before_applies = false;
                assert_eq!(lead(&settings, 2, FIVE_MINUTES_MS), 15_000);
            }
        }
    }
}
