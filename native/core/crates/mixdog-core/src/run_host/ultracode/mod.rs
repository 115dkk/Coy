//! The runs of ultracode (ADR 0022): a script of the head's goes on in the background, and the agents it asks for are
//! sub-agent sessions of the head's.
//!
//! The engine (`mixdog-ultracode`) runs the script in a process of its own and asks a [`host::RunHost`] for its agents. Beside that
//! a run is a folder (`files.rs`), a [`Record`] of how it stands, and a row of a job table of its own kind, by which `task`, the
//! head's turn loop, an undo and the end of the session know it as they know other background work. The head has it as a tool
//! (`tool.rs`).
//!
//! A run is among the live ones from before its folder exists until after its last file is written and its row has settled, so
//! whoever stops it or takes its session away finds it there and can wait for it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_agent::agent_tool::AgentParts;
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
pub use mixdog_ultracode::Engine;
use mixdog_ultracode::Entry;
use mixdog_ultracode::Limits;
use mixdog_ultracode::Outcome;
pub use mixdog_ultracode::OwnedCommand;
use mixdog_ultracode::Run;
use mixdog_ultracode::RunError;
use mixdog_ultracode::Script;
use serde_json::Value;
use tokio::sync::Notify;
use tokio::sync::OnceCell;
use tokio::sync::oneshot;
use tokio::sync::watch;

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
/// How often its file is written meanwhile.
const KEEP_EVERY: Duration = Duration::from_secs(2);
/// Characters of the result that reach the head.
const RESULT_CHARS: usize = 60_000;
/// How long the worktrees of a run's agents are looked for.
const LOOKING: Duration = Duration::from_secs(10);
/// Runs of a session that are kept. When one starts, those before the newest of them go.
const KEPT: usize = 200;

const STOPPED: &str = "the run was stopped";

/// What the runs are made of.
pub struct RunsParts {
    /// The program that runs a script.
    pub engine: Engine,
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
    /// The runs whose folders there are, by session and oldest first. Read from the folders once, before the first run starts or
    /// the first list is asked for.
    index: OnceCell<Mutex<HashMap<String, Vec<String>>>>,
}

/// A run that goes on.
struct Live {
    thread: String,
    record: Mutex<Record>,
    changed: Notify,
    stop: CancellationToken,
    /// Whoever stops it says so itself, so the head gets no message.
    untold: AtomicBool,
    /// Set when nothing of the run goes on any more and nothing is written for it.
    over: watch::Sender<bool>,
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

    fn notice(&self) -> CancelNotice {
        if self.untold.load(Ordering::SeqCst) { CancelNotice::Never } else { CancelNotice::Default }
    }

    async fn is_over(&self) {
        let _ = self.over.subscribe().wait_for(|over| *over).await;
    }
}

/// A run among the live ones. Dropping this takes it from there, whether it ended or its start broke off.
struct Among {
    runs: Runs,
    id: String,
    live: Arc<Live>,
    /// The folder of a run that has not started yet, which goes with it.
    begun: Option<PathBuf>,
}

impl Among {
    /// Takes away what there is of a run that did not start after all.
    async fn discard(mut self) {
        let folder = self.begun.take();
        self.runs.discard(&self.id, &self.live.thread, folder).await;
    }
}

impl Drop for Among {
    fn drop(&mut self) {
        let (runs, id, live) = (self.runs.clone(), std::mem::take(&mut self.id), self.live.clone());
        let Some(folder) = self.begun.take() else {
            runs.leave(&id, &live);
            return;
        };
        // The call that was starting it is gone. Nothing may find the run ended while its folder is still there.
        drop(mixdog_rt::spawn("ultracode-discard", TaskClass::Work, async move {
            runs.discard(&id, &live.thread, Some(folder)).await;
            runs.leave(&id, &live);
        }));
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
    /// Where changes of the run before still wait, for the head.
    pub waiting: Option<String>,
}

/// What a run starts with, once its call was found right.
struct Prepared {
    script: Script,
    args: Value,
    budget: Option<u64>,
    earlier: Vec<Entry>,
    waiting: Option<String>,
}

/// The agents that work, or worked, in a worktree of their own, with their sessions.
fn isolated(record: &Record) -> Vec<(u32, String)> {
    record.agents.iter().filter(|agent| agent.isolated).filter_map(|agent| Some((agent.index, agent.session_id.clone()?))).collect()
}

/// What the head is told of worktrees that are still there.
fn worktrees_of(record: &Record) -> Option<String> {
    let line = |agent: &record::Agent| Some(format!("- {}: sessionId {}, {}", agent.label, agent.session_id.as_ref()?, agent.worktree.as_ref()?));
    let lines: Vec<String> = record.agents.iter().filter_map(line).collect();
    (!lines.is_empty()).then(|| {
        format!(
            "Changes wait in worktrees of their own. Bring one in with the `agent` tool, `action: \"integrate\"` and its `sessionId`:\n{}",
            lines.join("\n")
        )
    })
}

fn lane_failed(error: CoreError) -> String {
    format!("the files of the run cannot be reached: {error}")
}

impl Runs {
    pub fn new(parts: RunsParts) -> Runs {
        Runs(Arc::new(Inner { parts, live: Mutex::default(), index: OnceCell::new() }))
    }

