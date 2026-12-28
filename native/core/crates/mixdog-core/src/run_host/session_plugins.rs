//! Which plugins a session goes without because other agents or models have them (ADRs 0035 and 0046).
//!
//! What the settings say is stamped on the header when the conversation begins ([`WITHHELD`]) and read from there for as long
//! as it lasts: its list of skills and its tools stay what they were, and with them the cached start of its requests
//! (docs/adr/0026). A plugin that the user brings in by typing `/name` is [`OPENED`]: its skills and tools can be used from then
//! on, and its hooks run. Model restrictions follow the answering model, even in Solo, and opening a plugin of other models does
//! not open its hooks: what they judge is those models' work.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use mixdog_agent::compact::blob_reads::turn_cancel;
use mixdog_core_agents::agents::AgentDefinitions;
use mixdog_core_agents::agents::is_contact;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_base::support::on_lane_wait;
use mixdog_core_config::config::Config;
use mixdog_core_config::config::prompt_layers::ModelPlugins;
use mixdog_core_ports::ports::threads::HeaderUpdates;
use mixdog_core_ports::ports::threads::ThreadState;
use mixdog_core_run::run_host::route_chain::resolve_session_mode;
use mixdog_core_session::session::session_options::header_profile_allowlist;
use mixdog_mcp::agent_plugins::ExtensionAgents;
use mixdog_mcp::agent_plugins::LEAD;
use mixdog_mcp::allotting::AgentRole;
use mixdog_mcp::scopes::ExtensionScopes;
use mixdog_mcp::scopes::ScopeKind;
use mixdog_mcp::skill_port::SessionPlugins;
use mixdog_mcp::skills::compact_manifest_text;
use mixdog_rt::MaintenanceIo;
use mixdog_store::agent_mode::is_agent_owner;
use mixdog_store::agent_mode::session_mode_of;
use mixdog_store::schema::record::Header;
use mixdog_store::schema::record::HeaderChange;
use mixdog_tools::orch::util::PortError;
use serde_json::Value;
use serde_json::json;

use super::tool_pool::model_surface::workflow_disallows_agent_tool;
use super::turn_settings::TurnSettings;

/// The header key of the plugins that the settings gave to others when the conversation began; none is no key.
pub const WITHHELD: &str = "withheldPlugins";
/// The model's own exclusions. Hooks use these even for an opened plugin.
pub const OTHER_MODELS: &str = "otherModelsPlugins";
/// The header key of those of them that the user brought into the conversation.
pub const OPENED: &str = "openedPlugins";

/// How much of a line of the agent list goes to plugins: so many titles, each so long.
const TITLES: usize = 10;
const TITLE_TEXT: usize = 32;
/// How many agents the answer to a skill call names.
const AGENTS_NAMED: usize = 6;

