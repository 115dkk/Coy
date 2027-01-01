//! What is done with an entry that is about to end: one function, from the time left, the size of the context and the
//! settings (ADR 0026, decisions 2 and 3).

use super::settings::{Before, PromptCache, WhenStopped};
use crate::warmer::plan::{Prices, TTL_1H_MS};

/// The least time a request needs before the end besides twice the provider's last latency: two percent of five minutes would
/// be six seconds.
pub const MARGIN_MS: f64 = 15_000.0;
/// A context below this many tokens is not worth a summary, nor an edit.
pub const WORTH_TOKENS: f64 = 20_000.0;
/// The time a summary needs while the entry still lives.
pub const SUMMARY_MS: f64 = 60_000.0;
/// The least share of the lifetime a summary begins at: it is a fork of the last request, which counts as warm only while more
/// than a tenth of the lifetime is left (`service::routes::compaction_cache_warm`), and it takes a while to write.
const SUMMARY_SHARE: u8 = 15;
/// How far past its moment a timer may ring and the moment still counts as met.
const LATE_MS: f64 = 5_000.0;
/// How many refreshes one loss costs at Anthropic's prices, for a route with none on record: an hour's entry is written at
/// twice the input price and read at a tenth of it, five minutes' at one and a quarter.
const MOST_1H: u32 = 19;
const MOST_5M: u32 = 11;

/// An entry and the conversation it holds, at a point in time (epoch milliseconds, as the warmer holds them).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Moment {
    pub now: f64,
    pub touched_at: f64,
    pub ttl_ms: f64,
    /// How long the last refresh took until the provider reported its usage.
    pub latency_ms: Option<f64>,
    pub context_tokens: f64,
    /// The refreshes since the last real request, and how many pay.
    pub done: u32,
    pub most: u32,
    /// The provider has a request that refreshes an entry.
    pub refreshes: bool,
    /// The account's quota gate refused.
    pub refused: bool,
    pub auto_compact: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice {
    /// Too early: ask again at this time.
    Wait(f64),
    Refresh,
    Compact,
    HeadEdits,
    Stop(Stopped),
}

/// Why an entry is not kept any longer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stopped {
    /// Keeping is switched off.
    Off,
    /// The provider has no request that refreshes an entry.
    Provider,
    /// As many refreshes went out as one loss costs.
    Most,
    /// The account's quota refused.
    Quota,
    /// The entry ended before a refresh could reach the provider.
    Late,
    /// The refresh found no entry.
    Missed,
    /// The refresh failed.
    Failed,
}

impl Stopped {
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Provider => "provider",
            Self::Most => "most",
            Self::Quota => "quota",
            Self::Late => "late",
            Self::Missed => "missed",
            Self::Failed => "failed",
        }
    }
}

fn floor_ms(latency_ms: Option<f64>) -> f64 {
    MARGIN_MS + 2.0 * latency_ms.filter(|ms| ms.is_finite() && *ms > 0.0).unwrap_or(0.0)
}

/// The part of the lifetime that is left when something is done.
fn share_ms(settings: &PromptCache, ttl_ms: f64) -> f64 {
    let share = |percent| f64::from(percent) / 100.0 * ttl_ms;
    match settings.before {
        Before::Refresh => share(settings.share),
        Before::Compact | Before::HeadEdits => share(settings.share.max(SUMMARY_SHARE)).max(SUMMARY_MS),
    }
}

/// When something is done: at the chosen share of the lifetime, never later than the margin and twice the last latency
/// before the end.
pub fn acts_at(settings: &PromptCache, touched_at: f64, ttl_ms: f64, latency_ms: Option<f64>) -> f64 {
    touched_at + ttl_ms - f64::max(share_ms(settings, ttl_ms), floor_ms(latency_ms)).min(ttl_ms)
}

