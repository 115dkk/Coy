//! The prompt cache in the popover of the composer's context button (ADR 0026): how long the provider still holds it, what Coy does
//! about that, and what the next message meets once it is gone. The core says when that changes and never how time passes, so the time
//! is counted down here, and only while the popover is open: then it draws this line alone.

use std::sync::Arc;
use std::time::Duration;

use coy_i18n::{Arg, Strings};
#[cfg(test)]
use coy_presentation::cache::WORTH_TOKENS;
use coy_presentation::cache::{
    Cache, CacheGoneWhy, CacheKeepStopped, CacheStatus, Due, KeepAct, Keeps, Next, PromptCacheSettings, Stand, Work, changes_in, shown_ms,
};
use coy_presentation::reading::short_tokens;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient};
use serde_json::json;

use crate::connection::Core;
use crate::fonts;
use crate::strings::{I18n, elapsed, moment, now_ms, t};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// What the popover says: beside the word, and in the sentences below it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Said {
    beside: Option<String>,
    /// How much of it is left all the same, and until when.
    left: Option<[String; 2]>,
    below: Vec<String>,
}

/// `used`: the tokens of the context. `settings`: as far as they are known.
fn said(strings: &Strings, cache: &CacheStatus, settings: Option<&PromptCacheSettings>, used: i64, now: i64) -> Said {
    let words = |key: &str| strings.t(key).into_owned();
    let cache = Cache::of(cache);
    let after = || cache.next(settings, used).map(next_words).map(words);
    let count = (cache.refreshed > 0).then(|| strings.t_with("Refreshes so far: {{done}}.", &[("done", Arg::Int(cache.refreshed.into()))]));
    let Said { beside, left, below } = match cache.stand(now) {
        Stand::Live { left_ms, about } => {
            let (key, wait) = match cache.due(now) {
                Some(Due { work, wait_ms }) => (coming(work, wait_ms.is_some()), wait_ms.unwrap_or_default()),
                None => (if about { "about {{time}} left" } else { "{{time}} left" }, left_ms),
            };
            let time = elapsed(strings, shown_ms(wait).unsigned_abs());
            Said { beside: Some(strings.t_with(key, &[("time", Arg::Str(&time))])), left: None, below: kept(&cache).map(words).into_iter().collect() }
        }
        Stand::Ended { at } => {
            let ended = at.and_then(|end| moment(strings, end, now)).map(|time| strings.t_with("ended at {{time}}", &[("time", Arg::Str(&time))]));
            Said { beside: Some(ended.unwrap_or_else(|| words(GONE))), left: None, below: after().into_iter().collect() }
        }
        Stand::Lost { why } => {
            let what = match why {
                // The line in the conversation says what was changed.
                CacheGoneWhy::Rewritten => None,
                CacheGoneWhy::Provider => Some("The conversation goes on with another provider."),
                CacheGoneWhy::Model => Some("The conversation goes on with another model."),
                CacheGoneWhy::Account => Some("The conversation goes on with another account."),
                CacheGoneWhy::Expired => return Said::default(),
            };
            let left = cache.front_at(now).and_then(|front| {
                let (time, tokens) = (moment(strings, front.expires_at, now)?, short_tokens(i64::try_from(front.tokens).unwrap_or(i64::MAX)));
                Some([strings.t_with(LEFT, &[("tokens", Arg::Str(&tokens))]), strings.t_with(UNTIL, &[("time", Arg::Str(&time))])])
            });
            Said { beside: Some(words(if what.is_some() { GONE } else { ANEW })), left, below: what.map(words).into_iter().chain(after()).collect() }
        }
        Stand::Open => Said { beside: None, left: None, below: vec![words("This provider does not say how long it holds the cache.")] },
    };
    // What comes next is read first, but that another one does not pay follows from the count.
    let first = cache.stopped == Some(CacheKeepStopped::Most) && matches!(cache.stand(now), Stand::Live { .. });
    let (before, after) = if first { (count, None) } else { (None, count) };
    Said { beside, left, below: before.into_iter().chain(below).chain(after).collect() }
}

