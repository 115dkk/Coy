//! What the providers say of their limits, held once for the whole program: the page Usage (`usage.rs`) and the popover of the composer's
//! context button (`plan_line.rs`) show the same answer in the same words. The core sends one by itself when something was used and when a
//! limit starts anew. It is asked besides when somebody looks, and it asks a provider for that only where it has nothing yet, or
//! when the person wants it to.

use std::time::Instant;

use coy_i18n::{Arg, Strings};
pub use coy_presentation::limits::{Ask, DASHBOARD, grouped, is_recent, money};
use coy_presentation::limits::{Holds, Limit, Limits, Span, is_due, may_tell};
use gpui_kit::{App, AppContext, Context, Entity, Global, Hsla, SharedString};
use mixdog_protocol::SectionName;
use serde_json::Value;

use crate::account::error_text;
use crate::connection::Core;
use crate::strings::elapsed;
use crate::theme::AppTheme;

pub const MINUTE: i64 = 60_000;

/// How long the limit runs, and the models it is for when it is not for all of the provider's.
pub fn name(limit: &Limit, strings: &Strings) -> Vec<String> {
    let span = match limit.span() {
        Span::Time(ms) => elapsed(strings, ms),
        Span::Named(name) => name.to_owned(),
    };
    [span].into_iter().filter(|span| !span.is_empty()).chain(limit.named().map(str::to_owned)).collect()
}

/// When it starts anew.
pub fn resets(limit: &Limit, strings: &Strings, now: i64) -> Option<String> {
    Some(match limit.resets_in(now)? {
        0 => strings.t("Reset due").into_owned(),
        left => strings.t_with("Resets in {{time}}", &[("time", Arg::Str(&elapsed(strings, left)))]),
    })
}

/// What an account holds: a whole count, or money.
pub fn holds(left: Holds, currency: Option<&str>, strings: &Strings) -> String {
    left.amount(currency).unwrap_or_else(|| strings.t("Unlimited").into_owned())
}

/// How old an answer is, in whole minutes.
pub fn updated(at: i64, strings: &Strings, now: i64) -> String {
    let time = elapsed(strings, ((now - at).max(0) / MINUTE * MINUTE).unsigned_abs().max(MINUTE.unsigned_abs()));
    strings.t_with("updated {{time}} ago", &[("time", Arg::Str(&time))])
}

/// The colour of a limit of which so much is used, in percent.
pub fn ink(used: f64, app: &AppTheme) -> Hsla {
    match used {
        used if used >= 90. => app.danger,
        used if used >= 70. => app.warning,
        _ => app.accent_bg,
    }
}

#[derive(Default)]
pub struct Quotas {
    core: Option<Core>,
    /// `None` until the core has said something.
    known: Option<Vec<Limits>>,
    /// A question is on its way.
    asking: bool,
    /// When it was asked last.
    asked: Option<Instant>,
    /// Why there was no answer, and why a switch was not saved.
    error: Option<SharedString>,
    not_saved: Option<SharedString>,
}

#[derive(Default)]
struct Shared(Option<Entity<Quotas>>);

impl Global for Shared {}

impl Quotas {
    /// The one that the whole program has.
    pub fn shared(cx: &mut App) -> Entity<Quotas> {
        if let Some(quotas) = &cx.default_global::<Shared>().0 {
            return quotas.clone();
        }
        let quotas = cx.new(|_| Quotas::default());
        cx.default_global::<Shared>().0 = Some(quotas.clone());
        quotas
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        *self = Quotas { core, ..Quotas::default() };
        self.told(cx);
        cx.notify();
    }

    /// Takes what the core has sent by itself.
    pub fn told(&mut self, cx: &mut Context<Self>) {
        if let Some(dashboard) = self.core.as_ref().and_then(|core| core.section(SectionName::Usage, Some(DASHBOARD))) {
            self.take(&dashboard, cx);
        }
    }

    fn take(&mut self, dashboard: &Value, cx: &mut Context<Self>) {
        if dashboard["rows"].is_array() {
            self.known = Some(Limits::settle(self.known.as_deref().unwrap_or_default(), dashboard));
            cx.notify();
        }
    }

    pub fn is_connected(&self) -> bool {
        self.core.is_some()
    }

    pub fn known(&self) -> Option<&[Limits]> {
        self.known.as_deref()
    }

    pub fn of(&self, provider: &str) -> Option<&Limits> {
        self.known.iter().flatten().find(|limits| limits.id == provider)
    }

    pub fn is_asking(&self) -> bool {
        self.asking
    }

    pub fn error(&self) -> Option<SharedString> {
        self.error.clone()
    }

