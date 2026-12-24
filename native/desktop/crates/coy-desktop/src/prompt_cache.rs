//! Settings, General, Prompt cache (ADR 0026). While the provider holds what it has read of a conversation, a message is cheap; once it
//! is gone, the whole conversation is paid for again. Here the person chooses whether Coy holds it over a break, how long before its
//! end, and what becomes of a conversation whose cache is gone. The core does all of it, and says with its answer which of the
//! choices do anything: a summary needs Auto-compact (`general.rs`).

use std::collections::VecDeque;
use std::sync::Arc;

use coy_i18n::{Arg, Strings};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use mixdog_app_protocol::error::METHOD_NOT_FOUND;
use mixdog_app_protocol::v2::cache::{CacheBefore, CacheRule, CacheWhenGone, PromptCacheChange, PromptCacheSettings};
use mixdog_app_server_client::engine::Client;
use mixdog_app_server_client::{CallOptions, ClientError, ProtocolClient, ProtocolClientExt};
use serde_json::json;

use crate::account::error_text;
use crate::connection::Core;
use crate::fonts;
use crate::strings::{I18n, elapsed, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

/// The shares of the lifetime that the core takes, in percent.
const SHARES: (u8, u8) = (2, 20);
/// The least share at which the core begins a summary (`cache_keep::choose`), and the least time before the end at which it does
/// anything.
const SUMMARY_SHARE: u8 = 15;
const MARGIN_MS: u64 = 15_000;

const HOUR_MS: u64 = 3_600_000;
const FIVE_MINUTES_MS: u64 = 300_000;

/// Some choices of which one holds.
struct Choices<T: 'static> {
    id: &'static str,
    /// Each with what its button says and what it does.
    all: &'static [(T, &'static str, &'static str)],
    change: fn(T) -> PromptCacheChange,
}

impl<T: Copy + PartialEq> Choices<T> {
    /// What the choice that holds does.
    fn does(&self, held: T) -> &'static str {
        self.all.iter().find(|(choice, ..)| *choice == held).map_or("", |(.., help)| help)
    }
}

const BEFORE: Choices<CacheBefore> = Choices {
    id: "cache-before",
    all: &[
        (CacheBefore::Refresh, "Refresh it", "The conversation stays as it is."),
        (CacheBefore::Summary, "Prepare a summary", "It is written before the end, and used only if you come back after it."),
    ],
    change: |before| PromptCacheChange { before: Some(before), ..PromptCacheChange::default() },
};
const WHEN_GONE: Choices<CacheWhenGone> = Choices {
    id: "cache-when-gone",
    all: &[
        (CacheWhenGone::HeadEdits, "The head tidies its context", "It takes out what it no longer needs. You can put everything back."),
        (CacheWhenGone::Summarise, "Summarize", "The head goes on from a summary of the conversation. You can still read all of it."),
        (CacheWhenGone::Leave, "Leave everything", "Your next message sends the whole conversation again, at the full price."),
    ],
    change: |when_gone| PromptCacheChange { when_gone: Some(when_gone), ..PromptCacheChange::default() },
};
/// What is said of a summary that was chosen while Auto-compact is off.
const BEFORE_IDLE: &str = "Auto-compact is off, so the cache is refreshed instead.";
const WHEN_GONE_IDLE: &str = "Auto-compact is off, so everything stays.";

/// How long before the end the core does something, for a cache that lasts `ttl`.
fn lead(settings: &PromptCacheSettings, share: u8, ttl: u64) -> u64 {
    let summary = settings.before == CacheBefore::Summary && settings.before_applies;
    let share = if summary { share.max(SUMMARY_SHARE) } else { share };
    (ttl * u64::from(share) / 100).max(MARGIN_MS)
}

/// The share as times.
fn leads(strings: &Strings, settings: &PromptCacheSettings, share: u8) -> String {
    let time = |ttl| elapsed(strings, lead(settings, share, ttl));
    let (hour, five) = (time(HOUR_MS), time(FIVE_MINUTES_MS));
    strings.t_with("{{hour}} before the end of an hour, {{five}} before the end of 5 minutes.", &[("hour", Arg::Str(&hour)), ("five", Arg::Str(&five))])
}

