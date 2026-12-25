//! Settings, Usage: how much of each subscription's limits is used and when they start anew (SidebarUsage.tsx,
//! usage-window-text.ts), as the providers report it to the core. The core asks a provider when the page is shown and it has no
//! recent answer, or on Refresh. A provider that sells credits has the switch that lets requests go on with them; until it is on,
//! the core sends none past a spent limit.

use std::time::Duration;

use coy_i18n::{Arg, Strings};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

use crate::account::error_text;
use crate::connection::Core;
use crate::fonts;
use crate::provider_model::provider_label;
use crate::strings::{I18n, elapsed, t, t_with};
use crate::theme::AppTheme;
use crate::widgets::{self, Look};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

/// A limit: the share that is used of what may be used until a time.
#[derive(Clone, Debug, PartialEq)]
struct Window {
    /// As the provider names it: `5H`, `7D`, `weekly`.
    label: String,
    /// The models it is for; empty for all.
    models: String,
    /// Percent. `None`: the provider names the limit and not its use.
    used: Option<f64>,
    resets_at: Option<i64>,
}

/// What an account may spend past its limits.
#[derive(Clone, Debug, PartialEq)]
struct Credits {
    /// What the account holds.
    left: String,
    /// How much of a month's limit is spent, and the limit. An account that holds nothing can have one, too.
    month: Option<(String, String)>,
    /// Requests go on with them once a limit is reached.
    on: bool,
}

/// What one provider reports for the account in use.
#[derive(Clone, Debug, PartialEq)]
struct Limits {
    id: String,
    provider: String,
    windows: Vec<Window>,
    /// What is left to spend, of a provider that is paid by use.
    remaining_usd: Option<f64>,
    credits: Option<Credits>,
    updated_at: Option<i64>,
}

/// Epoch milliseconds: some providers give seconds.
fn moment(value: &Value) -> Option<i64> {
    let at = value.as_f64().filter(|at| *at > 0.0)?;
    Some(if at < 1e12 { at * 1000.0 } else { at } as i64)
}

impl Window {
    fn read(value: &Value) -> Window {
        let text = |key: &str| value[key].as_str().unwrap_or_default().trim().to_owned();
        Window { label: text("label"), models: text("group"), used: value["usedPct"].as_f64(), resets_at: moment(&value["resetAt"]) }
    }

    /// How long the limit runs, and the models it is for when it is not for all of the provider's.
    fn name(&self, strings: &Strings) -> String {
        // A limit for some models may carry them in its label: `7D Fable`.
        let (span, named) = self.label.split_once(' ').filter(|(span, _)| span.starts_with(|c: char| c.is_ascii_digit())).unwrap_or((&self.label, ""));
        let label = span.to_ascii_lowercase();
        let count = |unit: char| label.strip_suffix(unit).and_then(|count| count.parse::<u64>().ok());
        let hours = match label.as_str() {
            "w" | "wk" | "week" | "weekly" => Some(7 * 24),
            _ => count('h').or_else(|| count('d').map(|days| days * 24)),
        };
        let span = hours.map_or_else(|| span.to_owned(), |hours| elapsed(strings, hours * 3_600_000));
        [span, named.to_owned(), self.models.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
    }

    /// When it starts anew: whole minutes, or whole hours from a day on.
    fn resets(&self, strings: &Strings, now: i64) -> Option<String> {
        let left = self.resets_at? - now;
        if left <= 0 {
            return Some(strings.t("Reset due").into_owned());
        }
        let step = if left >= DAY { 60 * MINUTE } else { MINUTE };
        let time = elapsed(strings, ((left + step - 1) / step * step).unsigned_abs());
        Some(strings.t_with("Resets in {{time}}", &[("time", Arg::Str(&time))]))
    }
}

impl Credits {
    /// What is left is a whole count, or money, or a dash when the provider does not say. Credits that are allowed are read
    /// even when the provider names none, so that they can be disallowed.
    fn read(row: &Value, strings: &Strings) -> Option<Credits> {
        let credits = &row["credits"];
        let on = row["useCredits"] == true;
        let sum = |amount: f64| money(amount, credits["currency"].as_str());
        let left = match credits["balance"].as_f64() {
            _ if credits["unlimited"] == true => strings.t("Unlimited").into_owned(),
            Some(left) if credits["unit"] == "usd" => sum(left),
            Some(left) => grouped(left.max(0.0).round() as u64),
            None => "—".to_owned(),
        };
        let month = credits["spent"].as_f64().zip(credits["monthlyLimit"].as_f64()).map(|(spent, limit)| (sum(spent), sum(limit)));
        (on || credits.is_object()).then_some(Credits { left, month, on })
    }

