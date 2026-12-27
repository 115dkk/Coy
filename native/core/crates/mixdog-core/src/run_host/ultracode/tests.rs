//! A run from the head's call to the message the head gets: the engine, the agent tool's flows, the job tables, the worker rows
//! and the sessions are the real ones over a store on disk. Only what a turn does is the test's (`Rig::set_script`).

use std::collections::HashSet;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::SeqCst;

use async_trait::async_trait;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use mixdog_agent::agent_tool::assemble;
use mixdog_agent::agent_tool::error_text::PlainErrorText;
use mixdog_agent::agent_tool::flow::seams::OwnerNotify;
use mixdog_agent::agent_tool::flow::seams::ReviewHandle;
use mixdog_agent::agent_tool::flow::seams::SubagentEvents;
use mixdog_agent::agent_tool::flow::seams::TaskStarts;
use mixdog_agent::agent_tool::flow::seams::TurnResult;
use mixdog_agent::agent_tool::flow::seams::TurnReviews;
use mixdog_agent::agent_tool::flow::seams::WorkerInbox;
use mixdog_agent::agent_tool::flow::worker_turns::WorkerTurns;
use mixdog_agent::agent_tool::flow::world::Created;
use mixdog_agent::agent_tool::flow::world::Delegation;
use mixdog_agent::agent_tool::flow::world::SpawnAdmission;
use mixdog_agent::agent_tool::flow::world::SpawnContext;
use mixdog_agent::agent_tool::flow::world::SpawnWorld;
use mixdog_agent::agent_tool::isolation::IsolatedWorkerInfo;
use mixdog_agent::agent_tool::isolation::IsolationFailure;
use mixdog_agent::agent_tool::isolation::IsolationPort;
use mixdog_agent::agent_tool::views::WorkerFacts;
use mixdog_agent::agent_tool::views::WorkerLive;
use mixdog_agent::agent_tool::views::Workers;
use mixdog_ai::service::admin_route::Obj;
use mixdog_core_api::CoreRequest;
use mixdog_core_api::DomainService as _;
use mixdog_core_api::Reply;
use mixdog_core_api::ThreadHandle as _;
use mixdog_core_api::call::CallContext;
use mixdog_core_api::domain::common::AbsPath;
use mixdog_core_api::domain::mock::MockApprovalGate;
use mixdog_core_api::domain::mock::MockFileService;
use mixdog_core_api::domain::mock::MockProcessManager;
use mixdog_core_api::domain::mock::MockProgress;
use mixdog_core_api::domain::tool::SurfaceKind;
use mixdog_core_api::domain::tool::Tool as _;
use mixdog_core_api::domain::tool::ToolContext;
use mixdog_core_api::domain::tool::ToolIo;
use mixdog_core_api::domain::tool::ToolPart;
use mixdog_core_api::ids::Method;
use mixdog_core_api::ids::OpId;
use mixdog_core_api::ids::TurnId;
use mixdog_core_session::session::RunOutcome;
use mixdog_core_session::session::agent_registry::AgentRegistry;
use mixdog_core_session::session::agent_registry::ReapWindow;
use mixdog_core_session::session::agent_registry::flow::RuntimeRelease;
use mixdog_core_session::session::agent_registry::flow::SessionTurns;
use mixdog_core_session::session::agent_registry::sessions::AgentSessions;
use mixdog_core_session::session::agent_registry::sessions::AgentStatusline;
use mixdog_core_session::session::shell_jobs::OwnedShells;
use mixdog_core_session::session::thread_state::SessionThreads;
use mixdog_protocol::PromptContent;
use mixdog_protocol::ToolCallId;
use mixdog_protocol::TurnError;
use mixdog_protocol::ultracode::AGENT_NOTE;
use mixdog_store::work_provenance::WorkProvenanceStore;
use mixdog_tools::exec::TaskNotifier;
use mixdog_tools::orch::agent::IntegrateView;
use mixdog_tools::orch::ultracode::UltracodeTool;
use serde_json::json;

use super::service::UltracodeService;
use super::tool::RunPort;
use super::*;
use crate::run_host::admission::Limits as Slots;
use crate::run_host::admission::ResourceAdmission;
use crate::run_host::agent_inputs::FileEnvironment;
use crate::run_host::agent_send_world::AgentConfig;
use crate::run_host::agent_send_world::AgentSendWorld;
use crate::run_host::agent_send_world::ThreadHeaders;
use crate::run_host::agent_send_world::tests::NoBots;
use crate::run_host::agent_send_world::tests::NoRuns;
use crate::run_host::agent_send_world::tests::Now;
use crate::run_host::agent_send_world::tests::Queue;
use crate::run_host::agent_send_world::tests::Routes;
use crate::run_host::agent_send_world::tests::Sizes;
use crate::run_host::pool_store_tests::World;
use crate::run_host::pool_store_tests::world_with_reap;

const HEAD: &str = "sess_head";

struct Quiet;

impl ReapWindow for Quiet {
    fn terminal_reap_ms(&self, _: &str) -> f64 {
        3_600_000.0
    }
}
impl AgentConfig for Quiet {
    fn agent(&self) -> Obj {
        Obj::new()
    }
}
impl TaskStarts for Quiet {
    fn record(&self, call: &str, _: &str) {
        panic!("an agent of a run is no tool call's: {call}");
    }
}
impl ReviewHandle for Quiet {
    fn complete(&self, _: Vec<String>) {}
}
impl TurnReviews for Quiet {
    fn begin(&self, _: &str, _: &str, _: &str, _: &str) -> Box<dyn ReviewHandle> {
        Box::new(Quiet)
    }
}
impl SubagentEvents for Quiet {
    fn start(&self, _: &str, _: &str, _: &str) {}
    fn stop(&self, _: &str, _: &str, _: &str, _: &str) {}
}
impl WorkerInbox for Quiet {
    fn enqueue_completion(&self, _: &str, _: &str, _: &Value) -> bool {
        false
    }
}
impl OwnerNotify for Quiet {
    fn notify(&self, owner: &str, text: &str, _: &Value) -> bool {
        panic!("{owner} is told of an agent of a run: {text}");
    }
}
impl RuntimeRelease for Quiet {
    fn release(&self, _: &ThreadId, _: &str) {}
}
impl AgentStatusline for Quiet {
    fn clear(&self, _: &str) {}
}
impl OwnedShells for Quiet {
    fn cancel_owned(&self, _: &ThreadId) {}
}
#[async_trait]
impl SpawnAdmission for Quiet {
    fn workspace_cwd_lock(&self, _: &[String]) -> Option<String> {
        None
    }
    async fn enter_worker_spawn(&self, _: &[String], _: &str) -> Result<Box<dyn Send>, String> {
        Ok(Box::new(()))
    }
}
#[async_trait]
impl Workers for Quiet {
    async fn session(&self, _: &str) -> Option<WorkerFacts> {
        None
    }
    fn live(&self, _: &str) -> WorkerLive {
        WorkerLive::default()
    }
    async fn entries(&self, _: bool, _: &Scope) -> Vec<(String, WorkerFacts)> {
        Vec::new()
    }
}

