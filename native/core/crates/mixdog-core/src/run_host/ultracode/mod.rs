//! The runs of ultracode (ADR 0022): a script of the head's goes on in the background, and the agents it asks for are
//! sub-agent sessions of the head's.
//!
//! The engine (`mixdog-ultracode`) runs the script and asks a [`host::RunHost`] for its agents. Beside that a run is a folder
//! (`files.rs`), a [`Record`] of how it stands, and a row of a job table of its own kind, by which `task`, the head's turn loop,
//! an undo and the end of the session know it as they know other background work. The head has it as a tool (`tool.rs`).

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_agent::agent_tool::AgentParts;
use mixdog_agent::agent_tool::board::CancelAll;
use mixdog_agent::agent_tool::board::CancelNotice;
use mixdog_agent::agent_tool::board::Completion;
use mixdog_agent::agent_tool::board::JobBoard;
use mixdog_agent::agent_tool::board::JobOwner;
use mixdog_agent::agent_tool::board::NewJob;
use mixdog_agent::agent_tool::flow::seams::shown_route;
use mixdog_agent::agent_tool::run_agents::RunAgents;
use mixdog_agent::agent_tool::scope::Caller;
use mixdog_agent::agent_tool::scope::Scope;
use mixdog_core_api::CoreError;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_api::work_provenance::LaunchProvenance;
use mixdog_core_api::work_provenance::WorkKind;
use mixdog_core_api::work_provenance::WorkLease;
use mixdog_core_api::work_provenance::WorkState;
use mixdog_core_base::support::on_lane;
use mixdog_core_base::support::on_lane_wait;
use mixdog_core_config::config::ultracode::Ultracode;
use mixdog_core_ports::ports::threads::Section;
use mixdog_core_ports::ports::threads::ThreadState;
use mixdog_core_session::session::Clock;
use mixdog_core_session::session::SessionDirectory;
use mixdog_core_session::session::WakeHandoff;
use mixdog_core_session::session::WorkerWakes;
use mixdog_core_session::session::thread_settings::ArchivedWorktrees;
use mixdog_rt::CancellationToken;
use mixdog_rt::DurabilityIo;
use mixdog_rt::InLane;
use mixdog_rt::InteractiveIo;
use mixdog_rt::TaskClass;
use mixdog_tools::orch::agent::TaskResult;
use mixdog_ultracode::Limits;
use mixdog_ultracode::Run;
use mixdog_ultracode::RunError;
use mixdog_ultracode::Script;
use serde_json::Value;
use tokio::sync::Notify;

mod files;
mod host;
pub mod record;
pub mod service;
#[cfg(test)]
mod tests;
pub mod tool;

use super::late::Bound;
use host::RunHost;
use record::AgentState;
use record::Record;
use record::State;

/// How often clients hear of a run that goes on, at most.
const TELL_EVERY: Duration = Duration::from_millis(250);
/// How often its file is written meanwhile, in tellings.
const KEEP_EVERY: u32 = 8;
/// Characters of the result that reach the head.
const RESULT_CHARS: usize = 60_000;

/// What the runs are made of.
pub struct RunsParts {
    /// `<data>/ultracode`.
    pub root: PathBuf,
    /// [`JobBoard::of_runs`] and [`JobBoard::of_run_agents`].
    pub board: JobBoard,
    pub agents: JobBoard,
    /// The head's agent tool, from which each run makes its own.
    pub parts: AgentParts,
    pub settings: Arc<dyn Fn() -> Ultracode + Send + Sync>,
    pub directory: Arc<SessionDirectory>,
    pub threads: Arc<dyn ThreadState>,
    pub clock: Arc<dyn Clock>,
    pub reads: InteractiveIo,
    pub writes: DurabilityIo,
}

/// The cell the tool and the session's own hooks find the runs in: they are made before the sessions a run needs.
#[derive(Default)]
pub struct LateRuns(OnceLock<Runs>);

impl LateRuns {
    /// A second bind is refused.
    pub fn bind(&self, runs: Runs) -> Result<(), Runs> {
        self.0.set(runs)
    }

    pub fn get(&self) -> Option<&Runs> {
        self.0.get()
    }
}

