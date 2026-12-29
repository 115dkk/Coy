//! The production [`SpawnWorld`] of the agent tool: what `createSpawnPreparer`
//! (`agent-tool/spawn-flow/spawn-prep.mjs`), `createSpawnPlanner` (`spawn-plan.mjs`) and
//! `createDeferredSpawn` (`deferred-spawn.mjs`) borrow from the rest of the runtime, over the
//! daemon's canonical session surface (`standalone/session-service/agent-tree.mjs`). The daemon's
//! surface is canonical and creates children itself, so the in-process builder methods
//! (`ensure_provider`, `prepare_session`, `prewarm_transport`) are never reached and refuse.
//!
//! Spawn admission (`workspaceCwdLock`, `enterWorkerSpawn`) is `SpawnAdmission`
//! (`SessionWorkspaces`, wp-session-39), not this world.

use std::sync::Arc;

use async_trait::async_trait;
use futures::FutureExt;
use futures::future::BoxFuture;
use mixdog_agent::agent_tool::flow::world::{Created, Delegation, SpawnContext, SpawnWorld};
use mixdog_agent::agent_tool::host::{CloseOptions, Sessions};
use mixdog_ai::registry::providers::ProviderRegistry;
use mixdog_ai::service::admin_route::Obj;
use mixdog_core_agents::agents::{AgentDefinitions, is_contact};
use mixdog_core_api::ids::ThreadId;
use mixdog_core_config::config::hidden_agents::hidden_agent;
use mixdog_core_config::config::{Config, agent_disabled};
use mixdog_core_run::run_host::route_chain::{BotRoutes, next_turn_route, route_candidates, same_route_model};
use mixdog_core_session::session::SessionDirectory;
use mixdog_core_session::session::agent_registry::AgentRegistry;
use mixdog_core_session::session::delegation::{acting_agent_of, delegation_chain, delegation_for_new_session};
use mixdog_core_session::session::route_session::RouteStatusline;
use mixdog_store::agent_mode::ULTRACODE_RUN;
use mixdog_store::schema::record::{Header, HeaderChange};
use mixdog_tools::policy::run_policy::RunKind;
use serde_json::{Map, Value, json};

use super::agent_dispatch::PrepareSpec;
use super::agent_world::{RouteWindows, resolve_runtime_spec};
use super::dispatch_sessions::{AdmittedHeader, AgentRoutes, admit_stamped_header_with_windows, apply_fallback_to_preset, rebind_fallback_context};
use super::session_plugins::withheld;
use super::session_tools::{SessionMcp, header_scope};
use super::unattended::UnattendedRunRegistry;

/// `runOfSession(creator)` (`human-gate/delegation.mjs:96`): the schedule or webhook run a
/// session is, as `{ kind, agentId, name }`; a room member's own session is no run here.
#[async_trait]
pub trait SessionRuns: Send + Sync {
    async fn run_of(&self, session: &str) -> Option<Value>;
}

#[async_trait]
impl SessionRuns for UnattendedRunRegistry {
    async fn run_of(&self, session: &str) -> Option<Value> {
        let (run, name) = self.named_run_of(&ThreadId::from(session)).await?;
        let kind = match run.kind {
            RunKind::Schedule => "schedule",
            RunKind::Webhook => "webhook",
            RunKind::Room => return None,
        };
        Some(json!({ "kind": kind, "agentId": run.agent_id, "name": name }))
    }
}

/// The refusal of the in-process builder path: the daemon only creates workers through its
/// canonical surface.
const NO_IN_PROCESS_BUILDER: &str = "agent spawn: this daemon creates workers through its canonical session surface only";

pub struct DirectorySpawnWorld {
    pub config: Config,
    pub bots: Arc<dyn BotRoutes>,
    pub definitions: Arc<AgentDefinitions>,
    pub catalog: Arc<mixdog_ai::catalog::CatalogService>,
    pub registry: Arc<AgentRegistry>,
    /// Closes a child whose parent was cancelled while it was created (`AgentSessions`).
    pub sessions: Arc<dyn Sessions>,
    pub directory: Arc<SessionDirectory>,
    pub providers: Arc<ProviderRegistry>,
    /// The ACP agents a child's route can name.
    pub agents: Option<Arc<dyn AgentRoutes>>,
    pub windows: Arc<dyn RouteWindows>,
    pub statusline: Arc<dyn RouteStatusline>,
    pub runs: Arc<dyn SessionRuns>,
    /// The connected servers' tools: a plugin's own agent has those of its plugin, also when its creator goes without it.
    pub mcp: Arc<dyn SessionMcp>,
}

fn text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(value) => mixdog_js::js_trim(&mixdog_js::value_to_string(value)).to_owned(),
    }
}

/// `resolveAgentSessionPermission(agent, callerPermission)` (`internal-agents.mjs:164`): a hidden
/// agent declared `permission: read` is read-locked, whatever the caller asks; otherwise the
/// caller's permission, else the hidden agent's own, else none.
pub fn resolve_agent_session_permission(agent: &str, caller: Option<&str>) -> Option<String> {
    let own = hidden_agent(agent).and_then(|hidden| hidden.get("permission").and_then(Value::as_str).filter(|p| !p.is_empty()).map(str::to_owned));
    if own.as_deref() == Some("read") {
        return own;
    }
    caller.filter(|permission| !permission.is_empty()).map(str::to_owned).or(own)
}

fn nonempty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