/// The user's agents: `reader` has a route of its own, `off` and the plain worker are turned off.
struct Agents {
    directory: Arc<SessionDirectory>,
    registry: Arc<AgentRegistry>,
}

#[async_trait]
impl SpawnWorld for Agents {
    async fn load_config(&self) -> Result<Obj, String> {
        Ok(Obj::new())
    }
    fn loaded_config(&self) -> Option<Obj> {
        None
    }
    async fn route_candidates(&self, _: &Obj, agent: &str) -> Result<Vec<Value>, String> {
        Ok((agent == "reader").then(|| json!({ "provider": "p", "model": "reads" })).into_iter().collect())
    }
    async fn caller_route(&self, _: &Obj, caller: &str) -> Result<Option<Value>, String> {
        Ok(self.directory.stored_header(&ThreadId::from(caller)).await.map(Value::Object))
    }
    async fn agent_defined(&self, agent: &str) -> Result<bool, String> {
        Ok(["worker", "reader", "off"].contains(&agent))
    }
    fn agent_disabled(&self, _: &Obj, agent: &str) -> bool {
        agent != "reader"
    }
    async fn agent_kind(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn is_contact_agent(&self, _: &str, _: Option<&str>) -> bool {
        false
    }
    async fn delegation(&self, _: &str) -> Delegation {
        Delegation::default()
    }
    async fn agent_permission(&self, _: &str) -> Result<Option<Value>, String> {
        Ok(None)
    }
    fn next_tag(&self, agent: &str, context: &SpawnContext) -> String {
        self.registry.next_tag(agent, &context.scope())
    }
    fn resolve_runtime_spec(&self, _: &Value, _: &str) -> Value {
        json!({})
    }
    fn route_window_meta(&self, _: &str, _: &str) -> Option<Value> {
        None
    }
    fn canonical_surface(&self) -> bool {
        true
    }
    fn can_create_child(&self) -> bool {
        true
    }
    fn prewarm_git_probes(&self, _: &str) -> BoxFuture<'static, ()> {
        std::future::ready(()).boxed()
    }
    async fn create_child(&self, spec: &Obj, _: &str, _: &str) -> Result<Created, String> {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let id = format!("sess_agent_{}", MADE.fetch_add(1, SeqCst));
        let mut header: Obj = ["owner", "agent", "agentTag", "parentSessionId", "ownerSessionId", "visibility", "cwd", "presetName", "ultracodeRun"]
            .into_iter()
            .filter_map(|key| spec.get(key).map(|value| (key.to_owned(), value.clone())))
            .collect();
        for key in ["provider", "model", "effort"] {
            header.insert(key.to_owned(), spec["preset"][key].clone());
        }
        self.directory.create_with_id(ThreadId::from(id.as_str()), header.clone(), json!({})).await.map_err(|error| format!("{error:?}"))?;
        header.insert("id".to_owned(), json!(id));
        Ok(Created { session: Value::Object(header), effective_cwd: None })
    }
    async fn ensure_provider(&self, _: &Obj, _: &str) -> Result<(), String> {
        unreachable!("the surface is canonical")
    }
    async fn prepare_session(&self, _: &Obj) -> Result<Created, String> {
        unreachable!("the surface is canonical")
    }
    fn write_statusline_route(&self, _: &str, _: &Value) {}
    fn bind_tag(&self, tag: &str, session: &Value, descriptor: &Obj) {
        self.registry.bind_tag_row(tag, session.as_object().expect("a session"), descriptor);
    }
    fn prewarm_transport(&self, _: &str, _: &Value) {}
    fn upsert_worker_row(&self, session: &Value, tag: &str, row: &Obj) {
        self.registry.upsert_worker_row(session.as_object().expect("a session"), tag, row);
    }
}

/// Passes every end on to the sessions, and keeps it.
struct Ends {
    directory: Arc<SessionDirectory>,
    told: Mutex<Vec<(String, String, String)>>,
    changed: Notify,
}

#[async_trait]
impl TaskNotifier for Ends {
    async fn finished(&self, owner: &ThreadId, surface: &str, task_id: &str, status: &str, text: String) -> bool {
        lock(&self.told).push((format!("{} {surface} {status}", owner.as_str()), task_id.to_owned(), text.clone()));
        self.changed.notify_waiters();
        self.directory.finished(owner, surface, task_id, status, text).await
    }
}

/// What an agent of the test does with its prompt.
type Act = Arc<dyn Fn(String, String) -> BoxFuture<'static, RunOutcome> + Send + Sync>;

struct Bench {
    world: World,
    runs: Runs,
    tool: UltracodeTool,
    ends: Arc<Ends>,
    /// (session, prompt) of each turn, the head's among them.
    turns: Arc<Mutex<Vec<(String, String)>>>,
}

fn says(text: &str) -> RunOutcome {
    RunOutcome::Completed(Box::new(TurnResult { content: text.to_owned(), iterations: 1, ..TurnResult::default() }))
}

fn acting(act: impl Fn(&str) -> RunOutcome + Send + Sync + 'static) -> Act {
    Arc::new(move |_, prompt| std::future::ready(act(&prompt)).boxed())
}

/// What the script asked for, without the paragraph every agent gets.
fn asked(prompt: &str) -> &str {
    prompt.strip_suffix(AGENT_NOTE).map_or(prompt, str::trim_end)
}

async fn bench(act: Act) -> Bench {
    bench_over(tempfile::tempdir().expect("a data folder"), act).await
}

/// Worktrees that are only noted down: an agent's stays when `changed` names its place among them.
struct Copies {
    changed: usize,
    bound: Mutex<Vec<(String, String)>>,
    /// The end of a run looks for worktrees: a test that holds this holds the end there.
    look: Arc<tokio::sync::Semaphore>,
}