impl Bound for LateRuns {
    fn cell(&self) -> &'static str {
        "ultracode runs"
    }

    fn is_bound(&self) -> bool {
        self.0.get().is_some()
    }
}

/// What wakes an idle agent when its background work ends, but for the agents of a run: a script has their answers from the end of
/// their turns, and what ended afterwards is told to nobody.
pub struct RunWakes {
    pub runs: Runs,
    pub others: Arc<dyn WorkerWakes>,
}

impl WorkerWakes for RunWakes {
    fn wake(&self, thread: &ThreadId, handoff: WakeHandoff) -> bool {
        self.runs.conducts(thread.as_str()) || self.others.wake(thread, handoff)
    }
}

/// The worktree side of putting sessions away, which ends their runs first.
pub struct ArchivedRuns {
    pub runs: Runs,
    pub worktrees: Arc<dyn ArchivedWorktrees>,
}

#[async_trait]
impl ArchivedWorktrees for ArchivedRuns {
    async fn set_archived(&self, session_ids: &[String], archived: bool) -> Result<(), String> {
        if archived {
            for session in session_ids {
                self.runs.stop_of(session);
            }
        }
        self.worktrees.set_archived(session_ids, archived).await
    }
}

#[derive(Clone)]
pub struct Runs(Arc<Inner>);

struct Inner {
    parts: RunsParts,
    live: Mutex<HashMap<String, Arc<Live>>>,
}

/// A run that goes on.
struct Live {
    record: Mutex<Record>,
    changed: Notify,
}

impl Live {
    fn with<R>(&self, change: impl FnOnce(&mut Record) -> R) -> R {
        let out = change(&mut lock(&self.record));
        self.changed.notify_one();
        out
    }

