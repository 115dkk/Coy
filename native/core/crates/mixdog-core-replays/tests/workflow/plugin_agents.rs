//! Who has which plugin (docs/adr/0035), over an install with two plugins written inline: what a conversation of each kind of
//! agent goes without, what a conductor's list of agents says of the others, and the answer to a skill that is theirs.

use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use mixdog_core::run_host::session_plugins::AllottedPlugins;
use mixdog_core::run_host::session_plugins::Elsewhere;
use mixdog_core::run_host::session_plugins::OPENED;
use mixdog_core::run_host::session_plugins::PluginHolders;
use mixdog_core::run_host::session_plugins::ThreadPlugins;
use mixdog_core::run_host::session_plugins::WITHHELD;
use mixdog_core::run_host::session_plugins::unlisted;
use mixdog_core::run_host::session_plugins::withheld;
use mixdog_core::run_host::turn_reminders::agent_list_entries;
use mixdog_core::run_host::turn_settings::TurnSettings;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_config::config::Config;
use mixdog_core_ports::ports::threads::ThreadState;
use mixdog_core_session::session::SessionDirectory;
use mixdog_core_session::session::testing::Rig;
use mixdog_core_session::session::thread_state::SessionThreads;
use mixdog_mcp::scopes::ExtensionScopes;
use mixdog_mcp::skill_port::SessionPlugins;
use mixdog_store::schema::record::Header;
use serde_json::Value;
use serde_json::json;

use super::testing::World;
use super::testing::open_world;

/// `pdf` (PDF Tools, with an agent of its own), `office` and `chat`, each with a skill; a worker, a writer without a description
/// and a bot.
async fn installed(allotted: Value) -> (World, Arc<AllottedPlugins>) {
    let skill = |name: &str| json!(format!("---\nname: {name}\ndescription: Does {name}.\n---\nText."));
    let data = json!({
        "agents/worker/AGENT.md": "Worker body.",
        "agents/worker/agent.json": "{\"name\":\"Worker\",\"description\":\"Does the work\"}",
        "agents/writer/AGENT.md": "Writer body.",
        "agents/writer/agent.json": "{\"name\":\"Writer\"}",
        "agents/botty/AGENT.md": "---\nkind: bot\n---\nBot body.",
        "agents/botty/agent.json": "{\"name\":\"Botty\",\"description\":\"Chats\"}",
        "plugins/installed/pdf/.claude-plugin/plugin.json": "{\"name\":\"pdf-tools\",\"title\":\"PDF Tools\"}",
        "plugins/installed/pdf/skills/forms/SKILL.md": skill("forms"),
        "plugins/installed/pdf/agents/reader.md": "---\ndescription: Reads long files.\n---\nRead.",
        "plugins/installed/office/.claude-plugin/plugin.json": "{\"name\":\"office\"}",
        "plugins/installed/office/skills/slides/SKILL.md": skill("slides"),
        "plugins/installed/chat/.claude-plugin/plugin.json": "{\"name\":\"chat\"}",
        "plugins/installed/chat/skills/talk/SKILL.md": skill("talk"),
    });
    let world = open_world(&json!({}), &data, &json!({ "extensionAgents": { "plugins": allotted } })).await;
    let row = |id: &str| json!({ "id": id, "name": id, "root": world.data.join("plugins/installed").join(id), "enabled": true });
    let registry = json!({ "version": 1, "plugins": [row("pdf"), row("office"), row("chat")] });
    mixdog_core::run_host::fixture_fs::write(&world.data.join("plugins/registry.json"), registry.to_string().into_bytes());
    let lane = mixdog_rt::testing::tokens().maintenance_io;
    let agents = Arc::new((*world.agents).clone().with_plugins(lane));
    let plugins = Arc::new(AllottedPlugins { config: world.config.clone(), agents, lane, data: world.data.clone() });
    (world, plugins)
}

fn header(session: Value) -> Header {
    session.as_object().cloned().unwrap_or_default()
}

fn agent(id: &str) -> Header {
    header(json!({ "owner": "agent", "agent": id }))
}

