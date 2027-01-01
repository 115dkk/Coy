//! The core's notices in the interface language (session-notice.ts). A coded notice has a phrase in the catalogs, with the names
//! it carries; any other is shown as the core wrote it.

use std::collections::BTreeMap;
use std::rc::Rc;

use coy_i18n::{Arg, Strings};
use coy_presentation::{Failure, Notice, Remedy, Stop, StoppedBy};
use gpui_kit::Global;

use crate::model_picker::{ModelChoice, Names};
use crate::strings::{WIRE, moment};

/// A code, what must stand in the notice's names, and the phrase.
type Phrase = (&'static str, &'static [(&'static str, &'static str)], &'static str);

/// Phrases by code. The first one holds whose conditions are met and whose names are all known, so that the particular ones
/// stand before the general.
const PHRASES: [Phrase; 116] = [
    (
        "acp-images-not-sent",
        &[("reason", "unsupported"), ("count", "1")],
        "1 image in this message was not sent to {{agent}} because it does not support images.",
    ),
    ("acp-images-not-sent", &[("reason", "unsupported")], "{{count}} images in this message were not sent to {{agent}} because it does not support images."),
    ("acp-images-not-sent", &[("count", "1")], "1 image in this message could not be read and was not sent to {{agent}}."),
    ("acp-images-not-sent", &[], "{{count}} images in this message could not be read and were not sent to {{agent}}."),
    ("acp-files-not-sent", &[], "Could not send attachment(s) to {{agent}} because they could not be read: {{files}}."),
    ("acp-mid-turn-summary-failed", &[], "Could not summarize the conversation mid-turn for {{agent}} ({{reason}}); continuing in the current session."),
    ("acp-mid-turn-summary-failed", &[], "Could not summarize the conversation mid-turn for {{agent}}; continuing in the current session."),
    ("acp-overflow-summary-failed", &[], "Could not summarize the conversation after {{agent}} ran out of context ({{reason}})."),
    ("acp-overflow-summary-failed", &[], "Could not summarize the conversation after {{agent}} ran out of context."),
    ("acp-tools-unconnected", &[], "{{agent}} did not connect to Coy's tool server, so it is working with its own tools only."),
    ("acp-session-reopened-summarized", &[], "{{agent}} could not reopen its earlier session, so the conversation above was summarized for the new one."),
    ("acp-call-refused", &[], "{{agent}} was not allowed to run \"{{call}}\" in this session."),
    ("acp-call-no-approver", &[], "{{agent}} was not allowed to run \"{{call}}\" because nobody in this session can approve it."),
    ("acp-tools-excluded", &[("count", "1")], "Excluded 1 incompatible tool from {{agent}}: {{tools}}."),
    ("acp-tools-excluded", &[], "Excluded {{count}} incompatible tools from {{agent}}: {{tools}}."),
    ("acp-stopped-early", &[("reason", "max_tokens")], "{{agent}} stopped early because it reached its output token limit."),
    ("acp-stopped-early", &[("reason", "max_turn_requests")], "{{agent}} stopped early because it reached its model request limit for one turn."),
    ("acp-stopped-early", &[], "{{agent}} stopped early."),
    ("quota-turn-unresumable", &[], "This turn cannot be resumed automatically. Send a new message to continue."),
    ("compact-nothing-to-compact", &[], "Nothing to compact."),
    ("compact-already-scheduled", &[], "Compaction is already scheduled for the end of this turn."),
    ("compact-scheduled", &[], "Compaction scheduled: it will run when the current turn finishes."),
    (
        "compaction-limit-reached",
        &[("reason", "no_progress")],
        "Automatic compaction ran {{limit}} times in quick succession without an edit or reply and is off for the rest of this turn.",
    ),
    ("goal-resume-failed", &[], "Could not resume the goal ({{reason}})."),
    ("goal-resume-failed", &[], "Could not resume the goal."),
    ("auto-mode-first-judge-failed", &[], "The first judge gave no verdict on {{tool}}, so the second one decides. {{cause}}"),
    ("auto-mode-judge-failed", &[], "The judge gave no verdict on {{tool}}, so the usual approvals apply. {{cause}}"),
    ("allow-not-saved", &[], "Allowed this once. The setting could not be saved."),
    // A hook that did not do its work (docs/hooks.md). Behind each stands what becomes of the call, and what the hook itself said.
    ("hook-failed", &[("why", "otherSystem")], "The {{event}} hook {{program}} is not a program for this system ({{system}})."),
    ("hook-failed", &[("why", "notExecutable")], "The {{event}} hook {{program}} may not be executed."),
    ("hook-failed", &[("why", "notFound")], "The {{event}} hook {{program}} was not found."),
    (
        "hook-failed",
        &[("why", "notSupported"), ("type", "agent")],
        "The {{event}} hook {{program}} was not asked, for Coy does not run hooks of the type {{type}} yet.",
    ),
    ("hook-failed", &[("why", "noModel")], "The {{event}} hook {{program}} could not ask a model because none was ready."),
    ("hook-failed", &[("why", "promptEvent")], "The {{event}} hook {{program}} cannot ask a model on this event."),
    ("hook-failed", &[("why", "unreadable"), ("type", "prompt")], "The {{event}} hook {{program}} got no valid verdict from the model."),
    (
        "hook-failed",
        &[("why", "notSupported"), ("type", "prompt")],
        "The {{event}} hook {{program}} was not asked, for Coy does not run hooks of the type {{type}} yet.",
    ),
    (
        "hook-failed",
        &[("why", "notSupported"), ("type", "mcp_tool")],
        "The {{event}} hook {{program}} was not asked, for Coy does not run hooks of the type {{type}} yet.",
    ),
    ("hook-failed", &[("why", "notSupported")], "The {{event}} hook {{program}} is of the type {{type}}, which Coy does not know."),
    ("hook-failed", &[("why", "incomplete")], "The {{event}} hook {{program}} has no \"{{field}}\" in its settings."),
    ("hook-failed", &[("why", "timedOut")], "The {{event}} hook {{program}} took longer than {{seconds}} s."),
    ("hook-failed", &[("why", "ended")], "The {{event}} hook {{program}} ended with the exit code {{number}}."),
    ("hook-failed", &[("why", "unreadable")], "The {{event}} hook {{program}} gave an answer that is not JSON."),
    ("hook-failed", &[], "The {{event}} hook {{program}} failed."),
    // One for each thing that Anthropic's safeguards look for. A program that they are looser in is named where there is one, and an account
    // that is in it already hears of its own access.
    (
        "safety-refusal",
        &[("category", "cyber")],
        "Your account’s access ({{access}}) does not seem to be enough: Claude’s safeguards took this for cybersecurity work and stopped the answer. \
         Rephrase the message, or go on with another model.",
    ),
    (
        "safety-refusal",
        &[("category", "cyber")],
        "Claude’s safeguards took this for cybersecurity work and stopped the answer. \
         Rephrase the message, or go on with another model. Accounts in Anthropic’s Cyber Verification Program are blocked less often.",
    ),
    (
        "safety-refusal",
        &[("category", "bio")],
        "Claude’s safeguards took this for biology work and stopped the answer. \
         Rephrase the message, or go on with another model. Teams and institutions in Anthropic’s Life Sciences Verification Program are blocked less often.",
    ),
    (
        "safety-refusal",
        &[("category", "cryptanalysis")],
        "Claude’s safeguards took this for research on breaking widely used encryption and stopped the answer. \
         Rephrase the message, or go on with another model.",
    ),
    (
        "safety-refusal",
        &[("category", "frontier_llm")],
        "Claude’s safeguards took this for work that speeds up frontier AI development and stopped the answer. \
         Rephrase the message, or go on with another model.",
    ),
    (
        "safety-refusal",
        &[("category", "reasoning_extraction")],
        "Claude’s safeguards took this for a request to write its thinking into the answer and stopped it. \
         Take that part out of the message or your instructions, then send it again.",
    ),
    (
        "safety-refusal",
        &[("category", "general_harms")],
        "Claude’s safeguards took this for a harmful request and stopped the answer. Rephrase the message, then send it again.",
    ),
    ("safety-refusal", &[], "Claude’s safeguards stopped the answer ({{category}}). Rephrase the message, or go on with another model."),
    ("safety-refusal", &[], "The model refused to respond (safety refusal) — retry or rephrase your prompt."),
    ("safeguard-fallback", &[], "{{to}} answers in place of {{from}}: {{reason}}"),
    ("safeguard-fallback", &[], "{{to}} answers in place of {{from}}, which its safeguards stopped."),
    // The model that the person picked could not go on, and the turn has ended. This line stands alone where it was not there at all. `cause` is
    // told by a phrase of its own and not by a name in one: the phone, which reads this table, has words for `reason` alone.
    (
        "safeguard-fallback-unavailable",
        &[("cause", "quota_exhausted")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and {{to}} has reached its usage limit. \
         Wait until the limit resets, or pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "rate_limited")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and {{to}} takes no more requests at the moment. Send the message again later.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "billing")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and the account of {{to}} is out of credits. \
         Add credits, or pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "entitlement")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and your account has no access to {{to}}. \
         Pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "permission")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and your account has no access to {{to}}. \
         Pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "auth")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and the sign-in or API key of {{to}} does not work. \
         Check it in the settings, then send the message again.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "auth_required")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and the sign-in or API key of {{to}} does not work. \
         Check it in the settings, then send the message again.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "context_overflow")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and the conversation is too long for {{to}}. \
         Compact the conversation, then send the message again.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "unavailable")],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and {{to}} is not available. \
         Check its provider or pick another model in the settings, then send the message again.",
    ),
    // The provider did not say what it took the request for.
    (
        "safeguard-fallback-unavailable",
        &[("cause", "quota_exhausted")],
        "Safeguards stopped the answer of {{from}}, and {{to}} has reached its usage limit. \
         Wait until the limit resets, or pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "rate_limited")],
        "Safeguards stopped the answer of {{from}}, and {{to}} takes no more requests at the moment. Send the message again later.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "billing")],
        "Safeguards stopped the answer of {{from}}, and the account of {{to}} is out of credits. \
         Add credits, or pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "entitlement")],
        "Safeguards stopped the answer of {{from}}, and your account has no access to {{to}}. \
         Pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "permission")],
        "Safeguards stopped the answer of {{from}}, and your account has no access to {{to}}. \
         Pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "auth")],
        "Safeguards stopped the answer of {{from}}, and the sign-in or API key of {{to}} does not work. \
         Check it in the settings, then send the message again.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "auth_required")],
        "Safeguards stopped the answer of {{from}}, and the sign-in or API key of {{to}} does not work. \
         Check it in the settings, then send the message again.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "context_overflow")],
        "Safeguards stopped the answer of {{from}}, and the conversation is too long for {{to}}. \
         Compact the conversation, then send the message again.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[("cause", "unavailable")],
        "Safeguards stopped the answer of {{from}}, and {{to}} is not available. \
         Check its provider or pick another model in the settings, then send the message again.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[],
        "Safeguards stopped the answer of {{from}} ({{reason}}), and {{to}} could not go on in its place. \
         Rephrase the message, or pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-unavailable",
        &[],
        "Safeguards stopped the answer of {{from}}, and {{to}} could not go on in its place. \
         Rephrase the message, or pick another model for this in the settings.",
    ),
    (
        "safeguard-fallback-stopped",
        &[],
        "The safeguards of {{to}}, which went on in place of {{from}}, stopped the answer as well. Rephrase the message, then send it again.",
    ),
    ("stop-hook-cannot-continue", &[], "A stop hook asked to continue, but the turn cannot continue."),
    ("stop-hook-limit-reached", &[], "Stop hook continuation limit ({{limit}}) reached; ending turn."),
    ("stop-hook-no-reason", &[], "A {{event}} hook blocked the stop without a reason and was ignored."),
    ("stop-hook-unattended", &[], "A {{event}} hook blocked the stop of an unattended session and was ignored."),
    (
        "tool-schema-excluded",
        &[],
        "Tool \"{{name}}\" was excluded from this session's requests because its input schema is invalid at {{pointer}}. Fix the tool's schema or disable the \
        tool.",
    ),
    ("provider-model-substituted", &[], "{{from}} is no longer offered — continuing on {{to}}."),
    ("provider-model-redirected", &[], "{{from}} is now served by Google as {{to}} (redirect effective {{date}}; billed at {{to}} rates)."),
    ("provider-images-not-sent", &[("count", "1")], "1 image in this message was not sent to {{model}} because it does not support images."),
    ("provider-images-not-sent", &[], "{{count}} images in this message were not sent to {{model}} because it does not support images."),
    ("route-switched", &[], "{{from}} {{reason}} — switched to {{to}}."),
    ("route-recovered", &[], "{{to}} is available again — switched back from {{from}}."),
    ("mcp-sign-in-started", &[], "MCP sign-in started for {{name}}."),
    ("mcp-signed-out", &[], "Signed out of MCP server {{name}}."),
    ("acp-agent-off", &[], "ACP agents are turned off in Settings."),
    ("acp-agent-not-installed", &[], "{{agent}} is not installed: \"{{command}}\" was not found. Install it in Settings."),
    ("acp-agent-version-too-old", &[], "{{agent}} {{version}} is too old; {{minVersion}} or later is needed. Update it in Settings."),
    ("acp-agent-signed-out", &[], "{{agent}} is signed out. Sign in to it in Settings."),
    ("acp-agent-version-unknown", &[], "{{agent}}'s version could not be read."),
    ("acp-agent-unsupported", &[], "{{agent}} ({{provider}}) does not run on this computer."),
    ("acp-agent-start-failed", &[], "{{agent}} did not start."),
    ("acp-agent-waiting", &[], "{{agent}} is not ready yet."),
    ("acp-agent-no-models", &[], "{{agent}} is signed in, but it reported no models to run."),
    ("acp-session-closed-starting", &[], "The session was closed while {{agent}} was starting."),
    ("acp-agent-checking", &[], "{{agent}} is still being checked."),
    ("acp-agent-fault", &[], "{{agent}} encountered an error."),
    ("acp-session-closed", &[], "The {{agent}} session closed unexpectedly."),
    ("acp-nothing-sendable", &[], "Nothing in this message could be sent to {{agent}}."),
    ("acp-summary-failed", &[], "Could not summarize the conversation for {{agent}} ({{reason}})."),
    ("acp-summary-failed", &[], "Could not summarize the conversation for {{agent}}."),
    ("acp-save-failed", &[("subject", "dispatch_intent"), ("cause", "closed")], "The continuation prompt could not be saved because the session closed."),
    ("acp-save-failed", &[("subject", "dispatch_intent"), ("cause", "cancelled")], "The continuation prompt was cancelled before it could be saved."),
    ("acp-save-failed", &[("subject", "dispatch_intent")], "The continuation prompt could not be saved."),
    ("acp-save-failed", &[("cause", "closed")], "The reply could not be saved because the session closed."),
    ("acp-save-failed", &[("cause", "cancelled")], "The reply was cancelled before it could be saved."),
    ("acp-save-failed", &[], "The reply could not be saved."),
    ("acp-model-unsupported", &[], "{{agent}} ({{provider}}) does not run \"{{model}}\". Choose it under {{runnerAgent}} ({{runnerProvider}})."),
    ("acp-model-unsupported", &[], "{{agent}} ({{provider}}) does not run \"{{model}}\"."),
    ("acp-model-unsupported", &[], "{{agent}} ({{provider}}) does not run its default model. Choose it under {{runnerAgent}} ({{runnerProvider}})."),
    ("acp-model-unsupported", &[], "{{agent}} ({{provider}}) does not run its default model."),
    ("acp-no-working-folder", &[], "The session has no working folder to start the agent in."),
    ("acp-prompt-rebuild-failed", &[], "Could not rebuild the session prompt after summarizing the conversation."),
];

