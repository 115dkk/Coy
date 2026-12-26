//! Settings, Usage, the first tab: how much of each subscription's limits is used and when they start anew (SidebarUsage.tsx,
//! usage-window-text.ts), as the providers report it to the core (`limits.rs`). A provider that sells credits has the switch that lets
//! requests go on with them; until it is on, the core sends none past a spent limit.

use std::time::Duration;

use coy_i18n::{Arg, Strings};
use coy_presentation::limits::{Credits, Limit, Limits};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::fonts;
use crate::limits::{self, Ask, Quotas, money};
use crate::strings::{I18n, now_ms, t};
use crate::theme::AppTheme;
use crate::widgets::{self, Look, fact};

/// What an account can go on with once a limit is reached, or a dash when the provider does not say.
fn about(credits: &Credits, strings: &Strings) -> String {
    let currency = credits.currency.as_deref();
    let left = credits.left.map_or_else(|| "—".to_owned(), |left| limits::holds(left, currency, strings));
    let left = strings.t_with("Once a limit is reached, requests go on with your credits. Left: {{left}}", &[("left", Arg::Str(&left))]);
    let month = credits.month.map(|(spent, limit)| {
        let (spent, limit) = (money(spent, currency), money(limit, currency));
        strings.t_with("Spent this month: {{spent}} of {{limit}}", &[("spent", Arg::Str(&spent)), ("limit", Arg::Str(&limit))])
    });
    [Some(left), month].into_iter().flatten().collect::<Vec<_>>().join("\n")
}

pub struct UsagePanel {
    quotas: Entity<Quotas>,
    /// Draws the times anew.
    _tick: Task<()>,
    _changes: Subscription,
}

impl UsagePanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        let quotas = Quotas::shared(cx);
        let changes = cx.observe(&quotas, |_, _, cx| cx.notify());
        let mut panel = UsagePanel { quotas, _tick: tick, _changes: changes };
        panel.shown(cx);
        panel
    }

    /// The page comes on the screen, or has another core behind it.
    pub fn shown(&mut self, cx: &mut Context<Self>) {
        self.quotas.update(cx, |quotas, cx| quotas.ask(Ask::Known, cx));
    }

    /// The button that asks the providers anew, for the end of the line with the tabs.
    pub fn refresh(&mut self, app: &AppTheme, cx: &mut Context<Self>) -> AnyElement {
        let quotas = self.quotas.read(cx);
        let (asking, ready) = (quotas.is_asking(), quotas.is_connected() && !quotas.is_asking());
        widgets::action("refresh-usage", t(cx, if asking { "Refreshing…" } else { "Refresh usage" }), Look::Plain, ready, app)
            .when(ready, |button| button.on_click(cx.listener(|this, _, _, cx| this.quotas.update(cx, |quotas, cx| quotas.ask(Ask::Anew(None), cx)))))
            .into_any_element()
    }

    fn limit(limit: &Limit, now: i64, last: bool, app: &AppTheme, cx: &App) -> AnyElement {
        let strings = &cx.global::<I18n>().0;
        let used = limit.used.map(|used| used.clamp(0.0, 100.0));
        let ink = limits::ink(used.unwrap_or_default(), app);
        let share = used.map_or_else(|| "—".to_owned(), |used| format!("{}%", used.round()));
        h_flex()
            .w_full()
            .py(px(12.))
            .gap(px(16.))
            .text_size(app.font_ui)
            .line_height(app.line_ui)
            .when(!last, |row| row.border_b_1().border_color(app.border_muted))
            .child(widgets::facts(limits::name(limit, strings).into_iter().map(fact)).w(px(120.)).flex_none().text_color(app.text))
            .child(div().flex_1().child(widgets::bar(used.unwrap_or_default(), px(6.), ink, app.pressed)))
            .child(div().w(px(44.)).flex_none().text_right().text_color(app.text).font_weight(fonts::LABEL).child(share))
            .child(div().w(px(168.)).flex_none().text_right().text_size(app.font_meta).text_color(app.text_muted).children(limits::resets(limit, strings, now)))
            .into_any_element()
    }

    fn provider(limits: &Limits, now: i64, app: &AppTheme, cx: &mut Context<Self>) -> Div {
        let credits = limits.credits.as_ref().map(|credits| {
            let provider = limits.id.clone();
            let switch =
                Switch::new(SharedString::from(format!("credits-{provider}"))).checked(credits.on).on_click(cx.listener(move |this, on: &bool, _, cx| {
                    this.quotas.update(cx, |quotas, cx| quotas.use_credits(provider.clone(), *on, cx));
                }));
            let about = about(credits, &cx.global::<I18n>().0);
            widgets::setting(t(cx, "Use credits"), Some(about.into()), switch, true, app)
        });
        let count = limits.limits.len();
        let mut rows: Vec<AnyElement> = limits
            .limits
            .iter()
            .enumerate()
            .map(|(at, limit)| Self::limit(limit, now, at + 1 == count && limits.remaining_usd.is_none() && credits.is_none(), app, cx))
            .collect();
        if let Some(remaining) = limits.remaining_usd {
            let remaining = div().text_size(app.font_ui).text_color(app.text).font_weight(fonts::LABEL).child(money(remaining, None));
            rows.push(widgets::setting(t(cx, "Remaining"), None, remaining, credits.is_none(), app));
        }
        rows.extend(credits);
        let updated = limits.updated_at.map(|at| widgets::muted(limits::updated(at, &cx.global::<I18n>().0, now), app).into_any_element());
        widgets::group(limits.provider.clone(), updated, rows, app)
    }
}

impl Render for UsagePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let quotas = self.quotas.read(cx);
        let (known, asking) = (quotas.known().map(<[Limits]>::to_vec), quotas.is_asking());
        let (error, not_saved) = (quotas.error(), quotas.not_saved());
        let page = v_flex().w_full().gap(px(24.));
        let page = page.children(error.map(|detail| widgets::error_notice(t(cx, "Couldn't load usage."), Some(detail), &app)));
        let page = page.children(not_saved.map(|detail| widgets::error_notice(t(cx, "The setting could not be saved."), Some(detail), &app)));
        match &known {
            Some(known) if !known.is_empty() => {
                let now = now_ms();
                page.children(known.iter().map(|limits| Self::provider(limits, now, &app, cx)).collect::<Vec<_>>())
            }
            // What the core sent by itself may have been put together before the person signed in.
            _ if asking => page.child(widgets::muted(t(cx, "Loading usage…"), &app)),
            Some(_) => page.child(widgets::muted(t(cx, "No usage limits to show"), &app)),
            None => page,
        }
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use coy_presentation::limits::Limits;
    use serde_json::json;

    use super::about;
    use crate::settings::Category;

    /// Anthropic's account may have a limit of 150 dollars a month past its plan and hold nothing.
    #[test]
    fn a_monthly_limit_is_not_told_as_what_is_left() {
        let (en, ko) = (Strings::new(Locale::En), Strings::new(Locale::Ko));
        let row = |credits: serde_json::Value, strings: &Strings| {
            let row = json!({ "id": "anthropic-oauth", "authenticated": true, "windows": [], "remainingUsd": credits["balance"], "credits": credits });
            let limits = Limits::read(&row).unwrap();
            assert_eq!(limits.remaining_usd, None, "the credits say it");
            about(&limits.credits.unwrap(), strings)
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