    pub fn not_saved(&self) -> Option<SharedString> {
        self.not_saved.clone()
    }

    /// Somebody looks at what is left at `provider`: the core is asked unless it was a moment ago, or has told of it since.
    pub fn look(&mut self, provider: &str, now: i64, cx: &mut Context<Self>) {
        if !may_tell(provider) {
            return;
        }
        let told = self.of(provider).and_then(|limits| limits.updated_at);
        if is_due(told, self.asked.map(|at| at.elapsed()), now) {
            self.ask(Ask::Known, cx);
        }
    }

    pub fn ask(&mut self, ask: Ask, cx: &mut Context<Self>) {
        cx.notify();
        let Some(core) = self.core.clone().filter(|_| !self.asking) else { return };
        let asked = core.spawn(Core::usage(core.client.clone(), ask.options()));
        (self.asking, self.asked, self.error) = (true, Some(Instant::now()), None);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |quotas, cx| {
                // Another core has taken the place of the one that was asked.
                if quotas.core.as_ref().is_none_or(|now| !std::sync::Arc::ptr_eq(&now.client, &core.client)) {
                    return;
                }
                quotas.asking = false;
                match answer {
                    Some(Ok(dashboard)) => quotas.take(&dashboard, cx),
                    Some(Err(error)) => {
                        log::warn!("reading the usage: {error}");
                        quotas.error = Some(error_text(&error).into());
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets requests to `provider` go on with credits, or not. It is shown at once, and taken back when the core refuses.
    pub fn use_credits(&mut self, provider: String, on: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let setting = core.spawn(Core::use_credits(core.client.clone(), provider.clone(), on));
        self.show_credits(&provider, on);
        self.not_saved = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            if let Some(Err(error)) = setting.await {
                log::warn!("the use of credits: {error}");
                let _ = this.update(cx, |quotas, cx| {
                    quotas.show_credits(&provider, !on);
                    quotas.not_saved = Some(error_text(&error).into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn show_credits(&mut self, provider: &str, on: bool) {
        for limits in self.known.iter_mut().flatten().filter(|limits| limits.id == provider) {
            if let Some(credits) = &mut limits.credits {
                credits.on = on;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` of its own.
    use coy_i18n::{Locale, Strings};
    use coy_presentation::limits::{Holds, Limit};

    use super::{MINUTE, holds, name, resets, updated};
    use crate::strings::tests::untranslated;

    fn limit(label: &str, models: &str, resets_at: Option<i64>) -> Limit {
        Limit { label: label.into(), models: models.into(), counts: None, leaves_out: Vec::new(), used: None, resets_at }
    }

    #[test]
    fn a_limit_is_named_by_its_time_and_its_models() {
        let ko = Strings::new(Locale::Ko);
        assert_eq!([name(&limit("5h", "", None), &ko), name(&limit("weekly", "Opus", None), &ko)], [vec!["5시간"], vec!["7일", "Opus"]]);
        let named = |label: &str| name(&limit(label, "", None), &ko).join(" | ");
        assert_eq!(["7D", "24H", "MONTH", "FLSH"].map(named), ["7일", "1일", "MONTH", "FLSH"]);
        assert_eq!(["7D Fable", "7D Claude code", "GEMINI PRO"].map(named), ["7일 | Fable", "7일 | Claude code", "GEMINI PRO"]);
    }

    #[test]
    fn a_limit_says_when_it_starts_anew() {
        let ko = Strings::new(Locale::Ko);
        let resets = |left: i64| resets(&limit("5H", "", Some(1_000 + left)), &ko, 1_000).unwrap();
        assert_eq!(resets(-1), "초기화 예정");
        assert_eq!(resets(10 * MINUTE - 5_000), resets(10 * MINUTE), "a begun minute counts");
    }

    #[test]
    fn an_amount_is_written_as_the_account_counts_it() {
        let ko = Strings::new(Locale::Ko);
        assert_eq!(holds(Holds::Count(8_938), None, &ko), "8,938");
        assert_eq!([holds(Holds::Money(12.5), None, &ko), holds(Holds::Money(2.5), Some("EUR"), &ko)], ["$12.50", "2.50 EUR"]);
        assert_eq!(holds(Holds::Unlimited, None, &ko), "무제한");
    }

    #[test]
    fn an_answer_that_is_no_new_one_says_its_age() {
        let en = Strings::new(Locale::En);
        assert_eq!([updated(0, &en, 20_000), updated(0, &en, 185_000)], ["updated 1m ago", "updated 3m ago"]);
        assert_eq!(untranslated(["updated {{time}} ago", "Unlimited", "Reset due", "Resets in {{time}}"]), [] as [String; 0]);
    }
}