/// Why a route was left (`localizedRouteReason`).
fn route_reason(reason: &str) -> &'static str {
    match reason {
        "quota_exhausted" => "usage limit reached",
        "entitlement" => "not included in the plan",
        "billing" => "out of credits",
        "rate_limited" => "rate-limited",
        "auth" => "sign-in failed",
        "auth_required" => "sign-in required",
        "permission" => "access denied",
        "invalid_request" => "model not available",
        "context_overflow" => "context too long",
        _ => "unavailable",
    }
}

/// Why something else failed (`localizedNoticeReason`).
fn failure_reason(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "timeout" => "timed out",
        "aborted" => "cancelled",
        "auth" => "sign-in expired",
        "rate_limited" => "rate-limited",
        "quota_exhausted" => "usage limit reached",
        "billing" => "out of credits",
        "entitlement" => "not included in the plan",
        "permission" => "access denied",
        "overloaded" => "provider busy",
        "context_overflow" => "context too long",
        "request_too_large" => "request too large",
        "policy" => "blocked by safety policy",
        "transient" => "connection or server error",
        "safeguard_cyber" => "flagged as cybersecurity work",
        "safeguard_bio" => "flagged as biology work",
        "safeguard_cryptanalysis" => "flagged as research on breaking encryption",
        "safeguard_frontier_llm" => "flagged as frontier AI development",
        "safeguard_reasoning_extraction" => "flagged as a request for the model’s thinking",
        "safeguard_general_harms" => "flagged as a harmful request",
        _ => return None,
    })
}

