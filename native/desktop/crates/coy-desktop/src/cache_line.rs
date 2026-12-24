//! The prompt cache in the popover of the composer's context button (ADR 0026): how long the provider still holds it, what Coy does
//! about that, and what the next message meets once it is gone. The core says when that changes and never how time passes, so the time
//! is counted down here, and only while the popover is open: then it draws this line alone.

use std::time::Duration;

use coy_i18n::{Arg, Strings};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use mixdog_app_protocol::v2::cache::{CacheGoneWhy, CacheKeep, CacheKeepAction, CacheKeepStopped, CacheProof, CacheState};
use mixdog_app_protocol::v2::cache::{CacheStatus, CacheWhenGone, PromptCacheSettings};

use crate::connection::Core;
use crate::fonts;
use crate::strings::{I18n, elapsed, moment, now_ms, t};
use crate::theme::AppTheme;
use crate::widgets;

/// From here on the seconds are counted, before it the minutes.
const SECONDS: i64 = 120_000;
/// A conversation of fewer tokens is sent as it is, whatever was chosen for one whose cache is gone (`cache_keep::choose::WORTH_TOKENS`).
const WORTH_TOKENS: i64 = 20_000;

/// How it stands now. The core's last word of it may be older than the end it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stand {
    /// For so many milliseconds more.
    Live(i64),
    /// Its time ran out, then.
    Ended(Option<i64>),
    /// The next message goes elsewhere, or what it would read was changed.
    Lost(CacheGoneWhy),
    /// Nobody says until when.
    Open,
}

impl Stand {
    fn of(cache: &CacheStatus, now: i64) -> Stand {
        match (cache.state, cache.expires_at, cache.gone_why) {
            (CacheState::Live, Some(end), _) if end > now => Stand::Live(end - now),
            (CacheState::Live, Some(end), _) => Stand::Ended(Some(end)),
            (CacheState::Gone, end, None | Some(CacheGoneWhy::Expired)) => Stand::Ended(end),
            (CacheState::Gone, _, Some(why)) => Stand::Lost(why),
            (CacheState::Live | CacheState::Unknown | CacheState::None, ..) => Stand::Open,
        }
    }
}

/// What the popover says: beside the word, and in the sentences below it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Said {
    beside: Option<String>,
    below: Vec<String>,
}

/// `used`: the tokens of the context. `settings`: as far as they are known.
fn said(strings: &Strings, cache: &CacheStatus, settings: Option<&PromptCacheSettings>, used: i64, now: i64) -> Said {
    let words = |key: &str| strings.t(key).into_owned();
    let keep = cache.keep.as_ref();
    match Stand::of(cache, now) {
        Stand::Live(left) => {
            // The seconds are counted up to the last one, the minutes that are left are whole ones.
            let shown = if left <= SECONDS { (left + 999) / 1_000 * 1_000 } else { left / 60_000 * 60_000 };
            let time = elapsed(strings, shown.unsigned_abs());
            let key = if cache.proof == CacheProof::Declared { "about {{time}} left" } else { "{{time}} left" };
            Said {
                beside: Some(strings.t_with(key, &[("time", Arg::Str(&time))])),
                below: keep.and_then(|keep| kept(strings, keep, now)).into_iter().collect(),
            }
        }
        Stand::Ended(end) => {
            let ended = end.and_then(|end| moment(strings, end, now)).map(|time| strings.t_with("ended at {{time}}", &[("time", Arg::Str(&time))]));
            let next = if is_held(keep) { Some(HELD) } else { settings.map(|settings| next(settings, used)) };
            Said { beside: Some(ended.unwrap_or_else(|| words(GONE))), below: next.map(words).into_iter().collect() }
        }
        Stand::Lost(why) => {
            let (what, next) = match why {
                CacheGoneWhy::Rewritten => ("The context was changed since the last answer.", Some("Your next message sends it as it is now.")),
                CacheGoneWhy::Provider => ("The conversation goes on with another provider.", settings.map(|settings| next(settings, used))),
                CacheGoneWhy::Model => ("The conversation goes on with another model.", settings.map(|settings| next(settings, used))),
                CacheGoneWhy::Account => ("The conversation goes on with another account.", settings.map(|settings| next(settings, used))),
                CacheGoneWhy::Expired => return Said::default(),
            };
            Said { beside: Some(words(GONE)), below: [what].into_iter().chain(next).map(words).collect() }
        }
        Stand::Open => Said { beside: None, below: vec![words("This provider does not say how long it holds the cache.")] },
    }
}

const GONE: &str = "gone";
const HELD: &str = "Your next message goes on from the summary that was written before the end.";