/// The settings as they will be once `change` is saved.
fn with(mut settings: PromptCacheSettings, change: &PromptCacheChange) -> PromptCacheSettings {
    if let Some(keep) = change.keep {
        (settings.keep, settings.rule) = (keep, if keep { CacheRule::Share } else { CacheRule::Off });
    }
    settings.share = change.share.unwrap_or(settings.share);
    settings.before = change.before.unwrap_or(settings.before);
    settings.when_gone = change.when_gone.unwrap_or(settings.when_gone);
    settings
}

impl Core {
    /// `config/getPromptCacheSettings`; an error of the kind [`is_missing`] from an older core.
    pub async fn prompt_cache(client: Arc<Client>) -> Result<PromptCacheSettings, ClientError> {
        client.call_typed("config/getPromptCacheSettings", &json!({}), CallOptions::default()).await
    }

    /// `config/setPromptCacheSettings`: what holds after the change.
    async fn set_prompt_cache(client: Arc<Client>, change: PromptCacheChange) -> Result<PromptCacheSettings, ClientError> {
        let held: PromptCacheSettings = client.call_typed("config/setPromptCacheSettings", &json!({ "input": change }), CallOptions::default()).await?;
        if change.keep != Some(false) || held.rule == CacheRule::Off {
            return Ok(held);
        }
        // An older switch that no page of Coy shows is on, and the cache would be kept by that one.
        client.call_raw("config/setCacheWarmingEnabled", json!({ "enabled": false }), CallOptions::default()).await?;
        Core::prompt_cache(client).await
    }
}

/// Whether the core does not know the call.
fn is_missing(error: &ClientError) -> bool {
    matches!(error, ClientError::Rpc(body) if body.code == METHOD_NOT_FOUND)
}