    /// Checks the script and starts it. Nothing has started when this fails.
    pub async fn start(&self, start: Start) -> Result<Started, String> {
        let parts = &self.0.parts;
        let mut prepared = self.prepare(&start).await?;
        let waiting = prepared.waiting.take();
        let id = parts.board.new_task_id();
        let folder = files::folder(&parts.root, &id).ok_or("the run has no id")?;
        let mut record = Record::new(&id, start.thread.as_str(), prepared.script.meta(), parts.clock.now_ms());
        record.again_from.clone_from(&start.again);
        record.args = self.shown(&start.thread, &prepared.args);
        record.budget = prepared.budget;
        record.name = self.shown_text(&start.thread, &record.name);
        record.description = self.shown_text(&start.thread, &record.description);
        let name = record.name.clone();
        let mut among = self.enter(&id, record.clone(), folder.clone());
        let live = among.live.clone();
        let hand = match self.begin(&start, &live, folder.clone(), record, prepared).await {
            Ok(hand) => hand,
            Err(why) => {
                among.discard().await;
                return Err(why);
            }
        };
        among.begun = None;
        let _ = hand.send(among);
        // Whoever stopped it before it had a row found none to cancel.
        if live.stop.is_cancelled() {
            parts.board.cancel(&id, STOPPED, live.notice());
        }
        Ok(Started { id, name, folder, waiting })
    }

    /// The part of a start that leaves something behind. The run goes on once it is given its place among the live ones, which it
    /// leaves when it is over.
    async fn begin(&self, start: &Start, live: &Arc<Live>, folder: PathBuf, record: Record, prepared: Prepared) -> Result<oneshot::Sender<Among>, String> {
        let parts = &self.0.parts;
        let (id, name) = (record.id.clone(), record.name.clone());
        let Prepared { script, args, budget, earlier, waiting: _ } = prepared;
        self.enter_index(start.thread.as_str(), &id).await?;
        let (journal, earlier) = {
            let script = self.shown_text(&start.thread, script.source());
            self.write(move |lane| files::create(lane, &folder, &script, &record, &earlier).map(|journal| (journal, earlier))).await??
        };
        let lease = self.admit(start, &id, &name).await?;
        let settings = (parts.settings)();
        let limits =
            Limits { at_once: usize::try_from(settings.at_once).unwrap_or(1), agents: u32::try_from(settings.agents).unwrap_or(u32::MAX), ..Limits::default() };
        let run = Run { script, args, budget, limits, journal: Box::new(journal), earlier };
        let host = Arc::new(self.host(start, &id, live.clone()));
        let job = NewJob {
            task_id: Some(id.clone()),
            operation: "ultracode".to_owned(),
            label: Some(name),
            owner: JobOwner { caller_session_id: Some(start.thread.as_str().to_owned()), ..JobOwner::default() },
            notify_on_cancel: true,
            cancel: Some(Arc::new({
                let stop = live.stop.clone();
                move || stop.cancel()
            })),
            ..NewJob::default()
        };
        let runs = self.clone();
        let (hand, taken) = oneshot::channel::<Among>();
        parts.board.start(job, move |id| async move {
            if let Ok(_among) = taken.await {
                runs.conduct(&id, run, host).await;
            }
            Ok(None)
        })?;
        if let Some(lease) = lease {
            parts.board.lease_run(&id, lease);
        }
        Ok(hand)
    }

    /// Puts a run that is about to begin among the live ones.
    fn enter(&self, id: &str, record: Record, folder: PathBuf) -> Among {
        let live = Arc::new(Live {
            thread: record.thread_id.clone(),
            record: Mutex::new(record),
            changed: Notify::new(),
            stop: CancellationToken::new(),
            untold: AtomicBool::new(false),
            over: watch::Sender::new(false),
        });
        lock(&self.0.live).insert(id.to_owned(), live.clone());
        Among { runs: self.clone(), id: id.to_owned(), live, begun: Some(folder) }
    }

