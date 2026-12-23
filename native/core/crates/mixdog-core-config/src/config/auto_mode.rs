//! Top-level `autoMode`. Normalize independently so a malformed timeout, for
//! example, never drops a valid `block` or the user's other rules.
use std::time::Duration;

use mixdog_tools::policy::{AutoModeRules, AutoModeSettings, FirstJudge, JudgeFailurePolicy};
use serde_json::Value;

/// The section's top-level key.
pub const SECTION: &str = "autoMode";

/// A text the person wrote; a blank one is none, so the core's own stands.
fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn effort(judge: &Value, whose: &str) -> Option<String> {
    mixdog_ai::effort::normalize_effort_input(judge.get("effort").filter(|v| v.is_string())).unwrap_or_else(|_| {
        tracing::warn!("Unrecognized autoMode.{whose}.effort; using the default");
        None
    })
}

fn timeout(judge: &Value) -> Option<Duration> {
    judge["timeoutMs"].as_u64().filter(|ms| *ms > 0).map(Duration::from_millis)
}

fn first_judge(judge: &Value) -> FirstJudge {
    let default = FirstJudge::default();
    FirstJudge {
        // Half a route is none: the model of one provider is not asked for at another.
        route: text(&judge["provider"]).zip(text(&judge["model"])),
        effort: effort(judge, "firstJudge"),
        timeout: timeout(judge).unwrap_or(default.timeout),
        probability: judge["answer"].as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("probability")),
        criteria: text(&judge["criteria"]),
        // A share beyond the whole reads as the default, not as "let everything through".
        pass_up_to_percent: judge["passUpToPercent"].as_u64().and_then(|n| u8::try_from(n).ok()).filter(|n| *n <= 100).unwrap_or(default.pass_up_to_percent),
    }
}

pub fn settings(doc: &super::Doc) -> AutoModeSettings {
    let Some(section) = doc.get(SECTION) else { return AutoModeSettings::default() };
    let judge = &section["judge"];
    let list = |key: &str| {
        section["rules"][key].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_owned).collect()
    };
    AutoModeSettings {
        enabled: section["enabled"].as_bool().unwrap_or(false),
        first: (section["stages"].as_u64() == Some(2)).then(|| first_judge(&section["firstJudge"])),
        provider: text(&judge["provider"]),
        model: text(&judge["model"]),
        effort: effort(judge, "judge"),
        timeout: timeout(judge).unwrap_or_else(|| AutoModeSettings::default().timeout),
        denial_answer: text(&judge["denialAnswer"]),
        on_failure: if section["onJudgeFailure"].as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("block")) {
            JudgeFailurePolicy::Block
        } else {
            JudgeFailurePolicy::Allow
        },
        rules: AutoModeRules { environment: list("environment"), allow: list("allow"), soft_deny: list("softDeny"), hard_deny: list("hardDeny") },
    }
}
