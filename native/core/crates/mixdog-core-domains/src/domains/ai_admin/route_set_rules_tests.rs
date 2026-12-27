//! `route/set` and `fast/set` over inline routes: what a selection asks of the runtime (the write's options, a session-only
//! request completed against the live route) and the paths through the real service that answer without a write or refuse.

use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use mixdog_ai::catalog::CatalogService;
use mixdog_ai::catalog::CatalogSnapshot;
use mixdog_ai::catalog::ModelsDevSource;
use mixdog_ai::oauth::CredentialIo;
use mixdog_ai::service::admin_route::Obj;
use mixdog_ai::service::admin_route::window_meta_of;
use mixdog_core_api::domain::provider::DeliveryState;
use mixdog_core_api::domain::provider::ErrorKind;
use mixdog_core_api::domain::provider::ProviderError;
use mixdog_core_api::domain::provider::WireRequest;
use mixdog_core_api::error::CoreError;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_api::mock::MockStatePublisher;
use mixdog_core_base::support::testing::request;
use mixdog_core_base::support::testing::scopes;
use mixdog_core_base::support::testing::value;
use mixdog_core_base::support::testing::with_op;
use mixdog_core_config::config::AgentRoutes;
use mixdog_core_config::config::Config;
use mixdog_core_config::config::ConfigLanes;
use mixdog_core_config::config::hidden_agents::hidden_agents;
use mixdog_core_ports::ports::route::ChatRouteSetter;
use mixdog_core_ports::ports::route::FollowOptions;
use mixdog_core_ports::ports::route::Followed;
use mixdog_core_ports::ports::route::Route;
use mixdog_core_ports::ports::route_write::RouteWriter;
use mixdog_tools::orch::util::PortError;
use serde_json::Value;
use serde_json::json;

use super::agent_route_service::AgentRouteSetter;
use super::chain::RouteContext;
use super::chain::RouteFacts;
use super::model_list::ModelListService;
use super::route_service::LiveControls;
use super::route_service::RouteService;
use super::route_service::SessionFollow;
use super::route_set_service::FAST_SET;
use super::route_set_service::ROUTE_SET;
use super::route_set_service::RouteSetService;

fn obj(value: Value) -> Obj {
    value.as_object().cloned().expect("an object")
}

fn live() -> Value {
    json!({ "provider": "openai", "model": "gpt-5", "effort": "high", "fast": false })
}

/// What the world answers: the model row the catalog holds and which providers can go fast.
struct Facts {
    meta: Value,
    fast: bool,
}

