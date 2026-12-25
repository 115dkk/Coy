//! Coy: who goes on when a safeguard has stopped an answer, as the requests show it. It is one value for the process, and nextest gives every
//! test a process of its own.

use std::sync::Arc;

use mixdog_ai::providers::anthropic::{AnthropicCodec, AnthropicConfig, Flavor};
use mixdog_ai::service::when_stopped::{adopt, provider_picks};
use mixdog_core_api::domain::provider::{Content, Message, ModelRequest, RequestOptions, Role, WireCodec};
use serde_json::{Value, json};

/// Whether a request asks for the provider's fallback, in its body and by its beta header.
fn asks(flavor: Flavor, kind: Option<&str>) -> (bool, bool) {
    let codec = AnthropicCodec::new(flavor, AnthropicConfig::new(Arc::new(|_: &str| None)));
    let options = RequestOptions { request_kind: kind.map(str::to_owned), ..RequestOptions::default() };
    let messages = vec![Message::new(Role::User, Content::Text("hi".into()))];
    let sent = codec.encode(&ModelRequest { model: "claude-opus-5".into(), messages, tools: Vec::new(), options }).expect("encodes");
    let body: Value = serde_json::from_slice(&sent.body).expect("a JSON body");
    (body.get("fallbacks").is_some(), sent.headers.iter().any(|(name, value)| name == "anthropic-beta" && value.contains("server-side-fallback")))
}

#[test]
fn no_request_asks_the_provider_once_the_person_has_picked_a_model_or_nobody() {
    let says = |stored: Value| adopt(json!({ "whenStopped": stored }).as_object().unwrap());
    let every = |expected: bool| {
        for flavor in [Flavor::ApiKey, Flavor::OAuth] {
            for kind in [None, Some("summary"), Some("side-question")] {
                assert_eq!(asks(flavor, kind), (expected, expected), "{flavor:?} {kind:?}");
            }
        }
    };
    every(true);
    says(json!({ "by": "model", "route": { "provider": "openai", "model": "gpt-5.5" } }));
    every(false);
    says(json!({ "by": "nobody" }));
    every(false);
    says(json!({ "by": "provider" }));
    every(true);
    says(json!({ "by": "model" }));
    assert!(provider_picks(), "a choice that does not read is as none");
}