fn ids(header: &Header, key: &str) -> Vec<String> {
    header.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Whether the session of `header` conducts a conversation and can give work to no one: its workflow has no agents, delegation is
/// off (Solo, a bot's switch), or it has no `agent` tool.
fn alone(header: &Header) -> bool {
    if is_agent_owner(header) {
        return false;
    }
    let bot = session_mode_of(header) == "agent";
    let names_agent =
        |list: &Value| list.as_array().is_some_and(|names| names.iter().any(|name| name.as_str().is_some_and(|name| name.eq_ignore_ascii_case("agent"))));
    let no_agents = |workflow: &Value| workflow["delegatesAgents"] == false || workflow_disallows_agent_tool(workflow, bot);
    header.get("workflow").is_some_and(no_agents)
        || (!bot && header.get("orchestrationMode").is_some_and(|mode| mode == "none"))
        || ["disallowedTools", "callerDisallowedTools"].iter().any(|key| header.get(*key).is_some_and(names_agent))
        || header.get("schemaAllowedTools").is_some_and(|list| list.is_array() && !names_agent(list))
        || header_profile_allowlist(header).is_some_and(|allowed| !allowed.contains(&"agent"))
}

/// The route is known before a new thread has its provider and model on the header.
pub(super) fn stamp_model(header: &mut Header, plugins: &ModelPlugins, provider: &str, model: &str) {
    let held = plugins.withheld(provider, model);
    if held.is_empty() {
        header.shift_remove(OTHER_MODELS);
    } else {
        header.insert(OTHER_MODELS.to_owned(), json!(held));
    }
}

fn other_models(header: &Header) -> Vec<String> {
    ids(header, OTHER_MODELS)
}

fn other_agents(header: &Header) -> Vec<String> {
    let held = ids(header, WITHHELD);
    if held.is_empty() || alone(header) { Vec::new() } else { held }
}

/// Opening a plugin for this model does not change the list allotted to the agent (ADR 0035).
pub fn unlisted(header: &Header) -> Vec<String> {
    let mut held = other_agents(header);
    let opened = ids(header, OPENED);
    for id in other_models(header) {
        if opened.contains(&id) {
            held.retain(|plugin| plugin != &id);
        } else if !held.contains(&id) {
            held.push(id);
        }
    }
    held
}

/// The plugins whose skills and servers the session cannot use: [`unlisted`] without what its user brought in.
pub fn withheld(header: &Header) -> Vec<String> {
    let opened = ids(header, OPENED);
    unlisted(header).into_iter().filter(|plugin| !opened.contains(plugin)).collect()
}

/// The plugins whose hooks do not run for the session: those it goes without ([`withheld`]), and those of other models also when its
/// user brought them in.
pub(super) fn without_hooks(header: &Header) -> Vec<String> {
    let mut held = withheld(header);
    for id in other_models(header) {
        if !held.contains(&id) {
            held.push(id);
        }
    }
    held
}

/// Stamps what a conversation that begins with `header` goes without.
pub(super) fn stamp(header: &mut Header, held: &[String]) {
    header.shift_remove(OPENED);
    if held.is_empty() {
        header.shift_remove(WITHHELD);
    } else {
        header.insert(WITHHELD.to_owned(), json!(held));
    }
}

/// What the settings say now.
#[async_trait]
pub trait PluginHolders: Send + Sync + 'static {
    /// The plugins that a conversation beginning now with `header` would go without.
    async fn withheld_now(&self, header: &Header) -> Result<Vec<String>, String>;
}

/// The plugins that a conductor does not have, for its list of agents.
#[derive(Clone, Debug, Default)]
pub struct Elsewhere {
    /// Id and title.
    plugins: Vec<(String, String)>,
    allotted: ExtensionAgents,
}

impl Elsewhere {
    /// What the line of `agent` says: its `description`, then those of them that it has, by their titles. `own` is the plugin
    /// that brings the agent.
    pub fn told_after(&self, description: &str, agent: &str, own: Option<&str>) -> String {
        let has: Vec<&str> = self.plugins.iter().filter(|(id, _)| self.allotted.has(id, &[agent], own)).map(|(_, title)| title.as_str()).collect();
        if has.is_empty() {
            return description.to_owned();
        }
        let mut titles: Vec<String> = has.iter().take(TITLES).map(|title| compact_manifest_text(title, TITLE_TEXT)).collect();
        if has.len() > TITLES {
            titles.push(format!("{} more", has.len() - TITLES));
        }
        let titles = titles.join(", ");
        match description.chars().last() {
            None => format!("Plugins: {titles}."),
            Some(last) if last.is_alphanumeric() => format!("{description}. Plugins: {titles}."),
            Some(_) => format!("{description} Plugins: {titles}."),
        }
    }
}

/// [`PluginHolders`] over the configuration and the agents.
pub struct AllottedPlugins {
    pub config: Config,
    pub agents: Arc<AgentDefinitions>,
    /// The lane the plugin folders are read on, and the data folder they are registered in.
    pub lane: MaintenanceIo,
    pub data: PathBuf,
}

