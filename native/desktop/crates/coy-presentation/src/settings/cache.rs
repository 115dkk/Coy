use super::words;
use mixdog_app_protocol::v2::cache::{CacheBefore, CacheWhenGone, PromptCacheChange, PromptCacheSettings};
/// The shares of the lifetime that the core takes, in percent.
pub const SHARES: (u8, u8) = (2, 20);
/// The least share at which the core begins a summary (`cache_keep::choose`), and the least time before the end at which it does
/// anything.
pub const SUMMARY_SHARE: u8 = 15;
pub const MARGIN_MS: u64 = 15_000;

pub const HOUR_MS: u64 = 3_600_000;
pub const FIVE_MINUTES_MS: u64 = 300_000;

/// Some choices of which one holds.
pub struct Choices<T: 'static> {
    pub id: &'static str,
    /// Each with what its button says and what it does.
    pub all: &'static [(T, &'static str, &'static str)],
    pub change: fn(T) -> PromptCacheChange,
}

impl<T: Copy + PartialEq> Choices<T> {
    /// What the choice that holds does.
    pub fn does(&self, held: T) -> &'static str {
        self.all.iter().find(|(choice, ..)| *choice == held).map_or("", |(.., help)| help)
    }
}

pub const BEFORE: Choices<CacheBefore> = Choices {
    id: "cache-before",
    all: &[
        (CacheBefore::Refresh, words::REFRESH_IT, words::THE_CONVERSATION_STAYS_AS_IT_IS),
        (CacheBefore::Summary, words::PREPARE_A_SUMMARY, words::IT_IS_WRITTEN_BEFORE_THE_END_AND),
    ],
    change: |before| PromptCacheChange { before: Some(before), ..PromptCacheChange::default() },
};
pub const WHEN_GONE: Choices<CacheWhenGone> = Choices {
    id: "cache-when-gone",
    all: &[
        (CacheWhenGone::HeadEdits, words::THE_HEAD_TIDIES_ITS_CONTEXT, words::IT_TAKES_OUT_WHAT_IT_NO_LONGER),
        (CacheWhenGone::Summarise, words::SUMMARIZE, words::THE_HEAD_GOES_ON_FROM_A_SUMMARY),
        (CacheWhenGone::Leave, words::LEAVE_EVERYTHING, words::YOUR_NEXT_MESSAGE_SENDS_THE_WHOLE_CONVERSATION),
    ],
    change: |when_gone| PromptCacheChange { when_gone: Some(when_gone), ..PromptCacheChange::default() },
};
/// What is said of a summary that was chosen while Auto-compact is off.
pub const BEFORE_IDLE: &str = words::AUTO_COMPACT_IS_OFF_SO_THE_CACHE;
pub const WHEN_GONE_IDLE: &str = words::AUTO_COMPACT_IS_OFF_SO_EVERYTHING_STAYS;

/// How long before the end the core does something, for a cache that lasts `ttl`.
pub fn lead(settings: &PromptCacheSettings, share: u8, ttl: u64) -> u64 {
    let summary = settings.before == CacheBefore::Summary && settings.before_applies;
    let share = if summary { share.max(SUMMARY_SHARE) } else { share };
    (ttl * u64::from(share) / 100).max(MARGIN_MS)
}