/// A summary was written, and nothing more is done until somebody comes back.
fn is_held(keep: Option<&CacheKeep>) -> bool {
    keep.is_some_and(|keep| keep.action == CacheKeepAction::Summary && keep.acts_at.is_none() && keep.stopped.is_none())
}

/// What Coy does before the end, or why it does nothing more.
fn kept(strings: &Strings, keep: &CacheKeep, now: i64) -> Option<String> {
    let words = |key: &str| Some(strings.t(key).into_owned());
    match keep.stopped {
        Some(CacheKeepStopped::Off) => return None,
        Some(CacheKeepStopped::Provider) => return words("This provider's cache cannot be refreshed."),
        Some(CacheKeepStopped::Most) => {
            // Without a noun beside it, the number needs no other form in any language.
            return Some(strings.t_with("Refreshes so far: {{done}}. Another one would cost more than it saves.", &[("done", Arg::Int(keep.done.into()))]));
        }
        Some(CacheKeepStopped::Quota) => return words("Coy does not refresh it: the usage limit is near, or not known."),
        Some(CacheKeepStopped::Late) => return words("There is not enough time left to refresh it."),
        Some(CacheKeepStopped::Missed) => return words("The provider had dropped it when Coy went to refresh it."),
        Some(CacheKeepStopped::Failed) => return words("Coy could not refresh it."),
        None => {}
    }
    let summary = keep.action == CacheKeepAction::Summary;
    let Some(at) = keep.acts_at else { return if summary { words("A summary is ready. It is used only if you come back after the end.") } else { None } };
    if at <= now {
        return words(if summary { "Coy is writing a summary." } else { "Coy is refreshing it." });
    }
    let time = moment(strings, at, now)?;
    Some(strings.t_with(if summary { "Coy writes a summary at {{time}}." } else { "Coy refreshes it at {{time}}." }, &[("time", Arg::Str(&time))]))
}

/// What becomes of the conversation with the next message, now that its cache is gone.
fn next(settings: &PromptCacheSettings, used: i64) -> &'static str {
    match settings.when_gone {
        CacheWhenGone::HeadEdits if used >= WORTH_TOKENS => "With your next message, the head first looks for what it can take out of its context.",
        CacheWhenGone::Summarise if used >= WORTH_TOKENS && settings.when_gone_applies => "Your next message goes on from a summary of the conversation.",
        CacheWhenGone::HeadEdits | CacheWhenGone::Summarise | CacheWhenGone::Leave => "Your next message sends the whole conversation again.",
    }
}

/// In how many milliseconds the line says something else; `None` when time alone changes nothing any more.
fn changes_in(cache: &CacheStatus, now: i64) -> Option<u64> {
    let Stand::Live(left) = Stand::of(cache, now) else { return None };
    let step = if left <= SECONDS {
        (left - 1) % 1_000 + 1
    } else if left < SECONDS + 60_000 {
        // Two minutes say the same as so many seconds.
        left - SECONDS + 1_000
    } else {
        left % 60_000 + 1
    };
    let acts = cache.keep.as_ref().and_then(|keep| keep.acts_at).map(|at| at - now).filter(|wait| *wait > 0);
    Some(acts.map_or(step, |acts| acts.min(step)).unsigned_abs())
}

#[derive(Default)]
pub struct CacheLine {
    core: Option<Core>,
    cache: Option<CacheStatus>,
    used: i64,
    /// As they were when the popover was last opened.
    settings: Option<PromptCacheSettings>,
    reading: Option<Task<()>>,
    /// Waits for the moment at which the line says something else.
    ticking: Option<Task<()>>,
}

impl CacheLine {
    pub fn set_core(&mut self, core: Option<&Core>) {
        self.core = core.cloned();
    }

    pub fn set(&mut self, cache: Option<CacheStatus>, used: i64, cx: &mut Context<Self>) {
        if self.cache != cache || self.used != used {
            (self.cache, self.used) = (cache, used);
            self.ticking = None;
            cx.notify();
        }
    }

    /// Whether there is anything to say.
    pub fn is_known(&self) -> bool {
        self.cache.is_some()
    }

