//! `setAgentRoute`: saving, clearing, switching off and switching on an agent's own route, and what each answers and publishes.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use mixdog_ai::service::admin_route::Obj;
use mixdog_core_api::mock::MockStatePublisher;
use mixdog_core_config::config::agent_routes::stored_file_of;
use mixdog_core_config::config::{AgentRoutes, Config, ConfigLanes};
use mixdog_core_ports::ports::domain_sessions::AgentRoutePublisher;
use serde_json::{Value, json};

use mixdog_core_ports::ports::route_facts::{AgentAnswer, AgentAsk};

use super::agent_route_service::AgentRouteSetter;
use super::chain::{RouteContext, RouteSender};

/// The route provider an agent outside the loop serves.
const AGENT: &str = "acp-agent";

/// A provider that the person has removed.
const GONE: &str = "custom-gone";

struct Context;

#[async_trait]
impl RouteContext for Context {
    fn resolve_main(&self) -> Result<Obj, String> {
        Ok(json!({ "provider": "openai-oauth", "model": "main-model" }).as_object().unwrap().clone())
    }
    async fn resolve_chain_entry(&self, requested: &Obj, _: &Obj) -> Result<Obj, String> {
        if requested.get("provider") == Some(&json!(GONE)) {
            return Err(format!("unknown provider: {GONE}"));
        }
        Ok(requested.clone())
    }
    async fn ensure_ready(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    async fn sender(&self, provider: &str) -> Result<Option<RouteSender>, String> {
        Ok((provider == AGENT).then(|| RouteSender::Agent(Arc::new(Unasked))))
    }
}

/// An agent a route save asks nothing.
struct Unasked;

#[async_trait]
impl AgentAsk for Unasked {
    async fn ask(&self, _: &str, _: Option<&str>, _: &str, _: &str) -> Result<AgentAnswer, String> {
        unreachable!("a route save asks no agent")
    }
}

#[derive(Default)]
struct Published(Mutex<Vec<Value>>);

#[async_trait]
impl AgentRoutePublisher for Published {
    async fn publish(&self, agent_id: &str, route: &Value) {
        self.0.lock().unwrap().push(json!({ "id": agent_id, "provider": route["provider"], "model": route["model"] }));
    }
}

async fn rig() -> (AgentRouteSetter, Arc<Published>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let path = dir.path().join("mixdog-config.json");
    std::fs::write(&path, serde_json::to_vec(&stored_file_of(&json!({}))).unwrap()).unwrap();
    let (config, _) = Config::open(path, Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let published = Arc::new(Published::default());
    let setter = AgentRouteSetter {
        routes: AgentRoutes::new(config.clone(), dir.path()),
        config,
        context: Arc::new(Context),
        publisher: published.clone(),
        hidden: HashSet::from(["maintainer".to_owned()]),
    };
    (setter, published, dir)
}

fn request(value: Value) -> Obj {
    value.as_object().unwrap().clone()
}

#[tokio::test]
async fn an_agent_that_does_not_exist_or_is_internal_has_no_route_to_set() {
    let (setter, _, _dir) = rig().await;
    assert_eq!(setter.set_agent_route("   ", &request(json!({ "provider": "openai", "model": "m" }))).await.unwrap_err(), "unknown agent \"   \"");
    assert_eq!(
        setter.set_agent_route("maintainer", &request(json!({ "provider": "openai", "model": "m" }))).await.unwrap_err(),
        "agent \"maintainer\" is internal and has no configurable route"
    );
}

#[tokio::test]
async fn a_saved_route_is_stored_answered_and_published_once() {
    let (setter, published, _dir) = rig().await;
    let saved = setter.set_agent_route("reviewer", &request(json!({ "provider": "openai", "model": "gpt-5" }))).await.unwrap();
    assert_eq!((saved["provider"].clone(), saved["model"].clone()), (json!("openai"), json!("gpt-5")));
    let own = setter.routes.own_route("reviewer").await.unwrap();
    assert_eq!((own["provider"].clone(), own["model"].clone()), (json!("openai"), json!("gpt-5")));
    assert_eq!(*published.0.lock().unwrap(), [json!({ "id": "reviewer", "provider": "openai", "model": "gpt-5" })]);

    setter.set_agent_route("reviewer", &request(json!({ "provider": "openai", "model": "gpt-5" }))).await.unwrap();
    assert_eq!(published.0.lock().unwrap().len(), 1, "the chats already run this route");
}

#[tokio::test]
async fn a_fallback_whose_provider_is_gone_is_no_obstacle_to_a_change_beside_it() {
    let (setter, _, _dir) = rig().await;
    let (gone, other) = (json!({ "provider": GONE, "model": "coder" }), json!({ "provider": "openai", "model": "gpt-5" }));
    let stored = json!({ "provider": "anthropic", "model": "claude-x", "fallbacks": [gone, other] });
    setter.routes.save_route("reviewer", stored, false).await.unwrap();
    let set = async |fallbacks: Value| {
        let change = json!({ "provider": "anthropic", "model": "claude-x", "effort": "high", "fallbacks": fallbacks });
        setter.set_agent_route("reviewer", &request(change)).await
    };
    let kept = set(json!([gone, other])).await.unwrap();
    assert_eq!((&kept["effort"], &kept["fallbacks"]), (&json!("high"), &json!([gone, other])));
    assert_eq!(set(json!([gone])).await.unwrap()["fallbacks"], json!([gone]), "the other one is taken away");
    // What the change is about has to be there.
    let changed = json!([{ "provider": GONE, "model": "coder", "effort": "low" }]);
    assert_eq!(set(changed).await.unwrap_err(), format!("unknown provider: {GONE}"));
    let first = setter.set_agent_route("reviewer", &request(json!({ "provider": GONE, "model": "coder" }))).await;
    assert_eq!(first.unwrap_err(), format!("unknown provider: {GONE}"));
    assert_eq!(set(json!([])).await.unwrap().get("fallbacks"), None);
}

#[tokio::test]
async fn naming_only_a_model_keeps_the_stored_provider() {
    let (setter, _, _dir) = rig().await;
    setter.set_agent_route("reviewer", &request(json!({ "provider": "openai", "model": "gpt-5" }))).await.unwrap();
    let changed = setter.set_agent_route("reviewer", &request(json!({ "model": "gpt-6" }))).await.unwrap();
    assert_eq!((changed["provider"].clone(), changed["model"].clone()), (json!("openai"), json!("gpt-6")));
}
