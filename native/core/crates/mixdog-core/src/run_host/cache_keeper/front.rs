//! A rewrite loses the history, not the tools and instructions before it (ADR 0026, decision 11).

use mixdog_agent::compact::estimate::{IMAGE_TOKEN_ALLOWANCE, MediaMeter, MessageMeter, PartMeter};
use mixdog_agent::compact::pressure::starting_items;
use mixdog_agent::compact::tool_schema::{RequestTools, estimate_request_reserve_tokens};
use mixdog_ai::service::routes::writes_tail_breakpoint;
use mixdog_app_protocol::v2::cache::CacheFront;
use mixdog_core_api::domain::cache_tail::{TTL_1H_MS, TTL_5M_MS};
use mixdog_core_api::domain::provider::{CacheTier, Content, ContentPart, Role};
use mixdog_core_prompt::prompt::blocks::{BASE_KEY, CORE_KEY, STABLE_KEY, TIER3_KEY};
use sha2::{Digest, Sha256};

use super::*;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Front {
    tokens: u64,
    touched_at: i64,
    ttl_ms: i64,
    signature: String,
}

/// Keep neither the prompt nor the schemas in the touch file. The environment follows the last
/// mark, and a clear resets it without changing the instructions that precede it.
fn signature(header: &Header) -> Option<String> {
    let core = if header.get("bp3EnvSplit") == Some(&Value::Bool(true)) { CORE_KEY } else { TIER3_KEY };
    let fields = [
        BASE_KEY,
        STABLE_KEY,
        core,
        "promptIdentity",
        "tools",
        "toolProfile",
        "deferredNativeTools",
        "deferredToolCatalog",
        "deferredLateToolCatalog",
        "deferredDiscoveredTools",
        "wireRoute",
    ];
    let bytes = serde_json::to_vec(&(next_route(header), fields.map(|key| header.get(key)))).ok()?;
    Some(format!("{:x}", Sha256::digest(bytes)))
}

// A settled request carries no attachment store. Use the gauge's flat allowance for unknown media.
struct SentMedia;

impl MediaMeter for SentMedia {
    fn part(&self, _: &ContentPart) -> PartMeter {
        PartMeter { text: String::new(), tokens: IMAGE_TOKEN_ALLOWANCE }
    }
}

pub(super) fn measure(side: &SideMaterial, reply: &ModelResponse, header: Option<&Header>, at: i64, context_tokens: u64) -> Option<Front> {
    let header = header?;
    let request = &side.request;
    let strategy = request.options.model_parameters.as_ref().and_then(|params| params.get("cacheStrategy"));
    if context_tokens == 0
        || (reply.usage.cache_read_tokens == 0 && reply.usage.cache_write_tokens == 0)
        || !is_kept(header)
        || request.options.wire_pin.as_ref().is_some_and(|pin| pin.wire != "messages")
        || !writes_tail_breakpoint(&canonical_route_provider(side.provider.id().as_str()), strategy)
    {
        return None;
    }
    // Anthropic's body marks the last block of each tier. Tools precede both, with no mark of their own.
    let layer = |key: &str| match strategy.and_then(|s| s.get(key)).and_then(Value::as_str) {
        Some("none") => None,
        Some("5m") => Some(TTL_5M_MS),
        _ => Some(TTL_1H_MS),
    };
    let system = layer("system");
    let tier3 = layer("tier3").map(|ttl| ttl.min(system.unwrap_or(ttl)));
    let meter = MessageMeter { media: &SentMedia, replay_owner: side.provider.id() };
    let tools = estimate_request_reserve_tokens(&RequestTools { native: &[], defined: &request.tools });
    let mut prefix = tools;
    let mut total = tools;
    let mut marked = None;
    for message in &request.messages {
        let cost = meter.wire_message(message);
        total += cost;
        if message.role != Role::System || message.cache_tier == Some(CacheTier::Env) {
            continue;
        }
        let empty = match &message.content {
            Content::Text(text) => text.trim().is_empty(),
            Content::Parts(parts) => !parts.iter().any(|part| matches!(part, ContentPart::Text(text, _) if !text.trim().is_empty())),
        };
        if empty {
            continue;
        }
        prefix += cost;
        if let Some(ttl) = if message.cache_tier == Some(CacheTier::Tier3) { tier3 } else { system } {
            marked = Some((prefix, ttl));
        }
    }
    let (prefix, ttl_ms) = marked?;
    let tokens = starting_items(&[prefix as f64, (total - prefix) as f64], context_tokens)[0];
    (tokens > 0).then_some(Front { tokens, touched_at: at, ttl_ms: ttl_ms as i64, signature: signature(header)? })
}

impl Front {
    fn touch(&mut self, at: i64) {
        self.touched_at = self.touched_at.max(at);
    }

    fn shown(&self, header: &Header, now: i64) -> Option<CacheFront> {
        let expires_at = self.touched_at.saturating_add(self.ttl_ms);
        (now < expires_at && self.signature == signature(header)?).then_some(CacheFront { tokens: self.tokens, expires_at })
    }
}

impl CacheKeeper {
    pub(super) fn front(&self, thread: &ThreadId, header: &Header, status: &Status) -> Option<CacheFront> {
        if status.state != State::Gone(GoneWhy::Rewritten) {
            return None;
        }
        self.sent(thread.as_str())?.front?.shown(header, self.now())
    }

    /// The fork or refresh read the original front. It is not a new main request.
    pub(in crate::run_host) fn touch_front(&self, thread: &ThreadId, at: i64) {
        let Some(mut sent) = self.sent(thread.as_str()) else { return };
        let Some(front) = &mut sent.front else { return };
        if !sent.rewritten && at > front.touched_at {
            front.touch(at);
            self.parts.touches.record_entry(thread.as_str(), Some(sent.json()));
        }
    }
}