#[async_trait]
impl IsolationPort for Copies {
    async fn create_worker(&self, cwd: &str, _: &str, _: &str, _: &CancellationToken) -> Result<IsolatedWorkerInfo, IsolationFailure> {
        static MADE: AtomicUsize = AtomicUsize::new(0);
        let worker_id = format!("copy-{}", MADE.fetch_add(1, SeqCst));
        Ok(IsolatedWorkerInfo {
            worktree_root: format!("/copies/{worker_id}"),
            effective_cwd: cwd.to_owned(),
            source_cwd: cwd.to_owned(),
            build_dir: String::new(),
            worker_session_id: None,
            cleanup_on_failure: true,
            setup_failures: Vec::new(),
            worker_id,
        })
    }
    async fn integrate(&self, _: &str, _: &str, _: Option<&str>, _: &CancellationToken) -> Result<IntegrateView, IsolationFailure> {
        unreachable!("the head brings changes in, not the run")
    }
    async fn worker_for_cwd(&self, _: &str, _: &str, _: &CancellationToken) -> Option<IsolatedWorkerInfo> {
        None
    }
    async fn worker_for_session(&self, session: &str, cancel: &CancellationToken) -> Option<IsolatedWorkerInfo> {
        let _look = self.look.acquire().await;
        let worker =
            lock(&self.bound).iter().enumerate().find(|(at, (_, bound))| *at == self.changed && bound == session).map(|(_, (worker, _))| worker.clone())?;
        let info = self.create_worker("/", "", "", cancel).await.ok()?;
        Some(IsolatedWorkerInfo { worktree_root: format!("/copies/{worker}"), ..info })
    }
    async fn bind_worker_session(&self, worker: &str, session: &str, _: &CancellationToken) -> Result<(), IsolationFailure> {
        lock(&self.bound).push((worker.to_owned(), session.to_owned()));
        Ok(())
    }
}

async fn bench_over(data: tempfile::TempDir, act: Act) -> Bench {
    bench_with(data, act, Arc::new(Copies::new(1)), None).await
}

impl Copies {
    fn new(changed: usize) -> Copies {
        Copies { changed, bound: Mutex::default(), look: Arc::new(tokio::sync::Semaphore::new(1)) }
    }
}

/// Run where a start reads the settings: its folder is there, and its row is not.
type AsItStarts = Arc<dyn Fn() + Send + Sync>;

async fn bench_with(data: tempfile::TempDir, act: Act, copies: Arc<Copies>, as_it_starts: Option<AsItStarts>) -> Bench {
    let world = world_with_reap(data, &[], Arc::new(Quiet), |store| store).await;
    let (directory, registry) = (world.directory.clone(), world.registry.clone());
    let turns: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
    let ran = turns.clone();
    world.rig.set_script(Arc::new(move |run| {
        let session = run.thread.as_str().to_owned();
        let prompt = match &run.input.prompt {
            PromptContent::Text(text) if !text.is_empty() => text.clone(),
            _ => run.input_body.to_string(),
        };
        lock(&ran).push((session.clone(), prompt.clone()));
        let done = if session == HEAD { std::future::ready(says("noted")).boxed() } else { act(session, prompt) };
        Box::pin(async move {
            run.port.input_durable().await.expect("input durable");
            tokio::select! {
                done = done => done,
                () = run.cancel.cancelled() => RunOutcome::Interrupted,
            }
        })
    }));
    let cwd = world.data.path().to_string_lossy().into_owned();
    if directory.handle(&ThreadId::from(HEAD)).is_none() {
        let head = json!({ "provider": "p", "model": "head-model", "effort": "high", "cwd": cwd, "ultracode": true, "sessionMode": "coding" });
        let _ = directory.create_with_id(ThreadId::from(HEAD), head.as_object().cloned().expect("a header"), json!({})).await;
    }
    let tokens = mixdog_rt::testing::tokens();
    let clock = Arc::new(Now);
    let threads: Arc<dyn ThreadState> = Arc::new(SessionThreads::new(directory.clone()));
    let provenance = WorkProvenanceStore::in_memory();
    let session_turns = Arc::new(SessionTurns::new(directory.clone(), Arc::new(Quiet)).with_provenance(provenance.clone()));
    let quiet = Arc::new(Quiet);
    let parts = AgentParts {
        board: JobBoard::new(clock.clone(), None, None),
        clock: clock.clone(),
        registry: registry.clone(),
        sessions: Arc::new(AgentSessions::new(
            directory.clone(),
            threads.clone(),
            registry.clone(),
            quiet.clone(),
            clock.clone(),
            quiet.clone(),
            Arc::new(mixdog_tools::fs::ReadState::new(None)),
        )),
        turn_sessions: session_turns,
        turns: Arc::new(WorkerTurns::new(directory.clone(), registry.clone(), registry.clone(), clock.clone(), Arc::new(|| {}))),
        reviews: quiet.clone(),
        events: quiet.clone(),
        inbox: quiet.clone(),
        owner_notify: quiet.clone(),
        admission: Arc::new(ResourceAdmission::new(Slots::from_env(16, &|_| None), clock.clone())),
        starts: quiet.clone(),
        workers: quiet.clone(),
        status_changed: Arc::new(|| {}),
        spawn_world: Arc::new(Agents { directory: directory.clone(), registry: registry.clone() }),
        spawn_admission: quiet.clone(),
        send_world: Arc::new(AgentSendWorld {
            sessions: registry.clone(),
            live: directory.clone(),
            runtime: directory.clone(),
            blob_sizes: Arc::new(Sizes(Vec::new())),
            clock: clock.clone(),
            config: quiet.clone(),
            bots: Arc::new(NoBots),
            routes: Arc::new(Routes::default()),
            queue: Arc::new(Queue { accept: true, ended: true, submitted: Mutex::default(), sizes: Mutex::default() }),
            records: directory.clone(),
            runs: Arc::new(NoRuns),
            headers: Arc::new(ThreadHeaders(Arc::new(SessionThreads::new(directory.clone())))),
        }),
        terminal_trace: registry.clone(),
        env: Arc::new(FileEnvironment::new(Arc::new(MockFileService::default()), tokens.interactive_io, cwd.clone(), Arc::default())),
        catalog: None,
        scopes: directory.clone(),
        errors: Arc::new(PlainErrorText),
        default_cwd: cwd.clone(),
        mcp_scope_id: None,
        isolation: Some(copies),
        copies: Default::default(),
        run: None,
    };
    // The head's own agent tool stands beside the run's, as in the daemon.
    drop(assemble(parts.clone()));
    let ends = Arc::new(Ends { directory: directory.clone(), told: Mutex::default(), changed: Notify::new() });
    let (board, agents) = (JobBoard::of_runs(clock.clone(), Some(ends.clone()), None), JobBoard::of_run_agents(clock.clone()));
    board.set_provenance(provenance.clone());
    agents.set_provenance(provenance);
    let runs = Runs::new(RunsParts {
        engine: Engine::on_threads(),
        root: world.data.path().join("ultracode"),
        board,
        agents,
        parts,
        settings: Arc::new(move || {
            as_it_starts.iter().for_each(|act| act());
            Ultracode::read(&Value::Null)
        }),
        directory,
        threads,
        clock,
        reads: tokens.interactive_io,
        writes: tokens.durability_io,
    });
    let late = Arc::new(LateRuns::default());
    assert!(late.bind(runs.clone()).is_ok());
    Bench { world, runs, tool: UltracodeTool::new(Arc::new(RunPort(late))), ends, turns }
}