    /// Takes away the folder of a run that did not start after all.
    async fn discard(&self, id: &str, thread: &str, folder: Option<PathBuf>) {
        if let Some(folder) = folder {
            // It may not exist yet.
            let _ = self.write(move |lane| files::remove(lane, &folder)).await;
        }
        if let Some(index) = self.0.index.get()
            && let Some(ids) = lock(index).get_mut(thread)
        {
            ids.retain(|kept| kept != id);
        }
    }

    fn leave(&self, id: &str, live: &Live) {
        lock(&self.0.live).remove(id);
        live.over.send_replace(true);
    }

    fn live(&self, id: &str) -> Option<Arc<Live>> {
        lock(&self.0.live).get(id).cloned()
    }

    /// The runs of a session that go on.
    fn live_of(&self, thread: &str) -> Vec<(String, Arc<Live>)> {
        lock(&self.0.live).iter().filter(|(_, live)| live.thread == thread).map(|(id, live)| (id.clone(), live.clone())).collect()
    }

    /// The runs whose folders there are.
    async fn index(&self) -> Result<&Mutex<HashMap<String, Vec<String>>>, String> {
        let read = || async {
            let root = self.0.parts.root.clone();
            on_lane(self.0.parts.reads, &CancellationToken::new(), move |lane| files::index(lane, &root)).await.map(Mutex::new).map_err(lane_failed)
        };
        self.0.index.get_or_try_init(read).await
    }

    /// Notes down a run that begins, and lets go of those of its session that are older than the newest [`KEPT`].
    async fn enter_index(&self, thread: &str, id: &str) -> Result<(), String> {
        let index = self.index().await?;
        let old = {
            let mut index = lock(index);
            let ids = index.entry(thread.to_owned()).or_default();
            ids.push(id.to_owned());
            let old: Vec<String> = ids[..ids.len().saturating_sub(KEPT)].iter().filter(|id| self.live(id).is_none()).cloned().collect();
            ids.retain(|id| !old.contains(id));
            old
        };
        self.remove(old).await;
        Ok(())
    }

    async fn remove(&self, ids: Vec<String>) {
        let folders: Vec<PathBuf> = ids.iter().filter_map(|id| files::folder(&self.0.parts.root, id)).collect();
        if folders.is_empty() {
            return;
        }
        let removed = self.write(move |lane| folders.iter().map(|folder| files::remove(lane, folder)).fold(Ok(()), std::io::Result::and));
        if let Err(why) | Ok(Err(why)) = removed.await.map(|removed| removed.map_err(|error| error.to_string())) {
            tracing::warn!("the folder of an ultracode run could not be removed: {why}");
        }
    }

    async fn prepare(&self, start: &Start) -> Result<Prepared, String> {
        let parts = &self.0.parts;
        let mut earlier = (None, Value::Null, None, Vec::new(), None);
        if let Some(again) = &start.again {
            let record = self.read_of(&start.thread, again).await?;
            if record.state == State::Running {
                return Err(format!("the run {again} still goes on: stop it before it is started again"));
            }
            let answers = self.answers_of(again).await?;
            earlier = (self.script(again).await.ok(), record.args.clone(), record.budget, answers, worktrees_of(&record));
        }
        let (script, args, budget, answers, waiting) = earlier;
        let script = start.script.clone().or(script).ok_or("give `script`, `script_path` or `run_id`")?;
        let script = Script::read(&parts.engine, &script).await.map_err(|error| error.to_string())?;
        Ok(Prepared { script, args: start.args.clone().unwrap_or(args), budget: start.budget.or(budget), earlier: answers, waiting })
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

    fn host(&self, start: &Start, id: &str, live: Arc<Live>) -> RunHost {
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
            refusals: Mutex::default(),
            closes: Mutex::default(),
        }
    }