/// The names of a notice, `reason` in the interface language; the ones the core may leave out have their usual values.
fn names(strings: &Strings, code: &str, params: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut names = params.clone();
    let usual = |name: &str, value: &str, names: &mut BTreeMap<String, String>| {
        names.entry(name.to_owned()).or_insert_with(|| value.to_owned());
    };
    // The core sets a provider before a model where the model alone would not tell the two apart. In a sentence they are one name.
    for name in ["from", "to"] {
        if let Some(said) = names.get_mut(name) {
            *said = said.replacen(WIRE, " ", 1);
        }
    }
    let limit = params.get("count").cloned().unwrap_or_else(|| if code == "stop-hook-limit-reached" { "1" } else { "4" }.to_owned());
    usual("limit", &limit, &mut names);
    usual("count", "1", &mut names);
    usual("event", "Stop", &mut names);
    usual("pointer", "/", &mut names);
    let reason = names.remove("reason").unwrap_or_default();
    let reason = if code == "route-switched" { Some(route_reason(&reason)) } else { failure_reason(&reason) };
    names.extend(reason.map(|reason| ("reason".to_owned(), strings.t(reason).into_owned())));
    if let (Some(plugin), Some(program)) = (params.get("plugin"), names.get_mut("program")) {
        *program = format!("{program} ({plugin})");
    }
    if let Some(cause) = names.get_mut("cause").filter(|_| code.starts_with("auto-mode-"))
        && let Some(words) = crate::verdict::failure(cause)
    {
        *cause = strings.t(words).into_owned();
    }
    names
}