pub struct CacheGroup {
    core: Option<Core>,
    /// What is shown: as the core last said it, with the changes that are on their way. `None` until it was read, and for a core
    /// that has none of this; then there is no group.
    held: Option<PromptCacheSettings>,
    line: Entity<SliderState>,
    /// The share the slider stands on. It is saved when the slider is let go.
    share: u8,
    /// The changes that are not saved yet. One is saved after the other, so that the last one made is the one that holds.
    waiting: VecDeque<PromptCacheChange>,
    /// The settings were to be read while a change was being saved, whose answer may be older than the reason to read them.
    owed: bool,
    error: Option<(&'static str, SharedString)>,
    /// The call that is on its way. A new read or a change takes the place of a read.
    asking: Option<Task<()>>,
    _subscription: Subscription,
}

impl CacheGroup {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let share = 10;
        let line = cx.new(|_| SliderState::new().min(f32::from(SHARES.0)).max(f32::from(SHARES.1)).step(1.).default_value(f32::from(share)));
        let subscription = cx.subscribe(&line, |this, _, event: &SliderEvent, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            this.share = value.end().round().clamp(f32::from(SHARES.0), f32::from(SHARES.1)) as u8;
            let new = this.held.as_ref().is_some_and(|held| held.share != this.share);
            if new && matches!(event, SliderEvent::Release(_)) {
                this.change(PromptCacheChange { share: Some(this.share), ..PromptCacheChange::default() }, cx);
            }
            cx.notify();
        });
        let mut group =
            CacheGroup { core: None, held: None, line, share, waiting: VecDeque::new(), owed: false, error: None, asking: None, _subscription: subscription };
        group.set_core(core, cx);
        group
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        self.core = core;
        self.waiting.clear();
        (self.asking, self.error) = (None, None);
        self.read(cx);
        cx.notify();
    }

    /// Whether there is nothing to show: it was not read yet, or the core is an older one.
    pub fn is_empty(&self) -> bool {
        self.held.is_none() && self.error.is_none()
    }

    /// Reads the settings anew, once every change is saved.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.owed = !self.waiting.is_empty();
        let Some(core) = self.core.as_ref().filter(|_| !self.owed) else { return };
        let asked = core.spawn(Core::prompt_cache(core.client.clone()));
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |group, cx| match answer {
                Some(Ok(settings)) => group.show(settings, cx),
                Some(Err(error)) if is_missing(&error) => {
                    group.held = None;
                    cx.notify();
                }
                Some(Err(error)) => {
                    log::warn!("config/getPromptCacheSettings: {error}");
                    group.error = Some(("Couldn't load settings.", error_text(&error).into()));
                    cx.notify();
                }
                None => {}
            });
        }));
    }

    fn show(&mut self, settings: PromptCacheSettings, cx: &mut Context<Self>) {
        self.share = settings.share;
        self.held = Some(settings);
        cx.notify();
    }

    /// Shows the change at once and saves it.
    fn change(&mut self, change: PromptCacheChange, cx: &mut Context<Self>) {
        if let Some(held) = self.held.take() {
            self.show(with(held, &change), cx);
        }
        self.error = None;
        self.waiting.push_back(change);
        if self.waiting.len() == 1 {
            self.save_next(cx);
        }
    }

    fn save_next(&mut self, cx: &mut Context<Self>) {
        let (Some(core), Some(change)) = (&self.core, self.waiting.front().cloned()) else { return };
        let saving = core.spawn(Core::set_prompt_cache(core.client.clone(), change));
        self.asking = Some(cx.spawn(async move |this, cx| {
            let answer = saving.await;
            let _ = this.update(cx, |group, cx| {
                group.waiting.pop_front();
                let settings = match answer {
                    Some(Ok(settings)) => Some(settings),
                    Some(Err(error)) => {
                        log::warn!("config/setPromptCacheSettings: {error}");
                        group.error = Some(("The setting could not be saved.", error_text(&error).into()));
                        None
                    }
                    None => None,
                };
                cx.notify();
                if !group.waiting.is_empty() {
                    return group.save_next(cx);
                }
                match settings {
                    Some(settings) if !group.owed => group.show(settings, cx),
                    // As it holds now, which is as before where it could not be saved.
                    _ => group.read(cx),
                }
            });
        }));
    }

    /// A setting whose control goes under its title where the page is too narrow for both.
    fn row(title: SharedString, help: SharedString, control: impl IntoElement, last: bool, app: &AppTheme) -> AnyElement {
        let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::LABEL).text_color(app.text).child(title);
        h_flex()
            .w_full()
            .flex_wrap()
            .py(px(14.))
            .gap_x(px(24.))
            .gap_y(px(8.))
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(v_flex().flex_1().min_w(px(220.)).gap(px(4.)).child(title).child(widgets::muted(help, app)))
            .child(div().flex_none().max_w_full().child(control))
            .into_any_element()
    }

    /// A button for each choice, of which one is on.
    fn choices<T: Copy + PartialEq>(&self, choices: &Choices<T>, held: T, ready: bool, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let mut buttons = h_flex().flex_wrap().gap(px(6.));
        for (at, (choice, label, _)) in choices.all.iter().enumerate() {
            let (on, change) = (*choice == held, (choices.change)(*choice));
            let button = widgets::button((choices.id, at), t(cx, label), if on { Look::Primary } else { Look::Plain }, ready, app);
            buttons = buttons.child(button.when(ready && !on, |button| button.on_click(cx.listener(move |this, _, _, cx| this.change(change.clone(), cx)))));
        }
        buttons
    }

    /// When to act: how much of the time is left then.
    fn slider(&self, ready: bool, app: &AppTheme, cx: &App) -> Div {
        let left = t_with(cx, "{{left}} left", &[("left", Arg::Str(&format!("{}%", self.share)))]);
        let line = Slider::new(&self.line).disabled(!ready).bg(app.accent_bg).accessibility_label(t(cx, "When to act"));
        h_flex()
            .w(px(280.))
            .gap(px(12.))
            .when(!ready, |slider| slider.opacity(0.5))
            .child(div().flex_1().px(px(8.)).child(line))
            .child(div().w(px(72.)).flex_none().text_right().text_size(app.font_ui).font_weight(fonts::LABEL).text_color(app.text).child(left))
    }
}