    fn about(&self, strings: &Strings) -> String {
        let left = [("left", Arg::Str(self.left.as_str()))];
        let left = strings.t_with("Once a limit is reached, requests go on with your credits. Left: {{left}}", &left);
        let month = self.month.as_ref().map(|(spent, limit)| {
            let of = [("spent", Arg::Str(spent.as_str())), ("limit", Arg::Str(limit.as_str()))];
            strings.t_with("Spent this month: {{spent}} of {{limit}}", &of)
        });
        [Some(left), month].into_iter().flatten().collect::<Vec<_>>().join("\n")
    }
}

/// An amount of money, in dollars when nobody says otherwise.
fn money(amount: f64, currency: Option<&str>) -> String {
    match currency {
        None | Some("USD") => format!("${amount:.2}"),
        Some(currency) => format!("{amount:.2} {currency}"),
    }
}

/// A count with a comma between the thousands.
pub fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let parts: Vec<&str> = digits.as_bytes().rchunks(3).rev().filter_map(|part| std::str::from_utf8(part).ok()).collect();
    parts.join(",")
}

impl Limits {
    /// A provider that the person has signed in to or given a key, when it reports anything.
    fn read(row: &Value, strings: &Strings) -> Option<Limits> {
        if row["authenticated"] != true {
            return None;
        }
        let windows: Vec<Window> = row["windows"].as_array().into_iter().flatten().map(Window::read).collect();
        let credits = Credits::read(row, strings);
        // With credits, that is what they come to, and they say it.
        let remaining_usd = row["remainingUsd"].as_f64().filter(|_| credits.is_none());
        let reports = !windows.is_empty() || remaining_usd.is_some() || credits.is_some();
        let id = row["id"].as_str()?.to_owned();
        let provider = provider_label(&id, row);
        reports.then(|| Limits { id, provider, windows, remaining_usd, credits, updated_at: moment(&row["updatedAt"]) })
    }
}

fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

pub struct UsagePanel {
    core: Option<Core>,
    /// `None` until the core has answered.
    limits: Option<Vec<Limits>>,
    /// A question is on its way.
    asking: bool,
    error: Option<SharedString>,
    not_saved: Option<SharedString>,
    /// Draws the times anew.
    _tick: Task<()>,
}

impl UsagePanel {
    pub fn new(core: Option<Core>, cx: &mut Context<Self>) -> Self {
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        let mut panel = UsagePanel { core: None, limits: None, asking: false, error: None, not_saved: None, _tick: tick };
        panel.set_core(core, cx);
        panel
    }

    pub fn set_core(&mut self, core: Option<Core>, cx: &mut Context<Self>) {
        (self.core, self.limits, self.asking) = (core, None, false);
        self.ask(false, cx);
    }