/// The names in a phrase: `{{agent}}`.
fn asked(phrase: &str) -> impl Iterator<Item = &str> {
    phrase.split("{{").skip(1).filter_map(|rest| Some(rest.split_once("}}")?.0.trim()))
}

pub fn text(strings: &Strings, notice: &Notice) -> String {
    let phrase = || {
        let code = notice.code.as_deref()?;
        let names = names(strings, code, &notice.params);
        let given = |(name, value): &(&str, &str)| notice.params.get(*name).map_or(*name == "count" && *value == "1", |given| given == value);
        let (.., phrase) = PHRASES.iter().find(|(of, when, phrase)| {
            *of == code && when.iter().all(given) && asked(phrase).all(|name| names.get(name).is_some_and(|value| !value.is_empty()))
        })?;
        let args: Vec<_> = names.iter().map(|(name, value)| (name.as_str(), Arg::Str(value))).collect();
        Some(strings.t_with(phrase, &args))
    };
    // What stands behind the first dot may be a name, and that can have one, too.
    let Some(said) = phrase() else { return notice.text.replacen(WIRE, ": ", 1) };
    if notice.code.as_deref() == Some("hook-failed") {
        [said].into_iter().chain(after_a_hook(strings, &notice.params)).collect::<Vec<_>>().join(" ")
    } else {
        said
    }
}

/// So the core begins what it says of a turn that a hook has refused (`mixdog-core`'s `drive.rs`). The hook's own words follow.
const REFUSED_BY_HOOK: &str = "prompt blocked by hook: ";
const MESSAGE_REFUSED: &str = "A hook refused this message: {{reason}}";
const REFUSED_UNTIL_IT_WORKS: &str = "What it was asked about is refused until it works.";
const WITHOUT_IT: &str = "Coy went on without it.";
const ITS_WORDS: &str = "The hook said: {{said}}";