/// How many refreshes cost what one loss costs: a write less a read, divided by a read. Without knowing when somebody
/// returns, no rule does better than to stop there.
pub fn most_refreshes(prices: &Prices, ttl_ms: f64) -> u32 {
    let known = |price: Option<f64>| price.filter(|price| price.is_finite() && *price >= 0.0);
    match (known(prices.read).filter(|read| *read > 0.0), known(prices.write)) {
        // A price per token is a small fraction: 2.0 - 0.1 over 0.1 must not come out as 18.999.
        (Some(read), Some(write)) => ((write - read) / read + 1e-6).floor().clamp(0.0, 1_000.0) as u32,
        _ if ttl_ms >= TTL_1H_MS => MOST_1H,
        _ => MOST_5M,
    }
}

/// Renewal may have ended even though the last entry is still warm.
pub fn stopped(settings: &PromptCache, moment: &Moment) -> Option<Stopped> {
    if !settings.keep {
        Some(Stopped::Off)
    } else if !moment.refreshes {
        Some(Stopped::Provider)
    } else if moment.refused {
        Some(Stopped::Quota)
    } else if moment.done >= moment.most {
        Some(Stopped::Most)
    } else {
        None
    }
}

/// What is done before the entry ends although `stop` keeps it from being refreshed, by settings that are
/// [`applied`](PromptCache::applied). Only the refresh has a choice of its own for that (ADR 0026, 3a). Whoever compacts or
/// tidies has the same done, unless the person has cancelled it. Nothing is done once all of it is switched off.
pub fn last_choice(settings: &PromptCache, stop: Stopped) -> Option<Before> {
    if !settings.keep {
        return None;
    }
    match (settings.before, settings.when_stopped) {
        (Before::Refresh, WhenStopped::Leave) => None,
        (Before::Refresh, WhenStopped::Compact) => Some(Before::Compact),
        (Before::Refresh, WhenStopped::HeadEdits) => Some(Before::HeadEdits),
        (before, _) => (stop != Stopped::Off).then_some(before),
    }
}