impl Bench {
    async fn call(&self, args: Value) -> Result<(String, Value), String> {
        let tokens = mixdog_rt::testing::tokens();
        let ctx = ToolContext {
            call_id: ToolCallId::from("call-1"),
            thread_id: ThreadId::from(HEAD),
            turn_id: TurnId::from("turn-1".to_owned()),
            tool: "ultracode".into(),
            cwd: AbsPath::new(self.world.data.path()).expect("absolute"),
            surface: SurfaceKind::Lead,
            cancel: CancellationToken::new(),
            deadline: None,
            progress: Arc::new(MockProgress::default()),
            io: ToolIo { interactive: tokens.interactive_io, durability: tokens.durability_io, maintenance: tokens.maintenance_io },
            approvals: Arc::new(MockApprovalGate::default()),
            files: Arc::new(MockFileService::default()),
            processes: Arc::new(MockProcessManager::default()),
            options: Default::default(),
            review: None,
        };
        let output = self.tool.call(&ctx, args).await.map_err(|error| error.message_for_model)?;
        let Some(ToolPart::Text(text)) = output.parts.first() else { panic!("text") };
        Ok((text.clone(), output.meta.expect("the run's id")))
    }

    /// Starts `body` as a script and gives the run's id.
    async fn run(&self, body: &str) -> String {
        self.run_with(json!({ "script": script(body) })).await
    }

    async fn run_with(&self, mut args: Value) -> String {
        args["action"] = json!("run");
        let (_, meta) = self.call(args).await.expect("started");
        assert_eq!(meta["code"], "ultracode");
        meta["runId"].as_str().expect("the id").to_owned()
    }

    /// The end the head was told of the run.
    async fn end_of(&self, id: &str) -> (String, String) {
        loop {
            let changed = self.ends.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if let Some((how, _, text)) = lock(&self.ends.told).iter().find(|(_, task, _)| task == id) {
                return (how.clone(), text.clone());
            }
            mixdog_rt::time::timeout(Duration::from_secs(20), changed).await.expect("the run ends");
        }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.world.data.path().join("ultracode").join(id)
    }

    async fn record(&self, id: &str) -> Record {
        self.runs.read(id).await.expect("read").expect("the run")
    }

    fn file(&self, id: &str, name: &str) -> String {
        crate::run_host::fixture_fs::read_to_string(&self.world.data.path().join("ultracode").join(id).join(name)).expect("the file")
    }

    fn asked(&self) -> Vec<String> {
        lock(&self.turns).iter().filter(|(session, _)| session != HEAD).map(|(_, prompt)| asked(prompt).to_owned()).collect()
    }
}

async fn until(reached: impl Fn() -> bool) {
    let waited = async {
        while !reached() {
            mixdog_rt::time::sleep(Duration::from_millis(5)).await;
        }
    };
    mixdog_rt::time::timeout(Duration::from_secs(20), waited).await.expect("it comes to that");
}

fn script(body: &str) -> String {
    format!("export const meta = {{ name: 'check', description: 'Checks it', phases: [{{ title: 'Read' }}] }}\n{body}")
}

/// The whole way: the call answers at once, each agent is a session of the head's on its route and is told that its answer is data,
/// its end is told to nobody, and the head gets one message, which wakes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_script_conducts_real_sub_agents_and_its_result_reaches_the_head() {
    let bench = bench(acting(|prompt| says(&format!("<{}>", asked(prompt))))).await;
    let body = "phase('Read')\nconst read = await parallel(args.map((file) => () => agent('read ' + file, { label: file })))\n\
                log(`${read.length} read`)\nreturn { read, judged: await agent('judge', { agentType: 'reader', phase: 'Judge' }) }";
    let (text, meta) = bench.call(json!({ "action": "run", "script": script(body), "args": ["a", "b"] })).await.expect("started");
    let id = meta["runId"].as_str().expect("the id").to_owned();
    assert!(text.starts_with(&format!("Started run {id} (\"check\"). Its result reaches you as a message when the run ends.")), "{text}");

    let (how, text) = bench.end_of(&id).await;
    assert_eq!(how, "sess_head ultracode completed");
    let result = r#"{"read":["<read a>","<read b>"],"judged":"<judge>"}"#;
    assert!(text.contains("Ultracode run \"check\" completed") && text.contains(result) && text.contains("Agents: 3 done."), "{text}");

    let record = bench.record(&id).await;
    assert_eq!((record.state, record.log.as_slice()), (State::Done, &["2 read".to_owned()][..]));
    let view = json!(record.view());
    assert_eq!(view["phases"][0]["title"], "Read");
    assert_eq!(view["phases"][0]["agents"][1]["label"], "b");
    assert_eq!((&view["phases"][1]["title"], &view["phases"][1]["agents"][0]["model"]), (&json!("Judge"), &json!("reads")));
    assert_eq!(view["agents"], json!({ "queued": 0, "running": 0, "done": 3, "failed": 0, "kept": 0 }));
    assert_eq!(view["result"], result);

    let sessions: HashSet<String> = record.agents.iter().filter_map(|agent| agent.session_id.clone()).collect();
    assert_eq!(sessions.len(), 3);
    for session in &sessions {
        let header = bench.runs.0.parts.threads.header(&ThreadId::from(session.as_str())).await.expect("its session");
        assert_eq!(header["ownerSessionId"], HEAD);
        assert_eq!(header["ultracodeRun"], id, "a client leads from it back to the run");
        assert!(header["ownerClosedAt"].is_number(), "closed: {header:?}");
        assert!(bench.runs.0.parts.parts.sessions.is_hidden(session).await, "and out of the lists");
        let route = if header["agent"] == "reader" { "reads" } else { "head-model" };
        assert_eq!(header["model"], route);
    }
    let turns = lock(&bench.turns).clone();
    assert!(turns.iter().filter(|(session, _)| session != HEAD).all(|(_, prompt)| prompt.ends_with(AGENT_NOTE)), "{turns:?}");
    until(|| lock(&bench.turns).iter().any(|(session, input)| session == HEAD && input.contains("Ultracode run"))).await;
    assert_eq!(lock(&bench.ends.told).len(), 1, "nobody is told of an agent");

    assert!(bench.file(&id, "script.js").contains("phase('Read')"));
    assert_eq!(serde_json::from_str::<Value>(&bench.file(&id, "result.json")).expect("JSON").to_string(), result);
    assert_eq!(bench.file(&id, "journal.jsonl").lines().count(), 3);
    assert_eq!(serde_json::from_str::<Record>(&bench.file(&id, "run.json")).expect("the record"), record);
}