    /// The run from its first line to its end, and what the head is told of it.
    async fn conduct(&self, id: &str, run: Run, host: Arc<RunHost>) {
        let live = host.live.clone();
        let ended = {
            let telling = self.tell(&live);
            tokio::pin!(telling);
            tokio::select! {
                ended = mixdog_ultracode::run(run, host.clone(), live.stop.clone()) => ended,
                never = &mut telling => match never {},
            }
        };
        host.end().await;
        let isolated = live.with_quietly(isolated);
        let found = self.find_worktrees(isolated).await;
        live.with(|record| record.found(found));
        let gave_up = lock(&host.refusals).gave_up.take();
        let (board, thread) = (&self.0.parts.board, &host.thread);
        let row = |id: &str| board.get(id, &Scope::default()).map(|row| row.status);
        let mut stopped = row(id).as_deref() == Some("cancelled") || (gave_up.is_none() && live.stop.is_cancelled());
        let (state, error) = match (&ended, gave_up) {
            (Ok(_), _) => (State::Done, None),
            (Err(_), Some(why)) => (State::Failed, Some(why)),
            (Err(RunError::Stopped), None) => (State::Stopped, None),
            (Err(error), None) => (State::Failed, Some(error.to_string())),
        };
        let error = error.map(|error| self.shown_text(thread, &error));
        let result = ended.ok().map(|value| self.shown(thread, &value));
        let text = result.as_ref().map(Value::to_string);
        let at = self.0.parts.clock.now_ms();
        loop {
            // What somebody stopped reads so whatever its script made of that: one whose agents were stopped before it gets `null`
            // for each and may come to its end with them. A result it has is kept.
            let (state, error) = (if stopped { State::Stopped } else { state }, error.clone());
            let record = live.with(|record| {
                record.result = text.as_deref().map(|text| record::start_of(text, record::PREVIEW).to_owned());
                record.error.clone_from(&error);
                record.end(state, at);
                record.clone()
            });
            self.keep(&record, result.clone()).await;
            self.told(&record).await;
            let body = Some(TaskResult::Content(self.report(&record, text.as_deref())));
            if stopped {
                // One that was stopped before it had a row.
                board.cancel(id, STOPPED, live.notice());
                board.settle_cancelled(id, body);
                return;
            }
            let status = if state == State::Done { "completed" } else { "failed" };
            if board.complete(id, Completion { result: body, error, ..Completion::new(status) }) {
                return;
            }
            // Somebody stopped it while this was written.
            stopped = true;
        }
    }

    /// Which of these agents left a worktree of their own: one without changes went with its agent.
    async fn find_worktrees(&self, isolated: Vec<(u32, String)>) -> Vec<(u32, String)> {
        let Some(isolation) = &self.0.parts.parts.isolation else { return Vec::new() };
        let mut found = Vec::new();
        let look = async {
            for (index, session) in isolated {
                if let Some(copy) = isolation.worker_for_session(&session, &CancellationToken::new()).await {
                    found.push((index, copy.worktree_root));
                }
            }
        };
        let _ = mixdog_rt::time::timeout(LOOKING, look).await;
        found
    }

