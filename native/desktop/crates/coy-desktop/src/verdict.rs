//! Why auto mode did not let a call run (ADR 0021): the band under the head of the call's card. The judge wrote the main
//! reason, the details and the rule; what the person can do about it is Coy's to say, in their language. A command that the person's
//! own list forbids (ADR 0031) has such a band too: the rule and the message are theirs, and a button leads to them.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;
use mixdog_protocol::command_rules::CommandRuleHit;
use mixdog_protocol::{AutoModeDecision, AutoModeVerdict};

use crate::fonts::{self, CodeText};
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

/// The judge failure's cause (`JudgeFailure::cause` in the core's policy) as a sentence for the person.
pub fn failure(cause: &str) -> Option<&'static str> {
    Some(match cause {
        "timeout" => "It did not answer in time.",
        "provider refused the request" => "Its provider refused the request.",
        "network error" => "Its provider could not be reached.",
        "quota or rate limit reached" => "Its usage limit is reached.",
        "unparsable answer" => "Its answer could not be read.",
        "arguments too large to judge" => "The call is too large to judge.",
        "the judge's provider rejected the request (check its provider, model and key)" => {
            "Its provider turned the request down. Check the provider, the model and the key."
        }
        "no judge provider or model configured" => "No model is chosen for it.",
        _ => return None,
    })
}

/// The plate of a band: what it is about at its left, and at its right what is said.
fn plate(icon: IconName, ink: Hsla, says: impl IntoElement, app: &AppTheme) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap(px(8.))
        .px(px(12.))
        .py(px(10.))
        .border_t_1()
        .border_color(app.border_muted)
        .child(Icon::new(icon).size(px(14.)).mt(px(3.)).flex_none().text_color(ink))
        .child(says)
}

/// Something that is named, and behind its name what it is.
fn named(name: SharedString, app: &AppTheme) -> Div {
    let name = div().flex_none().text_color(app.text_muted).child(name);
    h_flex().items_start().gap(px(8.)).text_size(app.font_meta).line_height(app.line_meta).child(name)
}

/// The rule of the person's list that forbade the command, and `show`, which leads to it.
pub fn rule_band(hit: &CommandRuleHit, show: impl IntoElement, app: &AppTheme, cx: &App) -> Div {
    let title = div().text_size(app.font_ui).line_height(app.line_ui).font_weight(fonts::TITLE).text_color(app.text);
    let rule = div().min_w_0().text_color(app.text_soft).code_font(cx).child(hit.rule.clone());
    let message = hit.message.clone().map(|message| named(t(cx, "Message"), app).child(div().min_w_0().text_color(app.text_soft).child(message)));
    let says = v_flex()
        .flex_1()
        .min_w(px(200.))
        .gap(px(6.))
        .child(title.child(t(cx, "Forbidden by your command permissions")))
        .child(named(t(cx, "Rule"), app).child(rule))
        .children(message);
    let says = h_flex().flex_1().min_w_0().flex_wrap().items_start().gap(px(8.)).child(says).child(show);
    plate(IconName::Ban, app.danger, says, app)
}

pub fn band(verdict: &AutoModeVerdict, app: &AppTheme, cx: &App) -> Div {
    let ink = if verdict.decision == AutoModeDecision::HardDeny { app.danger } else { app.warning };
    let line = |text: SharedString| div().text_size(app.font_ui).line_height(app.line_ui).child(text);
    let failed = verdict.failure.as_deref().map(|cause| failure(cause).map_or_else(|| SharedString::from(cause.to_owned()), |words| t(cx, words)));
    let reason = verdict.reason.clone().map(SharedString::from).or(failed);
    let rule = verdict.rule.clone().map(|rule| named(t(cx, "Rule"), app).child(div().min_w_0().text_color(app.text_soft).child(rule)));
    let says = v_flex()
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
        .child(div().text_size(app.font_meta).line_height(app.line_meta).text_color(app.text_muted).child(t(cx, next(verdict.decision))));
    plate(IconName::ShieldCheck, ink, says, app)
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use mixdog_protocol::AutoModeDecision;

    use super::{failure, next};

    /// The causes are the core's own words; a new one there has to get a sentence here.
    #[test]
    fn each_cause_of_a_failure_is_a_sentence_of_the_persons_language() {
        let policy = include_str!("../../../../core/crates/mixdog-tools/src/policy/auto_mode.rs");
        let causes = policy.split("fn cause(&self)").nth(1).and_then(|rest| rest.split("\n    }\n").next()).expect("the causes");
        let causes: Vec<&str> = causes.split('"').skip(1).step_by(2).collect();
        assert_eq!(causes.len(), 8);
        let ko = Strings::new(Locale::Ko);
        for cause in causes {
            let words = failure(cause).unwrap_or_else(|| panic!("no words for {cause}"));
            assert_ne!(ko.t(words), words);
        }
    }

    #[test]
    fn each_decision_says_what_follows_from_it() {
        let ko = Strings::new(Locale::Ko);
        let decisions = [AutoModeDecision::SoftDeny, AutoModeDecision::HardDeny, AutoModeDecision::Unavailable];
        for text in decisions.map(next).into_iter().chain(["Auto mode did not run this", "Rule"]) {
            assert_ne!(ko.t(text), text);
        }
    }
}