const STRICT: &str = "{ type: 'object', required: ['n'], properties: { n: { type: 'integer' } } }";

/// An answer that does not fit its schema goes back to the session it came from.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_answer_is_corrected_in_the_same_session() {
    let bench = bench(acting(|prompt| says(if prompt.contains("count") { "three" } else { r#"{ "n": 3 }"# }))).await;
    let id = bench.run(&format!("return agent('count', {{ schema: {STRICT} }})")).await;
    let (how, text) = bench.end_of(&id).await;
    assert!(how.ends_with("completed") && text.contains(r#"{"n":3}"#), "{how} {text}");
    let sessions: Vec<String> = lock(&bench.turns).iter().filter(|(session, _)| session != HEAD).map(|(session, _)| session.clone()).collect();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0], sessions[1]);
}

/// The head is told where changes wait that no agent brought in, and how to bring them in.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_worktrees_that_hold_changes_are_named_at_the_end() {
    let bench = bench(acting(|_| says("ok"))).await;
    let id = bench.run("for (const one of ['a', 'b']) await agent(one, { isolation: 'worktree' })\nreturn await agent('c')").await;
    let (_, text) = bench.end_of(&id).await;
    let record = bench.record(&id).await;
    assert_eq!(record.agents.iter().map(|agent| agent.worktree.is_some()).collect::<Vec<_>>(), [false, true, false]);
    let second = &record.agents[1];
    let line = format!("- b: sessionId {}, {}", second.session_id.as_deref().expect("a session"), second.worktree.as_deref().expect("a worktree"));
    assert!(text.contains("Changes wait in worktrees of their own.") && text.contains(&line), "{text}");
}

/// A call for something there is none of throws a sentence; one that starts and fails is `null`, and its cause is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_that_cannot_start_throws_and_an_agent_that_fails_is_null() {
    let failed = |message: &str| RunOutcome::Failed(TurnError { message: message.to_owned(), data: json!({}), provider_error: None });
    let bench = bench(acting(move |_| failed("the disk is full"))).await;
    let body = "const why = async (opts) => { try { return await agent('x', opts) } catch (error) { return error.message } }\n\
                return [await why({ agentType: 'nobody' }), await why({ agentType: 'off' }), await why({ agentType: 'worker' }), \
                await why({ provider: 'q', model: '!' }), await why({ label: 'plain' })]";
    let (_, text) = {
        let id = bench.run(body).await;
        bench.end_of(&id).await
    };
    let wanted = r#"["there is no agent \"nobody\"","the agent \"off\" is turned off","the agent \"worker\" is turned off","model \"!\" for provider \"q\" not found",null]"#;
    assert!(text.contains(wanted), "{text}");
    assert!(text.contains("The first failures:") && text.contains("- plain: the disk is full"), "{text}");
    assert_eq!(bench.asked(), ["x"], "only the last call started an agent");
}

/// An account that refuses three agents in a row refuses the others too: the run ends with that reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn three_refusals_of_the_account_in_a_row_end_the_run() {
    let refused = || {
        let detail = json!({ "provider": "p", "status": 429, "kind": "quota_exhausted" });
        let provider_error = serde_json::from_value(detail).expect("the detail of a provider's error");
        RunOutcome::Failed(TurnError { message: "usage limit reached".to_owned(), data: json!({}), provider_error })
    };
    let bench = bench(acting(move |prompt| if asked(prompt) == "fine" { says("ok") } else { refused() })).await;
    let id = bench.run("for (const one of ['a', 'b', 'fine', 'c', 'd', 'e', 'f', 'g']) await agent(one)\nreturn 'all'").await;
    let (how, text) = bench.end_of(&id).await;
    assert_eq!(how, "sess_head ultracode failed");
    assert!(
        text.contains("3 agents in a row failed for a reason of the provider&apos;s account")
            || text.contains("3 agents in a row failed for a reason of the provider's account"),
        "{text}"
    );
    assert!(text.contains(&format!("run it again with `run_id: \"{id}\"`")), "{text}");
    assert_eq!(bench.asked(), ["a", "b", "fine", "c", "d", "e"]);
    assert_eq!(bench.record(&id).await.state, State::Failed);
}

/// An agent that answers `quick` at once and works on everything else until it is stopped.
fn stuck() -> Act {
    Arc::new(|_, prompt| if asked(&prompt) == "quick" { std::future::ready(says("done")).boxed() } else { std::future::pending().boxed() })
}

impl Bench {
    async fn until_asked(&self, prompt: &str) {
        until(|| self.asked().iter().any(|asked| asked == prompt)).await;
    }
}

