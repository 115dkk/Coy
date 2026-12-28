//! The workflow sections push the values of the actions and only what changed, over the real `Config` and the real op scopes, with
//! no pack on disk.

#![allow(clippy::disallowed_methods, reason = "test setup: seeds config files on the test thread")]

use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use mixdog_core_api::mock::MockStatePublisher;
use serde_json::Value;
use serde_json::json;

use super::WorkflowConfig;
use super::WorkflowHost;
use super::WorkflowPaths;
use super::ids::Doc;
use crate::config::Config;
use crate::config::ConfigLanes;
use mixdog_core_base::support::testing::scopes;

struct Host {
    main: Mutex<Value>,
    custom_agents: Vec<String>,
    capable: bool,
    adopted: Mutex<Vec<Value>>,
}

#[async_trait]
impl WorkflowHost for Host {
    fn main_route(&self) -> Value {
        self.main.lock().unwrap().clone()
    }
    async fn adopt_lead_route(&self, selection: Value) {
        // The session resolves the selection into the live route (`modelParameters` included).
        let mut route = selection.clone();
        route.as_object_mut().unwrap().entry("modelParameters").or_insert(json!({}));
        *self.main.lock().unwrap() = route;
        self.adopted.lock().unwrap().push(selection);
    }
    async fn custom_agent_ids(&self) -> Vec<String> {
        self.custom_agents.clone()
    }
    fn provider_available(&self, _provider: &str) -> bool {
        true
    }
    fn agent_provider(&self, provider: &str) -> bool {
        provider == "acp-antigravity"
    }
    fn require_local_provider_management(&self) -> Result<(), String> {
        Ok(())
    }
    fn normalize_stored_custom_config(&self, entry: &Value) -> Result<Value, String> {
        Ok(entry.clone())
    }
    async fn after_credential_change(&self) {}
    async fn ensure_providers_ready(&self, providers: Doc) -> Result<(), String> {
        if providers.contains_key("anthropic") {
            return Err("sign in first".into());
        }
        Ok(())
    }
    async fn lookup_model_meta(&self, provider: &str, model: &str) -> Option<Value> {
        match model {
            "absent" => None,
            "withdrawn" => Some(json!({ "id": model, "provider": provider })),
            _ => Some(json!({ "id": model, "provider": provider, "name": model })),
        }
    }
    fn web_search_capable(&self, _provider: &str, _meta: Option<&Value>) -> bool {
        self.capable
    }
    fn fast_capable(&self, _: &str, _: Option<&Value>, _: Option<&str>, _: Option<&Value>) -> bool {
        false
    }
    fn web_search_route_saved(&self, _route: &Value) {}
}

fn doc(value: Value) -> Doc {
    value.as_object().unwrap().clone()
}

fn host() -> Host {
    Host { main: Mutex::new(json!({})), custom_agents: Vec::new(), capable: false, adopted: Mutex::default() }
}

