//! The agents of an ultracode run (ADR 0022). They are ordinary sub-agent sessions of the head, made by an agent tool of the
//! run's own: the flows of the head's, over a job table whose ends the run hears and nobody else is told of. What a run does
//! otherwise stands here, so that the flows need not know of runs.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use futures::future::BoxFuture;
use mixdog_rt::TaskClass;
use mixdog_tools::orch::agent::AgentReply;
use mixdog_tools::orch::agent::TaskResult;
use serde_json::Value;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::assembly::AgentParts;
use super::assembly::assemble;
use super::board::CancelNotice;
use super::board::JobBoard;
use super::board::JobMeta;
use super::dispatch::AgentRuntime;
use super::flow::seams::AssistantText;
use super::flow::seams::OwnerNotify;
use super::flow::seams::StoppedShellJobs;
use super::flow::seams::TurnCause;
use super::flow::seams::TurnError;
use super::flow::seams::TurnRequest;
use super::flow::seams::TurnResult;
use super::flow::seams::TurnSessions;
use super::flow::world::SpawnWorld;
use super::scope::Caller;
use super::scope::normalize_agent_name;

/// The agent a call without `agentType` starts.
pub const PLAIN_WORKER: &str = "worker";

const RUN_STOPPED: &str = "the run was stopped";

/// The route of the session that conducts the run, as it is now.
pub type HeadRoute = Arc<dyn Fn() -> BoxFuture<'static, Option<Value>> + Send + Sync>;

/// What a spawn of a run does otherwise.
#[derive(Clone)]
pub struct RunSpawns {
    /// The run, which each of its agents' sessions names.
    pub id: Option<String>,
    /// For an agent the user gave no route.
    pub head_route: HeadRoute,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Answer {
    /// The last text the agent wrote.
    pub text: String,
    pub session: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum NoAnswer {
    /// Nothing started: the call asks for something there is none of.
    Refused(String),
    Failed {
        why: String,
        cause: Option<TurnCause>,
    },
}

impl NoAnswer {
    fn stopped() -> NoAnswer {
        NoAnswer::Failed { why: RUN_STOPPED.to_owned(), cause: Some(TurnCause::Stopped) }
    }
}

/// The agent tool of one run.
#[derive(Clone)]
pub struct RunAgents {
    runtime: Arc<AgentRuntime>,
    board: JobBoard,
    world: Arc<dyn SpawnWorld>,
    turns: Arc<RunTurns>,
    /// The head, as the one who asks for each agent.
    caller: Caller,
    /// How many calls have work that goes on, the ends of those that were dropped included.
    working: Arc<watch::Sender<usize>>,
}

/// One of [`RunAgents::working`].
struct Working(Arc<watch::Sender<usize>>);

impl Working {
    fn begin(working: &Arc<watch::Sender<usize>>) -> Working {
        working.send_modify(|count| *count += 1);
        Working(working.clone())
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count -= 1);
    }
}

impl RunAgents {
    /// `parts` are the head's, over turns that write nothing beside an answer; `board` is [`JobBoard::of_run_agents`].
    pub fn new(parts: AgentParts, board: JobBoard, caller: Caller, head_route: HeadRoute) -> RunAgents {
        let turns = Arc::new(RunTurns { inner: parts.turn_sessions.clone(), causes: Mutex::default() });
        let world = parts.spawn_world.clone();
        let run = Some(RunSpawns { id: caller.parent_task_id.clone(), head_route });
        let assembled = assemble(AgentParts { board: board.clone(), turn_sessions: turns.clone(), owner_notify: Arc::new(Untold), run, ..parts });
        RunAgents { runtime: assembled.runtime, board, world, turns, caller, working: Arc::new(watch::channel(0).0) }
    }

    /// The agent a call names. Naming one that is turned off is refused as the `agent` tool refuses it; the plain worker, which
    /// no name asks for, is always there.
    pub async fn named(&self, agent: Option<&str>) -> Result<String, String> {
        let Some(name) = agent else { return Ok(PLAIN_WORKER.to_owned()) };
        let id = normalize_agent_name(name);
        if id.is_empty() || !self.world.agent_defined(&id).await? {
            return Err(format!("there is no agent \"{name}\""));
        }
        if self.world.agent_disabled(&self.world.load_config().await?, &id) {
            return Err(format!("the agent \"{name}\" is turned off"));
        }
        Ok(id)
    }

    /// Carries out a `spawn`, or a `send` to an agent this run started, and waits for the answer of its turn. `seen` hears the
    /// job's identity as it becomes known. Dropping the future stops the agent and closes its session.
    pub async fn ask(&self, args: Value, seen: impl FnMut(&JobMeta) + Send + 'static) -> Result<Answer, NoAnswer> {
        let stop = CancellationToken::new();
        let _stops = stop.clone().drop_guard();
        // In a task of its own: what a spawn has begun (a session, a worktree) is ended by its own steps, never by a drop between them.
        let (this, working) = (self.clone(), Working::begin(&self.working));
        let work = mixdog_rt::spawn("ultracode-agent", TaskClass::Work, async move {
            let _working = working;
            this.asked(args, stop, seen).await
        });
        work.await.unwrap_or_else(|_| Err(NoAnswer::Failed { why: "the agent's task ended without an answer".to_owned(), cause: None }))
    }