    /// Tells clients how the run stands and keeps it in its file, for as long as it is polled.
    async fn tell(&self, live: &Live) -> std::convert::Infallible {
        // From when on what was told is to be written.
        let mut keep_at = mixdog_rt::time::Instant::now();
        let mut kept = true;
        loop {
            tokio::select! {
                () = live.changed.notified() => {
                    let record = live.with_quietly(Record::clone);
                    self.told(&record).await;
                    kept = false;
                    // A telling has every agent in it, so a run of a thousand is told less often than one of ten.
                    let hundreds = u32::try_from(record.agents.len() / 100).unwrap_or(0);
                    mixdog_rt::time::sleep(TELL_EVERY * (1 + hundreds)).await;
                }
                () = mixdog_rt::time::sleep_until(keep_at), if !kept => {}
            }
            if !kept && mixdog_rt::time::Instant::now() >= keep_at {
                let record = live.with_quietly(Record::clone);
                self.keep(&record, None).await;
                kept = true;
                keep_at = mixdog_rt::time::Instant::now() + KEEP_EVERY;
            }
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
        parts.extend(worktrees_of(record));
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
        let Some(folder) = files::folder(&self.0.parts.root, id) else { return Ok(None) };
        let mut ended = false;
        loop {
            if let Some(live) = self.live(id) {
                return Ok(Some(live.with_quietly(Record::clone)));
            }
            let (folder, unlimited) = (folder.clone(), CancellationToken::new());
            let read = on_lane(self.0.parts.reads, &unlimited, move |lane| files::read(lane, &folder)).await.map_err(lane_failed)?;
            match read {
                Some(record) if record.state == State::Running => {
                    // A run is among the live ones from before its file exists until its file says that it ended. So this one ended
                    // between the two looks, and the file says so now, or it was going when its process ended.
                    if std::mem::replace(&mut ended, true) {
                        return Ok(Some(self.end_crashed(record).await));
                    }
                }
                other => return Ok(other),
            }
        }
    }

    /// The record of a run that was going when its process ended, which was stopped by that. The next reader finds it so.
    async fn end_crashed(&self, mut record: Record) -> Record {
        // The journal knows more than the record, which is written every few seconds only.
        for entry in self.answers_of(&record.id).await.unwrap_or_default() {
            if let (Some(agent), Outcome::Answer { session, .. }) = (record.agent(entry.index), entry.outcome) {
                agent.session_id = agent.session_id.take().or(session);
                if matches!(agent.state, AgentState::Queued | AgentState::Running) {
                    agent.state = AgentState::Done;
                }
            }
        }
        let last = record.agents.iter().filter_map(|agent| agent.ended_at.or(agent.started_at)).max().unwrap_or(record.started_at);
        record.end(State::Stopped, last);
        record.error = Some("Coy ended while the run was going.".to_owned());
        record.found(self.find_worktrees(isolated(&record)).await);
        let Ok(index) = self.index().await else { return record };
        let there = || lock(index).get(&record.thread_id).is_some_and(|ids| ids.contains(&record.id));
        if there() {
            self.keep(&record, None).await;
            // A folder leaves the index before it is removed. One that did meanwhile may be there again.
            if !there() {
                self.remove(vec![record.id.clone()]).await;
            }
        }
        record
    }

    /// What the agents of a run answered.
    async fn answers_of(&self, id: &str) -> Result<Vec<Entry>, String> {
        let folder = files::folder(&self.0.parts.root, id).ok_or("there is no such run")?;
        let read = on_lane(self.0.parts.reads, &CancellationToken::new(), move |_| files::answers(&folder)).await.map_err(lane_failed)?;
        read.map_err(|error| format!("the answers of the run {id} cannot be read: {error}"))
    }

    /// The runs of `thread`, oldest first.
    pub async fn list(&self, thread: &ThreadId) -> Result<Vec<Record>, String> {
        let ids = lock(self.index().await?).get(thread.as_str()).cloned().unwrap_or_default();
        let mut records = Vec::new();
        for id in ids {
            records.extend(self.read(&id).await?);
        }
        Ok(records)
    }

    /// The whole result of a run that ended, as it was told to the head.
    async fn whole_result(&self, record: &Record) -> Option<String> {
        let start = record.result.clone()?;
        let folder = files::folder(&self.0.parts.root, &record.id)?;
        let whole = on_lane(self.0.parts.reads, &CancellationToken::new(), move |lane| files::whole_result(lane, &folder)).await;
        Some(whole.ok().flatten().unwrap_or(start))
    }

    /// The script of a run, as its folder keeps it.
    pub async fn script(&self, id: &str) -> Result<String, String> {
        let folder = files::folder(&self.0.parts.root, id).ok_or("there is no such run")?;
        let read = on_lane(self.0.parts.reads, &CancellationToken::new(), move |lane| files::script(lane, &folder)).await;
        read.map_err(lane_failed)?.map_err(|error| format!("the script of the run {id} cannot be read: {error}"))
    }

    /// Ends a run and waits until it has. `told`: the head hears of it as of any end, and not when it is the one who stops it.
    pub async fn stop(&self, id: &str, told: bool) {
        let Some(live) = self.live(id) else { return };
        self.cancel(id, &live, STOPPED, told);
        live.is_over().await;
    }

    /// One that begins has no row yet: its start sees the token, and cancels the row when it is there.
    fn cancel(&self, id: &str, live: &Live, reason: &str, told: bool) {
        if !told {
            live.untold.store(true, Ordering::SeqCst);
        }
        self.0.parts.board.cancel(id, reason, live.notice());
        live.stop.cancel();
    }

    /// The session is put away: its runs end, and nobody is told.
    pub fn stop_of(&self, thread: &str) {
        for (id, live) in self.live_of(thread) {
            self.cancel(&id, &live, "the session was put away", false);
        }
    }

    /// The session was deleted, and what its runs left goes with it, once none of them writes any more.
    pub fn forget(&self, thread: &str) {
        let (runs, thread) = (self.clone(), thread.to_owned());
        drop(mixdog_rt::spawn("ultracode-forget", TaskClass::Work, async move {
            loop {
                let live = runs.live_of(&thread);
                if live.is_empty() {
                    break;
                }
                runs.stop_of(&thread);
                for (_, live) in live {
                    live.is_over().await;
                }
            }
            match runs.index().await.map(|index| lock(index).remove(&thread)) {
                Ok(ids) => runs.remove(ids.unwrap_or_default()).await,
                Err(why) => tracing::warn!("the runs of a deleted session could not be removed: {why}"),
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