/// What becomes of the call that a failed hook was asked about, and what the hook itself said of it.
fn after_a_hook(strings: &Strings, params: &BTreeMap<String, String>) -> impl Iterator<Item = String> {
    let refused = params.get("refused").is_some_and(|refused| refused == "yes");
    let then = strings.t(if refused { REFUSED_UNTIL_IT_WORKS } else { WITHOUT_IT }).into_owned();
    let said = params.get("said").filter(|said| !said.is_empty()).map(|said| strings.t_with(ITS_WORDS, &[("said", Arg::Str(said))]));
    [then].into_iter().chain(said)
}

/// Why a turn failed: what happened and what to do about it, in the interface language.
pub fn failure(strings: &Strings, failure: &Failure) -> String {
    if let Some(reason) = failure.summary.strip_prefix(REFUSED_BY_HOOK).filter(|reason| !reason.is_empty()) {
        return strings.t_with(MESSAGE_REFUSED, &[("reason", Arg::Str(reason))]);
    }
    // The catalogs have some of these sentences without their full stop.
    let known = strings.t(&failure.summary);
    let bare = failure.summary.trim_end_matches('.');
    let summary = if known == failure.summary { strings.t_with("{{sentence}}.", &[("sentence", Arg::Str(&strings.t(bare)))]) } else { known.into_owned() };
    let recovery = match failure.recovery.as_str() {
        "Try again in {{wait}}." => "The provider asked to wait {{wait}} before retrying.",
        recovery => recovery,
    };
    let args: Vec<_> = failure.params.iter().map(|(name, value)| (name.as_str(), Arg::Str(value))).collect();
    if recovery.is_empty() { summary } else { format!("{summary} {}", strings.t_with(recovery, &args)) }
}

/// Why a turn stopped that can go on, and what else the provider said of it. What to do stands below it on buttons, so it is not said.
pub fn stopped(strings: &Strings, failure: &Failure, stop: &Stop, called: Option<&Called>, now: i64) -> (String, Option<String>) {
    let said = failure.over_ways();
    let details = Some(said.details.trim()).filter(|details| !details.is_empty()).map(str::to_owned);
    match &stop.by {
        // The other stops of an account, as one without credits, are no limit that starts anew.
        StoppedBy::Limit(spent) if failure.remedy == Some(Remedy::Usage) => {
            let reached = match called.and_then(|called| called.providers.get(&spent.provider)) {
                Some(name) => strings.t_with("You reached the {{provider}} usage limit.", &[("provider", Arg::Str(name))]),
                None => strings.t("You reached the provider usage limit.").into_owned(),
            };
            let resets = spent.until.filter(|at| *at > now).and_then(|at| moment(strings, at, now));
            let resets = resets.map(|time| strings.t_with("Resets at {{time}}.", &[("time", Arg::Str(&time))]));
            ([reached].into_iter().chain(resets).collect::<Vec<_>>().join(" "), details)
        }
        StoppedBy::Limit(_) | StoppedBy::PassingError => (self::failure(strings, &said), details),
    }
}

/// The session went on with another model by itself, which the transcript marks as it marks a switch by the person.
pub fn is_route_change(notice: &Notice) -> bool {
    matches!(notice.code.as_deref(), Some("route-switched" | "route-recovered"))
}

/// Two models are named in it: those of a change of the route, or the one that has answered in place of the session's this time, or should have.
pub fn names_models(notice: &Notice) -> bool {
    is_route_change(notice) || notice.code.as_deref().is_some_and(|code| code.starts_with("safeguard-fallback"))
}

/// The providers and the models by the names that the pickers have for them. Those that the person has named the core calls by their ids.
#[derive(Default)]
pub struct Called {
    pub providers: Names,
    pub models: Rc<Vec<ModelChoice>>,
}

impl Global for Called {}

impl Called {
    /// The notice with the models that it names as they are called everywhere else in the window.
    pub fn in_notice(&self, notice: &Notice) -> Notice {
        let mut notice = notice.clone();
        if names_models(&notice) {
            notice.params.iter_mut().filter(|(name, _)| ["from", "to"].contains(&name.as_str())).for_each(|(_, said)| *said = self.name(said));
        }
        notice
    }