    /// The popover opens: what becomes of a conversation without a cache is read anew, for a page of Settings may have changed it.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.core.as_ref().filter(|_| self.is_known()) else { return };
        let asked = core.spawn(Core::prompt_cache(core.client.clone()));
        self.reading = Some(cx.spawn(async move |this, cx| {
            let Some(answer) = asked.await else { return };
            let _ = this.update(cx, |line, cx| {
                line.settings = answer.inspect_err(|error| log::warn!("config/getPromptCacheSettings: {error}")).ok();
                cx.notify();
            });
        }));
    }

    /// The popover is closed, and nothing is drawn any more.
    pub fn close(&mut self) {
        (self.reading, self.ticking) = (None, None);
    }

    fn tick(&mut self, now: i64, cx: &mut Context<Self>) {
        let Some(wait) = self.cache.as_ref().and_then(|cache| changes_in(cache, now)) else { return };
        self.ticking.get_or_insert_with(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(wait)).await;
                let _ = this.update(cx, |line, cx| {
                    line.ticking = None;
                    cx.notify();
                });
            })
        });
    }
}

impl Render for CacheLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let now = now_ms();
        self.tick(now, cx);
        let Some(cache) = &self.cache else { return div() };
        let Said { beside, below } = said(&cx.global::<I18n>().0, cache, self.settings.as_ref(), self.used, now);
        let line = h_flex().w_full().justify_between().gap(px(24.)).text_size(app.font_ui).line_height(app.line_ui);
        let line = line.child(div().flex_none().font_weight(fonts::LABEL).text_color(app.text).child(t(cx, "Cache")));
        let line = line.children(beside.map(|beside| div().min_w_0().text_right().text_color(app.text_muted).child(beside)));
        v_flex().w_full().gap(px(2.)).child(line).children((!below.is_empty()).then(|| widgets::muted(below.join(" "), &app)))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` of its own.
    use coy_i18n::{Locale, Strings};
    use mixdog_app_protocol::v2::cache::{CacheProof, CacheStatus, PromptCacheSettings};
    use serde_json::{Value, json};

    use super::{GONE, HELD, Said, WORTH_TOKENS, changes_in, next, said};
    use crate::strings::tests::untranslated;

    const NOW: i64 = 1_798_000_320_000;

    fn status(value: Value) -> CacheStatus {
        serde_json::from_value(value).unwrap()
    }

    fn live(left: i64, keep: Value) -> CacheStatus {
        let mut value = json!({ "state": "live", "expiresAt": NOW + left, "ttlMs": 3_600_000, "touchedAt": NOW - 1_000, "proof": "usage" });
        if !keep.is_null() {
            value["keep"] = keep;
        }
        status(value)
    }

    fn settings(when_gone: &str, applies: bool) -> PromptCacheSettings {
        let value = json!({ "keep": true, "share": 10, "before": "refresh", "whenGone": when_gone, "rule": "share", "beforeApplies": true, "whenGoneApplies": applies });
        serde_json::from_value(value).unwrap()
    }

    fn told(cache: &CacheStatus, settings: Option<&PromptCacheSettings>, used: i64) -> (String, String) {
        let Said { beside, below } = said(&Strings::new(Locale::En), cache, settings, used, NOW);
        (beside.unwrap_or_default(), below.join(" "))
    }

    #[test]
    fn the_time_that_is_left_is_in_minutes_and_at_the_end_in_seconds() {
        for (left, beside, changes) in [
            (3_600_000, "1h left", 1),
            (3_599_999, "59m left", 60_000),
            (2_530_000, "42m left", 10_001),
            (150_000, "2m left", 31_000),
            (120_000, "2m left", 1_000),
            (119_000, "1m 59s left", 1_000),
            (118_500, "1m 59s left", 500),
            (1_000, "1s left", 1_000),
            (1, "1s left", 1),
        ] {
            let cache = live(left, Value::Null);
            assert_eq!(told(&cache, None, 0), (beside.into(), String::new()), "{left}");
            assert_eq!(changes_in(&cache, NOW), Some(changes), "{left}");
            // Then it does say something else, or it is over.
            let later = NOW + changes as i64;
            assert_ne!(said(&Strings::new(Locale::En), &cache, None, 0, later).beside.as_deref(), Some(beside), "{left}");
        }
        let declared = CacheStatus { proof: CacheProof::Declared, ..live(600_000, Value::Null) };
        assert_eq!(told(&declared, None, 0).0, "about 10m left");
    }

    #[test]
    fn it_says_what_is_done_before_the_end_and_why_nothing_is() {
        let below = |keep: Value| told(&live(600_000, keep), None, 0).1;
        let does = |action: &str, wait: Option<i64>| {
            let mut keep = json!({ "action": action, "done": 1, "most": 19 });
            if let Some(wait) = wait {
                keep["actsAt"] = json!(NOW + wait);
            }
            below(keep)
        };
        assert!(does("refresh", Some(60_000)).starts_with("Coy refreshes it at "));
        assert!(does("summary", Some(60_000)).starts_with("Coy writes a summary at "));
        assert_eq!([does("refresh", Some(0)), does("summary", Some(-5))], ["Coy is refreshing it.", "Coy is writing a summary."]);
        assert_eq!([does("refresh", None), does("summary", None)], ["", "A summary is ready. It is used only if you come back after the end."]);
        let stopped = |why: &str| below(json!({ "action": "refresh", "done": 19, "most": 19, "stopped": why }));
        assert_eq!(stopped("off"), "", "the person knows");
        assert_eq!(stopped("most"), "Refreshes so far: 19. Another one would cost more than it saves.");
        let all = ["provider", "quota", "late", "missed", "failed"].map(stopped);
        assert!(all.iter().all(|words| !words.is_empty()) && all.iter().collect::<std::collections::HashSet<_>>().len() == all.len());
        // The moment to act comes before the next full minute.
        assert_eq!(changes_in(&live(650_000, json!({ "actsAt": NOW + 7_000, "action": "refresh", "done": 0, "most": 19 })), NOW), Some(7_000));
    }

    #[test]
    fn what_the_next_message_meets_goes_by_the_setting_and_by_what_is_there() {
        let ended = live(-60_000, json!({ "action": "refresh", "done": 19, "most": 19, "stopped": "most" }));
        assert!(told(&ended, None, 50_000).0.starts_with("ended at "), "the core does not say that time has passed");
        assert_eq!(changes_in(&ended, NOW), None);
        let next = |cache: &CacheStatus, when_gone, applies, used| told(cache, Some(&settings(when_gone, applies)), used).1;
        let whole = "Your next message sends the whole conversation again.";
        assert_eq!(next(&ended, "headEdits", true, 50_000), "With your next message, the head first looks for what it can take out of its context.");
        assert_eq!(next(&ended, "headEdits", true, 19_999), whole, "there is little to save");
        assert_eq!(next(&ended, "summarise", true, 50_000), "Your next message goes on from a summary of the conversation.");
        assert_eq!([next(&ended, "summarise", false, 50_000), next(&ended, "leave", true, 50_000)], [whole, whole]);
        assert_eq!(told(&ended, None, 50_000).1, "", "nothing is known of the setting");
        // A summary that was written for the end is used whatever else was chosen.
        let held = live(-60_000, json!({ "action": "summary", "done": 0, "most": 0 }));
        assert_eq!(next(&held, "leave", true, 50_000), HELD);

        let gone = |why: &str| status(json!({ "state": "gone", "ttlMs": 300_000, "touchedAt": NOW, "proof": "usage", "goneWhy": why }));
        assert_eq!(told(&gone("expired"), None, 0), (GONE.into(), String::new()));
        let model = told(&gone("model"), Some(&settings("leave", true)), 50_000);
        assert_eq!(model, (GONE.into(), format!("The conversation goes on with another model. {whole}")));
        // What the person just shaped goes out as they shaped it.
        assert_eq!(
            next(&gone("rewritten"), "headEdits", true, 50_000),
            "The context was changed since the last answer. Your next message sends it as it is now."
        );
    }

    #[test]
    fn a_provider_that_names_no_time_is_said_to_name_none() {
        let open = status(json!({ "state": "unknown", "touchedAt": NOW, "proof": "declared" }));
        assert_eq!(told(&open, Some(&settings("headEdits", true)), 50_000), (String::new(), "This provider does not say how long it holds the cache.".into()));
        assert_eq!(changes_in(&open, NOW), None);
    }

    /// What is chosen by what it stands for, which the test of the catalogs does not see.
    #[test]
    fn its_words_are_in_the_catalogs() {
        let next = ["headEdits", "summarise", "leave"].map(|when_gone| next(&settings(when_gone, true), WORTH_TOKENS));
        let more = [
            GONE,
            HELD,
            "about {{time}} left",
            "{{time}} left",
            "ended at {{time}}",
            "The context was changed since the last answer.",
            "Your next message sends it as it is now.",
            "The conversation goes on with another provider.",
            "The conversation goes on with another model.",
            "The conversation goes on with another account.",
            "This provider does not say how long it holds the cache.",
            "This provider's cache cannot be refreshed.",
            "Refreshes so far: {{done}}. Another one would cost more than it saves.",
            "Coy does not refresh it: the usage limit is near, or not known.",
            "There is not enough time left to refresh it.",
            "The provider had dropped it when Coy went to refresh it.",
            "Coy could not refresh it.",
            "A summary is ready. It is used only if you come back after the end.",
            "Coy is writing a summary.",
            "Coy is refreshing it.",
            "Coy writes a summary at {{time}}.",
            "Coy refreshes it at {{time}}.",
        ];
        assert_eq!(untranslated(next.into_iter().chain(more)), [] as [String; 0]);
    }
}