    fn with_quietly<R>(&self, read: impl FnOnce(&Record) -> R) -> R {
        read(&lock(&self.record))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A script to run, as the head's call names it.
pub struct Start {
    pub thread: ThreadId,
    pub turn: String,
    pub call: Option<String>,
    pub parent_task: Option<String>,
    /// The folder the agents work in.
    pub cwd: String,
    /// Absent only with `again`, whose script it then is.
    pub script: Option<String>,
    /// The run whose answers this one begins with, and whose `args` and `budget` it takes where it names none.
    pub again: Option<String>,
    pub args: Option<Value>,
    pub budget: Option<u64>,
}

pub struct Started {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
}

/// What a run starts with, once its call was found right.
struct Prepared {
    script: Script,
    args: Value,
    budget: Option<u64>,
    earlier: Vec<mixdog_ultracode::Entry>,
}

fn lane_failed(error: CoreError) -> String {
    format!("the files of the run cannot be reached: {error}")
}

impl Runs {
    pub fn new(parts: RunsParts) -> Runs {
        Runs(Arc::new(Inner { parts, live: Mutex::default() }))
    }

    /// Checks the script and starts it. Nothing has started when this fails.
    pub async fn start(&self, start: Start) -> Result<Started, String> {
        let parts = &self.0.parts;
        let prepared = self.prepare(&start).await?;
        let settings = (parts.settings)();
        let id = parts.board.new_task_id();
        let folder = files::folder(&parts.root, &id).ok_or("the run has no id")?;
        let mut record = Record::new(&id, start.thread.as_str(), prepared.script.meta(), parts.clock.now_ms());
        record.again_from.clone_from(&start.again);
        record.args = self.shown(&start.thread, &prepared.args);
        record.budget = prepared.budget;
        let (name, description) = (self.shown_text(&start.thread, &record.name), self.shown_text(&start.thread, &record.description));
        (record.name, record.description) = (name.clone(), description);
        let journal = {
            let (folder, script, record) = (folder.clone(), self.shown_text(&start.thread, prepared.script.source()), record.clone());
            self.write(move |lane| files::create(lane, &folder, &script, &record)).await??
        };
        let lease = match self.admit(&start, &id, &name).await {
            Ok(lease) => lease,
            Err(why) => {
                self.discard(&folder).await;
                return Err(why);
            }
        };
        let live = Arc::new(Live { record: Mutex::new(record), changed: Notify::new() });
        lock(&self.0.live).insert(id.clone(), live.clone());
        let stop = CancellationToken::new();
        let limits =
            Limits { at_once: usize::try_from(settings.at_once).unwrap_or(1), agents: u32::try_from(settings.agents).unwrap_or(u32::MAX), ..Limits::default() };
        let Prepared { script, args, budget, earlier } = prepared;
        let run = Run { script, args, budget, limits, journal: Box::new(journal), earlier };
        let host = Arc::new(self.host(&start, &id, live, stop.clone()));
        let job = NewJob {
            task_id: Some(id.clone()),
            operation: "ultracode".to_owned(),
            label: Some(name.clone()),
            owner: JobOwner { caller_session_id: Some(start.thread.as_str().to_owned()), ..JobOwner::default() },
            notify_on_cancel: true,
            cancel: Some(Arc::new({
                let stop = stop.clone();
                move || stop.cancel()
            })),
            ..NewJob::default()
        };
        let runs = self.clone();
        if let Err(why) = parts.board.start(job, move |id| async move { Ok(runs.conduct(&id, run, host).await) }) {
            lock(&self.0.live).remove(&id);
            self.discard(&folder).await;
            return Err(why);
        }
        if let Some(lease) = lease {
            parts.board.lease_run(&id, lease);
        }
        Ok(Started { id, name, folder })
    }

    /// Takes away the folder of a run that did not start after all.
    async fn discard(&self, folder: &Path) {
        let folder = folder.to_path_buf();
        let _ = self.write(move |lane| files::remove(lane, &folder)).await;
    }

    async fn prepare(&self, start: &Start) -> Result<Prepared, String> {
        let parts = &self.0.parts;
        let mut earlier = (None, Value::Null, None, Vec::new());
        if let Some(again) = &start.again {
            let record = self.read_of(&start.thread, again).await?;
            if record.state == State::Running {
                return Err(format!("the run {again} still goes on: stop it before it is started again"));
            }
            let folder = files::folder(&parts.root, again).ok_or("there is no such run")?;
            let read = on_lane(parts.reads, &CancellationToken::new(), move |lane| (files::script(lane, &folder), files::answers(&folder))).await;
            let (script, answers) = read.map_err(lane_failed)?;
            let answers = answers.map_err(|error| format!("the answers of the run {again} cannot be read: {error}"))?;
            earlier = (script.ok(), record.args, record.budget, answers);
        }
        let (script, args, budget, answers) = earlier;
        let script = start.script.clone().or(script).ok_or("give `script`, `script_path` or `run_id`")?;
        let script = Script::read(&script).map_err(|error| error.to_string())?;
        Ok(Prepared { script, args: start.args.clone().unwrap_or(args), budget: start.budget.or(budget), earlier: answers })
    }

    /// Records the launch under the turn that made it, as other background work is: an undo of the turn stops the run, and the
    /// turn loop waits for its end.
    async fn admit(&self, start: &Start, id: &str, name: &str) -> Result<Option<WorkLease>, String> {
        let Some(provenance) = self.0.parts.board.provenance() else { return Ok(None) };
        let thread = start.thread.as_str();
        provenance.check_admission(thread, Some(&start.turn), start.parent_task.as_deref()).map_err(|error| error.to_string())?;
        let record = LaunchProvenance {
            task_id: id.to_owned(),
            kind: WorkKind::AgentTask,
            origin_thread: thread.to_owned(),
            turn_id: Some(start.turn.clone()),
            tool_call_id: start.call.clone(),
            parent_task_id: start.parent_task.clone(),
            operation: Some("ultracode".to_owned()),
            label: Some(name.to_owned()),
            worker_session_id: None,
            worker_turn_id: None,
            queued_id: None,
            owns_worker_session: false,
            promoted: false,
            has_survivors: false,
            host_pid: std::process::id(),
            runtime_id: provenance.runtime_id().to_owned(),
            state: WorkState::Running,
            admitted_at_ms: u64::try_from(self.0.parts.clock.now_ms()).unwrap_or(0),
            settled_at_ms: None,
            completion_qid: None,
        };
        provenance.admit(record).await.map(Some).map_err(|error| error.to_string())
    }

    fn host(&self, start: &Start, id: &str, live: Arc<Live>, stop: CancellationToken) -> RunHost {
        let parts = &self.0.parts;
        let (threads, head) = (parts.threads.clone(), start.thread.clone());
        let head_route = Arc::new(move || {
            let (threads, head) = (threads.clone(), head.clone());
            let route = async move { threads.shared_header(&head).await.ok().map(|header| Value::Object(shown_route(&header, None))) };
            Box::pin(route) as futures::future::BoxFuture<'static, Option<Value>>
        });
        let caller = Caller {
            scope: Scope { caller_session_id: Some(start.thread.as_str().to_owned()), host_pid: None },
            cwd: start.cwd.clone(),
            // Each agent belongs to the turn that started the run, so that an undo of another turn has nothing to do with it.
            turn_id: Some(start.turn.clone()),
            parent_task_id: Some(id.to_owned()),
            ..Caller::default()
        };
        RunHost {
            live,
            agents: RunAgents::new(parts.parts.clone(), parts.agents.clone(), caller, head_route),
            thread: start.thread.clone(),
            directory: parts.directory.clone(),
            clock: parts.clock.clone(),
            stop,
            refusals: Mutex::default(),
            closes: Mutex::default(),
        }
    }

    /// The run from its first line to its end, and what the head is told of it.
    async fn conduct(self, id: &str, run: Run, host: Arc<RunHost>) -> Option<TaskResult> {
        let live = host.live.clone();
        let ended = {
            let telling = self.tell(&live);
            tokio::pin!(telling);
            tokio::select! {
                ended = mixdog_ultracode::run(run, host.clone(), host.stop.clone()) => ended,
                never = &mut telling => match never {},
            }
        };
        host.end().await;
        self.find_worktrees(&live).await;
        let gave_up = lock(&host.refusals).gave_up.take();
        let thread = host.thread.clone();
        let (state, error) = match (&ended, gave_up) {
            (Ok(_), _) => (State::Done, None),
            (Err(_), Some(why)) => (State::Failed, Some(why)),
            (Err(RunError::Stopped), None) => (State::Stopped, None),
            (Err(error), None) => (State::Failed, Some(error.to_string())),
        };
        let error = error.map(|error| self.shown_text(&thread, &error));
        let result = ended.ok().map(|value| self.shown(&thread, &value));
        let text = result.as_ref().map(Value::to_string);
        let at = self.0.parts.clock.now_ms();
        let record = live.with(|record| {
            record.result = text.as_deref().map(|text| record::start_of(text, record::PREVIEW).to_owned());
            record.error.clone_from(&error);
            record.end(state, at);
            record.clone()
        });
        self.keep(&record, result).await;
        self.told(&record).await;
        lock(&self.0.live).remove(id);
        let body = TaskResult::Content(self.report(&record, text.as_deref()));
        let board = &self.0.parts.board;
        match state {
            State::Done => return Some(body),
            State::Stopped => board.settle_cancelled(id, Some(body)),
            State::Failed | State::Running => {
                board.complete(id, Completion { result: Some(body), error, ..Completion::new("failed") });
            }
        }
        None
    }

    /// Which agents left changes in worktrees of their own: a worktree without any went with its agent.
    async fn find_worktrees(&self, live: &Live) {
        let Some(isolation) = &self.0.parts.parts.isolation else { return };
        let isolated = |agent: &record::Agent| agent.session_id.clone().filter(|_| agent.isolated).map(|session| (agent.index, session));
        let isolated: Vec<(u32, String)> = live.with_quietly(|record| record.agents.iter().filter_map(isolated).collect());
        for (index, session) in isolated {
            if let Some(copy) = isolation.worker_for_session(&session, &CancellationToken::new()).await {
                live.with(|record| {
                    if let Some(agent) = record.agent(index) {
                        agent.worktree = Some(copy.worktree_root);
                    }
                });
            }
        }
    }

    /// Tells clients how the run stands and keeps it in its file, for as long as it is polled.
    async fn tell(&self, live: &Live) -> std::convert::Infallible {
        let mut tellings = 0;
        loop {
            live.changed.notified().await;
            let record = live.with_quietly(Record::clone);
            self.told(&record).await;
            if tellings % KEEP_EVERY == 0 {
                self.keep(&record, None).await;
            }
            tellings += 1;
            // A telling has every agent in it, so a run of a thousand is told less often than one of ten.
            let hundreds = u32::try_from(record.agents.len() / 100).unwrap_or(0);
            mixdog_rt::time::sleep(TELL_EVERY * (1 + hundreds)).await;
        }
    }

    /// The clients that show the session hear how the run stands. One that comes later asks for it.
    async fn told(&self, record: &Record) {
        let _ = self.0.parts.threads.publish(&ThreadId::from(record.thread_id.as_str()), Section::UltracodeRun(Box::new(record.view()))).await;
    }

    async fn keep(&self, record: &Record, result: Option<Value>) {
        let Some(folder) = files::folder(&self.0.parts.root, &record.id) else { return };
        let record = record.clone();
        let written = self
            .write(move |lane| {
                if let Some(result) = &result {
                    files::keep_result(lane, &folder, result)?;
                }
                files::keep(lane, &folder, &record)
            })
            .await;
        if let Err(why) | Ok(Err(why)) = written.map(|written| written.map_err(|error| error.to_string())) {
            tracing::warn!("the record of an ultracode run could not be written: {why}");
        }
    }

    async fn write<R: Send + 'static>(&self, job: impl FnOnce(&InLane<DurabilityIo>) -> R + Send + 'static) -> Result<R, String> {
        on_lane_wait(self.0.parts.writes, &CancellationToken::new(), job).await.map_err(lane_failed)
    }

    /// What the head hears at the end, beside the state and the error: the result, how its agents did, and where the run lies.
    fn report(&self, record: &Record, result: Option<&str>) -> String {
        let folder = self.0.parts.root.join(&record.id);
        let mut parts = Vec::new();
        if let Some(result) = result {
            let start = record::start_of(result, RESULT_CHARS);
            parts.push(match start.len() < result.len() {
                false => result.to_owned(),
                true => format!("{start}\n[cut here: the whole result is in {}]", files::result(&folder).display()),
            });
        }
        let counts =
            [("done", AgentState::Done), ("failed", AgentState::Failed), ("stopped", AgentState::Stopped), ("kept from the earlier run", AgentState::Kept)];
        let counts: Vec<String> = counts
            .into_iter()
            .map(|(word, state)| (record.count(state), word))
            .filter(|(count, _)| *count > 0)
            .map(|(count, word)| format!("{count} {word}"))
            .collect();
        let agents = if counts.is_empty() { "none".to_owned() } else { counts.join(", ") };
        parts.push(format!("Agents: {agents}. Output tokens: {}. Folder: {}", record.output_tokens(), folder.display()));
        let failures: Vec<String> = record
            .agents
            .iter()
            .filter_map(|agent| agent.error.as_ref().map(|error| format!("- {}: {}", agent.label, record::start_of(error, 300))))
            .take(5)
            .collect();
        if !failures.is_empty() {
            parts.push(format!("The first failures:\n{}", failures.join("\n")));
        }
        let left =
            record.agents.iter().filter_map(|agent| Some(format!("- {}: sessionId {}, {}", agent.label, agent.session_id.as_ref()?, agent.worktree.as_ref()?)));
        let left: Vec<String> = left.collect();
        if !left.is_empty() {
            parts.push(format!(
                "Changes wait in worktrees of their own. Bring one in with the `agent` tool, `action: \"integrate\"` and its `sessionId`:\n{}",
                left.join("\n")
            ));
        }
        if record.state != State::Done {
            parts.push(format!("To go on, run it again with `run_id: \"{}\"`, with a changed `script` if that is what is needed.", record.id));
        }
        parts.join("\n\n")
    }

    /// How the run `id` stands, when it is `thread`'s.
    pub async fn read_of(&self, thread: &ThreadId, id: &str) -> Result<Record, String> {
        self.read(id).await?.filter(|record| record.thread_id == thread.as_str()).ok_or_else(|| format!("this session has no run {id}"))
    }

    pub async fn read(&self, id: &str) -> Result<Option<Record>, String> {
        let live = lock(&self.0.live).get(id).cloned();
        if let Some(live) = live {
            return Ok(Some(live.with_quietly(Record::clone)));
        }
        let Some(folder) = files::folder(&self.0.parts.root, id) else { return Ok(None) };
        on_lane(self.0.parts.reads, &CancellationToken::new(), move |lane| files::read(lane, &folder)).await.map_err(lane_failed)
    }

    /// The runs of `thread`, oldest first.
    pub async fn list(&self, thread: &ThreadId) -> Result<Vec<Record>, String> {
        let (root, owner) = (self.0.parts.root.clone(), thread.as_str().to_owned());
        let kept = on_lane(self.0.parts.reads, &CancellationToken::new(), move |lane| files::of_thread(lane, &root, &owner)).await;
        let live = lock(&self.0.live);
        // What a run that goes on wrote last is older than what it knows.
        let now = |record: Record| live.get(&record.id).map(|live| live.with_quietly(Record::clone)).unwrap_or(record);
        Ok(kept.map_err(lane_failed)?.into_iter().map(now).collect())
    }

    /// The script of a run, as its folder keeps it.
    pub async fn script(&self, id: &str) -> Result<String, String> {
        let folder = files::folder(&self.0.parts.root, id).ok_or("there is no such run")?;
        let read = on_lane(self.0.parts.reads, &CancellationToken::new(), move |lane| files::script(lane, &folder)).await;
        read.map_err(lane_failed)?.map_err(|error| format!("the script of the run {id} cannot be read: {error}"))
    }

    /// Ends a run and waits until it has. `told`: the head hears of it as of any end, and not when it is the one who stops it.
    pub async fn stop(&self, id: &str, told: bool) {
        let notice = if told { CancelNotice::Default } else { CancelNotice::Never };
        self.0.parts.board.cancel(id, "the run was stopped", notice);
        let _ = self.0.parts.board.wait_settled(id).await;
    }

    /// The session is put away: its runs end, and nobody is told.
    pub fn stop_of(&self, thread: &str) -> Vec<String> {
        let scope = Scope { caller_session_id: Some(thread.to_owned()), host_pid: None };
        let reason = "the session was put away".to_owned();
        self.0.parts.board.cancel_all(&CancelAll { reason, scope, notice: CancelNotice::Never, ..CancelAll::default() })
    }

    /// The session was deleted, and what its runs left goes with it.
    pub fn forget(&self, thread: &str) {
        let (runs, thread) = (self.clone(), thread.to_owned());
        drop(mixdog_rt::spawn("ultracode-forget", TaskClass::Work, async move {
            for id in runs.stop_of(&thread) {
                let _ = runs.0.parts.board.wait_settled(&id).await;
            }
            let root = runs.0.parts.root.clone();
            let removed = runs.write(move |lane| {
                for record in files::of_thread(lane, &root, &thread) {
                    if let Some(folder) = files::folder(&root, &record.id) {
                        files::remove(lane, &folder)?;
                    }
                }
                std::io::Result::Ok(())
            });
            if let Ok(Err(error)) = removed.await {
                tracing::warn!("the runs of a deleted session could not be removed: {error}");
            }
        }));
    }

    /// Whether `session` is an agent of a run that goes on: what wakes other agents does not wake it, since its answer is the
    /// script's from the end of its turn.
    pub fn conducts(&self, session: &str) -> bool {
        let live: Vec<Arc<Live>> = lock(&self.0.live).values().cloned().collect();
        live.iter().any(|live| live.with_quietly(|record| record.agents.iter().any(|agent| agent.session_id.as_deref() == Some(session))))
    }

    fn shown_text(&self, thread: &ThreadId, text: &str) -> String {
        self.0.parts.directory.deps().sensitive.redact_text(thread, text)
    }

    /// `value` without what the session keeps secret: nothing of a run holds that, in a file or in a message.
    fn shown(&self, thread: &ThreadId, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.shown_text(thread, text)),
            Value::Array(items) => items.iter().map(|item| self.shown(thread, item)).collect(),
            Value::Object(fields) => fields.iter().map(|(key, value)| (self.shown_text(thread, key), self.shown(thread, value))).collect(),
            other => other.clone(),
        }
    }
}