    /// `said` is a model, or `provider · model` where the model alone would not tell the two apart.
    fn name(&self, said: &str) -> String {
        let (provider, model) = said.split_once(WIRE).map_or((None, said), |(provider, model)| (Some(provider), model));
        let mut known = self.models.iter().filter(|it| it.id == model && provider.is_none_or(|provider| it.provider == provider)).map(|it| &it.name);
        // Two servers may each have a model of this id, and the person another name for each.
        let model = known.next().filter(|name| known.all(|other| other == *name)).map_or(model, String::as_str);
        let provider = provider.map(|provider| self.providers.get(provider).map_or(provider, String::as_str));
        provider.into_iter().chain([model]).collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use coy_presentation::{Failure, Notice, PASSING};

    use super::{Called, ITS_WORDS, MESSAGE_REFUSED, PHRASES, REFUSED_UNTIL_IT_WORKS, WITHOUT_IT, failure, failure_reason, route_reason, stopped, text};
    use crate::model_picker::{ModelChoice, Names};

    fn notice(code: &str, params: &[(&str, &str)]) -> Notice {
        let params = params.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
        Notice { text: "in English".into(), code: Some(code.into()), params, ..Notice::default() }
    }

    #[test]
    fn a_coded_notice_is_worded_by_the_catalog() {
        let en = Strings::new(Locale::En);
        let switched = notice("route-switched", &[("from", "Opus"), ("to", "GPT"), ("reason", "quota_exhausted")]);
        assert_eq!(text(&en, &switched), "Opus usage limit reached — switched to GPT.");
        assert_eq!(text(&Strings::new(Locale::Ko), &switched), "Opus (사용 한도 도달) — GPT로 전환했습니다.");
        let known_twice = [("from", "Cursor \u{b7} Opus"), ("to", "Antigravity \u{b7} Opus 5"), ("reason", "auth")];
        assert_eq!(text(&en, &notice("route-switched", &known_twice)), "Cursor Opus sign-in failed — switched to Antigravity Opus 5.");
        let unknown = Notice { text: "Provider overloaded \u{b7} retry 2/5 in 15s".into(), ..Notice::default() };
        assert_eq!(text(&en, &unknown), "Provider overloaded: retry 2/5 in 15s");
        let named = Notice { text: "Schedule \u{b7} Morning check \u{b7} 2".into(), ..Notice::default() };
        assert_eq!(text(&en, &named), "Schedule: Morning check \u{b7} 2", "a person named it so");
        assert_eq!(text(&en, &notice("goal-resume-failed", &[("reason", "timeout")])), "Could not resume the goal (timed out).");
        assert_eq!(text(&en, &notice("goal-resume-failed", &[("reason", "new_reason")])), "Could not resume the goal.");
        let refused = |category: &str| text(&en, &notice("safety-refusal", &[("category", category)]));
        let programs = ["cyber", "bio", "cryptanalysis", "frontier_llm", "reasoning_extraction", "general_harms"].map(|kind| refused(kind).contains("Program"));
        assert_eq!(programs, [true, true, false, false, false, false], "who cannot be let through hears of no program");
        let member = text(&en, &notice("safety-refusal", &[("category", "cyber"), ("access", "CVP: Defense Access")]));
        assert!(member.starts_with("Your account’s access (CVP: Defense Access) does not seem to be enough") && !member.contains("Program"), "{member}");
        assert_eq!(refused("new_kind"), "Claude’s safeguards stopped the answer (new_kind). Rephrase the message, or go on with another model.");
        assert!(text(&en, &notice("safety-refusal", &[])).starts_with("The model refused to respond"), "no category, or another provider");
        let handed = |reason: &str| text(&en, &notice("safeguard-fallback", &[("from", "Opus"), ("to", "Opus 4.8"), ("reason", reason)]));
        assert_eq!(handed("safeguard_bio"), "Opus 4.8 answers in place of Opus: flagged as biology work");
        assert_eq!(handed("safeguard_new_kind"), "Opus 4.8 answers in place of Opus, which its safeguards stopped.");
        let unavailable = |params: &[(&str, &str)]| {
            let both = [&[("from", "Opus"), ("to", "GPT")], params].concat();
            text(&en, &notice("safeguard-fallback-unavailable", &both))
        };
        let of = |cause: &str| unavailable(&[("reason", "safeguard_cyber"), ("cause", cause)]);
        assert_eq!(
            of("auth_required"),
            "Safeguards stopped the answer of Opus (flagged as cybersecurity work), and the sign-in or API key of GPT does not work. Check it in the settings, \
            then send the message again."
        );
        assert_eq!((of("auth"), of("permission")), (of("auth_required"), of("entitlement")));
        let general = "Rephrase the message, or pick another model for this in the settings.";
        for cause in ["invalid_request", "not_in_a_turn", "policy", "one_that_came_later"] {
            let said = of(cause);
            assert!(said.contains("cybersecurity work") && said.contains("GPT could not go on") && said.ends_with(general), "{said}");
        }
        let nameless = unavailable(&[("cause", "policy")]);
        assert!(nameless.starts_with("Safeguards stopped the answer of Opus, and GPT") && nameless.ends_with(general), "a stop without a topic: {nameless}");
        // Without a topic the cause is told all the same, for what to do depends on it.
        for cause in ["quota_exhausted", "rate_limited", "billing", "entitlement", "permission", "auth", "auth_required", "context_overflow", "unavailable"] {
            let bare = of(cause).replace(" (flagged as cybersecurity work)", "");
            assert_eq!(unavailable(&[("cause", cause)]), bare, "{cause}");
            assert_eq!(unavailable(&[("reason", "safeguard_new_kind"), ("cause", cause)]), bare, "{cause}, and a topic that has no words yet");
        }
        let stopped = text(&en, &notice("safeguard-fallback-stopped", &[("from", "Opus"), ("to", "GPT")]));
        assert_eq!(stopped, "The safeguards of GPT, which went on in place of Opus, stopped the answer as well. Rephrase the message, then send it again.");
        let judge = notice("auto-mode-first-judge-failed", &[("tool", "shell"), ("cause", "timeout")]);
        assert_eq!(text(&en, &judge), "The first judge gave no verdict on shell, so the second one decides. It did not answer in time.");
        assert_eq!(text(&en, &notice("stop-hook-limit-reached", &[])), "Stop hook continuation limit (1) reached; ending turn.");
    }

    /// Every `why` that the core has (mixdog-mcp, hook_bus/failure.rs), and one that comes later.
    #[test]
    fn a_failed_hook_is_told_with_what_is_wrong_and_what_follows() {
        let en = Strings::new(Locale::En);
        let of = |why: &str, more: &[(&str, &str)]| {
            text(&en, &notice("hook-failed", &[&[("event", "PreToolUse"), ("program", "guard"), ("why", why), ("refused", "no")], more].concat()))
        };
        for (why, more, words) in [
            ("otherSystem", ("system", "Linux, x64"), "is not a program for this system (Linux, x64)"),
            ("notExecutable", ("", ""), "may not be executed"),
            ("notFound", ("", ""), "was not found"),
            ("notSupported", ("type", "prompt"), "was not asked, for Coy does not run hooks of the type prompt yet"),
            ("notSupported", ("type", "agent"), "was not asked, for Coy does not run hooks of the type agent yet"),
            ("noModel", ("", ""), "could not ask a model because none was ready"),
            ("promptEvent", ("", ""), "cannot ask a model on this event"),
            ("unreadable", ("type", "prompt"), "got no valid verdict from the model"),
            ("notSupported", ("type", "comand"), "is of the type comand, which Coy does not know"),
            ("incomplete", ("field", "url"), "has no \"url\" in its settings"),
            ("timedOut", ("seconds", "5"), "took longer than 5 s"),
            ("ended", ("number", "3"), "ended with the exit code 3"),
            ("unreadable", ("", ""), "gave an answer that is not JSON"),
            ("failed", ("", ""), "failed"),
            ("later", ("", ""), "failed"),
        ] {
            assert_eq!(of(why, &[more]), format!("The PreToolUse hook guard {words}. Coy went on without it."));
        }
        let own = of("ended", &[("number", "1"), ("said", "no rules"), ("plugin", "secrets"), ("refused", "yes")]);
        assert_eq!(
            own,
            "The PreToolUse hook guard (secrets) ended with the exit code 1. What it was asked about is refused until it works. The hook said: no rules"
        );
    }

    #[test]
    fn a_route_change_calls_the_models_what_the_person_does() {
        let models = [("custom-1", "coder", "My coder"), ("custom-2", "coder", "My coder"), ("custom-1", "x", "One"), ("custom-2", "x", "Two")];
        let models = models.map(|(provider, id, name)| ModelChoice::plain(provider, id, Some(name))).to_vec();
        let called = Called { providers: Names::new([("custom-1".to_owned(), "Lab".to_owned())].into()), models: models.into() };
        let said = |code: &str, from: &str, to: &str| {
            let notice = called.in_notice(&notice(code, &[("from", from), ("to", to), ("reason", "auth")]));
            (notice.params["from"].clone(), notice.params["to"].clone())
        };
        let both = |from: &str, to: &str| (from.to_owned(), to.to_owned());
        assert_eq!(said("route-switched", "coder", "Claude Opus 5.5"), both("My coder", "Claude Opus 5.5"), "of others the core has the name");
        assert_eq!(said("route-switched", "custom-1 \u{b7} x", "custom-2 \u{b7} x"), both("Lab One", "custom-2 Two"));
        assert_eq!(said("route-recovered", "x", "Antigravity \u{b7} Gemini 4"), both("x", "Antigravity Gemini 4"), "nobody knows which x");
        assert_eq!(said("provider-model-substituted", "coder", "x"), both("coder", "x"));
        for code in ["safeguard-fallback", "safeguard-fallback-unavailable", "safeguard-fallback-stopped"] {
            assert_eq!(said(code, "Claude Opus 5.1", "coder"), both("Claude Opus 5.1", "My coder"), "{code}");
        }
    }

    #[test]
    fn the_particular_phrase_comes_before_the_general() {
        let en = Strings::new(Locale::En);
        let images = |params: &[(&str, &str)]| text(&en, &notice("provider-images-not-sent", params));
        assert!(images(&[("model", "M")]).starts_with("1 image in"));
        assert!(images(&[("model", "M"), ("count", "3")]).starts_with("3 images in"));
        let unsupported = [("agent", "A"), ("provider", "P"), ("model", "M"), ("runnerAgent", "B"), ("runnerProvider", "Q")];
        assert_eq!(text(&en, &notice("acp-model-unsupported", &unsupported)), "A (P) does not run \"M\". Choose it under B (Q).");
        assert_eq!(text(&en, &notice("acp-model-unsupported", &unsupported[..2])), "A (P) does not run its default model.");
    }

    #[test]
    fn a_notice_without_a_known_code_or_without_its_names_is_shown_as_it_came() {
        let ko = Strings::new(Locale::Ko);
        for notice in [notice("new-code", &[]), notice("route-switched", &[("from", "Opus")]), Notice { code: None, ..notice("", &[]) }] {
            assert_eq!(text(&ko, &notice), "in English");
        }
    }

    #[test]
    fn a_message_that_a_hook_refused_is_told_in_its_words() {
        let told = |summary: &str| failure(&Strings::new(Locale::En), &Failure { summary: summary.into(), ..Failure::default() });
        assert_eq!(told("prompt blocked by hook: Name the ticket first."), "A hook refused this message: Name the ticket first.");
        assert_eq!(told("prompt blocked by hook: "), "prompt blocked by hook: .");
    }

    #[test]
    fn a_failure_says_what_happened_and_what_to_do() {
        let ko = Strings::new(Locale::Ko);
        let said = |summary: &str, recovery: &str, params: &[(&str, &str)]| {
            let params = params.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
            failure(&ko, &Failure { summary: summary.into(), recovery: recovery.into(), params, ..Failure::default() })
        };
        let auth = said("Provider authentication failed.", "Check your sign-in or API key, then try again.", &[]);
        assert_eq!(auth, "프로바이더 인증에 실패했습니다. 로그인 상태나 API 키를 확인하고 다시 시도해 주세요.");
        assert!(said("The provider is temporarily limiting requests.", "Try again in {{wait}}.", &[("wait", "30s")]).contains("30s"));
        assert_eq!(said("No first response within 30s.", "", &[]), "No first response within 30s.");
    }

    /// The ends are as the core stores them, and what stands below them on buttons is not said once more.
    #[test]
    fn a_stop_that_can_go_on_says_why_and_no_more() {
        let ko = Strings::new(Locale::Ko);
        let called = Called { providers: Names::new([("anthropic-oauth".to_owned(), "Claude".to_owned())].into()), ..Called::default() };
        let now = 1_798_239_816_861;
        let said = |kind: &str, status: u16, detail: &str, details: &str, reset_at: Option<i64>| {
            let quota = (kind == "quota_exhausted").then(|| serde_json::json!({ "provider": "anthropic-oauth", "model": "m", "resetAt": reset_at }));
            let end = serde_json::json!({
                "type": "turnEnd", "id": "e", "status": "failed", "elapsedMs": 1, "detail": detail, "errorDetails": details, "quota": quota,
                "errorKind": { "kind": kind, "status": status, "resetAt": reset_at },
                "meta": { "at": now, "provider": "anthropic-oauth", "ext": { "attemptId": "a" } },
            });
            let Some(coy_presentation::Row::TurnEnd { failure: Some(failure), .. }) = coy_presentation::Row::read(&end) else { panic!("{end}") };
            stopped(&ko, &failure, failure.stop.as_ref().unwrap(), Some(&called), now)
        };
        let limit = |reset_at| said("quota_exhausted", 429, "Provider usage limit reached.", "Anthropic OAuth API 429 quota/rate limit", reset_at);
        let (words, details) = limit(Some(now + 60_000));
        assert!(words.starts_with("Claude 사용 한도에 도달했습니다. ") && words.ends_with("에 초기화됩니다."), "{words}");
        assert_eq!(details, None);
        for over in [Some(now - 60_000), None] {
            assert_eq!(limit(over).0, "Claude 사용 한도에 도달했습니다.");
        }
        let lost = said("transient", 0, "Connection to the provider was lost (UND_ERR_SOCKET).", "Connection error.", None);
        assert_eq!(lost.0, "프로바이더 연결이 끊어졌습니다.");
        let broken = said("transient", 500, "Anthropic OAuth API 500", "Anthropic OAuth API 500", None);
        assert_eq!(broken, ("프로바이더를 일시적으로 사용할 수 없습니다.".to_owned(), Some("Anthropic OAuth API 500".to_owned())));
        let busy = said("overloaded", 529, "Provider is busy at capacity.", "Anthropic OAuth API 529", None);
        assert_eq!(busy, ("프로바이더 서버가 혼잡합니다.".to_owned(), None));
        let many = said("rate_limited", 429, "The provider rejected this request (HTTP 429)", "Anthropic OAuth API 429 request rejected retryAfter=37s", None);
        assert_eq!(many.0, "프로바이더에서 일시적으로 요청을 제한하고 있습니다.");
        let unreached = said("transient", 0, "Could not reach the provider (ENOTFOUND).", "getaddrinfo ENOTFOUND api.anthropic.com", None);
        assert_eq!(unreached.0, "프로바이더에 연결할 수 없습니다.");
    }

    #[test]
    fn every_phrase_and_reason_is_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        let reasons =
            ["quota_exhausted", "entitlement", "billing", "rate_limited", "auth", "auth_required", "permission", "invalid_request", "context_overflow", "?"];
        let failures = [
            ["timeout", "aborted", "auth", "overloaded", "request_too_large", "policy", "transient"].map(str::to_owned).to_vec(),
            ["cyber", "bio", "cryptanalysis", "frontier_llm", "reasoning_extraction", "general_harms"].map(|kind| format!("safeguard_{kind}")).to_vec(),
        ]
        .concat();
        let reasons = reasons.map(route_reason).into_iter().chain(failures.iter().map(|reason| failure_reason(reason).expect(reason)));
        for phrase in PHRASES.iter().map(|(.., phrase)| *phrase).chain(reasons).chain([REFUSED_UNTIL_IT_WORKS, WITHOUT_IT, ITS_WORDS, MESSAGE_REFUSED]) {
            assert_ne!(ko.t(phrase), phrase);
        }
        for sentence in PASSING.map(|sentence| format!("{sentence}.")) {
            assert_ne!(failure(&ko, &Failure { summary: sentence.clone(), ..Failure::default() }), sentence);
        }
    }
}