fn row(value: &Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

/// `bridgeRouteForStatusline(preset)` (`helpers.mjs:139`) in the shape the gateway store's
/// `statusline_section` reads: provider and model, the preset's id, name and display, its effort
/// and its fast flag. Nothing without a provider and a model.
fn statusline_route(preset: &Value) -> Option<Map<String, Value>> {
    let (provider, model) = (text(preset.get("provider")), text(preset.get("model")));
    if provider.is_empty() || model.is_empty() {
        return None;
    }
    let mut route = Map::new();
    route.insert("provider".into(), json!(provider));
    route.insert("model".into(), json!(model));
    let effort = text(preset.get("effort"));
    if !effort.is_empty() {
        route.insert("effectiveEffort".into(), json!(effort));
    }
    let display = [preset.get("modelDisplay"), preset.get("display"), preset.get("displayName")]
        .into_iter()
        .map(text)
        .find(|shown| !shown.is_empty())
        .unwrap_or_default();
    let mut shown = Map::new();
    for (key, value) in [("id", text(preset.get("id"))), ("name", text(preset.get("name"))), ("modelDisplay", display)] {
        if !value.is_empty() {
            shown.insert(key.into(), json!(value));
        }
    }
    route.insert("preset".into(), Value::Object(shown));
    if let Some(fast) = preset.get("fast").and_then(Value::as_bool) {
        route.insert("fast".into(), json!(fast));
    }
    Some(route)
}

/// The header `createAgentChild` (`agent-child.mjs`) creates the child with: the record
/// `prepareAgentSession` stamps (`stamped_header`), with the session profile the child adds
/// (`agentTag`, `agent-only` visibility, the host pid, route fallbacks) and the delegation and
/// run its creator gives it (`session-record.mjs:112-118`). With `quota_diverts` a primary out of quota is left at
/// admission; else the child is started on its first ready route once created.
#[allow(clippy::too_many_arguments)]
async fn build_child_header(
    config_store: &Config,
    providers: &ProviderRegistry,
    agents: Option<&dyn AgentRoutes>,
    windows: &dyn RouteWindows,
    directory: &SessionDirectory,
    runs: &dyn SessionRuns,
    spec: &Obj,
    parent: &str,
    owner: &str,
    tag: &str,
    quota_diverts: bool,
) -> Result<Header, String> {
    let preset = spec.get("preset").filter(|p| p.is_object()).cloned().unwrap_or_else(|| json!({}));
    let (provider, model) = (text(preset.get("provider")), text(preset.get("model")));
    let provider = if provider.is_empty() { text(spec.get("provider")) } else { provider };
    let model = if model.is_empty() { text(spec.get("model")) } else { model };
    if provider.is_empty() || model.is_empty() {
        return Err("agent child route is incomplete".into());
    }
    let mut routed = preset.clone();
    routed["provider"] = json!(provider);
    routed["model"] = json!(model);
    let context: Map<String, Value> = ["contextPercent", "contextDefaultPercent", "contextTokens", "selectedContextWindow"]
        .iter()
        .filter_map(|key| spec.get(*key).map(|v| ((*key).to_owned(), v.clone())))
        .collect();
    let agent = nonempty(text(spec.get("agent"))).unwrap_or_else(|| "worker".into());
    let prepare = PrepareSpec {
        agent: agent.clone(),
        preset_name: text(spec.get("presetName")),
        preset: routed,
        runtime_spec: spec.get("runtimeSpec").cloned().unwrap_or_else(|| json!({})),
        context,
        // `prepareAgentSession`: `resolveAgentSessionPermission(agent, permission)`
        // (`session-builder.mjs:93`).
        permission: resolve_agent_session_permission(&agent, spec.get("permission").and_then(Value::as_str)),
        cwd: nonempty(text(spec.get("cwd"))),
        source_type: Some(nonempty(text(spec.get("sourceType"))).unwrap_or_else(|| "agent".into())),
        source_name: Some(nonempty(text(spec.get("sourceName"))).unwrap_or_else(|| agent.clone())),
        task_type: nonempty(text(spec.get("taskType"))),
        parent_session_id: Some(parent.to_owned()),
        owner_session_id: Some(owner.to_owned()),
        skip_role_reminder: false,
        schema_allowed_tools: spec
            .get("schemaAllowedTools")
            .and_then(Value::as_array)
            .map(|tools| tools.iter().filter_map(Value::as_str).map(str::to_owned).collect()),
    };
    let config = config_store.agent();
    let tag_for_runtime = runtime_tag(spec, tag, &agent);
    let AdmittedHeader { mut header, .. } =
        admit_stamped_header_with_windows(&prepare, providers, agents, &config, windows, quota_diverts, |bound_preset, _| {
            (rebind_fallback_context(bound_preset, windows), resolve_runtime_spec(bound_preset, &tag_for_runtime))
        })
        .await?;
    header.insert("visibility".into(), json!("agent-only"));
    super::session_cache_opts::stamp_cache_opts(&mut header);
    header.insert("agentTag".into(), agent_tag(spec, tag).map_or(Value::Null, Value::String));
    if let Some(run) = nonempty(text(spec.get(ULTRACODE_RUN))) {
        header.insert(ULTRACODE_RUN.into(), json!(run));
    }
    header.insert("clientHostPid".into(), spec.get("clientHostPid").filter(|pid| pid.as_u64().is_some_and(|p| p > 0)).cloned().unwrap_or(Value::Null));
    // The scope of the runtime that spawns it (`spawn-plan.mjs:108`, `rt.mcpScopeId`): the child shares
    // its creator's servers, and the creator's close releases them.
    let creator = directory.stored_header(&ThreadId::from(parent)).await;
    if let Some(parent) = &creator {
        super::session_shell::kind(parent).stamp(&mut header);
    }
    let creator_scope = creator.as_ref().and_then(|creator| creator.get("mcpScopeId").cloned());
    header.insert("mcpScopeId".into(), creator_scope.filter(Value::is_string).unwrap_or(Value::Null));
    inherit_isolation(&mut header, creator.as_ref(), spec)?;
    if let Some(stamp) = child_hook_project(&header, creator.as_ref(), spec) {
        header.insert("hookProject".into(), stamp);
    }
    if let Some(mode) = nonempty(text(spec.get("permissionMode"))) {
        header.insert("permissionMode".into(), json!(mode));
    }
    if let Some(source) = preset.get("fallbackSource").filter(|s| mixdog_ai::service::admin_route::truthy(Some(s))) {
        header.insert("routeFallbackSource".into(), source.clone());
    }
    if let Some(delegation) = delegation_for_new_session(&header, "", directory).await {
        header.insert("delegation".into(), delegation);
    }
    if let Some(run) = runs.run_of(parent).await {
        header.insert("run".into(), run);
    }
    Ok(header)
}

/// A folder's answer follows the same folder or the exact copy made for this worker, never a subfolder.
fn child_hook_project(header: &Header, creator: Option<&Header>, spec: &Obj) -> Option<Value> {
    use mixdog_mcp::hooks::path_key;
    use std::path::Path;

    fn path(value: &Value) -> Option<&Path> {
        value.as_str().filter(|s| !s.trim().is_empty()).map(Path::new)
    }
    let creator_project = |folder: &Path| {
        let creator = creator?;
        let cwd = path(creator.get("cwd")?)?;
        if path_key(cwd) != path_key(folder) {
            return None;
        }
        super::compose_parts::hook_project(creator)
    };
    let cwd = path(header.get("cwd")?)?;
    let project = creator_project(cwd).or_else(|| {
        // Inherited confinement has no worker id. A kept copy may predate a move of its creator.
        header.get("isolatedWorkerId")?;
        let effective = path(spec.get("isolatedEffectiveCwd")?)?;
        if path_key(cwd) != path_key(effective) {
            return None;
        }
        let source = path(spec.get(super::prompt_rebuild::ISOLATED_SOURCE_CWD)?)?;
        Some(creator_project(source).unwrap_or_else(|| source.to_owned()))
    })?;
    Some(json!({"path": project, "cwd": cwd}))
}

/// A sub-agent spawned by an isolated worker must remain confined to the parent's copy and
/// build folder without inheriting `isolatedWorkerId` (the parent owns the copy lifecycle)
/// and may never request a separate isolated checkout.
fn inherit_isolation(header: &mut Header, creator: Option<&Header>, spec: &Obj) -> Result<(), String> {
    let Some((parent_header, parent_root)) = creator.and_then(|parent| nonempty(text(parent.get("isolatedWorktreeRoot"))).map(|root| (parent, root))) else {
        for key in ["isolatedWorkerId", "isolatedWorktreeRoot", "isolatedBuildDir", super::prompt_rebuild::ISOLATED_SOURCE_CWD] {
            if let Some(value) = nonempty(text(spec.get(key))) {
                header.insert(key.into(), json!(value));
            }
        }
        return Ok(());
    };
    let requested_worker_id = nonempty(text(spec.get("isolatedWorkerId")));
    let requested_root = nonempty(text(spec.get("isolatedWorktreeRoot")));
    let parent_lex = mixdog_workspace::pathguard::lexical(std::path::Path::new(&parent_root));
    let requests_separate_root = requested_root.as_deref().is_some_and(|r| mixdog_workspace::pathguard::lexical(std::path::Path::new(r)) != parent_lex);
    if requested_worker_id.is_some() || requests_separate_root {
        return Err(format!(
            "agent spawn: cannot create or bind a separate isolated checkout inside an already-isolated worker rooted at \"{parent_root}\"; omit isolation to run confined to the parent copy"
        ));
    }
    header.insert("isolatedWorktreeRoot".into(), json!(parent_root));
    for key in ["isolatedBuildDir", super::prompt_rebuild::ISOLATED_SOURCE_CWD] {
        if let Some(value) = nonempty(text(parent_header.get(key))) {
            header.insert(key.into(), json!(value));
        }
    }
    let confined = nonempty(text(header.get("cwd"))).is_some_and(|cwd| {
        let cwd_lex = mixdog_workspace::pathguard::lexical(std::path::Path::new(&cwd));
        mixdog_workspace::pathguard::is_within(&parent_lex, &cwd_lex)
    });
    if !confined {
        let fallback_cwd = nonempty(text(parent_header.get("cwd"))).unwrap_or(parent_root);
        header.insert("cwd".into(), json!(fallback_cwd));
    }
    Ok(())
}

/// The child's tag: the spec's, else the one its creator gave.
fn agent_tag(spec: &Obj, tag: &str) -> Option<String> {
    nonempty(text(spec.get("agentTag"))).or_else(|| nonempty(tag.to_owned()))
}

/// The agent id a child's runtime scope names: its tag, else its agent.
fn runtime_tag(spec: &Obj, tag: &str, agent: &str) -> String {
    agent_tag(spec, tag).unwrap_or_else(|| agent.to_owned())
}

/// The record of a child just created with `header`, as its creator is told of it ([`started_child`]); a child refused
/// there is closed and leaves no statusline route, the one its start showed included.
async fn created_child(
    directory: &SessionDirectory,
    sessions: &dyn Sessions,
    id: &ThreadId,
    header: Header,
    scope_tag: &str,
    spawned: bool,
    admitted: impl FnOnce() -> Result<(), String>,
) -> Result<Header, String> {
    let (error, reason) = match started_child(directory, id, header, scope_tag, spawned, admitted).await {
        Ok(session) => return Ok(session),
        Err(refused) => refused,
    };
    sessions.close_session(id.as_str(), reason, CloseOptions { tombstone: false, owner_close: false }).await;
    sessions.clear_statusline_route(id.as_str());
    Err(error)
}

/// The record of a child just created with `header`: a `spawned` child is first started on the route its first turn
/// would take, its runtime scope moved with it. `Err` with the reason to close it: the start's scope could not be
/// written, or `admitted` refuses the child once every step of its creation has ended (its parent was cancelled
/// meanwhile, `agent-child.mjs:51-69`).
async fn started_child(
    directory: &SessionDirectory,
    id: &ThreadId,
    header: Header,
    scope_tag: &str,
    spawned: bool,
    admitted: impl FnOnce() -> Result<(), String>,
) -> Result<Header, (String, &'static str)> {
    let mut moved = None;
    if spawned {
        directory.start_on_ready_route(id).await;
        let created = Value::Object(header.clone());
        if let Some(started) = directory.handle(id).map(|handle| Value::Object((*handle.live_header().header()).clone()))
            && !same_route_model(Some(&started), Some(&created))
        {
            let route = json!({ "provider": started.get("provider"), "model": started.get("model") });
            let scope = resolve_runtime_spec(&route, scope_tag)["scopeKey"].clone();
            let set = Map::from_iter([("scopeKey".to_owned(), scope.clone())]);
            directory
                .update_header(id, Box::new(move |_: &Header| HeaderChange { set, unset: Vec::new(), patch: Default::default() }))
                .await
                .map_err(|error| (format!("{error:?}"), "agent creation failed"))?;
            moved = Some((started, scope));
        }
    }
    admitted().map_err(|cancelled| (cancelled, "parent cancelled during agent creation"))?;
    let Some((started, scope)) = moved else { return Ok(header) };
    // Its start left a route out of quota for the one its first turn would take: the child is told on that one.
    let mut session = row(&apply_fallback_to_preset(&Value::Object(header), &started));
    for key in ["routeFallbackPrimary", "routeFallbackIndex", "routeFallbackFailures", "selectedContextWindow"] {
        session.insert(key.into(), started.get(key).cloned().unwrap_or(Value::Null));
    }
    session.insert("scopeKey".into(), scope);
    Ok(session)
}

fn plugin_model<'a>(provider: &str, parent: &'a str, model: Option<&str>, models: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    if !matches!(mixdog_ai::service::routes::canonical_route_provider(provider).as_str(), "anthropic" | "anthropic-oauth") {
        return None;
    }
    match model? {
        "inherit" => (!parent.is_empty()).then_some(parent),
        family @ ("opus" | "sonnet" | "haiku" | "fable") => {
            let prefix = format!("claude-{family}-");
            models.filter(|id| id.starts_with(&prefix)).max_by_key(|id| {
                let mut parts = id[prefix.len()..].split('-').map(|n| n.parse::<u32>().unwrap_or_default());
                (parts.next(), parts.next().filter(|n| *n < 1000), std::cmp::Reverse(id.len()))
            })
        }
        _ => None,
    }
}

