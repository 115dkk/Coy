//! What is left at the provider that the conversation runs on, in the popover of the composer's context button: of each limit that a request
//! to the model counts for, of the credits, or of the balance of a key. The page Usage says how much is used of everything; here
//! somebody wants to know how far they can go on. A provider that tells nothing has no line. The numbers are the program's one answer
//! (`limits.rs`), and the times are drawn anew only while the popover is open.

use std::time::Duration;

use coy_i18n::{Arg, Strings};
use coy_presentation::limits::{Holds, Left, Limits};
use coy_presentation::models::is_local;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::fonts;
use crate::limits::{self, Ask, Quotas};
use crate::strings::{I18n, now_ms, t};
use crate::theme::AppTheme;
use crate::widgets;

/// How often the times are drawn anew.
const TICK: Duration = Duration::from_secs(20);

/// Whether the person has signed in to the provider with an account that has a plan. Others are paid by use, or run on this computer.
pub fn has_plan(provider: &str) -> bool {
    provider.ends_with("-oauth") || provider.starts_with("acp-")
}

/// A line of the popover.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    /// Over the limits.
    Heading,
    Limit {
        name: String,
        /// Percent.
        left: i64,
        said: String,
        resets: Option<String>,
    },
    /// Its key in the catalogs, and how much.
    Amount(&'static str, String),
}

fn left_of(strings: &Strings, amount: &str) -> String {
    strings.t_with("{{left}} left", &[("left", Arg::Str(amount))])
}

fn lines(strings: &Strings, provider: &str, left: &Left, now: i64) -> Vec<Line> {
    let limits = left.limits.iter().map(|(limit, left)| Line::Limit {
        name: limits::name(limit, strings),
        left: *left,
        said: left_of(strings, &format!("{left}%")),
        resets: limits::resets(limit, strings, now),
    });
    let credits = left.credits.map(|holds| {
        let amount = limits::holds(holds, left.currency, strings);
        Line::Amount("Credits", if holds == Holds::Unlimited { amount } else { left_of(strings, &amount) })
    });
    // What a plan still has in money is no balance that somebody has paid in.
    let balance = left.balance.map(|usd| Line::Amount(if has_plan(provider) { "Remaining" } else { "Balance" }, limits::money(usd, None)));
    let heading = (!left.limits.is_empty()).then_some(Line::Heading);
    heading.into_iter().chain(limits).chain(balance).chain(credits).collect()
}

/// What the button's tooltip says of limits that are nearly used up. One whose time has come has started anew by now.
fn warning(strings: &Strings, left: &Left, now: i64) -> Option<String> {
    let near = left.nearly_used_up().filter(|(limit, _)| limit.resets_at.is_none_or(|at| at > now));
    let near: Vec<String> = near.map(|(limit, left)| format!("{} ({})", limits::name(limit, strings), left_of(strings, &format!("{left}%")))).collect();
    (!near.is_empty()).then(|| strings.t_with("Nearly used up: {{limits}}", &[("limits", Arg::Str(&near.join(", ")))]))
}

pub struct PlanLine {
    quotas: Entity<Quotas>,
    provider: String,
    model: String,
    ticking: Option<Task<()>>,
    _changes: Subscription,
}

