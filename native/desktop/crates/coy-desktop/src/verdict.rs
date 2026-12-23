//! Why auto mode did not let a call run (ADR 0021): the band under the head of the call's card. The judge wrote the main
//! reason, the details and the rule; what the person can do about it is Coy's to say, in their language.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
use mixdog_protocol::{AutoModeDecision, AutoModeVerdict};

use crate::fonts;
use crate::strings::t;
use crate::theme::AppTheme;

/// What follows from the decision, for the person.
fn next(decision: AutoModeDecision) -> &'static str {
    match decision {
        AutoModeDecision::SoftDeny => "Ask for this in the conversation if you want it to run.",
        AutoModeDecision::HardDeny => "Your rules always block this, even when you ask for it.",
        AutoModeDecision::Unavailable => "The judge gave no verdict, and your settings block such calls.",
    }
}

pub fn band(verdict: &AutoModeVerdict, app: &AppTheme, cx: &App) -> Div {
    let ink = if verdict.decision == AutoModeDecision::HardDeny { app.danger } else { app.warning };
    let line = |text: SharedString| div().text_size(app.font_ui).line_height(app.line_ui).child(text);
    let reason = verdict.reason.clone().or_else(|| verdict.failure.clone()).map(SharedString::from);
    let rule = verdict.rule.clone().map(|rule| {
        h_flex()
            .items_start()
            .gap(px(8.))
            .text_size(app.font_meta)
            .line_height(app.line_meta)
            .child(div().flex_none().text_color(app.text_muted).child(t(cx, "Rule")))
            .child(div().min_w_0().text_color(app.text_soft).child(rule))
    });
    h_flex()
        .w_full()
        .items_start()
        .gap(px(8.))
        .px(px(12.))
        .py(px(10.))
        .border_t_1()
        .border_color(app.border_muted)
        .child(Icon::new(IconName::ShieldCheck).size(px(14.)).mt(px(3.)).flex_none().text_color(ink))
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap(px(6.))
                .child(
                    v_flex()
                        .child(line(t(cx, "Auto mode did not run this")).font_weight(fonts::TITLE).text_color(app.text))
                        .children(reason.map(|reason| line(reason).text_color(app.text))),
                )
                .children(verdict.details.clone().map(|details| line(details.into()).text_color(app.text_muted)))
                .children(rule)
                .child(div().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(t(cx, next(verdict.decision)))),
        )
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_protocol::AutoModeDecision;

    use super::next;

    #[test]
    fn each_decision_says_what_follows_from_it() {
        let ko = Strings::new(Locale::Ko);
        let decisions = [AutoModeDecision::SoftDeny, AutoModeDecision::HardDeny, AutoModeDecision::Unavailable];
        for text in decisions.map(next).into_iter().chain(["Auto mode did not run this", "Rule"]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