const GONE: &str = "gone";
/// After a compaction or a tidying: the next message writes the cache of what is left.
const ANEW: &str = "created with your next message";
const NO_REFRESH: &str = "The refreshes are stopped. Your next message starts them again.";
const NO_COMPACTION: &str = "The compaction is cancelled. Your next message schedules it again.";
const NO_TIDYING: &str = "The tidying is cancelled. Your next message schedules it again.";
/// The tools and the instructions at the start of the request, which the change of the conversation leaves as they are.
const LEFT: &str = "Cache left: about {{tokens}}";
const UNTIL: &str = "until {{time}}";
const REFUSED: &str = "The cache setting could not be changed. Try again.";
const HELD: &str = "Your next message goes on from the summary that was written before the end.";

/// What Coy does with it before its end, beside the word: when that is (`waits`), or that it is under way.
fn coming(work: Work, waits: bool) -> &'static str {
    match (work, waits) {
        (Work::Refresh, true) => "refresh in {{time}}",
        (Work::Compact, true) => "compaction in {{time}}",
        (Work::Tidy, true) => "tidying in {{time}}",
        (Work::Refresh, false) => "refreshing now",
        (Work::Compact, false) => "compacting now",
        (Work::Tidy, false) => "tidying now",
    }
}

/// Why it is not refreshed any more.
fn kept(cache: &Cache) -> Option<&'static str> {
    match (cache.keeps, cache.stopped) {
        (Some(Keeps::Held { resumes: Work::Compact }), _) => Some(NO_COMPACTION),
        (Some(Keeps::Held { resumes: Work::Tidy }), _) => Some(NO_TIDYING),
        (Some(Keeps::Held { resumes: Work::Refresh }), _) => Some(NO_REFRESH),
        (Some(Keeps::Ready), _) => Some("A summary is ready."),
        (_, Some(_)) if cache.held => Some(NO_REFRESH),
        (_, Some(why)) => stopped(why),
        (_, None) => None,
    }
}

fn stopped(why: CacheKeepStopped) -> Option<&'static str> {
    match why {
        CacheKeepStopped::Off => None,
        CacheKeepStopped::Provider => Some("This provider's cache cannot be refreshed."),
        CacheKeepStopped::Most => Some("Another one would cost more than it saves."),
        CacheKeepStopped::Quota => Some("Coy does not refresh it: the usage limit is near, or not known."),
        CacheKeepStopped::Late => Some("There is not enough time left to refresh it."),
        CacheKeepStopped::Missed => Some("The provider had dropped it when Coy went to refresh it."),
        CacheKeepStopped::Failed => Some("Coy could not refresh it."),
    }
}

/// What the button does, and its words.
fn button(cache: &Cache, now: i64) -> Option<(KeepAct, &'static str)> {
    let act = cache.act(now)?;
    let words = match (act, cache.keeps.map_or(Work::Refresh, Keeps::work)) {
        (KeepAct::Stop, Work::Refresh) => "Stop refreshing",
        (KeepAct::Stop, Work::Compact) => "Cancel the compaction",
        (KeepAct::Stop, Work::Tidy) => "Cancel the tidying",
        (KeepAct::Resume, Work::Refresh) => "Refresh again",
        (KeepAct::Resume, Work::Compact | Work::Tidy) => "Schedule it again",
    };
    Some((act, words))
}

impl Core {
    /// `thread/setCacheKeep`: whether the prompt cache of one conversation is renewed. How it stands then comes with the conversation.
    async fn keep_cache(client: Arc<Client>, thread_id: String, keep: bool) -> Result<(), ClientError> {
        client.call_raw("thread/setCacheKeep", json!({ "threadId": thread_id, "keep": keep }), CallOptions::default()).await.map(drop)
    }
}

