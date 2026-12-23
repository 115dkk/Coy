//! How a run stands: what its file `run.json` keeps, and the view of it that clients and the head get.

use mixdog_app_protocol::v2::ultracode::UltracodeAgent;
pub use mixdog_app_protocol::v2::ultracode::UltracodeAgentState as AgentState;
use mixdog_app_protocol::v2::ultracode::UltracodeCounts;
use mixdog_app_protocol::v2::ultracode::UltracodePhase;
use mixdog_app_protocol::v2::ultracode::UltracodeRun;
pub use mixdog_app_protocol::v2::ultracode::UltracodeRunState as State;
use mixdog_core_api::ids::ThreadId;
use mixdog_ultracode::AgentCall;
use mixdog_ultracode::AgentFailure;
use mixdog_ultracode::Event;
use mixdog_ultracode::Meta;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

/// Log lines of a view, from the newest back.
const LOG_LINES: usize = 50;
/// Characters of the result in a view.
pub(super) const PREVIEW: usize = 4_000;
/// Characters of the prompt that name an agent without a label.
const LABEL: usize = 60;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub index: u32,
    pub label: String,
    /// The title of its phase; empty for none.
    pub phase: String,
    pub state: AgentState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// It works, or worked, in a worktree of its own.
    #[serde(default)]
    pub isolated: bool,
    /// Where that worktree lies, once the agent has ended and left changes in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(default)]
    pub output_tokens: u64,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Phase {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    /// The session that conducts it.
    pub thread_id: String,
    pub name: String,
    pub description: String,
    pub state: State,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    /// The run whose answers it began with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again_from: Option<String>,
    #[serde(default)]
    pub args: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<u64>,
    /// Those of the script's `meta` in their order, then the others as they came up.
    pub phases: Vec<Phase>,
    pub agents: Vec<Agent>,
    pub log: Vec<String>,
    /// The start of the result; the whole is a file of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `text` in at most `most` characters.
pub(super) fn start_of(text: &str, most: usize) -> &str {
    text.char_indices().nth(most).map_or(text, |(at, _)| &text[..at])
}

impl Record {
    pub fn new(id: &str, thread: &str, meta: &Meta, started_at: i64) -> Record {
        Record {
            id: id.to_owned(),
            thread_id: thread.to_owned(),
            name: meta.name.clone(),
            description: meta.description.clone(),
            state: State::Running,
            started_at,
            ended_at: None,
            again_from: None,
            args: Value::Null,
            budget: None,
            phases: meta.phases.iter().map(|phase| Phase { title: phase.title.clone(), detail: phase.detail.clone() }).collect(),
            agents: Vec::new(),
            log: Vec::new(),
            result: None,
            error: None,
        }
    }

    pub fn agent(&mut self, index: u32) -> Option<&mut Agent> {
        self.agents.iter_mut().rev().find(|agent| agent.index == index)
    }

    pub fn output_tokens(&self) -> u64 {
        self.agents.iter().map(|agent| agent.output_tokens).sum()
    }

    /// `shown` is the text without the values the session keeps secret.
    pub fn note(&mut self, event: Event, now: i64, shown: &dyn Fn(&str) -> String) {
        match event {
            Event::Phase(title) => self.phase(&shown(&title)),
            Event::Log(line) => self.log.push(shown(&line)),
            Event::AgentQueued(call) => self.called(&call, AgentState::Queued, shown),
            Event::AgentKept(call) => self.called(&call, AgentState::Kept, shown),
            Event::AgentStarted { index } => {
                if let Some(agent) = self.agent(index) {
                    agent.state = AgentState::Running;
                    agent.started_at = Some(now);
                }
            }
            Event::AgentEnded { index, result } => {
                if let Some(agent) = self.agent(index) {
                    agent.ended_at = Some(now);
                    agent.state = match result {
                        Ok(()) => AgentState::Done,
                        Err(AgentFailure::Stopped) => AgentState::Stopped,
                        Err(AgentFailure::Failed(why) | AgentFailure::Refused(why)) => {
                            agent.error = Some(shown(&why));
                            AgentState::Failed
                        }
                    };
                }
            }
        }
    }

    fn phase(&mut self, title: &str) {
        if !self.phases.iter().any(|phase| phase.title == title) {
            self.phases.push(Phase { title: title.to_owned(), detail: None });
        }
    }

    fn called(&mut self, call: &AgentCall, state: AgentState, shown: &dyn Fn(&str) -> String) {
        let phase = shown(call.phase.as_deref().unwrap_or_default());
        self.phase(&phase);
        let label = shown(call.label.as_deref().unwrap_or_else(|| call.prompt.lines().next().unwrap_or_default()));
        self.agents.push(Agent {
            index: call.index,
            label: if call.label.is_some() { label } else { start_of(&label, LABEL).to_owned() },
            phase,
            state,
            session_id: None,
            model: None,
            started_at: None,
            ended_at: None,
            error: None,
            isolated: call.isolated,
            worktree: None,
            output_tokens: 0,
        });
    }

    /// Nothing of the run works any more: what still did, or waited to, was stopped with it.
    pub fn end(&mut self, state: State, at: i64) {
        self.state = state;
        self.ended_at = Some(at);
        for agent in self.agents.iter_mut().filter(|agent| matches!(agent.state, AgentState::Queued | AgentState::Running)) {
            agent.state = AgentState::Stopped;
            agent.ended_at = Some(at);
        }
    }

    pub fn count(&self, state: AgentState) -> usize {
        self.agents.iter().filter(|agent| agent.state == state).count()
    }

    /// The run as clients see it.
    pub fn view(&self) -> UltracodeRun {
        let phase = |phase: &Phase| UltracodePhase {
            title: phase.title.clone(),
            detail: phase.detail.clone(),
            agents: self.agents.iter().filter(|agent| agent.phase == phase.title).map(Agent::view).collect(),
        };
        let count = |state: AgentState| u32::try_from(self.count(state)).unwrap_or(u32::MAX);
        UltracodeRun {
            id: self.id.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            state: self.state,
            started_at: self.started_at,
            ended_at: self.ended_at,
            phases: self.phases.iter().map(phase).collect(),
            agents: UltracodeCounts {
                queued: count(AgentState::Queued),
                running: count(AgentState::Running),
                done: count(AgentState::Done),
                failed: count(AgentState::Failed) + count(AgentState::Stopped),
                kept: count(AgentState::Kept),
            },
            output_tokens: self.output_tokens(),
            budget: self.budget,
            log: self.log[self.log.len().saturating_sub(LOG_LINES)..].to_vec(),
            result: self.result.clone(),
            error: self.error.clone(),
        }
    }
}

impl Agent {
    fn view(&self) -> UltracodeAgent {
        UltracodeAgent {
            index: self.index,
            label: self.label.clone(),
            state: self.state,
            session_id: self.session_id.as_deref().map(ThreadId::from),
            model: self.model.clone(),
            started_at: self.started_at,
            ended_at: self.ended_at,
            error: self.error.clone(),
        }
    }
}
