//! Who has a plugin, decided and stored (docs/adr/0035). A person's choice is `config/setExtensionAgents`. Coy's comes from one
//! short question to a model ([`crate::allotting`]), asked beside what gave rise to it: a plugin was installed, an update changed
//! which skills, servers or hooks one has, an agent was added. What a person decided is never asked about, and a plugin that was there
//! before without an entry is asked about only by `plugins/allotAgents`.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_core_api::CoreError;
use mixdog_rt::LaneToken;
use mixdog_rt::MaintenanceIo;
use mixdog_rt::TaskClass;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::agent_plugins::Allotment;
use crate::agent_plugins::DecidedBy;
use crate::agent_plugins::ExtensionAgents;
use crate::agent_plugins::decorate;
use crate::agent_plugins::plugin_id;
use crate::agent_plugins::requested_agents;
use crate::agent_plugins::with_allotment;
use crate::allotting::AgentRole;
use crate::allotting::PLUGINS_ASKED;
use crate::allotting::PluginFacts;
use crate::allotting::Proposal;
use crate::allotting::SkillFact;
use crate::allotting::question;
use crate::allotting::read_answer;
use crate::declaration_cache::DeclarationCache;
use crate::extension_service::ExtensionConfig;
use crate::extension_service::ExtensionHost;
use crate::extension_service::domain_error;
use crate::extension_service::field;
use crate::mcp_glue::McpGlue;
use crate::plugin_admin::PluginAdmin;
use crate::plugin_admin::clean;
use crate::skills::collect_skills;

/// How long an answer may take before the question counts as failed.
const PATIENCE: Duration = Duration::from_secs(180);

/// The agents that work can be given to, and the model that is asked.
#[async_trait]
pub trait Allotter: Send + Sync {
    /// The agents that can be started now, without the conductor.
    async fn agents(&self) -> Result<Vec<AgentRole>, String>;
    /// `asked_for`: a person did something that calls for it, which background work that is switched off does not stop. `None`: that is off,
    /// and nobody was asked.
    async fn ask(&self, system: &str, message: &str, asked_for: bool) -> Result<Option<String>, String>;
    /// The language the reasons are read in.
    fn locale(&self) -> String;
}

/// How the last question about a plugin stands, for the page that shows it.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Asked {
    Now,
    Failed(String),
}

/// What was shown for a plugin, and what it was shown for: taken over as it was seen while both still hold.
#[derive(Clone)]
struct Shown {
    from: String,
    agents: Vec<AgentRole>,
    proposal: Option<Proposal>,
}

#[derive(Default)]
struct State {
    asked: HashMap<String, Asked>,
    shown: HashMap<String, Shown>,
    /// The agents of the last list, to tell one that was added; `None` before the first.
    listed: Option<BTreeSet<String>>,
}

pub struct AllotService {
    admin: Arc<PluginAdmin>,
    declarations: Arc<DeclarationCache>,
    config: Arc<dyn ExtensionConfig>,
    host: Arc<dyn ExtensionHost>,
    maintenance: MaintenanceIo,
    allotter: OnceLock<Arc<dyn Allotter>>,
    state: Mutex<State>,
    /// One question at a time: each goes by what the one before it stored.
    #[allow(clippy::disallowed_types, reason = "held across the model's answer")]
    asking: tokio::sync::Mutex<()>,
}

/// Which plugins a question that Coy asks by itself is about.
#[derive(Clone)]
enum Due {
    /// These, just installed, and those whose skills, servers or hooks are no longer what they were allotted for.
    Changed(Vec<String>),
    /// Every one that Coy allotted.
    Allotted,
}

impl AllotService {
    #[allow(clippy::disallowed_types, reason = "see AllotService::asking")]
    pub(crate) fn new(
        admin: Arc<PluginAdmin>,
        declarations: Arc<DeclarationCache>,
        config: Arc<dyn ExtensionConfig>,
        host: Arc<dyn ExtensionHost>,
        maintenance: MaintenanceIo,
    ) -> Arc<Self> {
        Arc::new(Self {
            admin,
            declarations,
            config,
            host,
            maintenance,
            allotter: OnceLock::new(),
            state: Mutex::default(),
            asking: tokio::sync::Mutex::new(()),
        })
    }