impl AllottedPlugins {
    /// The names a session goes by in the lists of agents, and the plugin that brings its agent. A bot conducts its own
    /// conversation: what the conductor has, it has too. `None`: an agent without a name, which goes without nothing.
    async fn names(&self, header: &Header) -> Result<Option<(Vec<String>, Option<String>)>, String> {
        if !is_agent_owner(header) {
            let who = ["id", "owner", "visibility", "ownerAgentId"].into_iter().filter_map(|key| Some((key.to_owned(), header.get(key)?.clone())));
            let (_, bot) = resolve_session_mode(&Value::Object(who.collect()));
            return Ok(Some((vec![bot, LEAD.to_owned()], None)));
        }
        let agent = header.get("agent").and_then(Value::as_str).map(mixdog_js::js_trim).unwrap_or_default().to_owned();
        if agent.is_empty() {
            return Ok(None);
        }
        let own = if agent.contains(':') { self.agents.plugin_agent(&agent).await.map_err(|error| error.to_string())?.map(|role| role.plugin) } else { None };
        Ok(Some((vec![agent], own)))
    }

    /// The agents that work can be given to now: the user's and the shipped ones that are on, then those of the plugins, each with
    /// the plugin that brings it.
    async fn delegates(&self) -> Result<Vec<(AgentRole, Option<String>)>, String> {
        let mut delegates = Vec::new();
        for id in self.agents.delegatable_agent_ids().await.map_err(|error| error.to_string())? {
            let Some(agent) = self.agents.load(&id).await.map_err(|error| error.to_string())? else { continue };
            if !is_contact(&id, agent.kind.as_deref()) {
                let role = if agent.description.is_empty() { agent.body } else { agent.description };
                delegates.push((AgentRole { id, name: agent.name, role }, None));
            }
        }
        for agent in self.agents.plugin_agents().await.map_err(|error| error.to_string())? {
            let name = agent.id.rsplit(':').next().unwrap_or_default().to_owned();
            delegates.push((AgentRole { id: agent.id, name, role: agent.description }, Some(agent.plugin)));
        }
        Ok(delegates)
    }

    /// The agents that work can be given to now, for the question who needs what.
    pub async fn roles(&self) -> Result<Vec<AgentRole>, String> {
        Ok(self.delegates().await?.into_iter().map(|(role, _)| role).collect())
    }

    async fn titles(&self) -> Result<Vec<(String, String)>, String> {
        let data = self.data.clone();
        on_lane_wait(self.lane, &turn_cancel(), move |lane| mixdog_mcp::agent_plugins::titles(lane, &data)).await.map_err(|error| format!("{error:?}"))
    }

    /// What the list of agents of the conductor `header` says about the plugins it goes without, as far as they are meant for the
    /// folder `cwd`.
    pub async fn elsewhere_of(&self, header: &Header, scopes: &ExtensionScopes, cwd: &Path) -> Result<Elsewhere, String> {
        let held = other_agents(header);
        if held.is_empty() || is_agent_owner(header) {
            return Ok(Elsewhere::default());
        }
        let here = |id: &String| held.contains(id) && scopes.allowed_for_cwd(ScopeKind::Plugins, id, cwd);
        let plugins = self.titles().await?.into_iter().filter(|(id, _)| here(id)).collect();
        Ok(Elsewhere { plugins, allotted: ExtensionAgents::of(&self.config.agent()) })
    }

    /// The answer to the call of a skill that belongs to others.
    async fn answer(&self, header: &Header, skill: &str, plugin: &str) -> Result<String, String> {
        let allotted = ExtensionAgents::of(&self.config.agent());
        let title = self.titles().await?.into_iter().find(|(id, _)| id == plugin).map_or_else(|| plugin.to_owned(), |(_, title)| title);
        if other_models(header).iter().any(|id| id == plugin) {
            return Ok(format!("The skill \"{skill}\" belongs to the plugin {title}, which the person keeps for other models."));
        }
        let holders: Vec<String> = self
            .delegates()
            .await?
            .iter()
            .filter(|(agent, own)| allotted.has(plugin, &[&agent.id], own.as_deref()))
            .take(AGENTS_NAMED)
            .map(|(agent, _)| format!("{} ({})", agent.name, agent.id))
            .collect();
        let (conducts, who) = (!is_agent_owner(header), holders.join(", "));
        let what = format!("The skill \"{skill}\" belongs to the plugin {title}, which you do not have.");
        let next = match (conducts, holders.is_empty()) {
            (true, false) => format!("These agents have it: {who}. Give one of them the task with `agent`: it loads the skill itself."),
            (true, true) => "No agent that can be started has it either. Go on without it.".to_owned(),
            (false, false) => format!("These agents have it: {who}. Go on without it, and say in your report which part of the task needs one of them."),
            (false, true) => "Go on without it, and say in your report what is missing.".to_owned(),
        };
        let user = if conducts { format!(" The user can load it in this conversation by typing /{skill}.") } else { String::new() };
        Ok(format!("{what} {next}{user} This is a setting, not a failure: calling the skill again gives the same answer."))
    }
}