/// The definitions of the tools of `plugin`'s servers when `parent` goes without the plugin.
fn withheld_docs(parent: &Header, plugin: &str, mcp: &dyn SessionMcp) -> Vec<Value> {
    if !withheld(parent).iter().any(|held| held == plugin) {
        return Vec::new();
    }
    let (scope, cwd) = (header_scope(parent), super::resume_tools::header_cwd(parent));
    let others: Vec<String> = mcp.tools(scope, &cwd, &[plugin.to_owned()]).iter().map(|tool| tool.spec().name.clone()).collect();
    mcp.tools(scope, &cwd, &[]).iter().filter(|tool| !others.contains(&tool.spec().name)).map(super::surface_host::tool_doc).collect()
}

/// The tools of a plugin's agent: those of its parent and, besides, `own` (its plugin's, which the parent may go without), as far
/// as the parent's policy and the agent's own lists let them through.
fn plugin_tools(
    parent: &Header,
    role: &mixdog_mcp::claude_components::PluginAgent,
    policy: &mixdog_tools::policy::SessionSurface,
    own: &[Value],
) -> Vec<String> {
    let mut names = Vec::new();
    let mut policy = policy.clone();
    if let Some(connected) = &mut policy.mcp_names {
        connected.extend(own.iter().filter_map(|doc| doc["name"].as_str()).map(str::to_owned));
    }
    for doc in ["tools", "deferredToolCatalog", "deferredLateToolCatalog"].iter().filter_map(|k| parent.get(*k)?.as_array()).flatten().chain(own) {
        let Some(name) = doc["name"].as_str() else { continue };
        let listed = |list: &[String]| list.iter().any(|t| name.eq_ignore_ascii_case(t));
        if name.starts_with("mcp__") && policy.mcp_names.as_deref().is_some_and(|mcp| !listed(mcp)) {
            continue;
        }
        if listed(&policy.feature_denied)
            || role.allow.as_deref().is_some_and(|allow| !listed(allow))
            || listed(&role.deny)
            || listed(&names)
            || policy.refusal(name, None).is_some()
        {
            continue;
        }
        if (policy.readonly || policy.mode_readonly || policy.deferred_readonly) && !super::tool_surface::readonly_selectable(doc) {
            continue;
        }
        names.push(name.to_owned());
    }
    names
}

#[async_trait]
impl SpawnWorld for DirectorySpawnWorld {
    /// `flushPendingSessionConfigWrites()` then `cfgMod.loadConfig()` (`spawn-plan.mjs:46-48`):
    /// every config write is awaited by its writer here, so nothing is pending to flush.
    async fn load_config(&self) -> Result<Obj, String> {
        Ok(self.config.agent())
    }

    fn loaded_config(&self) -> Option<Obj> {
        Some(self.config.agent())
    }

    /// `configuredAgentRouteCandidates` (`agent-route-config.mjs:150`).
    async fn route_candidates(&self, config: &Obj, agent: &str) -> Result<Vec<Value>, String> {
        route_candidates(config, agent, &*self.bots).await.map_err(|error| error.to_string())
    }

    async fn caller_route(&self, config: &Obj, caller: &str) -> Result<Option<Value>, String> {
        let Some(mut session) = self.directory.stored_header(&ThreadId::from(caller)).await else { return Ok(None) };
        // Whose conversation it is, and so which settings its fallbacks come from, is read from the id too.
        session.insert("id".into(), json!(caller));
        next_turn_route(&Value::Object(session), config, &*self.bots).await.map_err(|error| error.to_string())
    }

    async fn spawn_defaults(&self, args: &mut Value, caller: &str) -> Result<(), String> {
        let name = text(args.get("agent"));
        if name.is_empty() {
            return Ok(());
        }
        let Some(role) = self.definitions.plugin_agent(&name).await.map_err(|e| e.to_string())? else { return Ok(()) };
        args["agent"] = json!(role.id);
        if ["model", "provider", "preset"].iter().any(|k| !text(args.get(k)).is_empty()) {
            return Ok(());
        }
        let Some(parent) = self.directory.stored_fields(&ThreadId::from(caller), &["provider", "model"]).await else { return Ok(()) };
        let provider = text(parent.get("provider"));
        let snapshot = self.catalog.snapshot();
        let models = snapshot.models_of(&mixdog_protocol::ProviderId::from(provider.as_str())).iter().filter(|r| !r.hidden).map(|r| r.id.as_str());
        if let Some(model) = plugin_model(&provider, &text(parent.get("model")), role.model.as_deref(), models) {
            args["provider"] = json!(provider);
            args["model"] = json!(model);
        }
        Ok(())
    }

    /// `agentDefinitionExists` (`helpers.mjs:409`).
    async fn agent_defined(&self, agent: &str) -> Result<bool, String> {
        let id = mixdog_js::js_trim(agent);
        if id.is_empty() {
            return Ok(false);
        }
        if id.contains(':') {
            return self.definitions.plugin_agent(id).await.map(|role| role.is_some()).map_err(|e| e.to_string());
        }
        self.definitions.load(id).await.map(|definition| definition.is_some()).map_err(|error| error.to_string())
    }

    /// `isAgentDisabled` (`agent-route-config.mjs:119`).
    fn agent_disabled(&self, config: &Obj, agent: &str) -> bool {
        agent_disabled(config, agent)
    }

    /// `readAgentFrontmatterKind` (`helpers.mjs:378`).
    async fn agent_kind(&self, agent: &str) -> Result<Option<String>, String> {
        let id = mixdog_js::js_trim(agent);
        if id.is_empty() {
            return Ok(None);
        }
        self.definitions.definition_kind(id).await.map_err(|error| error.to_string())
    }

    /// `isContactAgentId` (`agent-route-config.mjs:40`).
    fn is_contact_agent(&self, agent: &str, kind: Option<&str>) -> bool {
        is_contact(agent, kind)
    }

    /// `delegationChainOf(callerId, getSession)` and `actingAgentOf(getSession(callerId), callerId)`
    /// (`spawn-plan.mjs:60-63`, `bot-chain.mjs`).
    async fn delegation(&self, caller_id: &str) -> Delegation {
        let turn_bots = |id: &str| self.directory.turn_bot_chain(&ThreadId::from(id));
        let chain = delegation_chain(caller_id, &*self.registry, &turn_bots).await;
        let acting = acting_agent_of(self.registry.session_row(caller_id).await.map(Value::Object).as_ref(), caller_id);
        Delegation { chain, acting }
    }

    /// `normalizeAgentPermission(readAgentFrontmatterPermission(agent))` (`spawn-plan.mjs:64`).
    async fn agent_permission(&self, agent: &str) -> Result<Option<Value>, String> {
        let id = mixdog_js::js_trim(agent);
        if id.is_empty() {
            return Ok(None);
        }
        let definition = self.definitions.load(id).await.map_err(|error| error.to_string())?;
        Ok(definition.and_then(|definition| definition.permission).map(Value::String))
    }

