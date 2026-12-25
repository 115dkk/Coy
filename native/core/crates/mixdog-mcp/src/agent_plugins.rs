//! Which agents have a plugin (`config.extensionAgents`, docs/adr/0035): beside the project scopes of [`crate::scopes`], the
//! other question that decides whether a session has the skills and servers of a plugin. An entry names the agents that have
//! it, who decided it and from what. No entry, or one that cannot be read, means everybody; an empty list means nobody. An
//! id that no agent has (any more) is kept and passed over.

use std::path::Path;

use mixdog_js::js_trim;
use mixdog_rt::InLane;
use mixdog_rt::MaintenanceIo;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

use crate::plugin_admin::clean;
use crate::plugin_admin::truthy;
use crate::plugins::manifest;
use crate::plugins::read_registry;

/// The conductor of a conversation, as the lists of agents name it.
pub const LEAD: &str = "lead";
/// The key of the agent config.
pub const CONFIG_KEY: &str = "extensionAgents";
const PLUGINS: &str = "plugins";

/// Who decided an entry. What a person decided is never changed by Coy.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DecidedBy {
    Coy,
    Person,
}

impl DecidedBy {
    pub fn key(self) -> &'static str {
        match self {
            Self::Coy => "coy",
            Self::Person => "person",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Allotment {
    /// The agents that have the plugin; `None` is everybody.
    pub agents: Option<Vec<String>>,
    pub by: DecidedBy,
    /// The digest of what the plugin brought when it was decided ([`crate::allotting::PluginFacts::digest`]).
    pub from: String,
}

impl Allotment {
    /// `None`: the entry cannot be read, which means everybody and by nobody.
    fn read(value: &Value) -> Option<Self> {
        let agents = match value.as_object()?.get("agents") {
            None | Some(Value::Null) => None,
            Some(Value::Array(list)) => {
                let named = agent_ids(list);
                if named.is_empty() && !list.is_empty() {
                    return None;
                }
                Some(named)
            }
            Some(_) => return None,
        };
        // Whoever else is named there: it is not Coy's to change.
        let by = if value["by"] == DecidedBy::Coy.key() { DecidedBy::Coy } else { DecidedBy::Person };
        Some(Self { agents, by, from: value["from"].as_str().unwrap_or_default().to_owned() })
    }

    fn to_value(&self) -> Value {
        json!({ "agents": self.agents, "by": self.by.key(), "from": self.from })
    }
}

/// The ids of `list`, trimmed, each once, in the order given; what is no text is dropped.
fn agent_ids(list: &[Value]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in list.iter().filter_map(Value::as_str).map(js_trim).filter(|id| !id.is_empty()) {
        if !ids.iter().any(|known| known == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

/// The entries of the config that can be read, by plugin id.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct ExtensionAgents(Vec<(String, Allotment)>);

impl ExtensionAgents {
    /// From the agent config (the section `extensionAgents` of it).
    pub fn of(agent: &Map<String, Value>) -> Self {
        let entries = agent.get(CONFIG_KEY).and_then(|section| section.get(PLUGINS)).and_then(Value::as_object);
        Self(entries.into_iter().flatten().filter_map(|(id, entry)| Some((id.clone(), Allotment::read(entry)?))).collect())
    }

    pub fn get(&self, plugin: &str) -> Option<&Allotment> {
        self.0.iter().find(|(id, _)| id == plugin).map(|(_, entry)| entry)
    }

    /// Whether one that goes by `names` has `plugin`. A plugin's own agent (`own`: the plugin that brings it) always has it.
    pub fn has(&self, plugin: &str, names: &[&str], own: Option<&str>) -> bool {
        own == Some(plugin)
            || self.get(plugin).and_then(|entry| entry.agents.as_ref()).is_none_or(|agents| agents.iter().any(|agent| names.contains(&agent.as_str())))
    }

    /// The plugins that one who goes by `names` does not have.
    pub fn withheld(&self, names: &[&str], own: Option<&str>) -> Vec<String> {
        self.0.iter().map(|(plugin, _)| plugin).filter(|plugin| !self.has(plugin, names, own)).cloned().collect()
    }
}

/// Why a change was refused.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum AllotError {
    #[error("plugin is required")]
    PluginRequired,
    #[error("plugin not registered: {0}")]
    NotRegistered(String),
    #[error("agents must be a list of agent ids, or null for everybody")]
    BadAgents,
}

/// The id of the plugin that `asked` names by its id, name or title, among the status rows `plugins`.
pub fn plugin_id(plugins: &[Value], asked: &Value) -> Result<String, AllotError> {
    let key = clean(asked);
    if key.is_empty() {
        return Err(AllotError::PluginRequired);
    }
    let names = |field: &str| plugins.iter().find(|row| clean(&row[field]) == key);
    let row = ["id", "name", "title"].into_iter().find_map(names).ok_or(AllotError::NotRegistered(key))?;
    Ok(clean(if truthy(&row["id"]) { &row["id"] } else { &row["name"] }))
}

/// `agents` of a request: null is everybody, a list is the agents that have the plugin.
pub fn requested_agents(agents: &Value) -> Result<Option<Vec<String>>, AllotError> {
    match agents {
        Value::Null => Ok(None),
        Value::Array(list) if list.iter().all(|id| id.as_str().is_some_and(|id| !js_trim(id).is_empty())) => Ok(Some(agent_ids(list))),
        _ => Err(AllotError::BadAgents),
    }
}

/// The agent config with the entry of `plugin` replaced; everything else, entries that cannot be read among them, stays as it is.
pub fn with_allotment(agent: &Map<String, Value>, plugin: &str, allotment: &Allotment) -> Map<String, Value> {
    let mut next = agent.clone();
    let mut section = next.get(CONFIG_KEY).and_then(Value::as_object).cloned().unwrap_or_default();
    let mut plugins = section.get(PLUGINS).and_then(Value::as_object).cloned().unwrap_or_default();
    plugins.insert(plugin.to_owned(), allotment.to_value());
    section.insert(PLUGINS.to_owned(), Value::Object(plugins));
    next.insert(CONFIG_KEY.to_owned(), Value::Object(section));
    next
}

/// The title of each enabled plugin by its id, as its manifest gives it.
pub fn titles(lane: &InLane<MaintenanceIo>, data_dir: &Path) -> Vec<(String, String)> {
    let enabled = read_registry(lane, data_dir).into_iter().filter(|plugin| plugin.enabled);
    enabled
        .map(|plugin| {
            let manifest = manifest(lane, &plugin.root).1;
            let title = ["title", "displayName", "name"].into_iter().map(|key| clean(&manifest[key])).find(|title| !title.is_empty());
            (plugin.id.clone(), title.unwrap_or(plugin.id))
        })
        .collect()
}

/// The status rows with `agents` (null: everybody) and `agentsBy` (`coy`, `person`, or null where nobody decided it).
pub fn decorate(mut status: Value, allotted: &ExtensionAgents) -> Value {
    for row in status["plugins"].as_array_mut().into_iter().flatten() {
        let entry = allotted.get(&clean(if truthy(&row["id"]) { &row["id"] } else { &row["name"] }));
        row["agents"] = json!(entry.and_then(|entry| entry.agents.as_ref()));
        row["agentsBy"] = json!(entry.map(|entry| entry.by.key()));
    }
    status
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(plugins: Value) -> Map<String, Value> {
        json!({ "theme": "dark", "extensionAgents": { "plugins": plugins } }).as_object().unwrap().clone()
    }

    #[test]
    fn a_plugin_is_with_those_its_entry_names_and_with_everybody_without_a_readable_one() {
        let allotted = ExtensionAgents::of(&config(json!({
            "pdf": { "agents": ["worker", " writer ", "gone", "worker"], "by": "coy", "from": "d1" },
            "nobody": { "agents": [], "by": "person" },
            "all": { "agents": null, "by": "person" },
            "text": "lead", "wrong": { "agents": "lead" }, "junk": { "agents": [5, null, " "] },
        })));
        assert_eq!(allotted.get("pdf").unwrap().agents.as_deref().unwrap(), ["worker", "writer", "gone"], "an id nobody has is kept");
        assert_eq!(allotted.withheld(&[LEAD], None), ["pdf", "nobody"]);
        assert_eq!(allotted.withheld(&["worker"], None), ["nobody"]);
        assert_eq!(allotted.withheld(&["reviewer"], None), ["pdf", "nobody"]);
        assert_eq!(allotted.withheld(&["ann", "writer"], None), ["nobody"], "either name will do");
        for everybody in ["all", "text", "wrong", "junk", "never heard of"] {
            assert!(allotted.has(everybody, &[LEAD], None), "{everybody}");
        }
        assert!(ExtensionAgents::of(&Map::new()).withheld(&[LEAD], None).is_empty());
        for unreadable in [json!([]), json!("x"), Value::Null] {
            assert!(ExtensionAgents::of(&config(unreadable)).withheld(&[LEAD], None).is_empty());
        }
    }

    #[test]
    fn a_plugins_own_agent_always_has_it_and_no_other_by_that() {
        let allotted = ExtensionAgents::of(&config(json!({ "p1": { "agents": [] }, "p2": { "agents": ["worker"] } })));
        assert_eq!(allotted.withheld(&["demo:review"], Some("p1")), ["p2"]);
    }

    #[test]
    fn an_entry_that_does_not_say_coy_is_a_persons() {
        let allotted = ExtensionAgents::of(&config(json!({ "a": { "agents": [], "by": "coy" }, "b": { "agents": [], "by": "admin" }, "c": { "agents": [] } })));
        assert_eq!(["a", "b", "c"].map(|id| allotted.get(id).unwrap().by), [DecidedBy::Coy, DecidedBy::Person, DecidedBy::Person]);
    }

    #[test]
    fn a_change_replaces_one_entry_and_keeps_the_rest_as_it_was() {
        let before = config(json!({ "keep": { "agents": ["lead"], "later": 1 }, "odd": 7 }));
        let to = Allotment { agents: Some(vec!["worker".into()]), by: DecidedBy::Person, from: "d".into() };
        let after = with_allotment(&before, "pdf", &to);
        assert_eq!(after["theme"], "dark");
        assert_eq!(
            after[CONFIG_KEY],
            json!({ "plugins": { "keep": { "agents": ["lead"], "later": 1 }, "odd": 7, "pdf": { "agents": ["worker"], "by": "person", "from": "d" } } })
        );
        assert_eq!(ExtensionAgents::of(&after).get("pdf"), Some(&to));
        let everybody = with_allotment(&after, "pdf", &Allotment { agents: None, ..to });
        assert!(ExtensionAgents::of(&everybody).has("pdf", &[LEAD], None));
        assert_eq!(ExtensionAgents::of(&everybody).get("pdf").unwrap().by, DecidedBy::Person, "everybody is a decision too");
        let garbage = json!({ "extensionAgents": "x" }).as_object().unwrap().clone();
        assert!(!ExtensionAgents::of(&with_allotment(&garbage, "pdf", after_allotment())).has("pdf", &[LEAD], None));
    }

    fn after_allotment() -> &'static Allotment {
        static NOBODY: std::sync::LazyLock<Allotment> =
            std::sync::LazyLock::new(|| Allotment { agents: Some(Vec::new()), by: DecidedBy::Person, from: String::new() });
        &NOBODY
    }

    #[test]
    fn a_request_names_a_registered_plugin_and_ids_or_null() {
        let rows = [json!({ "id": "reg-1", "name": "unity", "title": "Unity Tools" }), json!({ "id": "unity", "name": "other", "title": "Other" })];
        assert_eq!(plugin_id(&rows, &json!("reg-1")), Ok("reg-1".into()));
        assert_eq!(plugin_id(&rows, &json!("Unity Tools")), Ok("reg-1".into()));
        assert_eq!(plugin_id(&rows, &json!("unity")), Ok("unity".into()), "an id goes before a name");
        assert_eq!(plugin_id(&rows, &json!("ghost")), Err(AllotError::NotRegistered("ghost".into())));
        assert_eq!(plugin_id(&rows, &Value::Null), Err(AllotError::PluginRequired));
        assert_eq!(requested_agents(&Value::Null), Ok(None));
        assert_eq!(requested_agents(&json!([])), Ok(Some(Vec::new())));
        assert_eq!(requested_agents(&json!([" lead ", "lead"])), Ok(Some(vec!["lead".into()])));
        for bad in [json!("lead"), json!([1]), json!([""]), json!({})] {
            assert_eq!(requested_agents(&bad), Err(AllotError::BadAgents), "{bad}");
        }
    }

    #[test]
    fn a_status_row_says_who_has_the_plugin_and_who_decided_it() {
        let allotted = ExtensionAgents::of(&config(json!({ "a": { "agents": ["worker"], "by": "coy" }, "b": { "agents": null, "by": "person" } })));
        let status = decorate(json!({ "count": 3, "plugins": [{ "id": "a" }, { "id": "b" }, { "id": "c" }] }), &allotted);
        assert_eq!(
            status["plugins"],
            json!([{ "id": "a", "agents": ["worker"], "agentsBy": "coy" }, { "id": "b", "agents": null, "agentsBy": "person" }, { "id": "c", "agents": null, "agentsBy": null }])
        );
        assert_eq!(status["count"], 3);
    }
}