/// What is done with the entry of `moment` now. A missed rewrite falls back to renewal only while renewal still runs.
pub fn choose(settings: &PromptCache, moment: &Moment) -> Choice {
    let stop = stopped(settings, moment);
    let fallback = stop.map_or(Choice::Refresh, Choice::Stop);
    let applied = settings.applied(moment.auto_compact);
    let Some(before) = stop.map_or(Some(applied.before), |stop| last_choice(&applied, stop)) else { return fallback };
    let left = moment.touched_at + moment.ttl_ms - moment.now;
    if left <= moment.latency_ms.unwrap_or(0.0).max(0.0) {
        return Choice::Stop(stop.unwrap_or(Stopped::Late));
    }
    let at = acts_at(&PromptCache { before, ..*settings }, moment.touched_at, moment.ttl_ms, moment.latency_ms);
    if moment.now < at {
        return Choice::Wait(at);
    }
    if moment.now > at + LATE_MS || left + LATE_MS < SUMMARY_MS || moment.context_tokens < WORTH_TOKENS {
        return fallback;
    }
    match before {
        Before::Refresh => fallback,
        Before::Compact => Choice::Compact,
        Before::HeadEdits => Choice::HeadEdits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::warmer::plan::TTL_5M_MS;

    const MINUTE: f64 = 60_000.0;

    fn hour() -> Moment {
        Moment {
            now: 0.0,
            touched_at: 0.0,
            ttl_ms: TTL_1H_MS,
            latency_ms: None,
            context_tokens: 300_000.0,
            done: 0,
            most: 19,
            refreshes: true,
            refused: false,
            auto_compact: true,
        }
    }

    #[test]
    fn the_moment_is_the_share_and_never_later_than_the_margin_before_the_end() {
        let at = |share: u8, ttl_ms: f64, latency: Option<f64>| acts_at(&PromptCache { share, ..PromptCache::default() }, 1_000.0, ttl_ms, latency) - 1_000.0;
        assert_eq!(at(10, TTL_1H_MS, None), 54.0 * MINUTE);
        assert_eq!(at(20, TTL_1H_MS, None), 48.0 * MINUTE);
        assert_eq!(at(2, TTL_1H_MS, None), 58.8 * MINUTE);
        assert_eq!(at(10, TTL_5M_MS, None), 4.5 * MINUTE);
        assert_eq!(at(2, TTL_5M_MS, None), 285_000.0, "six seconds would be too few");
        assert_eq!(at(2, TTL_5M_MS, Some(4_000.0)), 277_000.0, "twice the latency on top");
        assert_eq!(at(10, 10_000.0, None), 0.0, "never before the touch");
    }

    #[test]
    fn as_many_refreshes_pay_as_one_loss_costs() {
        let prices = |read: f64, write: f64| Prices { read: Some(read), write: Some(write), output: Some(1.0) };
        assert_eq!(most_refreshes(&prices(0.5e-6, 10e-6), TTL_1H_MS), 19);
        assert_eq!(most_refreshes(&prices(0.5e-6, 6.25e-6), TTL_5M_MS), 11);
        assert_eq!(most_refreshes(&prices(0.3e-6, 3.75e-6), TTL_5M_MS), 11, "3.45 / 0.3 = 11.5");
        assert_eq!(most_refreshes(&prices(1e-6, 1e-6), TTL_5M_MS), 0, "a write that costs a read is never worth one");
        assert_eq!((most_refreshes(&Prices::default(), TTL_1H_MS), most_refreshes(&Prices::default(), TTL_5M_MS)), (19, 11));
        assert_eq!(most_refreshes(&prices(0.0, 1e-6), TTL_1H_MS), 19, "a price of nothing is no price");
    }

    #[test]
    fn last_chance_is_the_same_moment_but_a_different_choice() {
        let five = Moment { now: 4.0 * MINUTE, ttl_ms: TTL_5M_MS, ..hour() };
        for (before, last, choice) in [(Before::Compact, WhenStopped::Compact, Choice::Compact), (Before::HeadEdits, WhenStopped::HeadEdits, Choice::HeadEdits)]
        {
            let first = PromptCache { before, ..Default::default() };
            assert_eq!(choose(&first, &five), choice);
            assert_eq!(choose(&first, &Moment { now: five.now + 6_000.0, ..five }), Choice::Refresh);
            assert_eq!(choose(&first, &Moment { context_tokens: WORTH_TOKENS - 1.0, ..five }), Choice::Refresh);
            for (reason, facts) in [
                (Stopped::Provider, Moment { refreshes: false, ..five }),
                (Stopped::Most, Moment { done: five.most, ..five }),
                (Stopped::Off, five),
                (Stopped::Quota, Moment { refused: true, ..five }),
            ] {
                let settings = PromptCache { keep: reason != Stopped::Off, when_stopped: last, ..Default::default() };
                let choice = if reason == Stopped::Off { Choice::Stop(reason) } else { choice };
                assert_eq!(choose(&settings, &facts), choice);
                assert_eq!(choose(&settings, &Moment { now: five.now + 6_000.0, ..facts }), Choice::Stop(reason));
                assert_eq!(choose(&settings, &Moment { context_tokens: 0.0, ..facts }), Choice::Stop(reason));
                assert_eq!(choose(&settings, &Moment { auto_compact: false, ..facts }), if before == Before::Compact { Choice::Stop(reason) } else { choice });
                assert_eq!(choose(&PromptCache { when_stopped: WhenStopped::Leave, ..settings }, &facts), Choice::Stop(reason));
            }
        }
    }

    #[test]
    fn the_choice_for_a_stopped_refresh_counts_under_the_refresh_alone() {
        let settings = |before, when_stopped| PromptCache { before, when_stopped, ..Default::default() };
        for stop in [Stopped::Provider, Stopped::Most, Stopped::Quota] {
            assert_eq!(last_choice(&settings(Before::Compact, WhenStopped::HeadEdits), stop), Some(Before::Compact));
            assert_eq!(last_choice(&settings(Before::HeadEdits, WhenStopped::Leave), stop), Some(Before::HeadEdits));
        }
        for when_stopped in [WhenStopped::Leave, WhenStopped::Compact, WhenStopped::HeadEdits] {
            assert_eq!(last_choice(&settings(Before::Compact, when_stopped), Stopped::Off), None, "the person has cancelled it");
            let off = PromptCache { keep: false, ..settings(Before::Refresh, when_stopped) };
            assert_eq!(last_choice(&off, Stopped::Off), None, "switched off");
        }
        let one = last_choice(&settings(Before::Refresh, WhenStopped::HeadEdits), Stopped::Off);
        assert_eq!(one, Some(Before::HeadEdits), "the refreshes of one conversation were stopped");
        let unable = settings(Before::Compact, WhenStopped::HeadEdits).applied(false);
        assert_eq!(last_choice(&unable, Stopped::Most), Some(Before::HeadEdits), "without Auto-compact the cache is refreshed, and the question is asked");
    }

    #[test]
    fn one_function_decides_what_is_done() {
        let refresh = PromptCache::default();
        let summary = PromptCache { before: Before::Compact, ..refresh };
        let five = Moment { ttl_ms: TTL_5M_MS, most: 11, ..hour() };
        let at = |minutes: f64, moment: Moment| Moment { now: minutes * MINUTE, ..moment };
        let table = [
            ("before the share", refresh, at(53.0, hour()), Choice::Wait(54.0 * MINUTE)),
            ("the share met", refresh, at(54.0, hour()), Choice::Refresh),
            ("the share missed", refresh, at(58.0, hour()), Choice::Refresh),
            ("the end came", refresh, at(60.0, hour()), Choice::Stop(Stopped::Late)),
            ("no time for the latency", refresh, at(59.95, Moment { latency_ms: Some(4_000.0), ..hour() }), Choice::Stop(Stopped::Late)),
            ("five minutes, before the share", refresh, at(4.0, five), Choice::Wait(4.5 * MINUTE)),
            ("five minutes, met", refresh, at(4.5, five), Choice::Refresh),
            ("five minutes leave no time for a summary", summary, at(4.5, five), Choice::Refresh),
            (
                "five minutes at the largest share, its timer a little late",
                PromptCache { share: 20, ..summary },
                Moment { now: 4.0 * MINUTE + 40.0, ..five },
                Choice::Compact,
            ),
            ("a summary begins earlier than the share", summary, at(50.0, hour()), Choice::Wait(51.0 * MINUTE)),
            ("a summary, met", summary, at(51.0, hour()), Choice::Compact),
            ("a summary, its timer a little late", summary, Moment { now: 51.0 * MINUTE + 4_000.0, ..hour() }, Choice::Compact),
            ("a summary at a larger share", PromptCache { share: 20, ..summary }, at(48.0, hour()), Choice::Compact),
            ("a summary, missed", summary, at(53.0, hour()), Choice::Refresh),
            ("a summary without Auto-compact", summary, at(54.0, Moment { auto_compact: false, ..hour() }), Choice::Refresh),
            ("a summary of a small context", summary, at(51.0, Moment { context_tokens: 19_999.0, ..hour() }), Choice::Refresh),
            ("a small context is refreshed", refresh, at(54.0, Moment { context_tokens: 3_000.0, ..hour() }), Choice::Refresh),
            ("no refresh for this provider", refresh, at(54.0, Moment { refreshes: false, ..hour() }), Choice::Stop(Stopped::Provider)),
            ("a summary needs no renewal", summary, at(51.0, Moment { refreshes: false, ..hour() }), Choice::Compact),
            ("a summary missed where nothing refreshes", summary, at(57.0, Moment { refreshes: false, ..hour() }), Choice::Stop(Stopped::Provider)),
            ("one refresh left", refresh, at(54.0, Moment { done: 18, ..hour() }), Choice::Refresh),
            ("the most reached", refresh, at(54.0, Moment { done: 19, ..hour() }), Choice::Stop(Stopped::Most)),
            ("the quota refused", refresh, at(54.0, Moment { refused: true, ..hour() }), Choice::Stop(Stopped::Quota)),
            ("switched off", PromptCache { keep: false, ..refresh }, at(54.0, hour()), Choice::Stop(Stopped::Off)),
        ];
        for (case, settings, moment, expected) in table {
            assert_eq!(choose(&settings, &moment), expected, "{case}");
        }
    }
}
