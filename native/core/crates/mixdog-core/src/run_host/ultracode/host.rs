//! What the engine asks of the world while a script runs: agents, and an ear for what happens.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_agent::agent_tool::board::JobMeta;
use mixdog_agent::agent_tool::flow::seams::TurnCause;
use mixdog_agent::agent_tool::run_agents::NoAnswer;
use mixdog_agent::agent_tool::run_agents::RunAgents;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_session::session::Clock;
use mixdog_core_session::session::SessionDirectory;
use mixdog_protocol::ultracode::AGENT_NOTE;
use mixdog_rt::CancellationToken;
use mixdog_ultracode::AgentAnswer;
use mixdog_ultracode::AgentCall;
use mixdog_ultracode::AgentFailure;
use mixdog_ultracode::Event;
use mixdog_ultracode::Host;
use serde_json::Value;
use serde_json::json;
use tokio::task::JoinSet;

use super::Live;
use super::record::AgentState;

/// After this many agents in a row that the provider's account refused, no more are sent after them.
const REFUSALS: u32 = 3;

/// How long the end of a run waits for its agents to stop, as an undo does.
const STOPPING: Duration = Duration::from_secs(15);

pub(super) struct RunHost {
    pub live: Arc<Live>,
    pub agents: RunAgents,
    /// The head.
    pub thread: ThreadId,
    pub directory: Arc<SessionDirectory>,
    pub clock: Arc<dyn Clock>,
    /// Ends the run.
    pub stop: CancellationToken,
    pub refusals: Mutex<Refusals>,
    pub closes: Mutex<JoinSet<()>>,
}

/// The agents in a row that the account was refused for, and for what.
#[derive(Default)]
pub(super) struct Refusals {
    kind: Option<TurnCause>,
    count: u32,
    /// Why the run was given up.
    pub gave_up: Option<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl RunHost {
    async fn ask(&self, call: &AgentCall, args: Value) -> Result<AgentAnswer, AgentFailure> {
        let (live, index, mut known) = (self.live.clone(), call.index, (None, None));
        let seen = move |meta: &JobMeta| {
            let now = (meta.session_id.clone(), meta.model.clone());
            if now != known {
                known.clone_from(&now);
                live.with(|record| {
                    if let Some(agent) = record.agent(index) {
                        (agent.session_id, agent.model) = now;
                    }
                });
            }
        };
        let answer = self.agents.ask(args, seen).await;
        self.count_tokens(index);
        match answer {
            Ok(answer) => {
                *lock(&self.refusals) = Refusals::default();
                Ok(AgentAnswer { text: answer.text, session: answer.session })
            }
            Err(NoAnswer::Refused(why)) => Err(AgentFailure::Refused(why.trim_start_matches("agent spawn: ").to_owned())),
            Err(NoAnswer::Failed { cause: Some(TurnCause::Stopped), .. }) => Err(AgentFailure::Stopped),
            Err(NoAnswer::Failed { why, cause }) => {
                self.failed(&why, cause);
                Err(AgentFailure::Failed(why))
            }
        }
    }

    /// A fan-out of a thousand does not run into the same closed door a thousand times.
    fn failed(&self, why: &str, cause: Option<TurnCause>) {
        let mut refusals = lock(&self.refusals);
        if refusals.kind != cause {
            *refusals = Refusals { kind: cause, ..Refusals::default() };
        }
        // A failure of the agent's own.
        if cause.is_none() {
            return;
        }
        refusals.count += 1;
        if refusals.count >= REFUSALS && refusals.gave_up.is_none() {
            refusals.gave_up = Some(format!("{REFUSALS} agents in a row failed for a reason of the provider's account, so no more were started: {why}"));
            self.stop.cancel();
        }
    }

    fn tokens_of(&self, session: &str) -> Option<u64> {
        let header = self.directory.handle(&ThreadId::from(session))?.header_snapshot();
        header.get("totalOutputTokens").and_then(Value::as_u64)
    }

    /// The count of an agent whose turn is over: its session may be let go of from now on.
    fn count_tokens(&self, index: u32) {
        let session = self.live.with(|record| record.agent(index).and_then(|agent| agent.session_id.clone()));
        if let Some(tokens) = session.and_then(|session| self.tokens_of(&session)) {
            self.live.with(|record| {
                if let Some(agent) = record.agent(index) {
                    agent.output_tokens = tokens;
                }
            });
        }
    }

    /// When this returns no agent works any more and their sessions are closed, unless one takes longer to stop than anybody waits.
    pub async fn end(&self) {
        let mut closes = std::mem::take(&mut *lock(&self.closes));
        let open: Vec<u32> =
            self.live.with(|record| record.agents.iter().filter(|agent| agent.state == AgentState::Running).map(|agent| agent.index).collect());
        for index in open {
            self.count_tokens(index);
        }
        let rest = async {
            self.agents.at_rest().await;
            while closes.join_next().await.is_some() {}
        };
        let _ = mixdog_rt::time::timeout(STOPPING, rest).await;
    }
}

#[async_trait]
impl Host for RunHost {
    async fn agent(&self, call: &AgentCall) -> Result<AgentAnswer, AgentFailure> {
        let agent = self.agents.named(call.agent.as_deref()).await.map_err(AgentFailure::Refused)?;
        let mut args = json!({ "action": "spawn", "agent": agent, "prompt": format!("{}\n\n{AGENT_NOTE}", call.prompt) });
        for (key, value) in [("model", &call.model), ("provider", &call.provider), ("effort", &call.effort)] {
            if let Some(value) = value {
                args[key] = json!(value);
            }
        }
        if call.isolated {
            args["isolation"] = json!("worktree");
        }
        self.ask(call, args).await
    }

    async fn correct(&self, call: &AgentCall, answer: &AgentAnswer, complaint: &str) -> Result<AgentAnswer, AgentFailure> {
        let Some(session) = &answer.session else { return Err(AgentFailure::Failed("its session is not known".to_owned())) };
        self.ask(call, json!({ "action": "send", "sessionId": session, "prompt": complaint })).await
    }

    fn event(&self, event: Event) {
        let ended = if let Event::AgentEnded { index, .. } = &event { Some(*index) } else { None };
        let marks = &self.directory.deps().sensitive;
        let session = self.live.with(|record| {
            record.note(event, self.clock.now_ms(), &|text| marks.redact_text(&self.thread, text));
            ended.and_then(|index| record.agent(index)).and_then(|agent| agent.session_id.clone())
        });
        // The engine asks an agent again only before it says that the agent ended.
        if let Some(session) = session {
            let agents = self.agents.clone();
            lock(&self.closes).spawn(async move { agents.close(&session).await });
        }
    }

    fn spent(&self) -> u64 {
        self.live.with_quietly(|record| {
            let live = |agent: &super::record::Agent| match (&agent.session_id, agent.state) {
                (Some(session), AgentState::Running) => self.tokens_of(session).unwrap_or(agent.output_tokens),
                _ => agent.output_tokens,
            };
            record.agents.iter().map(live).sum()
        })
    }
}