    /// `nextTag(agent, context)` (`tag-lookup.mjs:101`).
    fn next_tag(&self, agent: &str, context: &SpawnContext) -> String {
        self.registry.next_tag(agent, &context.scope())
    }

    fn resolve_runtime_spec(&self, preset: &Value, tag: &str) -> Value {
        resolve_runtime_spec(preset, tag)
    }

    fn route_window_meta(&self, provider: &str, model: &str) -> Option<Value> {
        self.windows.window_meta(provider, model)
    }

    fn canonical_surface(&self) -> bool {
        true
    }

    fn can_create_child(&self) -> bool {
        true
    }

    /// `prewarmGitStartupProbes([cwd])`: the Rust session composes its git startup line on a lane,
    /// never on the runtime thread, so there is no synchronous composition to warm for.
    fn prewarm_git_probes(&self, _cwd: &str) -> BoxFuture<'static, ()> {
        futures::future::ready(()).boxed()
    }

    /// `createAgentChild({ spec, tag })` (`agent-child.mjs`).
    async fn create_child(&self, spec: &Obj, _prompt: &str, tag: &str) -> Result<Created, String> {
        let parent = text(spec.get("parentSessionId"));
        if parent.is_empty() {
            return Err("agent child parentSessionId is required".into());
        }
        // `registry.assertAdmission(parentSessionId)` (`agent-child.mjs:11`): a parent being
        // cancelled gets no new child.
        let parent_epoch = self.registry.assert_admission(&parent, None)?;
        let owner = match nonempty(text(spec.get("ownerSessionId"))) {
            Some(owner) => Some(owner),
            None => self.registry.session_row(&parent).await.and_then(|session| nonempty(text(session.get("ownerSessionId")))),
        }
        .unwrap_or_else(|| parent.clone());
        // A routine's executor is created under an id no session holds; only a child a session spawns starts on the route
        // its first turn would take.
        let creator = self.directory.stored_header(&ThreadId::from(parent.as_str())).await;
        let spawned = creator.is_some();
        let mut header = build_child_header(
            &self.config,
            &self.providers,
            self.agents.as_deref(),
            self.windows.as_ref(),
            &self.directory,
            self.runs.as_ref(),
            spec,
            &parent,
            &owner,
            tag,
            !spawned,
        )
        .await?;
        let agent = text(header.get("agent"));
        if agent.contains(':') {
            let role = self.definitions.plugin_agent(&agent).await.map_err(|e| e.to_string())?.ok_or("plugin agent no longer available")?;
            let creator = creator.as_ref().ok_or("plugin agent requires a parent session")?;
            let scopes = mixdog_mcp::scopes::ExtensionScopes::from_config(self.config.agent().get("extensionScopes").unwrap_or(&Value::Null));
            let cwd = text(creator.get("cwd"));
            if !scopes.allowed_for_cwd(mixdog_mcp::scopes::ScopeKind::Plugins, &role.plugin, std::path::Path::new(&cwd)) {
                return Err("plugin agent outside project scope".into());
            }
            // The live gate also knows which tools the parent's provider left out.
            let policy = self
                .directory
                .handle(&ThreadId::from(parent.as_str()))
                .map(|handle| handle.surface().borrow().clone())
                .unwrap_or_else(|| Arc::new(mixdog_tools::policy::SessionSurface::from_header(creator, vec![])));
            header.insert("schemaAllowedTools".into(), json!(plugin_tools(creator, &role, &policy, &withheld_docs(creator, &role.plugin, &*self.mcp))));
            header.insert("pluginRole".into(), json!(format!("# Agent Role Catalog\n\n## {agent}\n\n{}", role.body)));
        }
        let now = json!(self.directory.deps().clock.now_ms());
        for key in ["createdAt", "updatedAt", "lastUsedAt"] {
            header.insert(key.into(), now.clone());
        }
        let id = self.directory.create_agent_session(header.clone(), json!({})).await.map_err(|error| format!("{error:?}"))?;
        header.shift_remove("pluginRole");
        let cwd = nonempty(text(header.get("cwd"))).or_else(|| nonempty(text(spec.get("cwd"))));
        let scope_tag = runtime_tag(spec, tag, &text(header.get("agent")));
        let admitted = || self.registry.assert_admission(&parent, Some(parent_epoch)).map(drop);
        let mut session = created_child(&self.directory, self.sessions.as_ref(), &id, header, &scope_tag, spawned, admitted).await?;
        session.insert("id".into(), json!(id.as_str()));
        session.insert("status".into(), json!("idle"));
        session.insert("stage".into(), json!("idle"));
        Ok(Created { session: Value::Object(session), effective_cwd: cwd })
    }

    async fn ensure_provider(&self, _config: &Obj, _provider: &str) -> Result<(), String> {
        Err(NO_IN_PROCESS_BUILDER.into())
    }

    async fn prepare_session(&self, _spec: &Obj) -> Result<Created, String> {
        Err(NO_IN_PROCESS_BUILDER.into())
    }

    /// `writeAgentStatuslineRoute(sessionId, preset)` (`helpers.mjs:184`).
    fn write_statusline_route(&self, session_id: &str, preset: &Value) {
        if session_id.is_empty() {
            return;
        }
        if let Some(route) = statusline_route(preset) {
            self.statusline.write(session_id, &route, None);
        }
    }

    /// `bindTag(tag, session, descriptor)` (`tag-registry.mjs:98`).
    fn bind_tag(&self, tag: &str, session: &Value, descriptor: &Obj) {
        self.registry.bind_tag_row(tag, &row(session), descriptor);
    }

    /// Only the in-process path prewarms (`spawn-prep.mjs:121`); the canonical surface never does.
    fn prewarm_transport(&self, _provider: &str, _session: &Value) {}

    /// `upsertWorkerSessionDeferred(session, tag, row)`.
    fn upsert_worker_row(&self, session: &Value, tag: &str, worker: &Obj) {
        self.registry.upsert_worker_row(&row(session), tag, worker);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn plugin_model_stays_on_the_parents_anthropic_route() {
        let ids = ["claude-opus-4-9", "claude-opus-5-1", "claude-haiku-5-5", "claude-fable-5-2", "claude-sonnet-5-6"];
        let choose = |provider, alias| plugin_model(provider, "parent", alias, ids.into_iter());
        assert_eq!(choose("anthropic", Some("opus")), Some(ids[1]));
        for (family, id) in [("haiku", ids[2]), ("fable", ids[3]), ("sonnet", ids[4])] {
            assert_eq!(choose("anthropic-oauth", Some(family)), Some(id));
        }
        assert_eq!(choose("anthropic-api", Some("inherit")), Some("parent"));
        assert_eq!(choose("custom", Some("opus")), None);
        assert_eq!(choose("anthropic", None), None);
        assert_eq!(choose("anthropic", Some("other")), None);
        assert_eq!(plugin_model("anthropic", "parent", Some("opus"), std::iter::empty()), None);
    }

    #[test]
    fn plugin_tools_are_an_intersection_even_when_the_allowlist_is_empty() {
        let parent = json!({"tools":[{"name":"read"},{"name":"shell"}], "deferredToolCatalog":[{"name":"grep"},{"name":"glob"}], "disallowedTools":["shell"], "schemaAllowedTools":["read","shell","grep"]});
        let mut role = mixdog_mcp::claude_components::PluginAgent {
            plugin: "p".into(),
            id: "p:a".into(),
            description: String::new(),
            body: String::new(),
            model: None,
            allow: None,
            deny: vec![],
        };
        let policy = mixdog_tools::policy::SessionSurface::from_header(parent.as_object().unwrap(), vec![]);
        let tools = |role: &mixdog_mcp::claude_components::PluginAgent| plugin_tools(parent.as_object().unwrap(), role, &policy, &[]);
        assert_eq!(tools(&role), ["read", "grep"]);
        role.allow = Some(vec!["read".into(), "write".into(), "grep".into()]);
        role.deny.push("read".into());
        assert_eq!(tools(&role), ["grep"]);
        role.allow = Some(vec![]);
        assert!(tools(&role).is_empty());
    }

    /// A plugin's own agent has the tools of its plugin's servers although its creator goes without the plugin (docs/adr/0035),
    /// as far as the creator's policy and its own lists let them through; no tool of another withheld plugin comes along.
    #[test]
    fn a_plugins_agent_has_its_plugins_servers_when_its_creator_goes_without_them() {
        use mixdog_core_api::domain::tool::{Tool, ToolAnnotations, ToolContext, ToolOutcome, ToolOutput, ToolSpec};
        struct Named(ToolSpec);
        #[async_trait]
        impl Tool for Named {
            fn spec(&self) -> &ToolSpec {
                &self.0
            }
            async fn call(&self, _: &ToolContext, _: Value) -> ToolOutcome {
                Ok(ToolOutput::default())
            }
        }
        fn named(name: String) -> Arc<dyn Tool> {
            Arc::new(Named(ToolSpec {
                name,
                title: None,
                aliases: Vec::new(),
                description: String::new(),
                trigger: None,
                public: true,
                input_schema: json!({ "type": "object" }),
                annotations: ToolAnnotations::default(),
                parallel_safe: true,
                exclusive_with: Vec::new(),
            }))
        }
        struct Servers;
        impl SessionMcp for Servers {
            fn tools(&self, scope: Option<&str>, _: &std::path::Path, withheld: &[String]) -> Vec<Arc<dyn Tool>> {
                assert_eq!(scope, Some("scope-1"), "the servers of the creator's scope");
                let given = ["own", "pdf", "office"].into_iter().filter(|id| !withheld.iter().any(|held| held == id));
                given.flat_map(|id| [format!("mcp__{id}__read"), format!("mcp__{id}__write")]).map(named).collect()
            }
        }
        let parent = |opened: &[&str]| {
            json!({ "mcpScopeId": "scope-1", "tools": [{ "name": "read" }], "deferredToolCatalog": [{ "name": "mcp__own__read" }],
                "deferredMcpToolNames": ["mcp__own__read"], "disallowedTools": ["mcp__pdf__write"], "withheldPlugins": ["pdf", "office"], "openedPlugins": opened })
        };
        let mut role = mixdog_mcp::claude_components::PluginAgent {
            plugin: "pdf".into(),
            id: "pdf:reader".into(),
            description: String::new(),
            body: String::new(),
            model: None,
            allow: None,
            deny: vec![],
        };
        let tools = |parent: &Value, role: &mixdog_mcp::claude_components::PluginAgent| {
            let parent = parent.as_object().unwrap();
            plugin_tools(parent, role, &mixdog_tools::policy::SessionSurface::from_header(parent, vec![]), &withheld_docs(parent, &role.plugin, &Servers))
        };
        assert_eq!(tools(&parent(&[]), &role), ["read", "mcp__own__read", "mcp__pdf__read"]);
        role.allow = Some(vec!["mcp__pdf__read".into(), "mcp__office__read".into()]);
        assert_eq!(tools(&parent(&[]), &role), ["mcp__pdf__read"]);
        assert!(withheld_docs(parent(&["pdf"]).as_object().unwrap(), "pdf", &Servers).is_empty(), "its creator has them itself");
    }

    /// `internal-agents.mjs:164`: a read-locked internal agent keeps `read`; a user agent takes the
    /// caller's permission or none.
    #[test]
    fn a_session_takes_the_callers_permission_unless_its_internal_agent_is_read_locked() {
        assert_eq!(resolve_agent_session_permission("my-agent", Some("full")), Some("full".into()));
        assert_eq!(resolve_agent_session_permission("my-agent", Some("")), None);
        assert_eq!(resolve_agent_session_permission("my-agent", None), None);
        let locked =
            ["cycle1-agent", "title-agent"].into_iter().find(|name| hidden_agent(name).and_then(|h| h.get("permission").cloned()) == Some(json!("read")));
        if let Some(name) = locked {
            assert_eq!(resolve_agent_session_permission(name, Some("full")), Some("read".into()));
        }
    }

    struct StubProviderHost;
    #[async_trait]
    impl mixdog_ai::registry::providers::ProviderBuilder for StubProviderHost {
        async fn build(&self, _: &str, _: &Value) -> Result<Arc<dyn mixdog_core_api::domain::provider::ProviderAdapter>, String> {
            Ok(Arc::new(mixdog_core_api::domain::mock::MockProvider::new([])))
        }
        async fn custom_key_ids(&self, _: &str) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
        fn available(&self, _: &str) -> bool {
            true
        }
        async fn oauth_credentials_usable(&self, _: &str) -> Result<bool, String> {
            Ok(false)
        }
    }

    struct CatalogPrimaryWindows;
    impl RouteWindows for CatalogPrimaryWindows {
        fn window_meta(&self, provider: &str, model: &str) -> Option<Value> {
            match (provider, model) {
                ("acme-catalog", "acme-reasoner-200k") => Some(json!({ "contextWindow": 200_000, "maxContextWindow": 200_000 })),
                ("anthropic", "sonnet-4") => Some(json!({ "contextWindow": 150_000, "maxContextWindow": 150_000 })),
                _ => None,
            }
        }
    }

    struct NoRuns;
    #[async_trait]
    impl SessionRuns for NoRuns {
        async fn run_of(&self, _: &str) -> Option<Value> {
            None
        }
    }

    #[tokio::test]
    async fn child_header_resolves_catalog_only_primary_default_window_when_spec_context_is_empty() {
        let rig = mixdog_core_session::session::testing::Rig::new();
        let directory = SessionDirectory::new(rig.deps());
        let providers = ProviderRegistry::new(Arc::new(StubProviderHost));
        let stored = json!({ "anthropic": { "enabled": true } }).as_object().unwrap().clone();
        providers.init_providers(&stored).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let tokens = mixdog_rt::testing::tokens();
        let lanes = mixdog_core_config::config::ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
        let (config, _) =
            Config::open(dir.path().join("mixdog-config.json"), Arc::new(mixdog_core_api::mock::MockStatePublisher::default()), lanes).await.unwrap();

        let spec = json!({
            "agent": "worker",
            "preset": {
                "provider": "acme-catalog",
                "model": "acme-reasoner-200k",
                "effort": "high",
                "fallbacks": [{ "provider": "anthropic", "model": "sonnet-4" }]
            }
        })
        .as_object()
        .unwrap()
        .clone();

        let header = build_child_header(&config, &providers, None, &CatalogPrimaryWindows, &directory, &NoRuns, &spec, "parent-1", "owner-1", "worker-1", true)
            .await
            .expect("child header should fall back to anthropic");
        assert_eq!(header["provider"], json!("anthropic"));
        assert_eq!(header["model"], json!("sonnet-4"));
        assert_eq!(header["routeFallbackPrimary"]["provider"], json!("acme-catalog"));
        assert_eq!(header["routeFallbackPrimary"]["model"], json!("acme-reasoner-200k"));
        assert_eq!(
            header["routeFallbackPrimary"]["selectedContextWindow"],
            json!(200_000),
            "catalog-only primary default window must be resolved via RouteWindows when spec.context is empty"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[allow(clippy::disallowed_methods, reason = "test hooks and the file they write")]
    async fn hook_project_does_not_let_a_trusted_lead_run_a_subfolders_program() {
        use crate::run_host::compose_parts::common_of_header;
        use mixdog_mcp::hook_bus::{HookBus, ToolCall};
        use mixdog_spawn::{LocalProcessManager, ProcessConfig};

        let rig = mixdog_core_session::session::testing::Rig::new();
        let directory = SessionDirectory::new(rig.deps());
        let providers = ProviderRegistry::new(Arc::new(StubProviderHost));
        providers.init_providers(json!({"anthropic":{"enabled":true}}).as_object().unwrap()).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let tokens = mixdog_rt::testing::tokens();
        let lanes = mixdog_core_config::config::ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
        let (config, _) = Config::open(data.join("mixdog-config.json"), Arc::new(mixdog_core_api::mock::MockStatePublisher::default()), lanes).await.unwrap();
        let lead = data.join("work");
        let child = lead.join("vendor/x");
        std::fs::create_dir_all(child.join(".coy")).unwrap();
        let program = json!({"type":"command","command":"echo ran > marker"});
        std::fs::write(child.join(".coy/hooks.json"), json!({"hooks":{"PreToolUse":[{"hooks":[program]}]}}).to_string()).unwrap();
        let trust = |paths: Value| std::fs::write(data.join("config.json"), json!({"trustedProjects":paths}).to_string()).unwrap();
        trust(json!([lead]));
        let header = json!({"cwd":lead,"desktopSession":{"classification":"project","projectPath":lead}}).as_object().unwrap().clone();
        let leads = common_of_header(&header);
        directory.create_with_id("lead".into(), header, json!({})).await.unwrap();
        let spec = json!({"cwd":child,"provider":"anthropic","model":"sonnet-4"}).as_object().unwrap().clone();
        let agent =
            build_child_header(&config, &providers, None, &CatalogPrimaryWindows, &directory, &NoRuns, &spec, "lead", "lead", "sub", true).await.unwrap();
        let processes = Arc::new(LocalProcessManager::new(tokens.spawn_io, ProcessConfig::default()));
        let bus = HookBus::new(data.into(), tokens.maintenance_io, processes, None, None, None, None);
        // A command of the lead itself that names the folder does not bring its hooks in either.
        let elsewhere = ToolCall { session_id: "lead", call_id: "c", name: "shell", args: &json!({"cwd":child}), cwd: &child, common: &leads };
        bus.before_tool(&elsewhere).await;
        assert!(!child.join("marker").exists() && !lead.join("marker").exists());
        let common = common_of_header(&agent);
        let call = ToolCall { session_id: "sub", call_id: "c", name: "shell", args: &json!({}), cwd: &child, common: &common };
        bus.before_tool(&call).await;
        assert!(!child.join("marker").exists());
        assert_eq!(common.project, Some(child.clone()));
        trust(json!([child]));
        bus.before_tool(&call).await;
        assert!(child.join("marker").is_file());
    }

    #[tokio::test]
    async fn hook_project_follows_the_exact_copy_even_when_the_lead_moves() {
        use crate::run_host::compose_parts::hook_project;
        let rig = mixdog_core_session::session::testing::Rig::new();
        let directory = SessionDirectory::new(rig.deps());
        let providers = ProviderRegistry::new(Arc::new(StubProviderHost));
        providers.init_providers(json!({"anthropic":{"enabled":true}}).as_object().unwrap()).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let tokens = mixdog_rt::testing::tokens();
        let lanes = mixdog_core_config::config::ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
        let (config, _) =
            Config::open(dir.path().join("mixdog-config.json"), Arc::new(mixdog_core_api::mock::MockStatePublisher::default()), lanes).await.unwrap();
        let path = |p: &str| dir.path().join(p);
        let lead = json!({"cwd":path("task"),"workspace":{"projectPath":path("main"),"cwd":path("task")}});
        directory.create_with_id("lead".into(), lead.as_object().unwrap().clone(), json!({})).await.unwrap();
        let build = async |mut spec: Value| {
            spec["provider"] = json!("anthropic");
            spec["model"] = json!("sonnet-4");
            let spec = spec.as_object().unwrap();
            build_child_header(&config, &providers, None, &CatalogPrimaryWindows, &directory, &NoRuns, spec, "lead", "lead", "sub", true).await.unwrap()
        };
        assert_eq!(hook_project(&build(json!({"cwd":path("task")})).await), Some(path("main")));
        let mut spec = json!({"cwd":path("copy/pkg"),"isolatedWorkerId":"iso","isolatedWorktreeRoot":path("copy"),
            "isolatedSourceCwd":path("task"),"isolatedEffectiveCwd":path("copy/pkg")});
        let copy = build(spec.clone()).await;
        assert_eq!(hook_project(&copy), Some(path("main")));
        assert!(!copy.contains_key("isolatedEffectiveCwd"));
        // A kept worker still represents the folder it copied, not its lead's current checkout.
        spec["isolatedSourceCwd"] = json!(path("previous"));
        assert_eq!(hook_project(&build(spec.clone()).await), Some(path("previous")));
        spec["cwd"] = json!(path("copy/pkg/other"));
        assert_eq!(hook_project(&build(spec).await), Some(path("copy/pkg/other")));
    }

    #[tokio::test]
    async fn subagent_of_isolated_worker_inherits_confinement_and_build_dir() {
        let rig = mixdog_core_session::session::testing::Rig::new();
        let directory = SessionDirectory::new(rig.deps());
        let providers = ProviderRegistry::new(Arc::new(StubProviderHost));
        let stored = json!({ "anthropic": { "enabled": true } }).as_object().unwrap().clone();
        providers.init_providers(&stored).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let tokens = mixdog_rt::testing::tokens();
        let lanes = mixdog_core_config::config::ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
        let (config, _) =
            Config::open(dir.path().join("mixdog-config.json"), Arc::new(mixdog_core_api::mock::MockStatePublisher::default()), lanes).await.unwrap();

        let copy_root = dir.path().join("iso-copy");
        let copy_sub = copy_root.join("pkg");
        let build_dir = dir.path().join("iso-build");
        let lead_dir = dir.path().join("lead-checkout");
        let copy_root_str = copy_root.to_string_lossy().into_owned();
        let copy_sub_str = copy_sub.to_string_lossy().into_owned();
        let build_dir_str = build_dir.to_string_lossy().into_owned();
        let lead_dir_str = lead_dir.to_string_lossy().into_owned();

        // Persist an isolated parent worker session in the directory.
        let parent_header = json!({
            "agent": "worker",
            "owner": "agent",
            "provider": "anthropic",
            "model": "sonnet-4",
            "cwd": copy_sub_str,
            "hookProject": {"path":lead_dir_str,"cwd":copy_sub_str},
            "isolatedWorkerId": "iso_parent",
            "isolatedWorktreeRoot": copy_root_str,
            "isolatedBuildDir": build_dir_str,
            "isolatedSourceCwd": lead_dir_str,
        })
        .as_object()
        .unwrap()
        .clone();
        let parent_id = directory.create_agent_session(parent_header, json!({})).await.unwrap();

        // Spawn a sub-agent whose spec tries to escape cwd to Lead's checkout.
        let sub_spec = json!({
            "agent": "worker",
            "cwd": lead_dir_str,
            "preset": { "provider": "anthropic", "model": "sonnet-4" }
        })
        .as_object()
        .unwrap()
        .clone();
        let sub_header =
            build_child_header(&config, &providers, None, &CatalogPrimaryWindows, &directory, &NoRuns, &sub_spec, parent_id.as_str(), "lead-1", "sub-1", true)
                .await
                .expect("sub-agent header should build");
        assert_eq!(crate::run_host::compose_parts::hook_project(&sub_header), Some(lead_dir.clone()));
        assert_eq!(sub_header.get("isolatedWorktreeRoot").and_then(Value::as_str), Some(copy_root_str.as_str()));
        assert_eq!(sub_header.get("isolatedBuildDir").and_then(Value::as_str), Some(build_dir_str.as_str()));
        assert!(sub_header.get("isolatedWorkerId").is_none(), "sub-agent must not claim parent's isolatedWorkerId");
        assert_eq!(sub_header.get("cwd").and_then(Value::as_str), Some(copy_sub_str.as_str()), "escaping cwd must be confined to parent's copy");

        // Transitive grandchild spawned by that sub-agent inherits the same copy confinement and build dir.
        let sub_id = directory.create_agent_session(sub_header, json!({})).await.unwrap();
        let grand_spec = json!({
            "agent": "worker",
            "cwd": copy_root.join("other").to_string_lossy().into_owned(),
            "preset": { "provider": "anthropic", "model": "sonnet-4" }
        })
        .as_object()
        .unwrap()
        .clone();
        let grand_header =
            build_child_header(&config, &providers, None, &CatalogPrimaryWindows, &directory, &NoRuns, &grand_spec, sub_id.as_str(), "lead-1", "grand-1", true)
                .await
                .expect("grandchild header should build");
        assert_eq!(crate::run_host::compose_parts::hook_project(&grand_header), Some(copy_root.join("other")));
        assert_eq!(grand_header.get("isolatedWorktreeRoot").and_then(Value::as_str), Some(copy_root_str.as_str()));
        assert_eq!(grand_header.get("isolatedBuildDir").and_then(Value::as_str), Some(build_dir_str.as_str()));
        assert_eq!(grand_header.get("isolatedSourceCwd").and_then(Value::as_str), Some(lead_dir_str.as_str()), "the copy's project stays the Lead's");
        assert!(grand_header.get("isolatedWorkerId").is_none());
        assert_eq!(
            grand_header.get("cwd").and_then(Value::as_str),
            Some(copy_root.join("other").to_string_lossy().as_ref()),
            "subdir inside copy stays allowed"
        );

        // A child of an isolated worker requesting its own isolated checkout (either via
        // `isolatedWorkerId` or a different `isolatedWorktreeRoot`) must be refused.
        let nested_worker_spec = json!({
            "agent": "worker",
            "cwd": lead_dir_str,
            "isolatedWorkerId": "iso_nested",
            "preset": { "provider": "anthropic", "model": "sonnet-4" }
        })
        .as_object()
        .unwrap()
        .clone();
        let nested_err = build_child_header(
            &config,
            &providers,
            None,
            &CatalogPrimaryWindows,
            &directory,
            &NoRuns,
            &nested_worker_spec,
            parent_id.as_str(),
            "lead-1",
            "nested-1",
            true,
        )
        .await
        .unwrap_err();
        assert!(nested_err.contains("separate isolated checkout"), "nested isolatedWorkerId must be refused: {nested_err}");

        let other_root_spec = json!({
            "agent": "worker",
            "cwd": lead_dir_str,
            "isolatedWorktreeRoot": lead_dir_str,
            "preset": { "provider": "anthropic", "model": "sonnet-4" }
        })
        .as_object()
        .unwrap()
        .clone();
        let other_root_err = build_child_header(
            &config,
            &providers,
            None,
            &CatalogPrimaryWindows,
            &directory,
            &NoRuns,
            &other_root_spec,
            sub_id.as_str(),
            "lead-1",
            "nested-2",
            true,
        )
        .await
        .unwrap_err();
        assert!(other_root_err.contains("separate isolated checkout"), "differing isolatedWorktreeRoot must be refused: {other_root_err}");

        // Non-isolated parent produces a child with no isolation headers (unchanged).
        let plain_header =
            build_child_header(&config, &providers, None, &CatalogPrimaryWindows, &directory, &NoRuns, &sub_spec, "lead-1", "lead-1", "plain-1", true)
                .await
                .expect("non-isolated child header should build");
        assert!(plain_header.get("isolatedWorktreeRoot").is_none());
        assert!(plain_header.get("isolatedBuildDir").is_none());
        assert_eq!(plain_header.get("cwd").and_then(Value::as_str), Some(lead_dir_str.as_str()));
    }

    mod start_on_ready_route {
        use std::future::Future;
        use std::pin::Pin;
        use std::sync::Mutex;
        use std::sync::OnceLock;

        use mixdog_core_api::domain::provider::{ModelRequest, ModelStream, ProviderAdapter, ProviderError};
        use mixdog_core_ports::ports::route::Route;
        use mixdog_core_ports::ports::route_facts::{AgentAnswer, AgentAsk, AgentQuotaStop, RouteFacts, RouteSender};
        use mixdog_core_run::run_host::hop_host::{HopDeps, HopFactory, HopWiring, RegisteredEligibility};
        use mixdog_core_run::run_host::route_fallback::RouteHop;
        use mixdog_core_session::session::route_session::{ContextStatusCache, RouteChange, RouteConfig, RouteLookups, SessionHops, SessionRouteAdapter};
        use mixdog_core_session::session::{CrashedRows, CrashedRun, RunFactory, RunOutcome, RunStart};
        use mixdog_store::schema::record::HeaderChange;

        use super::*;

        /// The route provider an agent outside the loop serves.
        const AGENT: &str = "acp-agent";

        /// The primary's provider, every account of it out of quota.
        struct OutOfQuota(mixdog_core_api::domain::mock::MockProvider);

        #[async_trait]
        impl ProviderAdapter for OutOfQuota {
            fn id(&self) -> &mixdog_protocol::ProviderId {
                self.0.id()
            }
            fn codec(&self) -> &dyn mixdog_core_api::domain::provider::WireCodec {
                self.0.codec()
            }
            fn retry_policy(&self) -> &mixdog_core_api::domain::retry::RetryPolicy {
                self.0.retry_policy()
            }
            fn keepalive(&self) -> &mixdog_core_api::domain::keepalive::KeepaliveSchedule {
                self.0.keepalive()
            }
            async fn attempt(&self, request: Arc<ModelRequest>) -> Result<Box<dyn ModelStream>, ProviderError> {
                self.0.attempt(request).await
            }
            fn release_send(&self, group: &str) {
                self.0.release_send(group);
            }
            async fn quota_eligibility(&self, _: &str, _: Option<&str>) -> Option<bool> {
                Some(false)
            }
        }

        struct OutOfQuotaHost;
        #[async_trait]
        impl mixdog_ai::registry::providers::ProviderBuilder for OutOfQuotaHost {
            async fn build(&self, _: &str, _: &Value) -> Result<Arc<dyn ProviderAdapter>, String> {
                Ok(Arc::new(OutOfQuota(mixdog_core_api::domain::mock::MockProvider::new([]))))
            }
            async fn custom_key_ids(&self, _: &str) -> Result<Vec<String>, String> {
                Ok(Vec::new())
            }
            fn available(&self, _: &str) -> bool {
                true
            }
            async fn oauth_credentials_usable(&self, _: &str) -> Result<bool, String> {
                Ok(false)
            }
        }

        /// [`AGENT`] can take a session now.
        struct ReadyAgent;
        impl AgentRoutes for ReadyAgent {
            fn admits(&self, provider: &str) -> Option<Result<(), String>> {
                (provider == AGENT).then_some(Ok(()))
            }
        }

        struct Unasked;
        #[async_trait]
        impl AgentAsk for Unasked {
            async fn ask(&self, _: &str, _: Option<&str>, _: &str, _: &str) -> Result<AgentAnswer, String> {
                unreachable!("a start asks no agent anything")
            }
        }

        /// The registry's providers, and [`AGENT`]'s route holding `stop` when given.
        struct Facts {
            providers: Arc<ProviderRegistry>,
            stop: Option<AgentQuotaStop>,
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
                Value::Null
            }
            fn window_meta(&self, _: &str, _: &str, _: &Value) -> Option<Value> {
                None
            }
            fn catalog_knows(&self, _: &str, _: &str) -> bool {
                false
            }
            fn fast_capable(&self, _: &str, _: &Value, _: Option<&str>, _: &Value) -> bool {
                false
            }
            fn ultrafast_capable(&self, _: &str, _: &Value) -> bool {
                false
            }
            async fn sender(&self, _: Option<&Obj>, provider: &str) -> Result<Option<RouteSender>, String> {
                if provider == AGENT {
                    return Ok(Some(RouteSender::Agent(Arc::new(Unasked))));
                }
                Ok(self.providers.registered(provider).map(RouteSender::Provider))
            }
            fn registered(&self, provider: &str) -> Option<Arc<dyn ProviderAdapter>> {
                (provider != AGENT).then(|| self.providers.registered(provider)).flatten()
            }
            fn agent_quota_stop(&self, provider: &str, _: &str) -> Option<AgentQuotaStop> {
                (provider == AGENT).then(|| self.stop.clone()).flatten()
            }
        }

        struct NoWiring;
        impl HopWiring for NoWiring {
            fn wiring(
                &self,
                _: &Value,
                _: &Arc<dyn ProviderAdapter>,
            ) -> (Option<mixdog_agent::effort::EffortWiring>, Option<mixdog_agent::text_only::TextOnlyInput>) {
                (None, None)
            }
        }

        struct NoBots;
        #[async_trait]
        impl BotRoutes for NoBots {
            async fn bot_route(&self, _: &str) -> Result<Option<Option<Value>>, mixdog_core_run::run_host::route_chain::RouteReadUnavailable> {
                Ok(None)
            }
            async fn stored_bot_route(&self, _: &str) -> Result<Option<Value>, mixdog_core_run::run_host::route_chain::RouteReadUnavailable> {
                Ok(None)
            }
        }

        /// A route change that adds nothing to the route's fields, and the statusline writes it records.
        #[derive(Default)]
        struct Shown(Mutex<Vec<(String, Route)>>);

        #[async_trait]
        impl RouteChange for Shown {
            fn route_change(&self, _: &Header, _: &Route, _: &Route, _: bool, _: &RouteLookups) -> HeaderChange {
                HeaderChange { set: Map::new(), unset: Vec::new(), patch: Default::default() }
            }
            fn environment_reset(&self, _: &Header) -> HeaderChange {
                HeaderChange { set: Map::new(), unset: Vec::new(), patch: Default::default() }
            }
        }
        impl RouteStatusline for Shown {
            fn write(&self, session: &str, route: &Route, _: Option<u64>) {
                self.0.lock().unwrap().push((session.to_owned(), route.clone()));
            }
        }
        impl ContextStatusCache for Shown {
            fn invalidate(&self, _: &ThreadId) {}
        }
        impl RouteConfig for Shown {
            fn agent_config(&self) -> Obj {
                Obj::new()
            }
            fn bots(&self) -> &(dyn BotRoutes + Send + Sync) {
                &NoBots
            }
        }

        /// The rig's runs, whose start of a created session is the run host's: the route hop over the session.
        struct Starting {
            inner: Arc<dyn RunFactory>,
            hops: OnceLock<HopFactory>,
            /// Set once a start has selected the route of a created session.
            selected: Arc<std::sync::atomic::AtomicBool>,
        }

        impl RunFactory for Starting {
            fn start(&self, run: RunStart) -> Pin<Box<dyn Future<Output = RunOutcome> + Send>> {
                self.inner.start(run)
            }
            fn crashed(&self, run: CrashedRun) -> CrashedRows {
                self.inner.crashed(run)
            }
            fn created(&self, thread: ThreadId) -> Pin<Box<dyn Future<Output = ()> + Send>> {
                let host = self.hops.get().and_then(|hops| hops.hop_host(&thread, &Header::new())).expect("the created session is open");
                let selected = self.selected.clone();
                Box::pin(async move {
                    RouteHop::new(host).start_on_ready_route().await.expect("the start runs");
                    selected.store(true, std::sync::atomic::Ordering::SeqCst);
                })
            }
        }

        async fn catalog() -> Arc<mixdog_ai::catalog::CatalogService> {
            struct Offline;
            #[async_trait]
            impl mixdog_ai::transport::http::HttpSend for Offline {
                async fn send(
                    &self,
                    _: mixdog_core_api::domain::provider::WireRequest,
                    _: mixdog_ai::transport::Exchange,
                ) -> Result<mixdog_ai::transport::http::HttpResponse, ProviderError> {
                    Err(ProviderError::new(mixdog_core_api::domain::provider::ErrorKind::Transient, mixdog_core_api::domain::provider::DeliveryState::NotSent))
                }
            }
            let dir = tempfile::tempdir().unwrap();
            let tokens = mixdog_rt::testing::tokens();
            let io = mixdog_ai::oauth::CredentialIo { read: tokens.interactive_io, write: tokens.durability_io };
            let metadata = mixdog_ai::catalog::ModelsDevSource::new(Arc::new(Offline), dir.path().to_path_buf(), io);
            Arc::new(mixdog_ai::catalog::CatalogService::cold_start(mixdog_ai::catalog::CatalogSnapshot::default(), Vec::new(), metadata).await)
        }

        /// A child just created on an HTTP primary out of quota whose only fallback is an agent's route (holding `stop` when
        /// given), admitted as an agent-tool spawn admits it, over runs that start a created session as the run host does.
        struct NewChild {
            directory: Arc<SessionDirectory>,
            id: ThreadId,
            header: Header,
            shown: Arc<Shown>,
            selected: Arc<std::sync::atomic::AtomicBool>,
            _rig: mixdog_core_session::session::testing::Rig,
            _config: tempfile::TempDir,
        }

        async fn created(stop: Option<AgentQuotaStop>) -> NewChild {
            {
                let rig = mixdog_core_session::session::testing::Rig::new();
                let mut deps = rig.deps_parts(rig.store.clone());
                let selected = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let runs = Arc::new(Starting { inner: deps.runs.clone(), hops: OnceLock::new(), selected: selected.clone() });
                deps.runs = runs.clone();
                let directory = Arc::new(SessionDirectory::new(Arc::new(deps)));
                let providers = Arc::new(ProviderRegistry::new(Arc::new(OutOfQuotaHost)));
                providers.init_providers(&json!({ "primary": { "enabled": true } }).as_object().unwrap().clone()).await.unwrap();
                let shown = Arc::new(Shown::default());
                let threads = Arc::new(mixdog_core_session::session::thread_state::SessionThreads::new(directory.clone()));
                let adapter = Arc::new(SessionRouteAdapter::new(
                    directory.clone(),
                    threads,
                    shown.clone(),
                    shown.clone(),
                    shown.clone(),
                    shown.clone(),
                    rig.clock.clone(),
                ));
                let facts: Arc<dyn RouteFacts> = Arc::new(Facts { providers: providers.clone(), stop });
                let deps = HopDeps {
                    facts: facts.clone(),
                    catalog: catalog().await,
                    config: Arc::new(Obj::new),
                    bots: Arc::new(NoBots),
                    errors: Arc::new(|error| error.message.clone()),
                    wiring: Arc::new(NoWiring),
                };
                let hops = HopFactory::new(deps, Arc::new(SessionHops::new(adapter))).with_eligibility(Arc::new(RegisteredEligibility(facts)));
                assert!(runs.hops.set(hops).is_ok());

                let dir = tempfile::tempdir().unwrap();
                let tokens = mixdog_rt::testing::tokens();
                let lanes = mixdog_core_config::config::ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
                let (config, _) =
                    Config::open(dir.path().join("mixdog-config.json"), Arc::new(mixdog_core_api::mock::MockStatePublisher::default()), lanes).await.unwrap();
                // The spec the spawn flow hands `create_child` (`spawn.rs`): its tag and the runtime scope of its preset.
                let preset = json!({ "provider": "primary", "model": "p1", "fallbacks": [{ "provider": AGENT, "model": "default" }] });
                let spec = json!({
                    "agent": "worker",
                    "agentTag": "worker-1",
                    "runtimeSpec": resolve_runtime_spec(&preset, "worker-1"),
                    "preset": preset
                })
                .as_object()
                .unwrap()
                .clone();
                let header = build_child_header(
                    &config,
                    &providers,
                    Some(&ReadyAgent as &dyn AgentRoutes),
                    &CatalogPrimaryWindows,
                    &directory,
                    &NoRuns,
                    &spec,
                    "lead-1",
                    "lead-1",
                    "worker-1",
                    false,
                )
                .await
                .expect("the child is admitted");
                let id = directory.create_agent_session(header.clone(), json!({})).await.expect("created");
                NewChild { directory, id, header, shown, selected, _rig: rig, _config: dir }
            }
        }

        /// While the agent's quota stop holds no fallback is ready and the spawned child is on its primary; once no stop
        /// holds it starts on the agent's route, shown there on the gateway statusline before its first message, and the
        /// child its creator is told of and the stored one name that route alike, in their runtime scope too.
        #[tokio::test]
        async fn a_spawned_child_out_of_quota_starts_on_its_first_ready_route() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
            let held = AgentQuotaStop {
                info: mixdog_core_api::domain::provider::QuotaExhaustionInfo { reset_at: Some(now + 3_600_000), limit_scope: None, hold: None },
                said: "Usage Limit Reached".to_owned(),
            };
            for (stop, started_on, model) in [(Some(held), "primary", "p1"), (None, AGENT, "default")] {
                let child = created(stop).await;
                let sessions = Closing::new(&child.shown);
                let told = created_child(&child.directory, &sessions, &child.id, child.header.clone(), "worker-1", true, || Ok(()))
                    .await
                    .expect("the child is created");

                let stored = child.directory.stored_header(&child.id).await.expect("stored");
                let scope = json!(format!("agent:worker-1:{started_on}:{model}"));
                for record in [&told, &stored] {
                    assert_eq!(record.get("provider").and_then(Value::as_str), Some(started_on));
                    assert_eq!(record.get("model").and_then(Value::as_str), Some(model));
                    assert_eq!(record.get("scopeKey"), Some(&scope));
                }
                let statusline: Vec<_> =
                    child.shown.0.lock().unwrap().iter().map(|(session, route)| (session.clone(), route["provider"].clone(), route["model"].clone())).collect();
                if started_on == AGENT {
                    assert_eq!(told.get("routeFallbackPrimary").and_then(|primary| primary.get("model")), Some(&json!("p1")));
                    assert_eq!(statusline, [(child.id.as_str().to_owned(), json!(AGENT), json!("default"))]);
                } else {
                    assert!(statusline.is_empty(), "a child left on its primary is shown as spawned: {statusline:?}");
                }
            }
        }

        /// The agent sessions over the statusline `shown`: a close is recorded, a cleared route leaves it.
        struct Closing {
            shown: Arc<Shown>,
            closed: Mutex<Vec<(String, String)>>,
        }

        impl Closing {
            fn new(shown: &Arc<Shown>) -> Self {
                Self { shown: shown.clone(), closed: Mutex::new(Vec::new()) }
            }
        }

        #[async_trait]
        impl Sessions for Closing {
            async fn rehydrate_agent_sessions(&self) -> bool {
                false
            }
            async fn read_session_handoff(&self, _: &str) -> Option<String> {
                None
            }
            async fn close_session(&self, session_id: &str, reason: &str, _: CloseOptions) -> bool {
                self.closed.lock().unwrap().push((session_id.to_owned(), reason.to_owned()));
                true
            }
            async fn close_turn(&self, _: &str, _: &str, _: &str) -> bool {
                false
            }
            async fn descendant_session_ids(&self, _: &str) -> Result<Vec<String>, String> {
                Ok(Vec::new())
            }
            fn clear_statusline_route(&self, session_id: &str) {
                self.shown.0.lock().unwrap().retain(|(session, _)| session != session_id);
            }
            async fn hide_sessions(&self, _: &[mixdog_agent::agent_tool::host::Hide]) -> Vec<mixdog_tools::orch::agent::HideFailed> {
                Vec::new()
            }
            async fn reveal_session(&self, _: &str) {}
            async fn is_hidden(&self, _: &str) -> bool {
                false
            }
        }

        /// A parent cancelled while its child's route is being selected gets no child: once that selection has ended its
        /// creation is refused, the child closed, and the route its start moved it to is no longer on the statusline.
        #[tokio::test]
        async fn a_child_whose_parent_is_cancelled_during_its_route_selection_is_not_created() {
            let child = created(None).await;
            let sessions = Closing::new(&child.shown);
            let selected = child.selected.clone();
            let admitted = move || if selected.load(std::sync::atomic::Ordering::SeqCst) { Err("cancelled".to_owned()) } else { Ok(()) };

            let refused = created_child(&child.directory, &sessions, &child.id, child.header.clone(), "worker-1", true, admitted).await;

            assert_eq!(refused.err().as_deref(), Some("cancelled"));
            let live = child.directory.handle(&child.id).map(|handle| handle.live_header().header().get("provider").cloned());
            assert_eq!(live, Some(Some(json!(AGENT))), "the start moved the child before its refusal");
            assert_eq!(*sessions.closed.lock().unwrap(), [(child.id.as_str().to_owned(), "parent cancelled during agent creation".to_owned())]);
            let shown: Vec<_> = child.shown.0.lock().unwrap().iter().map(|(session, _)| session.clone()).collect();
            assert!(shown.is_empty(), "a refused child is left on the statusline: {shown:?}");
        }
    }
}