impl Render for CacheGroup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let error = self.error.clone().map(|(what, detail)| widgets::error_notice(t(cx, what), Some(detail), &app));
        let group = v_flex().w_full().gap(px(8.)).children(error);
        let Some(held) = self.held.clone() else { return group };
        let share = f32::from(self.share);
        if self.line.read(cx).value().end().round() != share {
            self.line.update(cx, |line, cx| line.set_value(share, window, cx));
        }
        let connected = self.core.is_some();
        let on = held.rule != CacheRule::Off;
        let keep = Switch::new("keep-cache")
            .checked(on)
            .disabled(!connected)
            .on_click(cx.listener(|this, on: &bool, _, cx| this.change(PromptCacheChange { keep: Some(*on), ..PromptCacheChange::default() }, cx)));
        let help = t(
            cx,
            "Coy prolongs the provider's cache while you are away, so that your next message stays cheap. It uses a little of your limit, at most as \
            much as losing the cache once.",
        );
        let keep = Self::row(t(cx, "Keep the cache during breaks"), help, keep, false, &app);
        let when = leads(&cx.global::<I18n>().0, &held, self.share);
        let when = Self::row(t(cx, "When to act"), when.into(), self.slider(connected && on, &app, cx), false, &app);
        let how = self.choices(&BEFORE, held.before, connected && on, &app, cx);
        // While nothing is done, nothing is done instead of it either.
        let help = if held.before_applies || !on { BEFORE.does(held.before) } else { BEFORE_IDLE };
        let how = Self::row(t(cx, "How"), t(cx, help), how, false, &app);
        let gone = self.choices(&WHEN_GONE, held.when_gone, connected, &app, cx);
        let help = if held.when_gone_applies { WHEN_GONE.does(held.when_gone) } else { WHEN_GONE_IDLE };
        let gone = Self::row(t(cx, "When the cache is gone"), t(cx, help), gone, true, &app);
        group.child(widgets::group(t(cx, "Prompt cache"), None, vec![keep, when, how, gone], &app))
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_app_protocol::v2::cache::{CacheBefore, CacheRule, CacheWhenGone, PromptCacheChange, PromptCacheSettings};

    use super::{BEFORE, BEFORE_IDLE, SHARES, WHEN_GONE, WHEN_GONE_IDLE, leads, with};
    use crate::strings::tests::untranslated;

    fn settings() -> PromptCacheSettings {
        PromptCacheSettings {
            keep: true,
            share: 10,
            before: CacheBefore::Refresh,
            when_gone: CacheWhenGone::HeadEdits,
            rule: CacheRule::Share,
            before_applies: true,
            when_gone_applies: true,
        }
    }

    #[test]
    fn a_share_says_what_it_comes_to_as_the_core_does_it() {
        let en = Strings::new(Locale::En);
        let said = |settings: &PromptCacheSettings, share| leads(&en, settings, share);
        assert_eq!(said(&settings(), 10), "6m before the end of an hour, 30s before the end of 5 minutes.");
        assert_eq!(said(&settings(), SHARES.0), "1m 12s before the end of an hour, 15s before the end of 5 minutes.", "never later than that");
        let summary = PromptCacheSettings { before: CacheBefore::Summary, ..settings() };
        assert_eq!(said(&summary, 10), "9m before the end of an hour, 45s before the end of 5 minutes.", "a summary takes its time");
        assert_eq!(said(&summary, SHARES.1), "12m before the end of an hour, 1m before the end of 5 minutes.");
        let refreshed = PromptCacheSettings { before_applies: false, ..summary };
        assert_eq!(said(&refreshed, 10), said(&settings(), 10), "without Auto-compact there is none");
    }

    #[test]
    fn a_change_is_seen_before_it_is_saved_and_leaves_the_rest() {
        let off = with(settings(), &PromptCacheChange { keep: Some(false), ..PromptCacheChange::default() });
        assert_eq!((off.keep, off.rule, off.share), (false, CacheRule::Off, 10));
        let later = with(off, &PromptCacheChange { when_gone: Some(CacheWhenGone::Leave), ..PromptCacheChange::default() });
        assert_eq!((later.when_gone, later.rule), (CacheWhenGone::Leave, CacheRule::Off));
    }

    #[test]
    fn the_choices_are_named_in_the_catalogs() {
        let words = BEFORE.all.iter().map(|(_, label, help)| [*label, *help]).chain(WHEN_GONE.all.iter().map(|(_, label, help)| [*label, *help]));
        let texts = words.flatten().chain([BEFORE_IDLE, WHEN_GONE_IDLE]);
        assert_eq!(untranslated(texts), [] as [String; 0]);
    }
}
