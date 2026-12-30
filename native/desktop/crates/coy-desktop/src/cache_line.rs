//! The prompt cache in the popover of the composer's context button (ADR 0026): how long the provider still holds it, what Coy does
//! about that, and what the next message meets once it is gone. The core says when that changes and never how time passes, so the time
//! is counted down here, and only while the popover is open: then it draws this line alone.

use std::sync::Arc;
use std::time::Duration;

use coy_i18n::{Arg, Strings};
#[cfg(test)]
use coy_presentation::cache::WORTH_TOKENS;
use coy_presentation::cache::{Cache, CacheGoneWhy, CacheKeepStopped, CacheStatus, KeepAct, Keeps, Next, PromptCacheSettings, Stand, changes_in, shown_ms};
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
    below: Vec<String>,
}

/// `used`: the tokens of the context. `settings`: as far as they are known.
fn said(strings: &Strings, cache: &CacheStatus, settings: Option<&PromptCacheSettings>, used: i64, now: i64) -> Said {
    let words = |key: &str| strings.t(key).into_owned();
    let cache = Cache::of(cache);
    let after = || cache.next(settings, used).map(next_words).map(words);
    let count = (cache.refreshed > 0).then(|| strings.t_with("Refreshes so far: {{done}}.", &[("done", Arg::Int(cache.refreshed.into()))]));
    let Said { beside, below } = match cache.stand(now) {
        Stand::Live { left_ms, about } => {
            let time = elapsed(strings, shown_ms(left_ms).unsigned_abs());
            let key = if about { "about {{time}} left" } else { "{{time}} left" };
            Said {
                beside: Some(strings.t_with(key, &[("time", Arg::Str(&time))])),
                below: cache.keeps.and_then(|keep| kept(strings, keep, now)).into_iter().collect(),
            }
        }
        Stand::Ended { at } => {
            let ended = at.and_then(|end| moment(strings, end, now)).map(|time| strings.t_with("ended at {{time}}", &[("time", Arg::Str(&time))]));
            Said { beside: Some(ended.unwrap_or_else(|| words(GONE))), below: after().into_iter().collect() }
        }
        Stand::Lost { why } => {
            let what = match why {
                CacheGoneWhy::Rewritten => "The context was changed since the last answer.",
                CacheGoneWhy::Provider => "The conversation goes on with another provider.",
                CacheGoneWhy::Model => "The conversation goes on with another model.",
                CacheGoneWhy::Account => "The conversation goes on with another account.",
                CacheGoneWhy::Expired => return Said::default(),
            };
            Said { beside: Some(words(GONE)), below: [words(what)].into_iter().chain(after()).collect() }
        }
        Stand::Open => Said { beside: None, below: vec![words("This provider does not say how long it holds the cache.")] },
    };
    // What comes next is read first, but that another one does not pay follows from the count.
    let first = cache.keeps == Some(Keeps::Stopped(CacheKeepStopped::Most)) && matches!(cache.stand(now), Stand::Live { .. });
    let (before, after) = if first { (count, None) } else { (None, count) };
    Said { beside, below: before.into_iter().chain(below).chain(after).collect() }
}

const GONE: &str = "gone";
const NO_REFRESH: &str = "The refreshes are stopped. Your next message starts them again.";
const NO_SUMMARY: &str = "The summary is cancelled. Your next message schedules it again.";
const REFUSED: &str = "The cache setting could not be changed. Try again.";
const HELD: &str = "Your next message goes on from the summary that was written before the end.";

fn kept(strings: &Strings, keep: Keeps, now: i64) -> Option<String> {
    let words = |key: &str| Some(strings.t(key).into_owned());
    let (at, summary) = match keep {
        Keeps::Refresh { at } => (at, false),
        Keeps::Summary { at } => (at, true),
        Keeps::Ready => return words("A summary is ready. It is used only if you come back after the end."),
        Keeps::Held { summary } => return words(if summary { NO_SUMMARY } else { NO_REFRESH }),
        Keeps::Stopped(why) => {
            return match why {
                CacheKeepStopped::Off => None,
                CacheKeepStopped::Provider => words("This provider's cache cannot be refreshed."),
                CacheKeepStopped::Most => words("Another one would cost more than it saves."),
                CacheKeepStopped::Quota => words("Coy does not refresh it: the usage limit is near, or not known."),
                CacheKeepStopped::Late => words("There is not enough time left to refresh it."),
                CacheKeepStopped::Missed => words("The provider had dropped it when Coy went to refresh it."),
                CacheKeepStopped::Failed => words("Coy could not refresh it."),
            };
        }
    };
    if at <= now {
        return words(if summary { "Coy is writing a summary." } else { "Coy is refreshing it." });
    }
    let time = moment(strings, at, now)?;
    Some(strings.t_with(if summary { "Coy writes a summary at {{time}}." } else { "Coy refreshes it at {{time}}." }, &[("time", Arg::Str(&time))]))
}