#[async_trait]
impl RouteFacts for Facts {
    fn is_known(&self, _: &str, _: &Obj) -> bool {
        true
    }
    async fn ensure_ready(&self, _: &Obj, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn model_meta(&self, _: &str, _: &str) -> Value {
        self.meta.clone()
    }
    fn window_meta(&self, _: &str, _: &str, meta: &Value) -> Option<Value> {
        window_meta_of(Some(meta), None).cloned()
    }
    fn catalog_knows(&self, _: &str, _: &str) -> bool {
        true
    }
    fn fast_capable(&self, _: &str, _: &Value, _: Option<&str>, _: &Value) -> bool {
        self.fast
    }
    fn ultrafast_capable(&self, _: &str, _: &Value) -> bool {
        false
    }
}

/// The live route of the one thread, and how often a session was asked to follow.
struct Writer {
    route: Mutex<Route>,
}

#[async_trait]
impl RouteWriter for Writer {
    fn route(&self, _: &ThreadId) -> Route {
        self.route.lock().unwrap().clone()
    }
    fn set_route_state(&self, _: &ThreadId, route: Route) {
        *self.route.lock().unwrap() = route;
    }
    fn generation(&self, _: &ThreadId) -> u64 {
        0
    }
    async fn refresh_route_effort(&self, _: &ThreadId, _: Option<Value>, _: bool, _: Option<u64>) -> Result<Option<Route>, PortError> {
        Ok(None)
    }
    fn refresh_statusline_usage(&self, _: &ThreadId, _: &Route) {}
}

#[derive(Default)]
struct Session {
    follows: Mutex<Vec<FollowOptions>>,
    selected: Mutex<Option<Route>>,
}

#[async_trait]
impl SessionFollow for Session {
    async fn tuning_pick(&self, _: &ThreadId) -> Result<Option<Route>, PortError> {
        Ok(self.selected.lock().unwrap().clone())
    }
    fn open_lease(&self, _: &ThreadId, origin: Option<u64>) -> u64 {
        origin.unwrap_or(0)
    }
    async fn follow(&self, _: &ThreadId, options: &FollowOptions) -> Result<Followed, PortError> {
        self.follows.lock().unwrap().push(options.clone());
        Ok(Followed::default())
    }
    async fn tune(&self, _: &ThreadId) -> Result<(), PortError> {
        Ok(())
    }
    async fn has_session(&self, _: &ThreadId) -> Result<bool, PortError> {
        Ok(true)
    }
    async fn seat(&self, _: &ThreadId) -> Result<(), PortError> {
        Ok(())
    }
    async fn switch_now(&self, _: &ThreadId) -> Result<Option<Value>, PortError> {
        Ok(None)
    }
}

struct NoControls;

impl LiveControls for NoControls {
    fn sync_live(&self, _: &mut dyn FnMut(&ThreadId)) {}
}

struct Offline;

#[async_trait]
impl mixdog_ai::transport::HttpSend for Offline {
    async fn send(&self, _: WireRequest, _: mixdog_ai::transport::Exchange) -> Result<mixdog_ai::transport::HttpResponse, ProviderError> {
        Err(ProviderError::new(ErrorKind::Transient, DeliveryState::NotSent))
    }
}

/// The Main route agents inherit, and the chain entries that resolve to themselves.
struct Agents;

#[async_trait]
impl RouteContext for Agents {
    fn resolve_main(&self) -> Result<Obj, String> {
        Ok(obj(json!({ "provider": "anthropic", "model": "claude-x" })))
    }
    async fn resolve_chain_entry(&self, entry: &Obj, _: &Obj) -> Result<Obj, String> {
        Ok(entry.clone())
    }
    async fn ensure_ready(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    async fn sender(&self, _: &str) -> Result<Option<super::chain::RouteSender>, String> {
        Ok(None)
    }
}

/// What the agents' chats were told: the agent and the route it takes from its next turn.
#[derive(Default)]
struct Published(Mutex<Vec<(String, Value)>>);

#[async_trait]
impl mixdog_core_ports::ports::domain_sessions::AgentRoutePublisher for Published {
    async fn publish(&self, agent: &str, route: &Value) {
        self.0.lock().unwrap().push((agent.to_owned(), route.clone()));
    }
}

struct Rig {
    service: RouteSetService,
    session: Arc<Session>,
    published: Arc<Published>,
    agent_routes: AgentRoutes,
    file: std::path::PathBuf,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

impl Rig {
    /// The `agent` section of the config file as it is on disk now.
    fn saved_agent(&self) -> Value {
        let file: Value = serde_json::from_slice(&std::fs::read(&self.file).unwrap()).unwrap();
        file["agent"].clone()
    }
}

/// The real route service over the real config file, with the live route `live`, the model row `meta` and whether the model can go fast.
async fn build(meta: Value, fast: bool) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let tokens = mixdog_rt::testing::tokens();
    let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
    let path = dir.path().join("mixdog-config.json");
    std::fs::write(&path, serde_json::to_vec(&json!({ "agent": {} })).unwrap()).unwrap();
    let (config, _) = Config::open(&path, Arc::new(MockStatePublisher::default()), lanes).await.unwrap();
    let io = CredentialIo { read: tokens.interactive_io, write: tokens.durability_io };
    let catalog = Arc::new(
        CatalogService::cold_start(CatalogSnapshot::default(), Vec::new(), ModelsDevSource::new(Arc::new(Offline), dir.path().to_path_buf(), io)).await,
    );
    let models = Arc::new(ModelListService { catalog, config: config.clone(), primary_provider: Arc::new(String::new), host: None });
    let session = Arc::new(Session::default());
    let routes = RouteService {
        config: config.clone(),
        facts: Arc::new(Facts { meta, fast }),
        writer: Arc::new(Writer { route: Mutex::new(obj(live())) }),
        session: session.clone(),
        models,
        controls: Arc::new(NoControls),
    };
    let published = Arc::new(Published::default());
    let agents = AgentRouteSetter {
        routes: AgentRoutes::new(config.clone(), dir.path()),
        config: config.clone(),
        context: Arc::new(Agents),
        publisher: published.clone(),
        hidden: hidden_agents(),
    };
    let ops = scopes(state.path(), "route").await;
    let agent_routes = AgentRoutes::new(config.clone(), dir.path());
    Rig {
        service: RouteSetService { routes: Arc::new(routes), agents: Arc::new(agents), ops },
        session,
        published,
        agent_routes,
        file: path,
        _dirs: (dir, state),
    }
}

fn text(error: CoreError) -> String {
    format!("{error:?}")
}

#[tokio::test]
async fn a_route_that_is_not_an_object_is_an_invalid_request() {
    let rig = build(Value::Null, false).await;
    let params = with_op(json!({ "threadId": "t", "route": "openai/gpt-5" }), 1);
    let error = value(&rig.service, request(ROUTE_SET, params, Some(1))).await.expect_err("refused");
    assert!(matches!(error, CoreError::InvalidParams { .. }), "{error:?}");
}

#[tokio::test]
async fn fast_cannot_be_turned_on_for_a_model_the_catalog_says_has_no_fast_mode() {
    let resolved = json!({ "id": "gpt-5", "provider": "openai", "contextWindow": 400000 });
    let rig = build(resolved, false).await;
    let params = with_op(json!({ "threadId": "t", "on": true }), 1);
    let error = value(&rig.service, request(FAST_SET, params, Some(1))).await.expect_err("refused");
    assert!(text(error).contains("fast mode is not available for openai/gpt-5"));
    let before = rig.saved_agent();
    let params = with_op(json!({ "threadId": "t", "route": { "provider": "openai", "model": "gpt-5", "fast": true, "applyToCurrentSession": true } }), 2);
    let error = value(&rig.service, request(ROUTE_SET, params, Some(2))).await.expect_err("the picker must not silently stage Standard");
    assert!(text(error).contains("fast mode is not available"));
    assert_eq!(rig.saved_agent(), before);
    assert!(rig.session.follows.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_repeated_op_answers_the_first_outcome_without_asking_again() {
    let resolved = json!({ "id": "gpt-5", "provider": "openai", "contextWindow": 400000 });
    let rig = build(resolved, false).await;
    let params = with_op(json!({ "threadId": "t", "on": true }), 7);
    let first = value(&rig.service, request(FAST_SET, params.clone(), Some(7))).await.expect_err("refused");
    let second = value(&rig.service, request(FAST_SET, params, Some(7))).await.expect_err("refused again");
    assert_eq!(text(first), text(second));
}
fn gpt_5_row() -> Value {
    json!({ "id": "gpt-5", "provider": "openai", "contextWindow": 400000 })
}

/// A worker's session still on the model it ran out of quota on is moved onto the model the Lead names, even when the live
/// route already reads that model (an unloaded thread reads the config's route as live).
#[tokio::test]
async fn a_chat_pick_of_the_live_model_moves_a_session_that_runs_another() {
    let rig = build(gpt_5_row(), false).await;
    let thread = ThreadId::from("t");
    *rig.session.selected.lock().unwrap() = Some(obj(json!({ "provider": "openai", "model": "exhausted", "effort": "high", "fast": false })));
    let chats = super::chat_routes::ChatRoutes::new(rig.service.routes.clone());
    let pick = obj(json!({ "provider": "openai", "model": "gpt-5", "sessionOnly": true }));
    chats.set_route(&thread, pick, FollowOptions::default()).await.unwrap();
    assert_eq!(rig.session.follows.lock().unwrap().len(), 1, "the session follows the named model");
}

/// A pick is compared with the whole route the session runs: Fast turned off reaches a session on the live model with Fast
/// on, though the live route already reads Fast off.
#[tokio::test]
async fn a_chat_pick_turning_fast_off_reaches_a_session_on_the_live_model_with_fast_on() {
    let rig = build(gpt_5_row(), true).await;
    let thread = ThreadId::from("t");
    *rig.session.selected.lock().unwrap() = Some(obj(json!({ "provider": "openai", "model": "gpt-5", "effort": "high", "fast": true })));
    let chats = super::chat_routes::ChatRoutes::new(rig.service.routes.clone());
    let pick = obj(json!({ "provider": "openai", "model": "gpt-5", "fast": false, "sessionOnly": true }));
    chats.set_route(&thread, pick, FollowOptions::default()).await.unwrap();
    assert_eq!(rig.session.follows.lock().unwrap().len(), 1, "the session turns Fast off");
}

/// `route/set` (a desktop pick, or a session's route control of another one) compares with the route the target session
/// runs: the live model named for a session still on a fallback moves it.
#[tokio::test]
async fn a_route_set_of_the_live_model_moves_a_session_on_another() {
    let rig = build(gpt_5_row(), false).await;
    *rig.session.selected.lock().unwrap() = Some(obj(json!({ "provider": "openai", "model": "fallback", "effort": "high", "fast": false })));
    let params = with_op(json!({ "threadId": "t", "route": { "provider": "openai", "model": "gpt-5", "sessionOnly": true } }), 3);
    value(&rig.service, request(ROUTE_SET, params, Some(3))).await.expect("an answer");
    assert_eq!(rig.session.follows.lock().unwrap().len(), 1, "the session leaves its fallback");
}

#[tokio::test]
async fn a_selection_saves_the_models_own_settings_and_the_session_follows_it_without_the_main_model_changing() {
    let rig = build(gpt_5_row(), false).await;
    let params = with_op(json!({ "threadId": "t", "route": { "provider": "openai", "model": "gpt-5", "effort": "low" } }), 1);
    let answer = value(&rig.service, request(ROUTE_SET, params, Some(1))).await.expect("an answer");
    assert_eq!(
        (&answer["provider"], &answer["model"], &answer["effort"]),
        (&json!("openai"), &json!("gpt-5"), &json!("low")),
        "the live route is the selection"
    );
    let saved = rig.saved_agent();
    assert_eq!(
        saved["modelSettings"],
        json!({ "openai/gpt-5": { "effort": "low", "fast": false, "modelParameters": {} } }),
        "the model's settings are saved under provider/model"
    );
    assert!(saved.get("presets").is_none() && saved.get("default").is_none(), "a selection keeps the Main model unless it says otherwise: {saved}");
    assert_eq!(rig.session.follows.lock().unwrap().len(), 1, "the addressed session follows the saved route once");
}

#[tokio::test]
async fn a_selection_that_does_not_keep_the_main_model_makes_it_the_lead_preset_and_the_default() {
    let rig = build(gpt_5_row(), false).await;
    let route = json!({ "provider": "openai", "model": "gpt-5", "effort": "low", "keepMainModel": false });
    let params = with_op(json!({ "threadId": "t", "route": route }), 1);
    value(&rig.service, request(ROUTE_SET, params, Some(1))).await.expect("an answer");
    let saved = rig.saved_agent();
    assert_eq!(saved["default"], "workflow-lead");
    assert_eq!(
        saved["presets"],
        json!([{ "id": "workflow-lead", "name": "WORKFLOW LEAD", "type": "agent", "provider": "openai", "model": "gpt-5", "effort": "low", "fast": false, "tools": "full" }])
    );
    assert_eq!(saved["modelSettings"]["openai/gpt-5"]["effort"], "low");
}

/// Coy: the settings name the model of new tasks with its effort, and that choice is the last one, as one in a conversation is.
#[tokio::test]
async fn the_effort_set_for_new_tasks_is_the_one_chosen_last() {
    let rig = build(gpt_5_row(), false).await;
    let kept = || rig.saved_agent()["modelSettings"]["openai/gpt-5"]["effort"].clone();
    let chosen = json!({ "provider": "openai", "model": "gpt-5", "effort": "low", "applyToCurrentSession": true, "keepMainModel": true });
    value(&rig.service, request(ROUTE_SET, with_op(json!({ "threadId": "t", "route": chosen }), 1), Some(1))).await.expect("an answer");
    assert_eq!(kept(), "low");
    let set = |agent: &str, effort: &str, op| with_op(json!({ "agentId": agent, "route": { "provider": "openai", "model": "gpt-5", "effort": effort } }), op);
    value(&rig.service, request(ROUTE_SET, set("lead", "high", 2), Some(2))).await.expect("an answer");
    assert_eq!(kept(), "high");
    value(&rig.service, request(ROUTE_SET, set("bench", "low", 3), Some(3))).await.expect("an answer");
    assert_eq!(kept(), "high", "an agent's effort is its own");
}

#[tokio::test]
async fn explicit_effort_is_saved_and_fast_can_be_toggled() {
    let rig = build(gpt_5_row(), false).await;
    let thread = ThreadId::from("t");
    let explicit = rig.service.routes.set_effort(&thread, &json!("low"), false).await.unwrap();
    assert_eq!(explicit["effort"], "low");
    let saved_explicit = rig.saved_agent();
    assert_eq!(saved_explicit["modelSettings"]["openai/gpt-5"]["effort"], "low");
    let fast_rig = build(gpt_5_row(), true).await;
    let params = with_op(json!({ "threadId": "t", "route": { "fast": true } }), 2);
    let answer = value(&fast_rig.service, request(ROUTE_SET, params, Some(2))).await.expect("fast toggle");
    assert_eq!(answer["fast"], true);
}

#[tokio::test]
async fn a_session_only_change_writes_nothing_to_the_config_file() {
    let rig = build(gpt_5_row(), false).await;
    let before = rig.saved_agent();
    let params = with_op(json!({ "threadId": "t", "route": { "sessionOnly": true, "effort": "low" } }), 1);
    let answer = value(&rig.service, request(ROUTE_SET, params, Some(1))).await.expect("an answer");
    assert_eq!(answer["effort"], "low", "the live route took it");
    assert_eq!(rig.saved_agent(), before, "the file is as it was");
    assert_eq!(rig.session.follows.lock().unwrap().len(), 1, "the session follows the new live route");
}

#[tokio::test]
async fn an_agents_route_is_saved_for_the_agent_and_its_chats_are_told_once_per_change() {
    let rig = build(gpt_5_row(), false).await;
    let set = |op: u64| with_op(json!({ "agentId": "bench", "route": { "provider": "openai", "model": "gpt-5" } }), op);
    let first = value(&rig.service, request(ROUTE_SET, set(1), Some(1))).await.expect("an answer");
    assert_eq!((&first["provider"], &first["model"]), (&json!("openai"), &json!("gpt-5")));
    let own = rig.agent_routes.own_route("bench").await.unwrap();
    assert_eq!((&own["provider"], &own["model"]), (&json!("openai"), &json!("gpt-5")), "the agent holds its own route now");
    assert_eq!(rig.published.0.lock().unwrap().len(), 1, "it left the Main route it inherited, so its chats are told");
    assert_eq!(rig.published.0.lock().unwrap()[0].0, "bench");
    value(&rig.service, request(ROUTE_SET, set(2), Some(2))).await.expect("an answer");
    assert_eq!(rig.published.0.lock().unwrap().len(), 1, "the same route again tells nobody");
    assert!(rig.session.follows.lock().unwrap().is_empty(), "an agent's route moves no session");
}

#[tokio::test]
async fn null_takes_an_agents_own_model_away_and_leaves_its_switch() {
    let rig = build(gpt_5_row(), false).await;
    let call = async |op: u64, params: Value| value(&rig.service, request(ROUTE_SET, with_op(params, op), Some(op))).await;
    let route = json!({ "provider": "openai", "model": "gpt-5", "fallbacks": [{ "provider": "anthropic", "model": "claude-y" }], "disabled": false });
    for (op, off) in [(1, false), (3, true)] {
        let mut route = route.clone();
        route["disabled"] = json!(off);
        call(op, json!({ "agentId": "bench", "route": route })).await.expect("an answer");
        call(op + 1, json!({ "agentId": "bench", "route": null })).await.expect("an answer");
        assert_eq!(rig.agent_routes.own_route("bench").await.unwrap(), json!({}), "with its fallbacks");
        assert_eq!(rig.saved_agent()["agents"], json!({}));
        assert_eq!(rig.agent_routes.is_disabled("bench"), off);
    }
    let error = call(5, json!({ "route": null })).await.expect_err("the main model cannot be taken away");
    assert!(text(error).contains("an object"));
}