fn next_words(next: Next) -> &'static str {
    match next {
        Next::HeadEdits => "With your next message, the head first tidies its context.",
        Next::Summary => "Your next message goes on from a summary of the conversation.",
        Next::Held => HELD,
        Next::Whole => "Your next message sends the whole conversation again.",
    }
}

#[cfg(test)]
fn next(settings: &PromptCacheSettings, used: i64) -> &'static str {
    next_words(Next::by(settings, used))
}

#[derive(Default)]
pub struct CacheLine {
    core: Option<Core>,
    thread: Option<String>,
    cache: Option<CacheStatus>,
    used: i64,
    /// As they were when the popover was last opened.
    settings: Option<PromptCacheSettings>,
    reading: Option<Task<()>>,
    /// The button was pressed, and the core has not answered yet.
    acting: Option<Task<()>>,
    refused: bool,
    /// Waits for the moment at which the line says something else.
    ticking: Option<Task<()>>,
}

impl CacheLine {
    pub fn set_work(&mut self, core: Option<&Core>, thread: Option<&String>, cx: &mut Context<Self>) {
        self.core = core.cloned();
        if self.thread.as_ref() != thread {
            self.thread = thread.cloned();
            (self.acting, self.refused) = (None, false);
            cx.notify();
        }
    }

