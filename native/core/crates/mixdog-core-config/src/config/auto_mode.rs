//! Top-level `autoMode`. Normalize independently so a malformed timeout, for
//! example, never drops a valid `block` or the user's other rules.
use std::time::Duration;

use mixdog_tools::policy::{AutoModeRules, AutoModeSettings, JudgeFailurePolicy};
use serde_json::Value;

/// The section's top-level key.
pub const SECTION: &str = "autoMode";

pub fn settings(doc: &super::Doc) -> AutoModeSettings {
    let Some(section) = doc.get(SECTION) else { return AutoModeSettings::default() };
    let judge = &section["judge"];
    let name = |key: &str| judge[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let list = |key: &str| {
        section["rules"][key].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|s| !s.trim().is_empty()).map(str::to_owned).collect()
    };
    AutoModeSettings {
        enabled: section["enabled"].as_bool().unwrap_or(false),
        provider: name("provider"),
        model: name("model"),
        effort: mixdog_ai::effort::normalize_effort_input(judge.get("effort").filter(|v| v.is_string())).unwrap_or_else(|_| {
            tracing::warn!("Unrecognized autoMode.judge.effort; using the provider default");
            None
        }),
        timeout: judge["timeoutMs"].as_u64().filter(|ms| *ms > 0).map(Duration::from_millis).unwrap_or_else(|| AutoModeSettings::default().timeout),
        on_failure: if section["onJudgeFailure"].as_str().is_some_and(|s| s.trim().eq_ignore_ascii_case("block")) {
            JudgeFailurePolicy::Block
        } else {
            JudgeFailurePolicy::Allow
        },
        rules: AutoModeRules { environment: list("environment"), allow: list("allow"), soft_deny: list("softDeny"), hard_deny: list("hardDeny") },
    }
}