/// The head's `stop` ends the agents and answers for itself, so no message comes. Started again, the run keeps what was answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_run_is_started_again_from_its_answers() {
    let first = bench(stuck()).await;
    let body = "return [await agent('quick'), await agent(args)]";
    let id = first.run_with(json!({ "script": script(body), "args": "slow", "budget": 900 })).await;
    first.until_asked("slow").await;
    let (text, _) = first.call(json!({ "action": "status", "run_id": id })).await.expect("status");
    assert!(text.contains("\"check\": running.") && text.contains("- (no phase): 1 done, 1 running") && text.contains("of 900"), "{text}");
    let again = first.call(json!({ "action": "run", "run_id": id })).await.expect_err("it goes on");
    assert!(again.contains("still goes on"), "{again}");

    let (text, _) = first.call(json!({ "action": "stop", "run_id": id })).await.expect("stopped");
    assert!(text.contains("stopped.") && text.contains("1 done, 1 stopped"), "{text}");
    assert!(lock(&first.ends.told).is_empty(), "the call has said it");
    let slow = first.record(&id).await.agents[1].session_id.clone().expect("its session");
    let handle = first.world.directory.handle(&ThreadId::from(slow.as_str()));
    assert!(handle.is_none_or(|handle| !handle.controller_live()), "its turn is stopped");

    // Another process: the runs are on the disk, and this one's agents answer all.
    let second = bench_over(first.world.data, acting(|prompt| says(&format!("<{}>", asked(prompt))))).await;
    // The clock of the test stands still, so the first id would be the same.
    second.runs.0.parts.board.new_task_id();
    let next = second.run_with(json!({ "run_id": id })).await;
    let (_, text) = second.end_of(&next).await;
    assert!(text.contains(r#"["done","<slow>"]"#) && text.contains("Agents: 1 done, 1 kept from the earlier run."), "{text}");
    assert_eq!(second.asked(), ["slow"], "the first answer is the earlier run's");
    let record = second.record(&next).await;
    assert_eq!((record.again_from.as_deref(), record.budget, &record.args), (Some(id.as_str()), Some(900), &json!("slow")));
}

/// What a run took over from the one before it is the next one's too, whatever became of it, and its answers are there to be read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_failed_early_is_as_good_a_start_as_the_one_before_it() {
    let bench = bench(acting(|prompt| says(&format!("<{}>", asked(prompt))))).await;
    let four = "const all = []\nfor (const n of ['a', 'b', 'c', 'd']) all.push(await agent(n))\nreturn all";
    let first = bench.run(four).await;
    bench.end_of(&first).await;
    let broken = script(&four.replace("all.push(", "if (n === 'b') throw new Error('no'); else all.push("));
    let second = bench.run_with(json!({ "run_id": first, "script": broken })).await;
    let (how, text) = bench.end_of(&second).await;
    assert!(how.ends_with("failed") && text.contains(&format!("run it again with `run_id: \"{second}\"`")), "{how} {text}");
    let third = bench.run_with(json!({ "run_id": second, "script": script(four) })).await;
    let (_, text) = bench.end_of(&third).await;
    assert!(text.contains("Agents: 4 kept from the earlier run."), "{text}");
    assert_eq!(bench.asked().len(), 4, "only the first run asked anybody");
    let kept = |record: &Record| record.agents.iter().map(|agent| agent.session_id.clone().expect("the session that answered")).collect::<Vec<_>>();
    assert_eq!(kept(&bench.record(&third).await), kept(&bench.record(&first).await));
}

/// Worktrees outlive the process that made them. Whoever reads a run that was going when its core ended is told of them, and so is
/// the head that starts it again, at once and at the end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_whose_core_ended_names_the_worktrees_that_wait() {
    let copies = Arc::new(Copies::new(0));
    let first = bench_with(tempfile::tempdir().expect("a data folder"), stuck(), copies.clone(), None).await;
    let id = first.run("await agent('quick', { isolation: 'worktree', label: 'editor' })\nreturn await agent('slow')").await;
    first.until_asked("slow").await;
    let session = first.record(&id).await.agents[0].session_id.clone().expect("its session");
    // What a core that is killed leaves: the record as it was last written, before it knew the agent's session.
    until(|| first.path(&id).join("journal.jsonl").exists() && !first.file(&id, "journal.jsonl").is_empty()).await;
    let mut left: Value = serde_json::from_str(&first.file(&id, "run.json")).expect("the record");
    // The file may be from before the first agent was asked.
    left["agents"] = json!([
        { "index": 0, "label": "editor", "phase": "", "state": "running", "isolated": true },
        { "index": 1, "label": "slow", "phase": "", "state": "running" },
    ]);
    first.runs.stop(&id, false).await;
    mixdog_fsio::write(&mixdog_fsio::Unlaned, &first.path(&id).join("run.json"), left.to_string().as_bytes()).expect("written");
    // The end of this process's own run brought its worktree's line into no message.
    assert!(lock(&first.ends.told).is_empty());

    let second = bench_with(first.world.data, acting(|_| says("ok")), copies, None).await;
    second.runs.0.parts.board.new_task_id();
    let worktree = format!("- editor: sessionId {session}, /copies/");
    let (text, _) = second.call(json!({ "action": "status", "run_id": id })).await.expect("status");
    assert!(text.contains("stopped.") && text.contains("Coy ended while the run was going.") && text.contains("1 done, 1 stopped"), "{text}");
    assert!(text.contains(&worktree), "{text}");
    let kept: Record = serde_json::from_str(&second.file(&id, "run.json")).expect("the record");
    assert_eq!(kept, second.record(&id).await, "it is settled once");

    let (text, meta) = second.call(json!({ "action": "run", "run_id": id })).await.expect("started");
    assert!(text.contains("Of the run before: Changes wait in worktrees of their own.") && text.contains(&worktree), "{text}");
    let (_, text) = second.end_of(meta["runId"].as_str().expect("the id")).await;
    assert!(text.contains("1 kept from the earlier run") && text.contains(&worktree), "{text}");
}

