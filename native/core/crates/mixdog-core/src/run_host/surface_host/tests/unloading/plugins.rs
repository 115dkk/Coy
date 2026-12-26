//! The plugins that a conversation goes without (docs/adr/0035), at the surface host: taken from the settings when it begins, kept
//! for as long as it lasts, and taken anew while nothing was sent.

use super::*;
use crate::run_host::session_plugins::OPENED;
use crate::run_host::session_plugins::PluginHolders;
use crate::run_host::session_plugins::WITHHELD;

/// The settings: the plugins that the conductor (`.0`) and an agent (`.1`) go without now.
#[derive(Default)]
struct Settings(Mutex<Vec<String>>, Mutex<Vec<String>>);

impl Settings {
    fn set(&self, conductor: &[&str], agent: &[&str]) {
        *self.0.lock().unwrap() = conductor.iter().map(|id| (*id).to_owned()).collect();
        *self.1.lock().unwrap() = agent.iter().map(|id| (*id).to_owned()).collect();
    }
}

#[async_trait]
impl PluginHolders for Settings {
    async fn withheld_now(&self, header: &Header) -> Result<Vec<String>, String> {
        let of = if is_agent_owner(&Value::Object(header.clone())) { &self.1 } else { &self.0 };
        Ok(of.lock().unwrap().clone())
    }
}

/// One server of the user and one of each of the plugins `pdf` and `office`, all connected.
struct Servers;
impl SessionMcp for Servers {
    fn tools(&self, _: Option<&str>, _: &std::path::Path, withheld: &[String]) -> Vec<Arc<dyn Tool>> {
        ["own", "pdf", "office"].iter().filter(|id| !withheld.iter().any(|held| held == *id)).map(|id| stub_tool(&format!("mcp__{id}__run"))).collect()
    }
}

/// A workflow with one agent, whose line says whether the list was asked for a conductor that goes without something; none when
/// there is no agent.
struct Agents(bool);
#[async_trait]
impl WorkflowSurface for Agents {
    async fn target(&self, header: &Header, _: &str, _: Option<&str>) -> Result<WorkflowTarget, SurfaceFailure> {
        let held = crate::run_host::session_plugins::unlisted(header);
        let list = if held.is_empty() { "- Worker (worker)".to_owned() } else { format!("- Worker (worker): Plugins: {}.", held.join(", ")) };
        Ok(WorkflowTarget {
            summary: json!({ "id": "default", "name": "Default", "delegatesAgents": self.0 }),
            orchestration_mode: "balanced".into(),
            pack_context: String::new(),
            orchestration_context: String::new(),
            agent_catalog_context: if self.0 { format!("# Available Agents\n\n{list}") } else { String::new() },
            contact_catalog_context: String::new(),
        })
    }
    async fn live_denied_tools(&self, _: &Header, _: &Value) -> Result<Vec<String>, SurfaceFailure> {
        Ok(Vec::new())
    }
    async fn internal_tools(&self, _: &Header) -> Result<Vec<Value>, SurfaceFailure> {
        Ok(Vec::new())
    }
    async fn orchestration_instructions(&self, _: &str) -> Result<String, SurfaceFailure> {
        Ok(String::new())
    }
}

struct World {
    settings: Arc<Settings>,
    store: Arc<Store>,
    prompt: Arc<RecordingPrompt>,
    host: Arc<LeadSurfaceHost>,
}

fn world(agents: bool) -> World {
    let (settings, store, prompt) = (Arc::new(Settings::default()), Arc::new(Store(Mutex::new(Header::new()))), RecordingPrompt::new());
    let host = LeadSurfaceHost::new(SurfaceSources {
        mode: "lead".into(),
        pool: vec![stub_tool("read"), stub_tool("load_tool"), stub_tool("agent"), stub_tool("worktree")],
        agent_tools: HashSet::from(["agent"]),
        mcp: Arc::new(Servers),
        scopes: Arc::new(Scopes),
        cwd: PathBuf::new(),
        routes: Arc::new(Routes),
        feature_denied: Arc::new(NoGates),
        connectors: Arc::new(NoConnectors),
        orchestration_mode: Arc::new(|| "balanced".to_owned()),
        hidden_agent: Arc::new(|_| false),
        prompt: prompt.clone(),
        skills: Arc::new(NoSkills),
        plugins: settings.clone(),
        tool_host: Arc::new(NoHost),
        clock: Arc::new(Now),
        sent_prefix: Arc::new(crate::run_host::sent_list::ByLastSend(Arc::new(Now))),
        threads: store.clone(),
        messages: Arc::new(NoMessages),
        live: Arc::new(NoneLive),
        workflow: Arc::new(Agents(agents)),
        config_revision: Arc::new(|| 1),
        surface_generation: SurfaceGeneration::default(),
    });
    World { settings, store, prompt, host: Arc::new(host.expect("surface host")) }
}

impl World {
    /// The plugins' tools that `header` can reach, at once or by loading them.
    fn servers(header: &Header) -> Vec<String> {
        let mut names: Vec<String> =
            ["tools", "deferredToolCatalog", "deferredLateToolCatalog"].iter().flat_map(|key| header_tool_names(header, key)).collect();
        names.retain(|name| name.starts_with("mcp__"));
        names.sort();
        names.dedup();
        names
    }