impl PlanLine {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let quotas = Quotas::shared(cx);
        let changes = cx.observe(&quotas, |_, _, cx| cx.notify());
        PlanLine { quotas, provider: String::new(), model: String::new(), ticking: None, _changes: changes }
    }

    /// The route that the conversation runs on now, which after a failure is the one that took its place.
    pub fn set(&mut self, provider: Option<&str>, model: &str, cx: &mut Context<Self>) {
        let provider = provider.unwrap_or_default();
        if self.provider != provider || self.model != model {
            (self.provider, self.model) = (provider.to_owned(), model.to_owned());
            cx.notify();
        }
    }

    pub fn open(&mut self, cx: &mut Context<Self>) {
        // An endpoint of the person's own, and what runs here, have no limits to ask for.
        if !self.provider.is_empty() && !self.provider.starts_with("custom-") && !is_local(&self.provider) {
            self.quotas.update(cx, |quotas, cx| quotas.look(&self.provider, now_ms(), cx));
        }
        self.ticking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        }));
    }

    /// The popover is closed, and nothing is drawn any more.
    pub fn close(&mut self) {
        self.ticking = None;
    }

    fn limits<'a>(&self, cx: &'a App) -> Option<&'a Limits> {
        self.quotas.read(cx).of(&self.provider)
    }

    /// Whether the first answer is still on its way, for a provider that will have one.
    fn waits(&self, cx: &App) -> bool {
        let quotas = self.quotas.read(cx);
        has_plan(&self.provider) && quotas.known().is_none() && quotas.is_asking()
    }

    /// Whether there is anything to show.
    pub fn is_shown(&self, cx: &App) -> bool {
        self.waits(cx) || self.limits(cx).is_some_and(|limits| !limits.left(&self.model).is_empty())
    }

    pub fn warning(&self, cx: &App) -> Option<SharedString> {
        warning(&cx.global::<I18n>().0, &self.limits(cx)?.left(&self.model), now_ms()).map(SharedString::from)
    }

    /// The button that has the provider asked, behind the first line's name.
    fn refresh(&self, app: &AppTheme, cx: &mut Context<Self>) -> Stateful<Div> {
        let (label, asking, ring) = (t(cx, "Refresh usage"), self.quotas.read(cx).is_asking(), app.border_strong);
        let ask = cx.listener(|this, _, _, cx| {
            let ask = Ask::Anew(Some(this.provider.clone()));
            this.quotas.update(cx, |quotas, cx| quotas.ask(ask, cx));
        });
        div()
            .id("refresh-limits")
            .size(px(20.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(app.radius_md)
            .border_1()
            .border_color(transparent_black())
            .child(Icon::new(gpui_kit::assets::IconName::RotateCw).size(px(12.)).text_color(app.icon_muted))
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .map(|button| {
                if asking {
                    return button.opacity(0.4);
                }
                button.tab_index(0).focus_visible(move |style| style.border_color(ring)).cursor_pointer().hover(|style| style.bg(app.hover)).on_click(ask)
            })
    }
}

impl Render for PlanLine {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = AppTheme::global(cx).clone();
        let list = v_flex().w_full().gap(px(8.));
        if self.waits(cx) {
            // As high as two limits, which most plans have.
            return list.h(px(126.)).child(widgets::muted(t(cx, "Loading usage…"), &app));
        }
        let now = now_ms();
        let strings = cx.global::<I18n>().0;
        let Some(limits) = self.limits(cx) else { return list };
        let age = limits.updated_at.filter(|at| !limits::is_recent(*at, now)).map(|at| limits::updated(at, &strings, now));
        let lines = lines(&strings, &self.provider, &limits.left(&self.model), now);
        let mut about = Some((self.refresh(&app, cx), age));
        list.children(lines.into_iter().map(|line| {
            let row = h_flex().w_full().justify_between().gap(px(12.)).text_size(app.font_ui).line_height(app.line_ui);
            let label = |words: SharedString| div().flex_none().font_weight(fonts::LABEL).text_color(app.text).child(words);
            let muted = |words: String| div().min_w_0().truncate().text_size(app.font_meta).text_color(app.text_muted).child(words);
            // The first line says how old the answer is, and has the button for a new one.
            let (refresh, age) = about.take().unzip();
            match line {
                Line::Heading => {
                    row.child(h_flex().gap(px(4.)).child(label(t(cx, "Usage limits"))).children(refresh)).children(age.flatten().map(muted)).into_any_element()
                }
                Line::Amount(name, amount) => {
                    let name = h_flex().gap(px(4.)).child(label(t(cx, name))).children(refresh);
                    let amount = div().flex_none().text_color(app.text).child(amount);
                    row.child(name).child(h_flex().min_w_0().gap(px(8.)).children(age.flatten().map(muted)).child(amount)).into_any_element()
                }
                Line::Limit { name, left, said, resets } => {
                    let ink = limits::ink((100 - left) as f64, &app);
                    let first =
                        row.child(div().min_w_0().truncate().text_color(app.text_soft).child(name)).child(div().flex_none().text_color(app.text).child(said));
                    let bar = widgets::bar(left as f64, px(3.), ink, app.border_muted);
                    v_flex().w_full().gap(px(3.)).child(first).child(bar).children(resets.map(|resets| widgets::muted(resets, &app))).into_any_element()
                }
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI has a `test` of its own.
    use coy_i18n::{Locale, Strings};
    use coy_presentation::limits::Limits;
    use serde_json::{Value, json};

    use super::{Line, has_plan, lines, warning};
    use crate::limits::MINUTE;
    use crate::strings::tests::untranslated;

    const NOW: i64 = 1_798_000_320_000;

    /// What the popover shows for a row of the dashboard and the model in use.
    fn told(row: Value, model: &str) -> Vec<String> {
        let Some(limits) = Limits::read(&row) else { return Vec::new() };
        let said = |line: Line| match line {
            Line::Heading => "Usage limits".to_owned(),
            Line::Limit { name, said, resets, .. } => format!("{name}: {said}, {}", resets.unwrap_or_default()),
            Line::Amount(name, amount) => format!("{name}: {amount}"),
        };
        lines(&Strings::new(Locale::En), &limits.id, &limits.left(model), NOW).into_iter().map(said).collect()
    }

    fn plan() -> Value {
        json!({
            "id": "anthropic-oauth", "authenticated": true, "remainingUsd": 12.5, "useCredits": false, "updatedAt": NOW,
            "credits": { "unit": "usd", "balance": 12.5, "monthlyLimit": 150, "spent": 0, "currency": "USD" },
            "windows": [
                { "label": "5H", "usedPct": 38, "resetAt": NOW + 134 * MINUTE },
                { "label": "7D", "usedPct": 55.4, "resetAt": NOW + 76 * 60 * MINUTE },
                { "label": "7D Opus", "usedPct": 99, "resetAt": NOW + 76 * 60 * MINUTE },
                { "label": "7D Fable", "usedPct": 93, "resetAt": NOW + 76 * 60 * MINUTE },
                { "label": "EXTRA", "usedPct": 0, "limitUsd": 150 },
            ],
        })
    }

    #[test]
    fn a_plan_says_what_is_left_of_the_models_own_limits_and_of_the_credits() {
        assert_eq!(
            told(plan(), "claude-fable-5-2"),
            ["Usage limits", "5h: 62% left, Resets in 2h 14m", "7d: 45% left, Resets in 3d 4h", "7d · Fable: 7% left, Resets in 3d 4h", "Credits: $12.50 left",]
        );
        assert_eq!(told(plan(), "claude-haiku-5-5").len(), 4, "another family's limits are not told");
    }

    #[test]
    fn a_key_says_its_balance_and_whoever_tells_nothing_has_no_line() {
        let key = |fields: Value| {
            let mut row = json!({ "id": "deepseek", "authenticated": true, "windows": [], "remainingUsd": null });
            row.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
            told(row, "deepseek-v4")
        };
        assert_eq!(key(json!({ "remainingUsd": 12.345 })), ["Balance: $12.35"]);
        for nothing in [json!({}), json!({ "usedUsd": 3.0 }), json!({ "authenticated": false, "remainingUsd": 1.0 })] {
            assert_eq!(key(nothing), [] as [String; 0]);
        }
        assert_eq!(key(json!({ "id": "cursor-oauth", "remainingUsd": 4.0 })), ["Remaining: $4.00"], "a plan's own allowance");
        assert_eq!(key(json!({ "id": "openai-oauth", "credits": { "unlimited": true } })), ["Credits: Unlimited"]);
        assert_eq!(["anthropic-oauth", "acp-antigravity", "anthropic", "mixdog-local"].map(has_plan), [true, true, false, false]);
    }

    #[test]
    fn the_button_warns_of_a_limit_of_this_model_that_is_nearly_used_up() {
        let said = |row: Value, model: &str, now: i64| warning(&Strings::new(Locale::En), &Limits::read(&row).unwrap().left(model), now);
        assert_eq!(said(plan(), "claude-fable-5-2", NOW).as_deref(), Some("Nearly used up: 7d · Fable (7% left)"));
        assert_eq!(said(plan(), "claude-haiku-5-5", NOW), None);
        assert_eq!(said(plan(), "claude-fable-5-2", NOW + 77 * 60 * MINUTE), None, "it has started anew since");
    }

    /// What is chosen by what it stands for, which the test of the catalogs does not see.
    #[test]
    fn its_words_are_in_the_catalogs() {
        assert_eq!(untranslated(["Credits", "Remaining", "Balance", "Usage limits", "{{left}} left", "Nearly used up: {{limits}}"]), [] as [String; 0]);
    }
}
