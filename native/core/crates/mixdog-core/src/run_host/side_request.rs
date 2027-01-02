//! One isolated provider request. No tools, retries, changes of account or route fallback.
use mixdog_agent::message::AgentMessage;
use mixdog_core_api::domain::provider::{ErrorKind, ModelRequest, ProviderAdapter, ProviderError, RequestOptions, Role, StopReason, StreamEvent};
use mixdog_core_ports::ports::route_facts::{RouteFacts, RouteSender};
use mixdog_tools::policy::JudgeFailure;
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) const CRITICAL_KEYS: &[&str] = &[
    "command",
    "cmd",
    "script",
    "code",
    "path",
    "file_path",
    "paths",
    "to",
    "from",
    "url",
    "uri",
    "urls",
    "recipient",
    "recipients",
    "cc",
    "bcc",
    "patch",
    "base_path",
    "query",
    "sql",
    "args",
];

/// `text` with no more than `longest` characters, half of them from each end, and a mark that says how many are gone.
pub(super) fn without_middle(text: &str, longest: usize) -> String {
    let count = text.chars().count();
    if count <= longest {
        return text.to_owned();
    }
    let half = longest / 2;
    let start = text.char_indices().nth(half).unwrap().0;
    let end = text.char_indices().rev().nth(half - 1).unwrap().0;
    format!("{}[… {} characters omitted …]{}", &text[..start], count - longest, &text[end..])
}

/// Leave critical fields whole, including arrays and objects below them.
pub(super) fn shorten(value: &mut Value) {
    match value {
        Value::String(text) => *text = without_middle(text, 8000),
        Value::Object(map) => {
            for (key, item) in map {
                if !CRITICAL_KEYS.contains(&key.as_str()) {
                    shorten(item);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(shorten),
        _ => {}
    }
}

pub(super) fn check_route(event: &StreamEvent, requested: &str) -> Result<(), JudgeFailure> {
    let substituted = match event {
        StreamEvent::ServedModel(model) => model != requested,
        StreamEvent::AccountStage(_) | StreamEvent::WireRerouted(_) => true,
        StreamEvent::ProviderMetadata(meta) => meta["anthropicFallbacks"].as_array().is_some_and(|entries| !entries.is_empty()),
        _ => false,
    };
    if substituted {
        return Err(JudgeFailure::Rejected("served by another model or account".into()));
    }
    Ok(())
}

pub(super) fn judge_sender(sender: Result<Option<RouteSender>, String>) -> Result<Arc<dyn mixdog_core_api::domain::provider::ProviderAdapter>, JudgeFailure> {
    sender.map_err(JudgeFailure::Rejected)?.and_then(RouteSender::adapter).ok_or(JudgeFailure::NotConfigured)
}

pub(super) fn provider_failure(error: ProviderError) -> JudgeFailure {
    let detail = error.message.clone();
    if matches!(error.status, Some(400..=499)) && error.status != Some(429) {
        return JudgeFailure::Rejected(detail);
    }
    let hint = format!("{} {} {}", error.code.as_deref().unwrap_or_default(), error.finish_reason.as_deref().unwrap_or_default(), detail).to_ascii_lowercase();
    if error.status == Some(429)
        || error.kind.is_quota()
        || error.kind == ErrorKind::RateLimited
        || hint.contains("usage_limit")
        || hint.contains("usage limit")
    {
        JudgeFailure::Quota(detail)
    } else if error.kind == ErrorKind::Policy || hint.contains("content_filter") || hint.contains("refusal") {
        JudgeFailure::Refused(detail)
    } else if error.timed_out || error.timeout_phase.is_some() {
        JudgeFailure::Timeout
    } else if error.transport.is_some() || error.kind == ErrorKind::Transient {
        JudgeFailure::Network(detail)
    } else {
        JudgeFailure::Unparsable(detail)
    }
}

/// One chosen route.
pub(super) struct Seat<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    pub effort: Option<String>,
}

pub(super) async fn ask(
    provider: Arc<dyn ProviderAdapter>,
    seat: Seat<'_>,
    account_pin: Option<String>,
    kind: &str,
    system: String,
    user: String,
    thread: &str,
) -> Result<String, JudgeFailure> {
    let Seat { provider: id, model, effort } = seat;
    let mut system = AgentMessage::user(system).message;
    system.role = Role::System;
    let request = Arc::new(ModelRequest {
        model: model.to_owned(),
        messages: vec![system, AgentMessage::user(user).message],
        tools: Vec::new(),
        options: RequestOptions {
            effort,
            account_pin,
            request_kind: Some(kind.into()),
            model_parameters: mixdog_agent::explorer::explorer_model_parameters(id, None),
            parent_session_id: Some(thread.to_owned()),
            usage_session_id: Some(thread.to_owned()),
            prompt_cache_scope: Some(mixdog_agent::cache_scope::SHARED.into()),
            ..Default::default()
        },
    });
    provider.prepare_send(&request).await;
    let mut stream = provider.attempt(request).await.map_err(provider_failure)?;
    stream.on_wire_left(Arc::new(|| {}));
    let mut text = String::new();
    while let Some(event) = stream.next().await {
        let event = event.map_err(provider_failure)?;
        check_route(&event, model)?;
        match event {
            StreamEvent::TextDelta(delta) => text.push_str(&delta),
            StreamEvent::FinalContent(answer) => text = answer,
            StreamEvent::Refusal(detail) => return Err(JudgeFailure::Refused(detail)),
            StreamEvent::Completed { stop: Some(StopReason::ContentFilter | StopReason::Refusal), .. } => return Err(JudgeFailure::Refused(text)),
            StreamEvent::Completed { .. } => return Ok(text),
            _ => {}
        }
    }
    Err(JudgeFailure::Unparsable("incomplete judge response".into()))
}

/// A yes or no needs no long thought: without an effort of the person's, the least the model offers.
pub(super) fn least_effort(config: &serde_json::Map<String, Value>, facts: &dyn RouteFacts, provider: &str, model: &str) -> Option<String> {
    // The efforts a person wrote down for a model of their own endpoint are in the configuration only.
    let endpoint = config.get("providers").and_then(|providers| providers.get(provider));
    let own = endpoint.and_then(|endpoint| endpoint.get("modelOverrides")?.get(model)?.get("reasoning")?.get("levels"));
    let row = match own {
        Some(levels) => json!({ "id": model, "reasoningLevels": levels, "customReasoning": true }),
        None => facts.effort_meta(provider, model).unwrap_or_else(|| facts.model_meta(provider, model)),
    };
    let rejected = facts.effort_rejection(provider, model);
    // Such a model's effort is only ever lowered to one it has, so the least is found from below.
    ["minimal", "low", "medium", "high"].iter().find_map(|effort| mixdog_ai::effort::coerce_effort_for(provider, &row, effort, rejected.as_ref()))
}