/// What the button does, and its words.
fn button(cache: &Cache, now: i64) -> Option<(KeepAct, &'static str)> {
    let act = cache.act(now)?;
    let summary = matches!(cache.keeps, Some(Keeps::Summary { .. } | Keeps::Held { summary: true }));
    let words = match (act, summary) {
        (KeepAct::Stop, false) => "Stop refreshing",
        (KeepAct::Stop, true) => "Cancel the summary",
        (KeepAct::Resume, false) => "Refresh again",
        (KeepAct::Resume, true) => "Schedule it again",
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
        Next::HeadEdits => "With your next message, the head first looks for what it can take out of its context.",
        Next::Summary => "Your next message goes on from a summary of the conversation.",
        Next::Held => HELD,
        Next::Whole => "Your next message sends the whole conversation again.",
        Next::AsIs => "Your next message sends it as it is now.",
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
        let Said { beside, below } = said(&cx.global::<I18n>().0, cache, self.settings.as_ref(), self.used, now);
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
        let below = (!below.is_empty()).then(|| widgets::muted(below.join(" "), &app));
        v_flex().w_full().gap(px(2.)).child(line).children(below).children(refused).children(button)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` of its own.
    use coy_i18n::{Locale, Strings};
    use mixdog_app_protocol::v2::cache::{CacheProof, CacheStatus, PromptCacheSettings};
    use serde_json::{Value, json};

    use super::{Cache, GONE, HELD, NO_REFRESH, NO_SUMMARY, REFUSED, Said, WORTH_TOKENS, button, changes_in, next, said};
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
            let mut keep = json!({ "action": action, "done": 0, "most": 19 });
            if let Some(wait) = wait {
                keep["actsAt"] = json!(NOW + wait);
            }
            below(keep)
        };
        assert!(does("refresh", Some(60_000)).starts_with("Coy refreshes it at "));
        assert!(does("summary", Some(60_000)).starts_with("Coy writes a summary at "));
        assert_eq!([does("refresh", Some(0)), does("summary", Some(-5))], ["Coy is refreshing it.", "Coy is writing a summary."]);
        assert_eq!([does("refresh", None), does("summary", None)], ["", "A summary is ready. It is used only if you come back after the end."]);
        let stopped = |why: &str| below(json!({ "action": "refresh", "done": 0, "most": 19, "stopped": why }));
        assert_eq!(stopped("off"), "", "the person knows");
        // Every one of this conversation counts, and not only those since the last message.
        let counted = |refreshed: u32, left: i64, keep: Value| told(&CacheStatus { refreshed: Some(refreshed), ..live(left, keep) }, None, 0).1;
        let refresh = json!({ "action": "refresh", "actsAt": NOW + 60_000, "done": 1, "most": 19 });
        assert!(counted(3, 600_000, refresh).ends_with(". Refreshes so far: 3."));
        let most = || json!({ "action": "refresh", "done": 19, "most": 19, "stopped": "most" });
        assert_eq!(counted(23, 600_000, most()), "Refreshes so far: 23. Another one would cost more than it saves.");
        assert_eq!(
            [counted(0, 600_000, most()), counted(23, -1, most())],
            ["Refreshes so far: 19. Another one would cost more than it saves.", "Refreshes so far: 23."]
        );
        let all = ["provider", "quota", "late", "missed", "failed"].map(stopped);
        assert!(all.iter().all(|words| !words.is_empty()) && all.iter().collect::<std::collections::HashSet<_>>().len() == all.len());
        let held = |action: &str| below(json!({ "action": action, "held": true, "stopped": "off", "done": 1, "most": 19 }));
        assert_eq!([held("refresh"), held("summary")], [NO_REFRESH, NO_SUMMARY]);
        // The moment to act comes before the next full minute.
        assert_eq!(changes_in(&live(650_000, json!({ "actsAt": NOW + 7_000, "action": "refresh", "done": 0, "most": 19 })), NOW), Some(7_000));
    }

    #[test]
    fn the_button_stops_what_is_to_come_and_takes_it_up_again() {
        let button = |keep: Value, left: i64| button(&Cache::of(&live(left, keep)), NOW).map(|(_, words)| words);
        let next = |action: &str| json!({ "action": action, "actsAt": NOW + 60_000, "held": false, "done": 1, "most": 19 });
        let held = |action: &str| json!({ "action": action, "held": true, "stopped": "off", "done": 1, "most": 19 });
        assert_eq!([button(next("refresh"), 600_000), button(held("refresh"), 600_000)], [Some("Stop refreshing"), Some("Refresh again")]);
        assert_eq!([button(next("summary"), 600_000), button(held("summary"), 600_000)], [Some("Cancel the summary"), Some("Schedule it again")]);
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
            NO_REFRESH,
            NO_SUMMARY,
            REFUSED,
            "Stop refreshing",
            "Refresh again",
            "Cancel the summary",
            "Schedule it again",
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
            "Refreshes so far: {{done}}.",
            "Another one would cost more than it saves.",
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