/// Each conversation goes by its own name, a bot by the conductor's as well, and an agent that a plugin brings always has it.
/// Nobody goes without a plugin that has no entry.
#[tokio::test]
async fn a_conversation_goes_without_the_plugins_that_others_were_given() {
    let allotted = json!({ "pdf": { "agents": ["worker", "gone"] }, "office": { "agents": [] }, "chat": { "agents": ["botty", "lead"] }, "broken": 1 });
    let (_world, plugins) = installed(allotted).await;
    for (who, header, without) in [
        ("the conductor", header(json!({ "id": "sess_a" })), vec!["pdf", "office"]),
        ("Mixy", header(json!({ "id": "sess_home_lead" })), vec!["pdf", "office"]),
        ("a bot", header(json!({ "id": "sess_home_botty" })), vec!["pdf", "office"]),
        ("the worker", agent("worker"), vec!["office", "chat"]),
        ("another agent", agent("writer"), vec!["pdf", "office", "chat"]),
        ("the plugin's own agent", agent("pdf-tools:reader"), vec!["office", "chat"]),
        ("an agent without a name", agent(""), vec![]),
    ] {
        assert_eq!(plugins.withheld_now(&header).await.unwrap(), without, "{who}");
    }
    let (_world, plugins) = installed(json!({ "chat": { "agents": ["botty"] } })).await;
    assert_eq!(plugins.withheld_now(&header(json!({ "id": "sess_a" }))).await.unwrap(), ["chat"]);
    assert!(plugins.withheld_now(&header(json!({ "id": "sess_home_botty" }))).await.unwrap().is_empty(), "a bot may be named itself");
}