#[cfg(test)]
mod tests {
    use mixdog_core_api::domain::mock::MockProvider;
    use mixdog_core_api::domain::provider::{Content, Message, ModelRequest, RequestOptions, Usage};
    use mixdog_core_prompt::prompt::blocks::request_system_messages;

    use super::*;

    fn header() -> Header {
        json!({
            "provider": "anthropic", "model": "claude", "bp3EnvSplit": true,
            "promptBase": "same", "bp3CoreContext": "same", "promptEnv": "same"
        })
        .as_object()
        .unwrap()
        .clone()
    }

    fn sent(header: &Header, strategy: Value) -> SideMaterial {
        let mut provider = MockProvider::new([]);
        provider.id = text_of(header, "provider").into();
        let mut messages = request_system_messages(header);
        messages.push(Message::new(Role::User, Content::Text("same".into())));
        let options = RequestOptions { model_parameters: Some(json!({ "cacheStrategy": strategy })), ..RequestOptions::default() };
        let request = ModelRequest { model: "claude".into(), messages, tools: Vec::new(), options };
        SideMaterial { request: Arc::new(request), provider: Arc::new(provider) }
    }

    fn read() -> ModelResponse {
        ModelResponse { usage: Usage { cache_read_tokens: 15, input_tokens: 5, ..Usage::default() }, ..ModelResponse::default() }
    }

    #[test]
    fn a_front_needs_usage_and_a_system_breakpoint_on_the_wire() {
        let mut header = header();
        let strategy = json!({ "tools": "1h", "system": "none", "tier3": "none", "messages": "1h" });
        assert!(measure(&sent(&header, strategy), &read(), Some(&header), 1_000, 20).is_none());
        let side = sent(&header, json!({}));
        assert!(measure(&side, &ModelResponse::default(), Some(&header), 1_000, 20).is_none());
        assert!(measure(&side, &read(), Some(&header), 1_000, 0).is_none());
        assert!(measure(&side, &read(), None, 1_000, 20).is_none());
        header.insert("provider".into(), json!("openai"));
        assert!(measure(&sent(&header, json!({ "system": "1h" })), &read(), Some(&header), 1_000, 20).is_none());
        header.insert("provider".into(), json!("openrouter"));
        let mut gateway = sent(&header, json!({ "system": "1h" }));
        let pin = json!({ "provider": "openrouter", "model": "claude", "wire": "chat" });
        Arc::make_mut(&mut gateway.request).options.wire_pin = mixdog_core_api::domain::provider::WirePin::from_route(&pin);
        assert!(measure(&gateway, &read(), Some(&header), 1_000, 20).is_none(), "a strategy cannot mark a chat request");
    }

    #[test]
    fn the_last_mark_includes_earlier_layers_and_cannot_outlive_them() {
        let header = header();
        let write = ModelResponse { usage: Usage { cache_write_tokens: 10, input_tokens: 10, ..Usage::default() }, ..ModelResponse::default() };
        for (system, tier3, tokens) in [("5m", "none", 5), ("5m", "1h", 10), ("1h", "5m", 10), ("none", "5m", 10)] {
            let side = sent(&header, json!({ "system": system, "tier3": tier3 }));
            let front = measure(&side, &write, Some(&header), 1_000, 20).unwrap();
            assert_eq!(json!(front.shown(&header, 2_000)), json!({ "tokens": tokens, "expiresAt": 301_000 }), "{system} / {tier3}");
        }
    }

    #[test]
    fn a_stored_front_follows_the_latest_read_but_not_a_change_of_tools_or_instructions() {
        let mut header = header();
        header.insert("tools".into(), json!([{"name":"read","description":"original"}]));
        let mut side = sent(&header, json!({}));
        Arc::make_mut(&mut side.request).tools.push(mixdog_core_api::domain::provider::ToolDefinition {
            name: "read".into(),
            description: "original".into(),
            input_schema: Value::Null,
            defer_loading: false,
            freeform: None,
        });
        let mut front = measure(&side, &read(), Some(&header), 1_000, 20).unwrap();
        front.touch(31_000);
        front.touch(30_000);
        let front: Front = serde_json::from_value(json!(front)).unwrap();
        header.insert("promptEnv".into(), json!("reset on clear"));
        header.insert("promptFoldPending".into(), json!(true));
        let shown = front.shown(&header, 3_601_000).unwrap();
        assert!(shown.tokens > 10, "the tools precede the system breakpoint");
        assert_eq!(shown.expires_at, 3_631_000);
        for (key, value) in [
            ("tools", json!([{"name":"read","description":"new"}])),
            ("promptBase", json!("changed")),
            ("bp3CoreContext", json!("changed")),
            ("promptIdentity", json!({"systemPrompt":"new instructions"})),
            ("toolProfile", json!("headless")),
            ("account", json!("other")),
            ("model", json!("other")),
            ("provider", json!("other")),
        ] {
            let mut changed = header.clone();
            changed.insert(key.into(), value);
            assert!(front.shown(&changed, 3_601_000).is_none(), "{key}");
        }
    }

    #[test]
    fn the_front_counts_the_marked_system_prefix_not_the_environment_or_history() {
        let header = header();
        let side = sent(&header, json!({ "messages": "5m" }));
        let front = measure(&side, &read(), Some(&header), 1_000, 20).unwrap();
        // Two of four equally sized messages. The tail's five minutes are not the system's hour.
        assert_eq!(json!(front.shown(&header, 3_600_999)), json!({ "tokens": 10, "expiresAt": 3_601_000 }));
        assert!(front.shown(&header, 3_601_000).is_none());
    }
}