#[async_trait]
impl PluginHolders for AllottedPlugins {
    async fn withheld_now(&self, header: &Header) -> Result<Vec<String>, String> {
        let allotted = ExtensionAgents::of(&self.config.agent());
        // The rule for everybody costs nothing: no entry limits anyone.
        if alone(header) || allotted.withheld(&[], None).is_empty() {
            return Ok(Vec::new());
        }
        let Some((names, own)) = self.names(header).await? else { return Ok(Vec::new()) };
        Ok(allotted.withheld(&names.iter().map(String::as_str).collect::<Vec<_>>(), own.as_deref()))
    }
}

/// [`SessionPlugins`] over the threads' headers: what the `Skill` tool asks.
pub struct ThreadPlugins {
    pub threads: Arc<dyn ThreadState>,
    pub updates: Arc<dyn HeaderUpdates>,
    /// Brings the tools of an opened plugin's servers into the thread.
    pub settings: Arc<dyn TurnSettings>,
    pub allotted: Arc<AllottedPlugins>,
}

fn unavailable(message: String) -> PortError {
    PortError::Failed { capability: "plugins".to_owned(), message }
}

#[async_trait]
impl SessionPlugins for ThreadPlugins {
    /// What the conversation began without and still goes without by the settings: a plugin that its agent was given meanwhile
    /// is not in its list, and its skills load when they are called.
    async fn withheld(&self, thread: &ThreadId) -> Result<Vec<String>, PortError> {
        let header = self.threads.shared_header(thread).await?;
        let held = withheld(&header);
        if held.is_empty() {
            return Ok(held);
        }
        let models = other_models(&header);
        if held.iter().all(|id| models.contains(id)) {
            return Ok(held);
        }
        let now = self.allotted.withheld_now(&header).await.map_err(unavailable)?;
        Ok(held.into_iter().filter(|plugin| models.contains(plugin) || now.contains(plugin)).collect())
    }

    async fn open(&self, thread: &ThreadId, plugin: &str) -> Result<(), PortError> {
        // By what the conversation began with: a plugin that its agent was given since is not there yet, with its tools and hooks.
        if !withheld(&*self.threads.shared_header(thread).await?).iter().any(|held| held == plugin) {
            return Ok(());
        }
        let plugin = plugin.to_owned();
        let update = move |header: &Header| {
            let mut opened = ids(header, OPENED);
            if opened.contains(&plugin) {
                return HeaderChange::default();
            }
            opened.push(plugin);
            HeaderChange { set: serde_json::Map::from_iter([(OPENED.to_owned(), json!(opened))]), ..HeaderChange::default() }
        };
        self.updates.update_header(thread, Box::new(update)).await?;
        self.settings.refresh_mcp(thread).await.map_err(unavailable)
    }

    async fn elsewhere(&self, thread: &ThreadId, skill: &str, plugin: &str) -> Result<String, PortError> {
        let header = self.threads.shared_header(thread).await?;
        self.allotted.answer(&header, skill, plugin).await.map_err(unavailable)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Settings that give every plugin to everybody.
    pub(crate) struct Everybody;

    #[async_trait]
    impl PluginHolders for Everybody {
        async fn withheld_now(&self, _: &Header) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
    }
}