    /// What the last prompt was composed for: the plugins whose skills it leaves out and its list of agents.
    fn composed(&self) -> (Vec<String>, String) {
        let requests = self.prompt.requests.lock().unwrap();
        let last = requests.last().expect("a prompt");
        (last.unlisted.clone(), last.target.agent_catalog_context.clone())
    }

    fn stored(&self) -> Header {
        self.store.0.lock().unwrap().clone()
    }
}

fn lead() -> Header {
    json!({ "id": "sess_a", "model": "m", "toolMode": "lead", "toolSpec": "full", "callerDisallowedTools": [], "promptIdentity": {} })
        .as_object()
        .cloned()
        .unwrap()
}

const ALL: [&str; 3] = ["mcp__office__run", "mcp__own__run", "mcp__pdf__run"];

#[tokio::test]
async fn a_new_conversation_begins_with_what_the_settings_give_it_and_keeps_that() {
    let world = world(true);
    let thread = ThreadId::from("sess_a");
    let plain = world.host.seed_imported(&thread, &lead()).await.expect("a seed");
    assert!(!plain.contains_key(WITHHELD), "nothing allotted leaves no trace");
    assert_eq!((World::servers(&plain), world.composed()), (ALL.map(str::to_owned).to_vec(), (vec![], "# Available Agents\n\n- Worker (worker)".to_owned())));

    world.settings.set(&["pdf"], &["office"]);
    let seeded = world.host.seed_imported(&thread, &lead()).await.expect("a seed");
    assert_eq!(seeded[WITHHELD], json!(["pdf"]));
    assert_eq!(World::servers(&seeded), ["mcp__office__run", "mcp__own__run"]);
    assert_eq!(world.composed(), (vec!["pdf".to_owned()], "# Available Agents\n\n- Worker (worker): Plugins: pdf.".to_owned()));

    // A conversation that runs: the settings move, its tools and its prompt do not.
    *world.store.0.lock().unwrap() = seeded.clone();
    world.settings.set(&["office"], &[]);
    let after = world.host.reconcile(&thread, true).await.expect("a turn start");
    world.host.refresh_mcp(&thread).await.expect("a request boundary");
    for (key, header) in [("the turn start", &after), ("the request boundary", &world.stored())] {
        assert_eq!((World::servers(header), &header[WITHHELD]), (World::servers(&seeded), &json!(["pdf"])), "{key}");
        assert_eq!(header.get("pendingDeferredToolDelta"), None, "{key}");
    }
    // What its user brings in is there from the next boundary on, told as a server that came late.
    world.store.0.lock().unwrap().insert(OPENED.to_owned(), json!(["pdf"]));
    world.host.refresh_mcp(&thread).await.expect("a request boundary");
    let opened = world.stored();
    assert_eq!(World::servers(&opened), ALL);
    assert_eq!(opened["tools"], after["tools"], "the definitions already sent stay as they are");
    assert_eq!(opened["pendingDeferredToolDelta"]["added"][0]["name"], "mcp__pdf__run");
}

/// An empty conversation has sent nothing: it takes the settings as they stand at its first turn, both ways.
#[tokio::test]
async fn an_empty_conversation_follows_the_settings() {
    let world = world(true);
    let thread = ThreadId::from("sess_a");
    let mut seeded = world.host.seed_imported(&thread, &lead()).await.expect("a seed");
    seeded.insert(OPENED.to_owned(), json!(["office"]));
    *world.store.0.lock().unwrap() = seeded;
    for (settings, servers) in [(vec!["pdf"], vec![ALL[0], ALL[1]]), (vec!["office"], vec![ALL[1], ALL[2]]), (vec![], ALL.to_vec())] {
        world.settings.set(&settings, &[]);
        let header = world.host.reconcile(&thread, false).await.expect("a first turn start");
        assert_eq!(World::servers(&header), servers, "{settings:?}");
        assert_eq!(header.get(WITHHELD), (!settings.is_empty()).then(|| json!(settings)).as_ref());
        assert!(!header.contains_key(OPENED), "what was opened before is the conversation's that is gone");
        assert_eq!(world.composed().0, settings);
    }
}

#[tokio::test]
async fn an_agent_goes_by_its_own_and_a_conductor_without_agents_has_all() {
    let world = world(true);
    world.settings.set(&["pdf"], &["office"]);
    let worker = json!({ "id": "sess_w", "owner": "agent", "agent": "worker", "model": "m", "preset": "full" }).as_object().cloned().unwrap();
    let thread = ThreadId::from("sess_w");
    let seeded = world.host.seed_agent(&thread, &worker).await.expect("an agent's seed");
    assert_eq!((World::servers(&seeded), &seeded[WITHHELD]), (vec![ALL[1].to_owned(), ALL[2].to_owned()], &json!(["office"])));
    *world.store.0.lock().unwrap() = seeded;
    let first = world.host.reconcile(&thread, false).await.expect("its first turn start");
    assert_eq!((World::servers(&first), &first[WITHHELD]), (vec![ALL[1].to_owned(), ALL[2].to_owned()], &json!(["office"])));
    assert_eq!(world.composed().0, ["office"]);

    let alone = self::world(false);
    alone.settings.set(&["pdf"], &[]);
    let seeded = alone.host.seed_imported(&ThreadId::from("sess_a"), &lead()).await.expect("a seed");
    assert_eq!((World::servers(&seeded), seeded.get(WITHHELD)), (ALL.map(str::to_owned).to_vec(), None));
    assert!(alone.composed().0.is_empty());
}