    /// Binds the model and the agents, which exist after the services do; before it Coy allots nothing by itself.
    pub fn bind(&self, allotter: Arc<dyn Allotter>) {
        let _ = self.allotter.set(allotter);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn allotted(&self) -> ExtensionAgents {
        ExtensionAgents::of(&self.config.agent())
    }

    /// The status rows with who has each plugin, who decided it, and how a question about it stands: `agentsAsking` while one
    /// is under way, `agentsError` when the last one failed.
    pub(crate) fn decorated(&self, status: Value) -> Value {
        let mut status = decorate(status, &self.allotted());
        let state = self.state();
        for row in status["plugins"].as_array_mut().into_iter().flatten() {
            match state.asked.get(&clean(field(row, "id"))) {
                Some(Asked::Now) => row["agentsAsking"] = json!(true),
                Some(Asked::Failed(why)) => row["agentsError"] = json!(why),
                None => {}
            }
        }
        status
    }

    /// The ids of the registered plugins.
    pub(crate) async fn registered(&self) -> Result<Vec<String>, CoreError> {
        let admin = Arc::clone(&self.admin);
        let job = self.maintenance.submit(&CancellationToken::new(), move |lane| admin.list_registered_plugins(lane))?;
        let rows = job.await.map_err(|_| CoreError::Cancelled { by: "maintenance lane".into() })?.map_err(|e| domain_error("plugins", e.0))?;
        Ok(rows.iter().map(|row| clean(field(row, "id"))).collect())
    }

    /// What each enabled plugin brings; one that brings neither skills nor servers is not among them.
    async fn facts(&self) -> Result<Vec<PluginFacts>, String> {
        let (admin, declarations) = (Arc::clone(&self.admin), Arc::clone(&self.declarations));
        let cancel = CancellationToken::new();
        let job = self.maintenance.submit_wait(&cancel, move |lane| {
            // Both go by one reading: a plugin that is switched on in between would seem to have no skills, and be asked about twice.
            let rows = admin.list_registered_plugins(lane).map_err(|e| e.0)?;
            let skills = collect_skills(lane, admin.data_dir(), &McpGlue::skill_roots_of(lane, &rows)).skills;
            let enabled = rows.iter().filter(|row| row["enabled"] != false && row["exists"] == true);
            let facts = enabled.map(|row| {
                let id = clean(field(row, "id"));
                let of_it = skills.iter().filter(|skill| skill.plugin.as_deref() == Some(&id));
                let told = |skill: &crate::skills::Skill| if skill.when_to_use.is_empty() { skill.description.clone() } else { skill.when_to_use.clone() };
                let root = clean(field(row, "root"));
                PluginFacts {
                    title: clean(field(row, "title")),
                    description: clean(field(row, "description")),
                    skills: of_it.map(|skill| SkillFact { name: skill.name.clone(), description: told(skill) }).collect(),
                    servers: declarations.load(lane, Path::new(&root)).servers.into_iter().map(|server| server.key).collect(),
                    hooks: crate::hooks::plugin_hook_events(Path::new(&root)),
                    id,
                }
            });
            Ok::<_, String>(facts.filter(PluginFacts::allottable).collect())
        });
        job.await.map_err(|error| error.to_string())?.await.map_err(|error| error.to_string())?
    }

    /// The model's proposal for each of `plugins`; `None` where the answer decides nothing, and in the place of all of them when no model
    /// was asked.
    async fn ask(
        &self,
        allotter: &dyn Allotter,
        plugins: &[PluginFacts],
        agents: &[AgentRole],
        asked_for: bool,
    ) -> Result<Option<Vec<Option<Proposal>>>, String> {
        let mut proposals = Vec::new();
        for asked in plugins.chunks(PLUGINS_ASKED) {
            let (system, message) = question(asked, agents, &allotter.locale());
            let answer = mixdog_rt::time::timeout(PATIENCE, allotter.ask(&system, &message, asked_for))
                .await
                .map_err(|_| "the model did not answer in time".to_owned())??;
            let Some(answer) = answer else { return Ok(None) };
            proposals.extend(read_answer(&answer, asked, agents)?);
        }
        Ok(Some(proposals))
    }

    /// Stores what Coy decided, over the config as it stands now: an entry that a person made meanwhile stays, unless they hand it back
    /// (`anew`).
    async fn store(&self, decided: &[(&PluginFacts, Option<Vec<String>>)], anew: bool) -> Result<(), String> {
        let before = self.config.agent();
        let mut after = before.clone();
        for (plugin, agents) in decided {
            if anew || ExtensionAgents::of(&before).get(&plugin.id).is_none_or(|entry| entry.by == DecidedBy::Coy) {
                after = with_allotment(&after, &plugin.id, &Allotment { agents: agents.clone(), by: DecidedBy::Coy, from: plugin.digest() });
            }
        }
        if after != before {
            self.config.save_agent(&before, &after).await?;
        }
        Ok(())
    }

    /// Asks beside the caller what an installation or an update calls for. `installed` are the plugins that were not there
    /// before. Those say from now on that they are asked about.
    pub(crate) fn follow(self: &Arc<Self>, installed: Vec<String>) {
        if self.allotter.get().is_none() {
            return;
        }
        self.state().asked.extend(installed.iter().map(|id| (id.clone(), Asked::Now)));
        self.spawn(Due::Changed(installed));
    }

    /// Tells the agents that can be started now (`ids`): one that was not in the list before is a reason to ask again about the
    /// plugins that Coy allotted.
    pub fn agents_listed(self: &Arc<Self>, ids: impl IntoIterator<Item = String>) {
        let ids: BTreeSet<String> = ids.into_iter().collect();
        let known = self.state().listed.replace(ids.clone());
        if known.is_some_and(|known| !ids.is_subset(&known)) && self.allotter.get().is_some() {
            self.spawn(Due::Allotted);
        }
    }

    fn spawn(self: &Arc<Self>, due: Due) {
        let service = Arc::clone(self);
        mixdog_rt::spawn("plugin-allotment", TaskClass::Work, async move { service.keep_up(due).await });
    }

    async fn keep_up(&self, due: Due) {
        let _turn = self.asking.lock().await;
        // Whatever ends the question, these are no longer asked about.
        let mut about = if let Due::Changed(installed) = &due { installed.clone() } else { Vec::new() };
        let failed: Vec<(String, String)> = match self.allot_due(&due, &mut about).await {
            Ok(undecided) => undecided.into_iter().map(|id| (id, "the answer named no agent that exists".to_owned())).collect(),
            Err(why) => about.iter().map(|id| (id.clone(), why.clone())).collect(),
        };
        if about.is_empty() {
            return;
        }
        {
            let mut state = self.state();
            for id in &about {
                state.asked.remove(id);
                state.shown.remove(id);
            }
            for (id, why) in failed {
                tracing::warn!(plugin = %id, %why, "the plugin was not allotted to agents: everybody keeps it, or those who had it");
                state.asked.insert(id, Asked::Failed(why));
            }
        }
        self.host.announce("plugins").await;
    }

    /// The plugins that the answer left undecided. `about` gets every plugin that is asked about, before the question.
    async fn allot_due(&self, due: &Due, about: &mut Vec<String>) -> Result<Vec<String>, String> {
        let Some(allotter) = self.allotter.get() else { return Ok(Vec::new()) };
        let allotted = self.allotted();
        let is_due = |plugin: &PluginFacts| match (allotted.get(&plugin.id), due) {
            (Some(entry), _) if entry.by == DecidedBy::Person => false,
            (Some(entry), Due::Changed(_)) => entry.from != plugin.digest(),
            (Some(_), Due::Allotted) => true,
            (None, Due::Changed(installed)) => installed.contains(&plugin.id),
            (None, Due::Allotted) => false,
        };
        let plugins: Vec<PluginFacts> = self.facts().await?.into_iter().filter(is_due).collect();
        if plugins.is_empty() {
            return Ok(Vec::new());
        }
        for plugin in &plugins {
            if !about.contains(&plugin.id) {
                about.push(plugin.id.clone());
            }
        }
        self.state().asked.extend(plugins.iter().map(|plugin| (plugin.id.clone(), Asked::Now)));
        let agents = allotter.agents().await?;
        if agents.is_empty() {
            // Everybody, for now: the first agent that is added is the reason to ask.
            self.store(&plugins.iter().map(|plugin| (plugin, None)).collect::<Vec<_>>(), false).await?;
            return Ok(Vec::new());
        }
        // A person has installed a plugin or added an agent. What an update brings comes by itself, and waits for the button while background
        // work is off.
        let asked_for = !matches!(due, Due::Changed(installed) if installed.is_empty());
        let Some(proposals) = self.ask(&**allotter, &plugins, &agents, asked_for).await? else { return Ok(Vec::new()) };
        let (decided, undecided): (Vec<_>, Vec<_>) = plugins.iter().zip(proposals).partition(|(_, proposal)| proposal.is_some());
        let decided: Vec<_> = decided.into_iter().map(|(plugin, proposal)| (plugin, proposal.map(|proposal| proposal.agents))).collect();
        self.store(&decided, false).await?;
        Ok(undecided.into_iter().map(|(plugin, _)| plugin.id.clone()).collect())
    }

    /// `config/setExtensionAgents { plugin, agents }` over the status rows `plugins`: a person's decision; null is everybody.
    pub(crate) async fn set(&self, params: &Value, plugins: &[Value]) -> Result<(), CoreError> {
        let refused = |error: crate::agent_plugins::AllotError| domain_error("config", error.to_string());
        let id = plugin_id(plugins, field(params, "plugin")).map_err(refused)?;
        let agents = requested_agents(field(params, "agents")).map_err(refused)?;
        let from = self.facts().await.map_err(|e| domain_error("plugins", e))?.iter().find(|plugin| plugin.id == id).map(PluginFacts::digest);
        let before = self.config.agent();
        let after = with_allotment(&before, &id, &Allotment { agents, by: DecidedBy::Person, from: from.unwrap_or_default() });
        self.config.save_agent(&before, &after).await.map_err(|message| domain_error("config", message))?;
        {
            let mut state = self.state();
            state.asked.remove(&id);
            state.shown.remove(&id);
        }
        self.host.announce("plugins").await;
        Ok(())
    }

    /// `plugins/allotAgents { plugins?, apply, anew? }` over the status rows `rows`: what each plugin is and what it would become, and
    /// why. `anew` hands the named plugins back that a person decided about. With `apply` it becomes that; what was shown before is taken over as it was shown, without another question, while
    /// the plugins and the agents are still those it was shown for.
    pub(crate) async fn allot(&self, params: &Value, rows: &[Value]) -> Result<Value, CoreError> {
        let refused = |message: String| domain_error("plugins", message);
        let wanted = match field(params, "plugins") {
            Value::Null => None,
            list => {
                let asked = list.as_array().ok_or_else(|| refused("plugins must be a list".to_owned()))?;
                Some(asked.iter().map(|asked| plugin_id(rows, asked)).collect::<Result<Vec<_>, _>>().map_err(|e| refused(e.to_string()))?)
            }
        };
        let (apply, anew) = (params["apply"] == true, params["anew"] == true);
        if anew && wanted.is_none() {
            return Err(refused("which plugins are to be allotted anew has to be said".to_owned()));
        }
        let allotter = self.allotter.get().ok_or_else(|| refused("no model can be asked yet".to_owned()))?;
        let _turn = self.asking.lock().await;
        let facts = self.facts().await.map_err(refused)?;
        let facts: Vec<PluginFacts> = facts.into_iter().filter(|plugin| wanted.as_ref().is_none_or(|ids| ids.contains(&plugin.id))).collect();
        let allotted = self.allotted();
        let is_a_persons = |plugin: &PluginFacts| !anew && allotted.get(&plugin.id).is_some_and(|entry| entry.by == DecidedBy::Person);
        let open: Vec<PluginFacts> = facts.iter().filter(|plugin| !is_a_persons(plugin)).cloned().collect();
        let agents = allotter.agents().await.map_err(refused)?;
        if agents.is_empty() && !open.is_empty() {
            return Err(refused("there is no agent that a plugin could be given to: switch one on or add one".to_owned()));
        }
        let proposals = match self.shown_for(&open, &agents).filter(|_| apply) {
            Some(shown) => shown,
            None if open.is_empty() => Vec::new(),
            None => self.ask(&**allotter, &open, &agents, true).await.map_err(refused)?.unwrap_or_default(),
        };
        let proposals: HashMap<&str, Proposal> =
            open.iter().zip(&proposals).filter_map(|(plugin, proposal)| Some((plugin.id.as_str(), proposal.clone()?))).collect();
        {
            let mut state = self.state();
            for plugin in &open {
                let shown = Shown { from: plugin.digest(), agents: agents.clone(), proposal: proposals.get(plugin.id.as_str()).cloned() };
                if apply {
                    state.shown.remove(&plugin.id);
                    state.asked.remove(&plugin.id);
                } else {
                    state.shown.insert(plugin.id.clone(), shown);
                }
            }
        }
        if apply {
            let decided: Vec<_> = open.iter().filter_map(|plugin| Some((plugin, Some(proposals.get(plugin.id.as_str())?.agents.clone())))).collect();
            self.store(&decided, anew).await.map_err(|message| domain_error("config", message))?;
            self.host.announce("plugins").await;
        }
        let answered: Vec<Value> = facts.iter().map(|plugin| row(plugin, &allotted, is_a_persons(plugin), proposals.get(plugin.id.as_str()))).collect();
        Ok(json!({ "plugins": answered, "applied": apply }))
    }

    /// What was shown for every one of `plugins` when both they and `agents` were as they are now.
    fn shown_for(&self, plugins: &[PluginFacts], agents: &[AgentRole]) -> Option<Vec<Option<Proposal>>> {
        let state = self.state();
        let shown = plugins.iter().map(|plugin| state.shown.get(&plugin.id).filter(|shown| shown.from == plugin.digest() && shown.agents == agents));
        shown.map(|shown| shown.map(|shown| shown.proposal.clone())).collect()
    }
}

/// A row of `plugins/allotAgents`: `agents` and `agentsBy` as they are, `proposed` as they would be (null: everybody, as now),
/// `changes` whether that is something else, and `why`. A person's decision is `kept`; `undecided` is one the answer left out.
fn row(plugin: &PluginFacts, allotted: &ExtensionAgents, kept: bool, proposal: Option<&Proposal>) -> Value {
    let entry = allotted.get(&plugin.id);
    let now = entry.and_then(|entry| entry.agents.clone());
    let proposed = proposal.map_or_else(|| now.clone(), |proposal| Some(proposal.agents.clone()));
    let set = |agents: &Option<Vec<String>>| agents.as_ref().map(|agents| agents.iter().cloned().collect::<BTreeSet<_>>());
    let mut out = Map::new();
    out.insert("plugin".to_owned(), json!(plugin.id));
    out.insert("title".to_owned(), json!(plugin.title));
    out.insert("agents".to_owned(), json!(now));
    out.insert("agentsBy".to_owned(), json!(entry.map(|entry| entry.by.key())));
    out.insert("changes".to_owned(), json!(set(&proposed) != set(&now)));
    out.insert("proposed".to_owned(), json!(proposed));
    out.insert("why".to_owned(), json!(proposal.map_or("", |proposal| proposal.why.as_str())));
    out.insert("kept".to_owned(), json!(kept));
    out.insert("undecided".to_owned(), json!(!kept && proposal.is_none()));
    Value::Object(out)
}