    pub fn set(&mut self, cache: Option<CacheStatus>, used: i64, cx: &mut Context<Self>) {
        if self.cache != cache || self.used != used {
            (self.cache, self.used) = (cache, used);
            (self.ticking, self.refused) = (None, false);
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
        self.refused = false;
    }

    /// What is pressed goes on when the popover is closed.
    fn act(&mut self, act: KeepAct, cx: &mut Context<Self>) {
        let (Some(core), Some(thread)) = (&self.core, self.thread.clone()) else { return };
        let asked = core.spawn(Core::keep_cache(core.client.clone(), thread, act == KeepAct::Resume));
        self.refused = false;
        self.acting = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |line, cx| {
                line.acting = None;
                line.refused = !matches!(answer, Some(Ok(())));
                if let Some(Err(error)) = answer {
                    log::warn!("thread/setCacheKeep: {error}");
                }
                cx.notify();
            });
        }));
        cx.notify();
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
        let Said { beside, left, below } = said(&cx.global::<I18n>().0, cache, self.settings.as_ref(), self.used, now);
        let line = h_flex().w_full().justify_between().gap(px(24.)).text_size(app.font_ui).line_height(app.line_ui);
        let line = line.child(div().flex_none().font_weight(fonts::LABEL).text_color(app.text).child(t(cx, "Cache")));
        let line = line.children(beside.map(|beside| div().min_w_0().text_right().text_color(app.text_muted).child(beside)));
        let button = button(&Cache::of(cache), now).map(|(act, words)| {
            let enabled = self.acting.is_none() && self.core.is_some();
            let button = widgets::action("cache-keep", t(cx, words), Look::Plain, enabled, &app);
            let button = button.when(enabled, |button| button.on_click(cx.listener(move |line, _, _, cx| line.act(act, cx))));
            h_flex().w_full().justify_end().pt(px(6.)).child(button)
        });
        let refused = self.refused.then(|| widgets::muted(t(cx, REFUSED), &app).text_color(app.warning));
        let left = left.map(|left| widgets::quiet(widgets::facts_in_lines(left.map(widgets::fact)), &app));
        let below = (!below.is_empty()).then(|| widgets::muted(below.join(" "), &app));
        v_flex().w_full().gap(px(2.)).child(line).children(left).children(below).children(refused).children(button)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` of its own.
    use coy_i18n::{Locale, Strings};
    use mixdog_app_protocol::v2::cache::{CacheProof, CacheStatus, PromptCacheSettings};
    use serde_json::{Value, json};

    use super::{
        ANEW, Cache, GONE, HELD, LEFT, NO_COMPACTION, NO_REFRESH, NO_TIDYING, REFUSED, Said, UNTIL, WORTH_TOKENS, Work, button, changes_in, coming, next, said,
    };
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
        let Said { beside, below, .. } = said(&Strings::new(Locale::En), cache, settings, used, NOW);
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
        let does = |action: &str, edits: bool, wait: Option<i64>| {
            let mut keep = json!({ "action": action, "edits": edits, "done": 0, "most": 19 });
            if let Some(wait) = wait {
                keep["actsAt"] = json!(NOW + wait);
            }
            told(&live(600_000, keep), None, 0)
        };
        let beside = |action: &str, edits: bool, wait: i64| {
            let (beside, below) = does(action, edits, Some(wait));
            assert_eq!(below, "", "the line says it all");
            beside
        };
        // What is to come is counted down to its own moment, and not to the end behind it.
        assert_eq!(beside("refresh", false, 540_000), "refresh in 9m");
        assert_eq!(beside("summary", false, 540_000), "compaction in 9m");
        assert_eq!(beside("summary", true, 119_000), "tidying in 1m 59s");
        assert_eq!(
            [beside("refresh", false, 0), beside("summary", false, -5), beside("summary", true, -5)],
            ["refreshing now", "compacting now", "tidying now"]
        );
        let left = || "10m left".to_owned();
        assert_eq!([does("refresh", false, None), does("summary", false, None)], [(left(), String::new()), (left(), "A summary is ready.".into())]);
        let stopped = |why: &str| below(json!({ "action": "refresh", "done": 0, "most": 19, "stopped": why }));
        assert_eq!(stopped("off"), "", "the person knows");
        // Every one of this conversation counts, and not only those since the last message.
        let counted = |refreshed: u32, left: i64, keep: Value| told(&CacheStatus { refreshed: Some(refreshed), ..live(left, keep) }, None, 0).1;
        let refresh = json!({ "action": "refresh", "actsAt": NOW + 60_000, "done": 1, "most": 19 });
        assert_eq!(counted(3, 600_000, refresh), "Refreshes so far: 3.");
        let most = || json!({ "action": "refresh", "done": 19, "most": 19, "stopped": "most" });
        assert_eq!(counted(23, 600_000, most()), "Refreshes so far: 23. Another one would cost more than it saves.");
        assert_eq!(
            [counted(0, 600_000, most()), counted(23, -1, most())],
            ["Refreshes so far: 19. Another one would cost more than it saves.", "Refreshes so far: 23."]
        );
        let all = ["provider", "quota", "late", "missed", "failed"].map(stopped);
        assert!(all.iter().all(|words| !words.is_empty()) && all.iter().collect::<std::collections::HashSet<_>>().len() == all.len());
        let held = |action: &str, edits: bool| below(json!({ "action": action, "edits": edits, "held": true, "stopped": "off", "done": 0, "most": 19 }));
        assert_eq!([held("refresh", false), held("summary", false), held("summary", true)], [NO_REFRESH, NO_COMPACTION, NO_TIDYING]);
        // What comes although it is not refreshed any more.
        let last = |why: &str, held: bool| {
            let keep =
                json!({ "action": "summary", "edits": true, "actsAt": NOW + 540_000, "canStop": true, "stopped": why, "held": held, "done": 0, "most": 19 });
            let (beside, below) = told(&live(600_000, keep), None, 0);
            assert_eq!(beside, "tidying in 9m");
            below
        };
        assert_eq!(last("off", true), NO_REFRESH);
        assert_eq!(last("off", false), "", "it is off for all, which the person knows");
        assert_eq!(last("provider", false), "This provider's cache cannot be refreshed.");
    }

    #[test]
    fn the_button_stops_what_is_to_come_and_takes_it_up_again() {
        let button = |keep: Value, left: i64| button(&Cache::of(&live(left, keep)), NOW).map(|(_, words)| words);
        let next = |action: &str| json!({ "action": action, "actsAt": NOW + 60_000, "held": false, "done": 1, "most": 19 });
        let held = |action: &str| json!({ "action": action, "held": true, "stopped": "off", "done": 1, "most": 19 });
        assert_eq!([button(next("refresh"), 600_000), button(held("refresh"), 600_000)], [Some("Stop refreshing"), Some("Refresh again")]);
        assert_eq!([button(next("summary"), 600_000), button(held("summary"), 600_000)], [Some("Cancel the compaction"), Some("Schedule it again")]);
        let tidy =
            json!({ "action": "summary", "edits": true, "actsAt": NOW + 60_000, "canStop": true, "stopped": "off", "held": true, "done": 1, "most": 19 });
        assert_eq!(button(tidy, 600_000), Some("Cancel the tidying"), "after the refreshes this can be stopped too");
        assert_eq!(button(held("refresh"), 0), None, "there is nothing left to keep");
        assert_eq!(button(json!({ "action": "refresh", "stopped": "off", "done": 0, "most": 0 }), 600_000), None, "it is switched off for all");
        assert_eq!(button(Value::Null, 600_000), None);
    }

    #[test]
    fn what_the_next_message_meets_goes_by_the_setting_and_by_what_is_there() {
        let ended = live(-60_000, json!({ "action": "refresh", "done": 0, "most": 19, "stopped": "late" }));
        assert!(told(&ended, None, 50_000).0.starts_with("ended at "), "the core does not say that time has passed");
        assert_eq!(changes_in(&ended, NOW), None);
        let next = |cache: &CacheStatus, when_gone, applies, used| told(cache, Some(&settings(when_gone, applies)), used).1;
        let whole = "Your next message sends the whole conversation again.";
        assert_eq!(next(&ended, "headEdits", true, 50_000), "With your next message, the head first tidies its context.");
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
        // The conversation has a line of its own about what was changed.
        assert_eq!(told(&gone("rewritten"), Some(&settings("headEdits", true)), 50_000), (ANEW.into(), String::new()));
        let mut front = gone("rewritten");
        front.front = serde_json::from_value(json!({ "tokens": 11_830, "expiresAt": NOW + 600_000 })).unwrap();
        let said = said(&Strings::new(Locale::Ko), &front, Some(&settings("leave", true)), 50_000, NOW);
        let [left, until] = said.left.expect("what is left");
        assert_eq!(left, "잔여 캐시: 약 11.8k");
        assert!(until.ends_with("까지"), "{until}");
        assert_eq!(said.below, [] as [String; 0]);
        assert_eq!(changes_in(&front, NOW), Some(1), "it goes from the line in time");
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
            NO_REFRESH,
            NO_COMPACTION,
            NO_TIDYING,
            LEFT,
            UNTIL,
            REFUSED,
            "Stop refreshing",
            "Refresh again",
            "Cancel the compaction",
            "Cancel the tidying",
            "Schedule it again",
            "about {{time}} left",
            "{{time}} left",
            "ended at {{time}}",
            ANEW,
            "The conversation goes on with another provider.",
            "The conversation goes on with another model.",
            "The conversation goes on with another account.",
            "This provider does not say how long it holds the cache.",
            "This provider's cache cannot be refreshed.",
            "Refreshes so far: {{done}}.",
            "Another one would cost more than it saves.",
            "Coy does not refresh it: the usage limit is near, or not known.",
            "There is not enough time left to refresh it.",
            "The provider had dropped it when Coy went to refresh it.",
            "Coy could not refresh it.",
            "A summary is ready.",
        ];
        let coming = [Work::Refresh, Work::Compact, Work::Tidy].into_iter().flat_map(|work| [coming(work, true), coming(work, false)]);
        assert_eq!(untranslated(next.into_iter().chain(more).chain(coming)), [] as [String; 0]);
    }
}