    /// Asks for the limits. `anew`: the providers are asked whatever the core remembers.
    pub fn ask(&mut self, anew: bool, cx: &mut Context<Self>) {
        cx.notify();
        let Some(core) = self.core.clone().filter(|_| !self.asking) else { return };
        let asked = core.spawn(Core::usage(core.client.clone(), anew));
        (self.asking, self.error) = (true, None);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            let _ = this.update(cx, |panel, cx| {
                panel.asking = false;
                match answer {
                    Some(Ok(answer)) => {
                        let strings = &cx.global::<I18n>().0;
                        panel.limits = Some(answer["rows"].as_array().into_iter().flatten().filter_map(|row| Limits::read(row, strings)).collect());
                    }
                    Some(Err(error)) => {
                        log::warn!("reading the usage: {error}");
                        panel.error = Some(error_text(&error).into());
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets requests to `provider` go on with credits, or not. The page shows it at once, and takes it back when the core refuses.
    fn use_credits(&mut self, provider: String, on: bool, cx: &mut Context<Self>) {
        let Some(core) = self.core.clone() else { return };
        let setting = core.spawn(Core::use_credits(core.client.clone(), provider.clone(), on));
        self.show_credits(&provider, on);
        self.not_saved = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            if let Some(Err(error)) = setting.await {
                log::warn!("the use of credits: {error}");
                let _ = this.update(cx, |panel, cx| {
                    panel.show_credits(&provider, !on);
                    panel.not_saved = Some(error_text(&error).into());
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn show_credits(&mut self, provider: &str, on: bool) {
        for limits in self.limits.iter_mut().flatten().filter(|limits| limits.id == provider) {
            if let Some(credits) = &mut limits.credits {
                credits.on = on;
            }
        }
    }

    fn window(window: &Window, now: i64, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
        let strings = &cx.global::<I18n>().0;
        let used = window.used.map(|used| used.clamp(0.0, 100.0));
        let ink = match used {
            Some(used) if used >= 90.0 => app.danger,
            Some(used) if used >= 70.0 => app.warning,
            _ => app.accent_bg,
        };
        let share = used.map_or_else(|| "—".to_owned(), |used| format!("{}%", used.round()));
        h_flex()
            .w_full()
            .py(px(12.))
            .gap(px(16.))
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(div().w(px(120.)).flex_none().truncate().text_color(app.text).child(window.name(strings)))
            .child(
                div()
                    .flex_1()
                    .h(px(6.))
                    .rounded_full()
                    .bg(app.pressed)
                    .child(div().h_full().rounded_full().bg(ink).w(relative(used.unwrap_or_default() as f32 / 100.))),
            )
            .child(div().w(px(44.)).flex_none().text_right().text_color(app.text).font_weight(fonts::LABEL).child(share))
            .child(div().w(px(168.)).flex_none().text_right().text_size(app.font_meta).text_color(app.text_muted).children(window.resets(strings, now)))
            .into_any_element()
    }

    fn provider(limits: &Limits, now: i64, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let credits = limits.credits.as_ref().map(|credits| {
            let provider = limits.id.clone();
            let switch = Switch::new(SharedString::from(format!("credits-{provider}")))
                .checked(credits.on)
                .on_click(cx.listener(move |this, on: &bool, _, cx| this.use_credits(provider.clone(), *on, cx)));
            let about = credits.about(&cx.global::<I18n>().0);
            widgets::setting(t(cx, "Use credits"), Some(about.into()), switch, true, app)
        });
        let strings = &cx.global::<I18n>().0;
        let count = limits.windows.len();
        let mut rows: Vec<AnyElement> = limits
            .windows
            .iter()
            .enumerate()
            .map(|(at, window)| Self::window(window, now, at + 1 == count && limits.remaining_usd.is_none() && credits.is_none(), app, cx))
            .collect();
        if let Some(remaining) = limits.remaining_usd {
            let remaining = div().text_size(app.font_ui).text_color(app.text).font_weight(fonts::LABEL).child(format!("${remaining:.2}"));
            rows.push(widgets::setting(t(cx, "Remaining"), None, remaining, credits.is_none(), app));
        }
        rows.extend(credits);
        let updated = limits.updated_at.map(|at| {
            let time = elapsed(strings, ((now - at).max(0) / MINUTE * MINUTE).unsigned_abs().max(MINUTE.unsigned_abs()));
            widgets::muted(t_with(cx, "updated {{time}} ago", &[("time", Arg::Str(&time))]), app).into_any_element()
        });
        widgets::group(limits.provider.clone(), updated, rows, app)
    }
}

impl Render for UsagePanel {
    fn render(&mut self, _window: &mut gpui_kit::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let ready = self.core.is_some() && !self.asking;
        let refresh = widgets::action("refresh-usage", t(cx, if self.asking { "Refreshing…" } else { "Refresh usage" }), Look::Plain, ready, &app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.ask(true, cx))));
        let page = v_flex().w_full().gap(px(24.)).child(h_flex().w_full().justify_end().child(refresh));
        let page = page.children(self.error.clone().map(|detail| widgets::error_notice(t(cx, "Couldn't load usage."), Some(detail), &app)));
        let page = page.children(self.not_saved.clone().map(|detail| widgets::error_notice(t(cx, "The setting could not be saved."), Some(detail), &app)));
        match &self.limits {
            Some(limits) if !limits.is_empty() => {
                let now = now();
                page.children(limits.iter().map(|limits| Self::provider(limits, now, &app, cx)).collect::<Vec<_>>())
            }
            Some(_) => page.child(widgets::muted(t(cx, "No usage limits to show"), &app)),
            None if self.asking => page.child(widgets::muted(t(cx, "Loading usage…"), &app)),
            None => page,
        }
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::{Credits, DAY, Limits, MINUTE, Window, grouped, moment};
    use crate::settings::Category;

    #[test]
    fn a_provider_that_reports_nothing_is_not_listed() {
        let row = |fields: serde_json::Value| {
            let mut row = json!({ "id": "openai-oauth", "label": "OpenAI OAuth", "authenticated": true, "windows": [], "remainingUsd": null, "updatedAt": 1_790_000_000 });
            row.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
            Limits::read(&row, &Strings::new(Locale::Ko))
        };
        assert_eq!(row(json!({})), None);
        assert_eq!(row(json!({ "authenticated": false, "remainingUsd": 3.0 })), None);
        let paid = row(json!({ "remainingUsd": 3.0 })).unwrap();
        assert_eq!((paid.provider.as_str(), paid.remaining_usd, paid.updated_at), ("OpenAI OAuth", Some(3.0), Some(1_790_000_000_000)));
        assert_eq!(row(json!({ "credits": null, "useCredits": false })), None);
        assert_eq!(row(json!({ "credits": null, "useCredits": true })).unwrap().credits, Some(Credits { left: "—".into(), month: None, on: true }));
        let left =
            |balance: serde_json::Value| row(json!({ "credits": balance, "useCredits": true })).and_then(|limits| limits.credits).map(|credits| credits.left);
        assert_eq!(left(json!({ "unit": "credits", "balance": 8937.64 })).as_deref(), Some("8,938"));
        assert_eq!(left(json!({ "unit": "usd", "balance": 12.5, "monthlyLimit": 50 })).as_deref(), Some("$12.50"));
        assert_eq!(left(json!({ "unlimited": true })).as_deref(), Some("무제한"));
        assert_eq!(left(json!({ "unit": "credits", "balance": null })).as_deref(), Some("—"));
        assert_eq!([0, 999, 1_000, 1_234_567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
        let kept = row(json!({ "credits": { "balance": 1 } })).unwrap();
        assert_eq!(kept.credits, Some(Credits { left: "1".into(), month: None, on: false }), "not unless the person says so");
        let limited =
            row(json!({ "windows": [{ "label": "5h", "usedPct": 41.6, "resetAt": 1_790_000_000_000_i64 }, { "label": "weekly", "group": "Opus" }] })).unwrap();
        assert_eq!((limited.windows[0].used, limited.windows[0].resets_at), (Some(41.6), Some(1_790_000_000_000)));
        assert_eq!((limited.windows[1].used, limited.windows[1].resets_at), (None, None));
        let ko = Strings::new(Locale::Ko);
        assert_eq!(limited.windows.iter().map(|window| window.name(&ko)).collect::<Vec<_>>(), ["5시간", "7일 · Opus"]);
        let named = |label: &str| Window { label: label.into(), models: String::new(), used: None, resets_at: None }.name(&ko);
        assert_eq!(["7D", "24H", "MONTH", "FLSH"].map(named), ["7일", "1일", "MONTH", "FLSH"]);
        assert_eq!(["7D Fable", "7D Claude code", "GEMINI PRO"].map(named), ["7일 · Fable", "7일 · Claude code", "GEMINI PRO"]);
    }

    /// Anthropic's account may have a limit of 150 dollars a month past its plan and hold nothing.
    #[test]
    fn a_monthly_limit_is_not_told_as_what_is_left() {
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        let row = |credits: serde_json::Value, strings: &Strings| {
            let row = json!({ "id": "anthropic-oauth", "authenticated": true, "windows": [], "remainingUsd": credits["balance"], "credits": credits });
            let limits = Limits::read(&row, strings).unwrap();
            assert_eq!(limits.remaining_usd, None, "the credits say it");
            limits.credits.unwrap().about(strings)
        };
        let nothing = json!({ "unit": "usd", "balance": 0, "monthlyLimit": 150, "spent": 0, "currency": "USD" });
        let about = row(nothing.clone(), &en);
        assert!(about.ends_with("Left: $0.00\nSpent this month: $0.00 of $150.00"), "{about}");
        assert_ne!(row(nothing, &ko).lines().last(), about.lines().last());
        let unknown = row(json!({ "unit": "usd", "balance": null, "monthlyLimit": 150, "spent": 2.5, "currency": "EUR" }), &en);
        assert!(unknown.ends_with("Left: —\nSpent this month: 2.50 EUR of 150.00 EUR"), "{unknown}");
        assert_eq!(row(json!({ "unit": "usd", "balance": 5 }), &en).lines().count(), 1);
    }

    #[test]
    fn a_limit_says_when_it_starts_anew() {
        let ko = Strings::new(Locale::Ko);
        let resets = |left: i64| Window { label: "5H".into(), models: String::new(), used: None, resets_at: Some(1_000 + left) }.resets(&ko, 1_000).unwrap();
        assert_eq!(resets(-1), "초기화 예정");
        assert_eq!(resets(10 * MINUTE - 5_000), resets(10 * MINUTE), "a begun minute counts");
        assert_eq!(resets(DAY + MINUTE), resets(DAY + 60 * MINUTE), "from a day on, hours");
        assert_ne!(resets(DAY), resets(DAY - MINUTE));
        assert_eq!(moment(&json!(0)), None);
    }

    #[test]
    fn the_page_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in [
            Category::Usage.label(),
            "Refresh usage",
            "Refreshing…",
            "Loading usage…",
            "Couldn't load usage.",
            "No usage limits to show",
            "Remaining",
            "Use credits",
            "Unlimited",
            "Once a limit is reached, requests go on with your credits. Left: {{left}}",
            "Spent this month: {{spent}} of {{limit}}",
            "updated {{time}} ago",
        ] {
            assert_ne!(ko.t(text), text);
        }
    }
}