/// A conductor that can hand nothing on goes without nothing: with delegation off, without agents in its workflow, or without the
/// `agent` tool. An agent is no conductor. The stamp of the header is what counts, less what the user brought in.
#[tokio::test]
async fn a_conductor_that_can_hand_nothing_on_has_every_plugin() {
    let (_world, plugins) = installed(json!({ "pdf": { "agents": ["worker"] }, "office": { "agents": [] } })).await;
    let stamped = json!({ "id": "sess_a", WITHHELD: ["pdf", "office"], OPENED: ["pdf"] });
    let with = |more: Value| {
        let mut header = header(stamped.clone());
        header.extend(more.as_object().cloned().unwrap());
        header
    };
    for delegates in [
        json!({}),
        json!({ "orchestrationMode": "balanced", "workflow": { "id": "default", "delegatesAgents": true } }),
        json!({ "sessionMode": "agent", "orchestrationMode": "none" }),
        json!({ "disallowedTools": ["goal"], "schemaAllowedTools": ["agent", "read"] }),
        json!({ "toolProfile": "headless", "headlessDelegation": true }),
    ] {
        let header = with(delegates.clone());
        assert_eq!((unlisted(&header), withheld(&header)), (vec!["pdf".to_owned(), "office".to_owned()], vec!["office".to_owned()]), "{delegates}");
        assert_eq!(plugins.withheld_now(&header).await.unwrap(), ["pdf", "office"], "{delegates}");
    }
    for alone in [
        json!({ "orchestrationMode": "none" }),
        json!({ "workflow": { "id": "default", "delegatesAgents": false } }),
        json!({ "workflow": { "id": "w", "agentsConfigured": true, "agents": [] } }),
        json!({ "disallowedTools": ["Agent"] }),
        json!({ "callerDisallowedTools": ["agent"] }),
        json!({ "schemaAllowedTools": ["read"] }),
        json!({ "toolProfile": "headless" }),
    ] {
        let header = with(alone.clone());
        assert!(unlisted(&header).is_empty() && withheld(&header).is_empty(), "{alone}");
        assert!(plugins.withheld_now(&header).await.unwrap().is_empty(), "{alone}");
        let agent = with(
            json!({ "owner": "agent", "agent": "writer" })
                .as_object()
                .unwrap()
                .iter()
                .chain(alone.as_object().unwrap())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
        assert_eq!(withheld(&agent), ["office"], "an agent is no conductor: {alone}");
    }
}

/// The list of agents names after each one what it has and its conductor has not, as far as it is meant for the folder, and stays
/// a list that the reminder of changed agents can read.
#[tokio::test]
async fn the_list_of_agents_says_who_has_what_the_conductor_has_not() {
    let (world, plugins) =
        installed(json!({ "pdf": { "agents": ["worker", "writer"] }, "office": { "agents": ["worker"] }, "chat": { "agents": ["lead"] } })).await;
    let begun = header(json!({ "id": "sess_a", "cwd": world.data, WITHHELD: ["pdf", "office"], OPENED: ["pdf"] }));
    let line = |told: &Elsewhere, id: &str, description: &str, own: Option<&str>| told.told_after(description, id, own);
    let told = plugins.elsewhere_of(&begun, &ExtensionScopes::default(), &world.data).await.unwrap();
    assert_eq!(line(&told, "worker", "Does the work", None), "Does the work. Plugins: PDF Tools, office.", "what the user brought in stays named");
    assert_eq!(line(&told, "writer", "", None), "Plugins: PDF Tools.");
    assert_eq!(line(&told, "pdf-tools:reader", "Reads long files.", Some("pdf")), "Reads long files. Plugins: PDF Tools.");
    assert_eq!(line(&told, "reviewer", "Reads code.", None), "Reads code.");
    let elsewhere = ExtensionScopes::from_config(&json!({ "plugins": { "pdf": ["/somewhere/else"] } }));
    let told = plugins.elsewhere_of(&begun, &elsewhere, &world.data).await.unwrap();
    assert_eq!(line(&told, "worker", "Does the work", None), "Does the work. Plugins: office.");
    for silent in [header(json!({ "id": "sess_a" })), header(json!({ "id": "sess_a", "orchestrationMode": "none", WITHHELD: ["pdf"] }))] {
        let told = plugins.elsewhere_of(&silent, &ExtensionScopes::default(), &world.data).await.unwrap();
        assert_eq!(line(&told, "worker", "Does the work", None), "Does the work");
    }

    let surface = super::lead_and_target_rules::surface_with(&world, plugins);
    let target = |header: Header| {
        let surface = &surface;
        async move {
            mixdog_core_session::session::thread_switches::WorkflowSurface::target(surface, &header, "", Some("balanced")).await.unwrap().agent_catalog_context
        }
    };
    let plain = "# Available Agents\n\n- Worker (worker): Does the work\n- Writer (writer)";
    let listed = target(begun).await;
    let expected = "# Available Agents\n\n- Worker (worker): Does the work. Plugins: PDF Tools, office.\n- Writer (writer): Plugins: PDF Tools.";
    assert_eq!(listed, expected);
    assert_eq!(target(header(json!({ "id": "sess_a", "cwd": world.data }))).await, plain, "a conversation that began with everything reads the list as it was");
    let ids = |list: &str| agent_list_entries(list).expect("a list").into_iter().map(|entry| entry.id).collect::<Vec<_>>();
    assert_eq!(ids(&listed), ids(plain));
}

/// Which threads were told to take the servers of an opened plugin in.
#[derive(Default)]
struct Refreshed(Mutex<Vec<String>>);

#[async_trait]
impl TurnSettings for Refreshed {
    async fn reconcile(&self, _: &ThreadId, _: bool) -> Result<Header, String> {
        unreachable!("no turn starts")
    }

    async fn refresh_mcp(&self, thread: &ThreadId) -> Result<(), String> {
        self.0.lock().unwrap().push(thread.to_string());
        Ok(())
    }
}

async fn allot(config: &Config, plugin: &str, agents: Value) {
    let before = config.agent();
    let mut after = before.clone();
    after["extensionAgents"]["plugins"][plugin] = json!({ "agents": agents, "by": "person" });
    config.save_agent_config(&before, &after, false).await.unwrap();
}

/// What the `Skill` tool asks of a real session: who has the skill, in words that give the task on and ask for no second try; the
/// plugin that the user brings in is the conversation's from then on, and one that its agent is given meanwhile loads as well.
#[tokio::test(flavor = "multi_thread")]
async fn a_skill_of_another_agents_plugin_is_answered_with_who_has_it() {
    let (world, allotted) = installed(json!({ "pdf": { "agents": ["worker", "gone"] }, "office": { "agents": [] }, "chat": { "agents": ["writer"] } })).await;
    let directory = Arc::new(SessionDirectory::new(Rig::new().deps()));
    let begun = |more: Value| {
        let mut header = header(json!({ "provider": "anthropic", "model": "m", "cwd": "/ws", WITHHELD: ["pdf", "office", "chat"] }));
        header.extend(more.as_object().cloned().unwrap());
        header
    };
    let conductor = directory.create_agent_session(begun(json!({ "owner": "user" })), json!({})).await.unwrap();
    let writer = directory.create_agent_session(begun(json!({ "owner": "agent", "agent": "writer" })), json!({})).await.unwrap();
    let threads = Arc::new(SessionThreads::new(directory.clone()));
    let refreshed = Arc::new(Refreshed::default());
    let port = ThreadPlugins { threads: threads.clone(), updates: threads.clone(), settings: refreshed.clone(), allotted };

    assert_eq!(port.withheld(&conductor).await.unwrap(), ["pdf", "office", "chat"]);
    assert_eq!(
        port.elsewhere(&conductor, "forms", "pdf").await.unwrap(),
        "The skill \"forms\" belongs to the plugin PDF Tools, which you do not have. These agents have it: Worker (worker), reader (pdf-tools:reader). \
         Give one of them the task with `agent`: it loads the skill itself. The user can load it in this conversation by typing /forms. \
         This is a setting, not a failure: calling the skill again gives the same answer."
    );
    assert_eq!(
        port.elsewhere(&conductor, "slides", "office").await.unwrap(),
        "The skill \"slides\" belongs to the plugin office, which you do not have. No agent that can be started has it either. Go on without it. \
         The user can load it in this conversation by typing /slides. This is a setting, not a failure: calling the skill again gives the same answer."
    );
    let told = port.elsewhere(&writer, "forms", "pdf").await.unwrap();
    assert!(told.contains("Go on without it, and say in your report") && !told.contains("`agent`") && !told.contains("/forms"), "{told}");
    assert_eq!(port.withheld(&writer).await.unwrap(), ["pdf", "office"], "the writer was given `chat` after it began");

    for _ in 0..2 {
        port.open(&conductor, "pdf").await.unwrap();
    }
    let held = threads.header(&conductor).await.unwrap();
    assert_eq!((&held[OPENED], &held[WITHHELD]), (&json!(["pdf"]), &json!(["pdf", "office", "chat"])), "its lists stay as they are");
    assert_eq!(port.withheld(&conductor).await.unwrap(), ["office", "chat"]);
    assert_eq!(refreshed.0.lock().unwrap().len(), 1, "the tools of its servers come with it, once");
    allot(&world.config, "office", json!(["lead"])).await;
    assert_eq!(port.withheld(&conductor).await.unwrap(), ["chat"]);
    // Its skills load now, and the first of them brings the rest of the plugin, its hooks among them.
    port.open(&conductor, "office").await.unwrap();
    let held = threads.header(&conductor).await.unwrap();
    assert_eq!((withheld(&held), refreshed.0.lock().unwrap().len()), (vec!["chat".to_owned()], 2));
    directory.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_answer_for_a_models_plugin_names_no_agent_and_the_user_can_open_it() {
    use mixdog_core::run_host::session_plugins::OTHER_MODELS;
    let (_world, allotted) = installed(json!({})).await;
    let directory = Arc::new(SessionDirectory::new(Rig::new().deps()));
    let begun = header(json!({"owner":"user", "orchestrationMode":"none", "provider":"local", "model":"m", OTHER_MODELS:["pdf"]}));
    let thread = directory.create_agent_session(begun, json!({})).await.unwrap();
    let threads = Arc::new(SessionThreads::new(directory.clone()));
    let refreshed = Arc::new(Refreshed::default());
    let port = ThreadPlugins { threads: threads.clone(), updates: threads.clone(), settings: refreshed.clone(), allotted };
    assert_eq!(port.withheld(&thread).await.unwrap(), ["pdf"]);
    assert_eq!(
        port.elsewhere(&thread, "forms", "pdf").await.unwrap(),
        "The skill \"forms\" belongs to the plugin PDF Tools, which the person keeps for other models."
    );
    port.open(&thread, "pdf").await.unwrap();
    assert!(port.withheld(&thread).await.unwrap().is_empty());
    assert_eq!(threads.header(&thread).await.unwrap()[OTHER_MODELS], json!(["pdf"]));
    assert_eq!(refreshed.0.lock().unwrap().len(), 1);
    directory.shutdown().await;
}
