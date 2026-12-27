//! The `agents` app section (SPEC R14): the list of `listAgents()` ([`AgentDefinitions::catalog`], [`listing`]),
//! pushed at start and after every change of the config (an agent's route lives there) or of a
//! definition (an `agents_changed` announcement), only when it differs from the last value pushed.
//! A listing that fails (a definition folder that cannot be read) is not pushed: the section
//! keeps the last good value.

use std::sync::Arc;
use std::sync::OnceLock;

use async_trait::async_trait;
use mixdog_core_api::state::StatePublisher;
use mixdog_core_base::state::change_of;
use mixdog_core_config::section_watch::FolderTrigger;
use mixdog_core_config::section_watch::Watched;
use mixdog_protocol::SectionName;
use mixdog_rt::CancellationToken;
use mixdog_rt::TaskClass;
use serde_json::Value;
use tokio::sync::Notify;
use tokio::sync::watch;

use super::AgentDefinitions;
use super::AgentEffects;
use super::OwnedRoutines;
use super::catalog_json::listing;
use super::is_contact;

/// [`AgentEffects`] that also wakes the `agents` section after a definition changed, and tells the clients of what that
/// section does not carry (an agent's texts, Mixy's own status).
pub struct AnnouncingEffects {
    pub inner: Arc<dyn AgentEffects>,
    pub changed: Arc<Notify>,
    pub tell_clients: Arc<dyn Fn() + Send + Sync>,
}

#[async_trait]
impl AgentEffects for AnnouncingEffects {
    async fn agents_changed(&self) {
        self.inner.agents_changed().await;
        self.changed.notify_one();
        (self.tell_clients)();
    }

    async fn lead_status_changed(&self) {
        (self.tell_clients)();
    }

    async fn reload_routines(&self) -> Result<(), String> {
        self.inner.reload_routines().await
    }

    async fn set_agent_route(&self, agent_id: &str, route: &Value) -> Result<(), String> {
        self.inner.set_agent_route(agent_id, route).await
    }

    async fn delete_owned_routines(&self, agent_id: &str) -> Result<OwnedRoutines, String> {
        self.inner.delete_owned_routines(agent_id).await
    }
}

/// What Node ran when `listAgents` was read (`session-host-lifecycle.ts`: the agent-home retire
/// and the greeting reconcile): called with the catalog after every build. The daemon binds
/// `AgentLifecycle::listed` here once the home sessions it needs exist, which is after the
/// section's task started; a build before that tells nobody (the bind wakes the task for one more).
pub type ListedHook = Arc<dyn Fn(Value) + Send + Sync>;

/// The agents of `catalog` that a conversation can give work to and that no plugin brings: on, no fixed service and no bot.
pub fn delegatable_ids(catalog: &Value) -> Vec<String> {
    let on = |row: &&Value| row["locked"] != true && row["disabled"] != true;
    let rows = catalog.as_array().into_iter().flatten().filter(on);
    rows.filter_map(|row| Some((row["id"].as_str()?, row["kind"].as_str()))).filter(|(id, kind)| !is_contact(id, *kind)).map(|(id, _)| id.to_owned()).collect()
}

/// One build of the catalog: its list is pushed when it differs from the last one pushed (the list, not the catalog:
/// a section value holding every agent's instructions outgrows what a section carries, and the clients then show no
/// agent at all), and the catalog is handed to the hook every time. A listing that fails (a definition folder that cannot be read) pushes and
/// tells nothing: the section keeps the last good value.
async fn pass(agents: &AgentDefinitions, last: &mut Option<Value>, publisher: &dyn StatePublisher, listed: &OnceLock<ListedHook>) {
    let Ok(current) = agents.catalog().await else { return };
    let list = listing(current.clone());
    if last.as_ref() != Some(&list) {
        publisher.publish(SectionName::Agents, None, change_of(&list));
        *last = Some(list);
    }
    if let Some(hook) = listed.get() {
        hook(current);
    }
}

/// Starts the task that keeps the `agents` section pushed. `config_changes` is `Config::changes()`,
/// `definitions_changed` the notifier given to [`AnnouncingEffects`]. `folders` are the agent
/// folders, shipped and user: another process changing a definition there wakes the task too,
/// as Node's listing reads them afresh on every call.
pub fn spawn_agents_section(
    agents: Arc<AgentDefinitions>,
    mut config_changes: watch::Receiver<u64>,
    definitions_changed: Arc<Notify>,
    folders: Watched,
    listed: Arc<OnceLock<ListedHook>>,
    publisher: Arc<dyn StatePublisher>,
    cancel: CancellationToken,
) -> Result<(), String> {
    let trigger = FolderTrigger::start("agent-definitions", folders, definitions_changed.clone()).map_err(|error| error.to_string())?;
    mixdog_rt::spawn("agents-section", TaskClass::Work, async move {
        // The folder watch lives as long as the task.
        let _trigger = trigger;
        let mut last: Option<Value> = None;
        loop {
            pass(&agents, &mut last, &*publisher, &listed).await;
            tokio::select! {
                () = cancel.cancelled() => return,
                changed = config_changes.changed() => if changed.is_err() { return },
                () = definitions_changed.notified() => {}
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn work_can_be_given_to_the_agents_that_are_on_and_no_bot_or_fixed_service() {
        let catalog = json!([
            { "id": "explore", "locked": true, "disabled": false },
            { "id": "worker", "kind": null, "disabled": false },
            { "id": "reviewer", "kind": null, "disabled": true },
            { "id": "mine", "kind": "agent", "disabled": false },
            { "id": "ann", "kind": "bot", "disabled": false },
            { "id": "demo:review", "kind": "agent", "locked": true, "disabled": false },
        ]);
        assert_eq!(delegatable_ids(&catalog), ["worker", "mine"]);
        assert!(delegatable_ids(&Value::Null).is_empty());
    }
}