/// A stop that comes while the end of a run still waits for something: the head hears what the run had, not only that it was
/// cancelled, and the record says that somebody stopped it. An undo comes to the same: a run it stopped never reads `done`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_at_the_last_moment_is_told_with_what_the_run_had() {
    let (copies, open) = (Arc::new(Copies::new(0)), Arc::new(Notify::new()));
    let gate = open.clone();
    let act: Act = Arc::new(move |_, prompt| {
        let gate = gate.clone();
        Box::pin(async move {
            if asked(&prompt) == "slow" {
                std::future::pending().await
            } else {
                gate.notified().await
            }
            says("ok")
        })
    });
    let bench = bench_with(tempfile::tempdir().expect("a data folder"), act, copies.clone(), None).await;
    let id = bench.run("agent('slow', { isolation: 'worktree' })\nawait agent('a')\nreturn { found: 'the precious result' }").await;
    bench.until_asked("slow").await;
    bench.until_asked("a").await;
    // The end of the agent that the script lets go looks for its worktree.
    let held = copies.look.clone().acquire_owned().await.expect("the end waits");
    open.notify_one();
    until(|| lock(&bench.runs.0.live).get(&id).is_some_and(|live| live.with_quietly(|record| record.count(AgentState::Done) == 1))).await;
    mixdog_rt::time::sleep(Duration::from_millis(100)).await;
    let (runs, stopped) = (bench.runs.clone(), id.clone());
    let stop = tokio::spawn(async move { runs.stop(&stopped, true).await });
    until(|| bench.runs.0.parts.board.get(&id, &Scope::default()).is_some_and(|row| row.status == "cancelled")).await;
    drop(held);
    stop.await.expect("stopped");
    let (how, text) = bench.end_of(&id).await;
    assert!(how.ends_with("cancelled") && text.contains("the precious result") && text.contains("1 done, 1 stopped"), "{how} {text}");
    let record = bench.record(&id).await;
    assert_eq!((record.state, record.result.as_deref()), (State::Stopped, Some(r#"{"found":"the precious result"}"#)));
    // The report of a cancelled row waits for longer than the end of a run can take.
    let end = host::STOPPING + LOOKING + Duration::from_secs(10);
    assert!(mixdog_agent::agent_tool::board::JobKind::Run.cancel_grace() > end);
}

/// Between its folder and its row a run is there already: a stop finds it, and it asks nobody.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stop_while_a_run_begins_ends_it() {
    let late: Arc<OnceLock<Runs>> = Arc::default();
    let begins = late.clone();
    let as_it_starts: AsItStarts = Arc::new(move || {
        let runs = begins.get().expect("the runs");
        let live = runs.live_of(HEAD);
        assert_eq!(live.len(), 1, "it is among the live ones");
        assert!(runs.0.parts.board.get(&live[0].0, &Scope::default()).is_none(), "and has no row yet");
        runs.cancel(&live[0].0, &live[0].1, STOPPED, true);
    });
    let bench = bench_with(tempfile::tempdir().expect("a data folder"), stuck(), Arc::new(Copies::new(0)), Some(as_it_starts)).await;
    assert!(late.set(bench.runs.clone()).is_ok());
    let id = bench.run("return agent('slow')").await;
    let (how, _) = bench.end_of(&id).await;
    assert!(how.ends_with("cancelled"), "{how}");
    until(|| lock(&bench.runs.0.live).is_empty()).await;
    assert_eq!(bench.record(&id).await.state, State::Stopped);
    assert!(bench.asked().is_empty());
}

/// A deletion waits for every run of the session, whoever stopped it before, and nothing of them comes back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deleted_session_leaves_no_folder_of_a_run() {
    let copies = Arc::new(Copies::new(0));
    let bench = bench_with(tempfile::tempdir().expect("a data folder"), stuck(), copies.clone(), None).await;
    let id = bench.run("return agent('slow', { isolation: 'worktree' })").await;
    bench.until_asked("slow").await;
    let held = copies.look.clone().acquire_owned().await.expect("the end waits");
    // The close of the session comes first, and cancels the row.
    bench.runs.0.parts.board.cancel(&id, "closed", CancelNotice::Never);
    bench.runs.forget(HEAD);
    mixdog_rt::time::sleep(Duration::from_millis(100)).await;
    assert!(bench.path(&id).exists(), "the run still writes there");
    drop(held);
    until(|| !bench.path(&id).exists()).await;
    until(|| lock(&bench.runs.0.live).is_empty()).await;
    assert!(!bench.path(&id).exists() && bench.runs.list(&ThreadId::from(HEAD)).await.expect("list").is_empty());
}

/// The head is given the whole result whenever it asks, as far as a message goes, and is told where it was cut.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_result_is_whole_in_the_status_too() {
    let bench = bench(acting(|_| says("ok"))).await;
    for (words, cut) in [(3_000, false), (20_000, true)] {
        let id = bench.run(&format!("return Array.from({{ length: {words} }}, (_, at) => `word ${{at}}`)")).await;
        let (_, told) = bench.end_of(&id).await;
        let (text, _) = bench.call(json!({ "action": "status", "run_id": id })).await.expect("status");
        for text in [&told, &text] {
            assert_eq!((text.contains(&format!("\"word {}\"]", words - 1)), text.contains("[cut here: the whole result is in ")), (!cut, cut));
            assert!(text.contains("word 2999"));
        }
    }
}

/// Every telling has the last lines in it, so a line of a megabyte would go to each client four times a second.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_line_of_the_log_is_only_so_long() {
    let bench = bench(acting(|_| says("ok"))).await;
    let id = bench.run("log('x'.repeat(900_000)); await agent('a', { label: 'l'.repeat(5_000), phase: 'p'.repeat(5_000) })").await;
    bench.end_of(&id).await;
    let record = bench.record(&id).await;
    assert_eq!(record.log[0], format!("{} [cut here: 900000 characters]", "x".repeat(20_000)));
    let view = record.view();
    assert_eq!(view.log[0].len(), 2_000 + " [cut here: 20032 characters]".len());
    let agent = &view.phases[1].agents[0];
    assert_eq!((view.phases[1].title.len(), agent.label.len()), (200, 200));
}

/// The folders are read once to know whose they are. Of a session's runs the newest 200 are kept, and other sessions' are not
/// counted with them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_oldest_runs_of_a_session_go_when_a_new_one_starts() {
    let data = tempfile::tempdir().expect("a data folder");
    let meta = Script::read(&Engine::on_threads(), &script("return 1")).await.expect("a script").meta().clone();
    let put = |id: &str, thread: &str, at: i64| {
        let folder = data.path().join("ultracode").join(id);
        mixdog_fsio::create_dir_all(&mixdog_fsio::Unlaned, &folder).expect("a folder");
        let mut record = Record::new(id, thread, &meta, at);
        record.end(State::Done, at);
        mixdog_fsio::write(&mixdog_fsio::Unlaned, &folder.join("run.json"), json!(record).to_string().as_bytes()).expect("written");
    };
    for at in 0..203 {
        put(&format!("ultra_old{at}_1"), HEAD, 1_000 - at);
    }
    put("ultra_other_1", "sess_other", 1);
    let bench = bench_over(data, acting(|_| says("ok"))).await;
    let head = ThreadId::from(HEAD);
    let listed = bench.runs.list(&head).await.expect("list");
    assert_eq!((listed.len(), listed[0].id.as_str(), listed[202].id.as_str()), (203, "ultra_old202_1", "ultra_old0_1"), "oldest first");
    let id = bench.run("return 1").await;
    bench.end_of(&id).await;
    let listed = bench.runs.list(&head).await.expect("list");
    assert_eq!((listed.len(), listed[0].id.as_str(), listed[199].id.as_str()), (200, "ultra_old198_1", id.as_str()));
    assert!(!bench.path("ultra_old199_1").exists() && bench.path("ultra_old198_1").exists() && bench.path("ultra_other_1").exists());
}