    async fn asked(self, args: Value, stop: CancellationToken, mut seen: impl FnMut(&JobMeta)) -> Result<Answer, NoAnswer> {
        let failed = |why: &str| NoAnswer::Failed { why: why.to_owned(), cause: None };
        let reply = match self.runtime.run(&args, &self.caller, &stop).await {
            Err(_) if stop.is_cancelled() => return Err(NoAnswer::stopped()),
            Err(why) => return Err(NoAnswer::Refused(why)),
            Ok(reply) => reply,
        };
        let AgentReply::Task { view, .. } = reply else { return Err(failed("the agent's session is at work on something else")) };
        let row = tokio::select! {
            row = self.board.watch_settled(&view.task_id, |row| seen(&row.meta)) => row,
            () = stop.cancelled() => return Err(self.stopped(&view.task_id).await),
        };
        let row = row.ok_or_else(|| failed("the agent's task is gone"))?;
        let session = row.meta.session_id.filter(|id| !id.is_empty());
        if row.status == "completed" {
            let text = row.result.as_ref().and_then(TaskResult::content).unwrap_or_default().to_owned();
            return Ok(Answer { text, session });
        }
        let cause = session.as_deref().and_then(|id| self.turns.lock().remove(id));
        let cause = if row.status == "cancelled" { Some(TurnCause::Stopped) } else { cause };
        Err(NoAnswer::Failed { why: row.error.filter(|why| !why.is_empty()).unwrap_or_else(|| "the agent failed".to_owned()), cause })
    }

    /// Ends the job of a call nobody waits for any more, and the session it made.
    async fn stopped(&self, task: &str) -> NoAnswer {
        self.board.cancel(task, RUN_STOPPED, CancelNotice::Never);
        if let Some(session) = self.board.wait_settled(task).await.and_then(|row| row.meta.session_id) {
            self.close(&session).await;
        }
        NoAnswer::stopped()
    }

    /// Resolves when no agent works any more, those whose calls were dropped included.
    pub async fn at_rest(&self) {
        let _ = self.working.subscribe().wait_for(|count| *count == 0).await;
    }

    /// The run is done with the agent: it is closed as the head closes one, so that a thousand of them do not stand in its list.
    /// Its session stays to be read, and a worktree of its own only when it holds changes.
    pub async fn close(&self, session: &str) {
        if let Err(why) = self.runtime.close(&serde_json::json!({ "sessionId": session }), &self.caller, false).await {
            tracing::warn!(session, "an agent of an ultracode run was not closed: {why}");
        }
    }
}

/// The head is told of the run, not of each agent.
struct Untold;

impl OwnerNotify for Untold {
    fn notify(&self, _: &str, _: &str, _: &Value) -> bool {
        false
    }
}

/// The turns of a run's agents. Their answers are data for a script, so nothing is written beside them, and what ended a turn
/// that threw is kept for the run.
struct RunTurns {
    inner: Arc<dyn TurnSessions>,
    /// By session.
    causes: Mutex<HashMap<String, TurnCause>>,
}

impl RunTurns {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, TurnCause>> {
        self.causes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Without the answers that the turn went on past.
fn answer_alone(result: &TurnResult) -> TurnResult {
    TurnResult { report_content: None, ..result.clone() }
}

#[async_trait]
impl TurnSessions for RunTurns {
    async fn run_turn(&self, mut request: TurnRequest) -> Result<TurnResult, TurnError> {
        let session = request.session_id.clone();
        if let Some(told) = request.hooks.on_terminal_result.take() {
            request.hooks.on_terminal_result = Some(Arc::new(move |result| told(&answer_alone(result))));
        }
        let ended = self.inner.run_turn(request).await;
        if let Err(TurnError { cause: Some(cause), .. }) = &ended {
            self.lock().insert(session, *cause);
        }
        ended.map(|result| answer_alone(&result))
    }

    fn take_stopped_shell_jobs(&self, session_id: &str) -> StoppedShellJobs {
        self.inner.take_stopped_shell_jobs(session_id)
    }

    async fn message_count(&self, session_id: &str) -> usize {
        self.inner.message_count(session_id).await
    }

    async fn assistant_texts(&self, session_id: &str, start: usize) -> Vec<AssistantText> {
        self.inner.assistant_texts(session_id, start).await
    }

    fn not_done_report(&self, session_id: &str) -> String {
        self.inner.not_done_report(session_id)
    }

    fn unload_runtime(&self, session_id: &str, reason: &str) {
        self.inner.unload_runtime(session_id, reason);
    }

    fn carry_marks(&self, session_id: &str, owner_session_id: &str) {
        self.inner.carry_marks(session_id, owner_session_id);
    }

    fn redact_text(&self, session_id: &str, text: &str) -> String {
        self.inner.redact_text(session_id, text)
    }
}