#[test]
fn a_completion_stores_the_lead_route_and_the_agent_routes_it_was_sent() {
    let before = doc(json!({ "agents": { "maintainer": { "provider": "openai", "model": "old" }, "explore": { "provider": "openai", "model": "keep" } } }));
    let payload = json!({
        "workflowRoutes": { "lead": { "provider": "openai", "model": "gpt-5" }, "agent": { "provider": "openai", "model": "w" }, "memory": null },
        "agentRoutes": { "explore": null, "unlisted": { "provider": "openai", "model": "x" } },
    });
    let done = super::onboarding::completed(&before, &payload, &json!({}), &[], "2026-01-01T00:00:00Z").unwrap();
    assert_eq!(done.lead.as_ref().unwrap()["model"], "gpt-5");
    assert_eq!(done.after["default"], "workflow-lead");
    let presets = done.after["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0]["id"], "workflow-lead");
    let agents = done.after["agents"].as_object().unwrap();
    assert_eq!(agents.keys().collect::<Vec<_>>(), ["worker"], "memory and explore were cleared, an unlisted agent was ignored");
    assert_eq!(agents["worker"]["model"], "w");
    assert_eq!(done.after["onboarding"]["completed"], true);
    assert_eq!(done.after["onboarding"]["completedAt"], "2026-01-01T00:00:00Z");
}

#[test]
fn a_completion_adopts_a_sent_default_route_and_a_custom_agent_may_be_routed() {
    let payload = json!({ "defaultRoute": { "provider": "openai", "model": "gpt-5" }, "agentRoutes": { "mine": { "provider": "openai", "model": "m" } } });
    let done = super::onboarding::completed(&Doc::new(), &payload, &json!({}), &["mine".to_owned()], "now").unwrap();
    assert_eq!(done.lead.as_ref().unwrap()["model"], "gpt-5");
    assert_eq!(done.after["default"], "workflow-lead");
    assert_eq!(done.after["agents"]["mine"]["model"], "m");
    assert!(super::onboarding::completed(&Doc::new(), &Value::Null, &json!({}), &[], "now").is_err());
}

#[test]
fn model_preferences_are_stored_per_model_and_a_custom_provider_keeps_its_visibility_in_its_overrides() {
    let host = host();
    let plain = doc(json!({ "modelSettings": { "openai/gone": { "favorite": true } } }));
    let changes = json!([{ "model": "a", "hidden": true, "favorite": true }, { "model": "gone", "favorite": false }]);
    let saved = super::prefs::prepare(&plain, &json!("openai"), &changes, &host).unwrap();
    assert_eq!(saved.after["modelSettings"], json!({ "openai/a": { "hidden": true, "favorite": true } }));
    assert_eq!(saved.result, json!({ "provider": "openai", "changed": 2, "customCatalogChanged": false }));
    assert!(!saved.custom_catalog_changed);

    let id = "custom-12345678-1234-1234-1234-123456789abc";
    let custom = doc(json!({ "providers": { id: { "type": "custom", "name": "P" } } }));
    let changes = json!([{ "model": "m", "hidden": true, "favorite": true }]);
    let saved = super::prefs::prepare(&custom, &json!(id), &changes, &host).unwrap();
    assert_eq!(saved.after["modelSettings"], json!({ format!("{id}/m"): { "favorite": true } }));
    assert_eq!(saved.after["providers"][id]["modelOverrides"], json!({ "m": { "hidden": true } }));
    assert_eq!((saved.after["providers"][id]["type"].clone(), saved.after["providers"][id]["enabled"].clone()), (json!("custom"), json!(true)));
    assert!(saved.custom_catalog_changed);
    assert!(super::prefs::prepare(&plain, &json!("nope"), &json!([]), &host).is_err());

    // An outside agent's models keep their marks as a provider's do, though the provider config holds no entry of it.
    let changes = json!([{ "model": "gemini-3.8-flash", "favorite": true }, { "model": "gpt-oss-120b-medium", "hidden": true }]);
    let saved = super::prefs::prepare(&plain, &json!("acp-antigravity"), &changes, &host).unwrap();
    assert_eq!(saved.after["modelSettings"]["acp-antigravity/gemini-3.8-flash"], json!({ "favorite": true }));
    assert_eq!(saved.after["modelSettings"]["acp-antigravity/gpt-oss-120b-medium"], json!({ "hidden": true }));
    assert_eq!(saved.after.get("providers"), None);
}

/// The pushed sections hold what the session actions return (`listPresets`, `getWebSearchRoute`, `listWorkflows`,
/// `getOnboardingStatus`), and a pass pushes only the one whose value changed.
#[tokio::test]
async fn the_sections_push_the_values_of_the_actions_and_only_what_changed() {
    use mixdog_core_api::state::SectionChange;
    use mixdog_protocol::SectionName;

    let dir = tempfile::tempdir().unwrap();
    let (root, data) = (dir.path().join("root"), dir.path().join("data"));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let config_path = dir.path().join("cfg").join("mixdog-config.json");
    std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
    std::fs::write(&config_path, serde_json::to_vec(&crate::config::agent_routes::stored_file_of(&json!({}))).unwrap()).unwrap();
    let (config, _) = Config::open(config_path, Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let host = Arc::new(Host { main: Mutex::new(json!({})), custom_agents: Vec::new(), capable: false, adopted: Mutex::default() });
    let service = WorkflowConfig::new(config.clone(), WorkflowPaths { root, data }, host, scopes(dir.path(), "config").await, &tokens);
    let publisher = MockStatePublisher::default();
    let mut last = [None, None, None, None];

    super::sections::push_changed(&service, &publisher, &mut last).await;
    let first = publisher.published();
    let sections: Vec<(SectionName, Option<String>)> = first.iter().map(|(section, key, _)| (*section, key.clone())).collect();
    assert_eq!(
        sections,
        [(SectionName::Presets, None), (SectionName::WebSearch, None), (SectionName::Workflows, None), (SectionName::Config, Some("onboarding".to_owned())),]
    );
    let pushed = |change: &SectionChange| match change {
        SectionChange::Set(bytes) => serde_json::from_slice::<Value>(bytes).unwrap(),
        other => panic!("{other:?}"),
    };
    assert_eq!(pushed(&first[0].2), service.list_presets());
    assert_eq!(pushed(&first[1].2), service.web_search_route().unwrap());
    assert_eq!(pushed(&first[2].2), service.list_workflows().await.unwrap());
    assert_eq!(pushed(&first[3].2), service.onboarding_status().await.unwrap());
    assert!(pushed(&first[3].2).get("workflowRoutes").is_some(), "the status carries the route summary");

    super::sections::push_changed(&service, &publisher, &mut last).await;
    assert_eq!(publisher.published().len(), 4, "nothing changed, nothing is pushed");

    config
        .update_agent(|doc| {
            doc.insert("presets".into(), json!([{ "id": "mine", "provider": "openai", "model": "gpt-5" }]));
            Ok(())
        })
        .await
        .unwrap();
    super::sections::push_changed(&service, &publisher, &mut last).await;
    let after = publisher.published();
    assert!(after.len() > 4 && after[4].0 == SectionName::Presets, "a changed config pushes the presets again");
    assert!(pushed(&after[4].2).as_array().unwrap().iter().any(|preset| preset["id"] == "mine"));
}

#[tokio::test]
async fn set_web_search_route_validates_acp_providers_through_agent_readiness() {
    struct AcpHost {
        agent_ready: Result<(), String>,
        agent_checked: Mutex<Vec<String>>,
        catalog_checked: Mutex<Vec<Doc>>,
        capable_models: Vec<String>,
    }

    #[async_trait]
    impl WorkflowHost for AcpHost {
        fn main_route(&self) -> Value {
            json!({})
        }
        async fn adopt_lead_route(&self, _: Value) {}
        async fn custom_agent_ids(&self) -> Vec<String> {
            Vec::new()
        }
        fn provider_available(&self, _: &str) -> bool {
            true
        }
        fn agent_provider(&self, provider: &str) -> bool {
            matches!(provider, "acp-antigravity" | "acp-antigravity-cli")
        }
        fn require_local_provider_management(&self) -> Result<(), String> {
            Ok(())
        }
        fn normalize_stored_custom_config(&self, entry: &Value) -> Result<Value, String> {
            Ok(entry.clone())
        }
        async fn after_credential_change(&self) {}
        async fn ensure_providers_ready(&self, providers: Doc) -> Result<(), String> {
            self.catalog_checked.lock().unwrap().push(providers);
            Ok(())
        }
        async fn ensure_agent_provider_ready(&self, provider: &str) -> Result<(), String> {
            self.agent_checked.lock().unwrap().push(provider.to_owned());
            self.agent_ready.clone()
        }
        async fn lookup_model_meta(&self, provider: &str, model: &str) -> Option<Value> {
            Some(json!({ "id": model, "provider": provider }))
        }
        fn web_search_capable(&self, _provider: &str, meta: Option<&Value>) -> bool {
            meta.and_then(|m| m.get("id")).and_then(Value::as_str).is_some_and(|id| self.capable_models.iter().any(|m| m == id))
        }
        fn fast_capable(&self, _: &str, _: Option<&Value>, _: Option<&str>, _: Option<&Value>) -> bool {
            false
        }
        fn web_search_route_saved(&self, _: &Value) {}
    }

    let ready_host = AcpHost {
        agent_ready: Ok(()),
        agent_checked: Mutex::default(),
        catalog_checked: Mutex::default(),
        capable_models: vec!["gemini-3-flash".into(), "gpt-5.2".into()],
    };
    let planned = super::search::plan(
        &Doc::new(),
        &json!({
            "provider": "acp-antigravity",
            "model": "gemini-3-flash",
            "fallbacks": [{ "provider": "openai", "model": "gpt-5.2" }]
        }),
        &ready_host,
    )
    .await
    .unwrap();
    assert_eq!(planned["provider"], "acp-antigravity");
    assert_eq!(planned["model"], "gemini-3-flash");
    assert_eq!(planned["fallbacks"][0]["provider"], "openai");
    assert_eq!(*ready_host.agent_checked.lock().unwrap(), ["acp-antigravity"]);
    assert_eq!(ready_host.catalog_checked.lock().unwrap().len(), 1, "catalog readiness runs only for the hosted fallback");
    assert!(ready_host.catalog_checked.lock().unwrap()[0].contains_key("openai"));
    assert!(!ready_host.catalog_checked.lock().unwrap()[0].contains_key("acp-antigravity"));

    // An own-orchestration or incapable model is refused even when the ACP provider is ready.
    let err = super::search::plan(&Doc::new(), &json!({ "provider": "acp-antigravity", "model": "gemini-pro-orchestrator" }), &ready_host).await.unwrap_err();
    assert!(err.contains("not marked as web-search capable"), "{err}");

    // A signed-out / not-installed ACP agent surfaces its readiness refusal.
    let unready_host = AcpHost {
        agent_ready: Err("Antigravity is signed out. Sign in to it in Settings.".into()),
        agent_checked: Mutex::default(),
        catalog_checked: Mutex::default(),
        capable_models: vec!["gemini-3-flash".into()],
    };
    let err = super::search::plan(&Doc::new(), &json!({ "provider": "acp-antigravity", "model": "gemini-3-flash" }), &unready_host).await.unwrap_err();
    assert!(err.contains("signed out"), "{err}");
    assert!(unready_host.catalog_checked.lock().unwrap().is_empty());
}

/// Coy: who goes on when a safeguard has stopped an answer. A model that nobody can ask is refused when it is picked, and the choice that held stays.
#[tokio::test]
async fn a_model_that_goes_on_is_picked_only_when_somebody_can_ask_it() {
    let host = host();
    let plan = |agent: Value, input: Value| {
        let (agent, host) = (doc(agent), &host);
        async move { super::when_stopped::plan(&agent, &input, host).await }
    };
    let pick = |provider: &str| json!({ "by": "model", "route": { "provider": provider, "model": "m" } });
    assert_eq!(plan(json!({}), pick("openai-api")).await.unwrap(), pick("openai"));
    assert!(plan(json!({}), pick("nowhere")).await.unwrap_err().contains("unknown provider"));
    let gone = "custom-12345678-1234-1234-1234-123456789abc";
    assert!(plan(json!({}), pick(gone)).await.unwrap_err().contains("unknown provider"));
    let own = json!({ "providers": { gone: { "type": "custom", "name": "Mine" } } });
    assert_eq!(plan(own, pick(gone)).await.unwrap(), pick(gone));
    assert!(plan(json!({}), pick("acp-antigravity")).await.unwrap_err().contains("in the middle of a turn"));
    // Nobody goes on, and the model that was picked before is kept for the page. It may be gone by now, and is not asked for.
    let held = json!({ "whenStopped": pick(gone) });
    assert_eq!(plan(held.clone(), json!({ "by": "nobody" })).await.unwrap(), json!({ "by": "nobody", "route": { "provider": gone, "model": "m" } }));
    assert!(plan(held, json!({ "by": "model" })).await.is_err(), "picked again, it has to be there");
}

#[tokio::test]
async fn the_phone_picks_a_reachable_side_chat_model_for_every_conversation_or_leaves_it_to_coy() {
    use mixdog_core_api::Reply;
    use mixdog_core_api::call::CallContext;
    use mixdog_core_api::ids::ConnectionId;
    use mixdog_core_api::state::SectionChange;
    use mixdog_core_base::support::testing::{op, request};
    use mixdog_protocol::{Origin, SectionName};

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mixdog-config.json");
    let agent = json!({ "default": "main", "providers": { "gemini": { "enabled": false } } });
    std::fs::write(&file, json!({ "agent": agent, "sideChat": { "later": 1 } }).to_string()).unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let publisher = Arc::new(MockStatePublisher::default());
    let config = Config::open(file.clone(), publisher.clone(), lanes).await.unwrap().0;
    let paths = WorkflowPaths { root: dir.path().to_owned(), data: dir.path().to_owned() };
    let service = WorkflowConfig::new(config.clone(), paths, Arc::new(host()), scopes(dir.path(), "config").await, &tokens);
    let choose = |n, model: Value| {
        let mut req = request("sideChat/setModel", json!({ "opId": op(n), "model": model }), Some(n));
        req.ctx = CallContext::connection(ConnectionId(1), Origin::Relay, mixdog_rt::CancellationToken::new());
        req
    };
    let picked = || json!(crate::config::side_chat::picked(&config.full()));
    let saved = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(picked(), Value::Null);
    let first = choose(1, json!({ "provider": "openai-api", "model": " m " }));
    let Reply::Value(result) = service.set_side_chat_model(&first).await.unwrap() else { panic!("a value") };
    assert_eq!(result, json!({}));
    let model = json!({ "provider": "openai", "model": "m" });
    assert_eq!(picked(), model);
    let held = saved();
    assert_eq!(held["sideChat"], json!({ "model": model, "later": 1 }));
    assert_eq!(held["agent"], agent);
    for (n, (provider, id)) in
        [("nowhere", "m"), ("acp-antigravity", "m"), ("anthropic", "m"), ("gemini", "m"), ("openai", "withdrawn"), ("openai", " "), ("openai", "not a model")]
            .into_iter()
            .enumerate()
    {
        let req = choose(10 + n as u64, json!({ "provider": provider, "model": id }));
        assert!(service.set_side_chat_model(&req).await.is_err(), "{provider}/{id}");
    }
    // Nobody could be asked about it: that is no reason to refuse it. Who answers is settled anew with each question.
    service.set_side_chat_model(&choose(30, json!({ "provider": "openai", "model": "absent" }))).await.unwrap();
    assert_eq!(picked()["model"], "absent");
    service.set_side_chat_model(&choose(31, model.clone())).await.unwrap();
    let missing = request("sideChat/setModel", json!({ "opId": op(3) }), Some(3));
    assert!(service.set_side_chat_model(&missing).await.is_err());
    assert_eq!(saved(), held);
    assert_eq!(picked(), model);
    service.set_side_chat_model(&choose(2, Value::Null)).await.unwrap();
    service.set_side_chat_model(&first).await.unwrap(); // A duplicate cannot undo the later reset.
    assert_eq!(picked(), Value::Null);
    assert_eq!(saved()["sideChat"], json!({ "model": null, "later": 1 }));
    let told: Vec<Value> = publisher
        .published()
        .into_iter()
        .filter(|(section, key, _)| *section == SectionName::Config && key.as_deref() == Some("sideChat"))
        .map(|(_, _, change)| {
            let SectionChange::Set(bytes) = change else { panic!("a section") };
            serde_json::from_slice(&bytes).unwrap()
        })
        .collect();
    let absent = json!({ "provider": "openai", "model": "absent" });
    assert_eq!(told, [&Value::Null, &model, &absent, &model, &Value::Null].map(|model| json!({ "model": model })));
}

#[tokio::test]
async fn the_choice_for_a_stopped_answer_is_read_and_saved_in_the_agent_config() {
    use mixdog_core_api::call::CallContext;
    use mixdog_core_api::ids::Method;
    use mixdog_core_api::ids::OpId;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mixdog-config.json");
    std::fs::write(&file, json!({ "agent": { "whenStopped": { "by": "claude" }, "default": "main" } }).to_string()).unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let config = Config::open(file.clone(), Arc::new(MockStatePublisher::default()), lanes).await.unwrap().0;
    let paths = WorkflowPaths { root: dir.path().to_owned(), data: dir.path().to_owned() };
    let service = WorkflowConfig::new(config, paths, Arc::new(host()), scopes(dir.path(), "config").await, &tokens);
    let call = |method: &'static str, params: Value| {
        let service = service.clone();
        async move {
            let op = params["opId"].as_str().map(OpId::from);
            let req = mixdog_core_api::CoreRequest { method: Method(method), params, op, ctx: CallContext::internal("test") };
            service.call(&req).await.map(|reply| if let mixdog_core_api::Reply::Value(value) = reply { value } else { panic!("a value") })
        }
    };
    assert_eq!(call("config/getWhenStopped", json!({})).await.unwrap(), json!({ "by": "provider", "unread": true }));
    let saved = call("config/setWhenStopped", json!({ "opId": "0190f3c2-7a31-7c00-8000-000000000001", "input": { "by": "nobody" } })).await.unwrap();
    assert_eq!(saved, json!({ "by": "nobody", "unread": false }));
    let on_disk: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!((&on_disk["agent"]["whenStopped"], &on_disk["agent"]["default"]), (&json!({ "by": "nobody" }), &json!("main")));
    let refused = call("config/setWhenStopped", json!({ "opId": "0190f3c2-7a31-7c00-8000-000000000002", "input": { "by": "model" } })).await;
    assert!(format!("{refused:?}").contains("pick the model that goes on"), "{refused:?}");
}