/// A run is background work: the stop of the head's turn leaves it, the end of the session does not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_turn_leaves_the_run_and_a_session_put_away_ends_it() {
    let bench = bench(stuck()).await;
    let id = bench.run("return agent('slow')").await;
    bench.until_asked("slow").await;
    let head = bench.world.directory.handle(&ThreadId::from(HEAD)).expect("the head");
    let stop = CoreRequest {
        method: Method("turn/interrupt"),
        params: json!({ "threadId": HEAD, "opId": "op-stop" }),
        op: Some(OpId::from("op-stop")),
        ctx: CallContext::internal("test"),
    };
    let _ = head.request(stop).await;
    assert_eq!(bench.record(&id).await.state, State::Running);
    let board = &bench.runs.0.parts.board;
    assert!(board.has_running(HEAD), "the session is not idle");
    assert_eq!(mixdog_tools::exec::AgentTasks::list(board, &ThreadId::from(HEAD)).len(), 1, "`task` lists the run and not its agents");

    struct Moved(Mutex<Vec<bool>>);
    #[async_trait]
    impl ArchivedWorktrees for Moved {
        async fn set_archived(&self, _: &[String], archived: bool) -> Result<(), String> {
            lock(&self.0).push(archived);
            Ok(())
        }
    }
    let worktrees = Arc::new(Moved(Mutex::default()));
    let archive = ArchivedRuns { runs: bench.runs.clone(), worktrees: worktrees.clone() };
    archive.set_archived(&[HEAD.to_owned()], false).await.expect("restored");
    assert!(board.has_running(HEAD), "a restore ends nothing");
    archive.set_archived(&[HEAD.to_owned()], true).await.expect("archived");
    assert_eq!(*lock(&worktrees.0), [false, true]);
    let _ = board.wait_settled(&id).await;
    assert_eq!(bench.record(&id).await.state, State::Stopped);
    assert!(lock(&bench.ends.told).is_empty(), "a session put away is told nothing");

    let folder = bench.world.data.path().join("ultracode").join(&id);
    assert!(folder.exists());
    bench.runs.forget(HEAD);
    until(|| !folder.exists()).await;
}

/// What the session keeps secret is in no file of a run and in no message.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_secret_of_the_session_is_in_nothing_a_run_leaves() {
    const CODE: &str = "482913";
    let bench = bench(acting(|_| says("it was 482913"))).await;
    let fill = json!({ "name": "browser", "arguments": { "action": "fill", "input": { "sensitive": true, "text": CODE } } });
    assert!(bench.world.rig.sensitive.remember(HEAD, &[fill]));
    let body = format!("log('code ' + args.code)\nreturn [await agent('type {CODE}'), args]");
    let id = bench.run_with(json!({ "script": script(&body), "args": { "code": CODE } })).await;
    let (_, text) = bench.end_of(&id).await;
    assert!(text.contains("redacted") && !text.contains(CODE), "{text}");
    for file in ["script.js", "run.json", "result.json", "journal.jsonl"] {
        let kept = bench.file(&id, file);
        assert!(!kept.contains(CODE), "{file}: {kept}");
    }
}

/// What a client sees: the runs of a session and one of them whole, each change while it goes on, and at last how it ended. A
/// person's stop is told to the head.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_client_lists_reads_follows_and_stops_a_run() {
    let bench = bench(stuck()).await;
    let service = UltracodeService(bench.runs.clone());
    let ask = async |method: &'static str, params: Value| {
        let request = CoreRequest { method: Method(method), params, op: None, ctx: CallContext::internal("test") };
        match service.call(request).await {
            Ok(Reply::Value(value)) => Ok(value),
            Ok(_) => panic!("a value"),
            Err(error) => Err(error),
        }
    };
    let heard = || -> Vec<Value> {
        let frames = bench.world.rig.feeds.frames(HEAD);
        frames.into_iter().filter(|(_, method, _)| method == "ultracode/run/updated").map(|(_, _, params)| params).collect()
    };
    assert_eq!(ask("ultracode/list", json!({ "threadId": HEAD })).await.expect("list"), json!({ "runs": [] }));
    let id = bench.run("log('begun')\nreturn agent('slow', { phase: 'Read' })").await;
    bench.until_asked("slow").await;
    until(|| heard().last().is_some_and(|told| told["run"]["phases"][0]["agents"][0]["sessionId"].is_string())).await;
    assert_eq!(heard()[0]["threadId"], HEAD);

    let listed = ask("ultracode/list", json!({ "threadId": HEAD })).await.expect("list");
    assert_eq!((&listed["runs"][0]["id"], &listed["runs"][0]["state"]), (&json!(id), &json!("running")));
    let read = ask("ultracode/read", json!({ "runId": id })).await.expect("read");
    assert!(read["script"].as_str().is_some_and(|script| script.contains("agent('slow'")), "{read}");
    assert_eq!((&read["threadId"], &read["log"]), (&json!(HEAD), &json!(["begun"])));
    assert!(ask("ultracode/read", json!({ "runId": "ultra_gone" })).await.is_err());

    let stopped = ask("ultracode/stop", json!({ "opId": "0190f3c2-7a31-7c00-8000-000000000001", "runId": id })).await.expect("stop");
    assert_eq!((&stopped["state"], &stopped["agents"]["failed"]), (&json!("stopped"), &json!(1)));
    let (how, text) = bench.end_of(&id).await;
    assert!(how.ends_with("cancelled") && text.contains("Agents: 1 stopped."), "{how} {text}");
    until(|| heard().last().is_some_and(|told| told["run"] == stopped)).await;
}

/// A run that logs without a pause is told a few times a second, and its last state always.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_run_is_told_four_times_a_second_at_most() {
    let bench = bench(acting(|_| says("ok"))).await;
    let began = std::time::Instant::now();
    let id = bench.run("for (let i = 0; i < 40; i++) { log('line ' + i); if (i % 10 == 0) await agent('x' + i) }").await;
    bench.end_of(&id).await;
    let quarters = began.elapsed().as_millis() / 250 + 1;
    let told = || -> Vec<Value> {
        let frames = bench.world.rig.feeds.frames(HEAD);
        frames.into_iter().filter(|(_, method, _)| method == "ultracode/run/updated").map(|(_, _, params)| params["run"].clone()).collect()
    };
    until(|| told().last().is_some_and(|run| run["state"] == "done" && run["log"][39] == "line 39")).await;
    assert!(told().len() as u128 <= quarters + 1, "{} in {quarters} quarters of a second", told().len());
}

/// A run belongs to the session that started it, and an id is never a path.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wrong_script_or_a_foreign_run_starts_and_shows_nothing() {
    let bench = bench(stuck()).await;
    for (args, why) in [
        (json!({ "action": "run", "script": "return 1" }), "meta"),
        (json!({ "action": "run", "script": script("return (") }), "line"),
        (json!({ "action": "run", "run_id": "../../secret" }), "this session has no run"),
        (json!({ "action": "status", "run_id": "ultra_gone" }), "this session has no run"),
    ] {
        let error = bench.call(args).await.expect_err("refused");
        assert!(error.starts_with("ultracode: ") && error.contains(why), "{error}");
    }
    assert!(!bench.world.data.path().join("ultracode").exists(), "nothing has started");
    let id = bench.run("return 1").await;
    bench.end_of(&id).await;
    assert!(bench.runs.read_of(&ThreadId::from("sess_other"), &id).await.is_err());
}
