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
/// Characters of a label, and of the title of a phase. Every telling has all of them in it.
const TITLE: usize = 200;
/// Phases a run can have. An agent of a phase beyond them stands under none.
const PHASES: usize = 200;
/// Characters of a log line and of an agent's error, as the file keeps them.
const LINE: usize = 20_000;
/// Characters of a log line that the head and clients get: each telling has the last lines in it.
const SHOWN_LINE: usize = 2_000;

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

/// `text` in at most `most` characters, and a mark that says so when some is gone.
pub(super) fn cut(text: &str, most: usize) -> String {
    let start = start_of(text, most);
    if start.len() == text.len() { text.to_owned() } else { format!("{start} [cut here: {} characters]", text.chars().count()) }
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
            phases: meta
                .phases
                .iter()
                .take(PHASES)
                .map(|phase| Phase { title: start_of(&phase.title, TITLE).to_owned(), detail: phase.detail.as_deref().map(|detail| cut(detail, SHOWN_LINE)) })
                .collect(),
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
            Event::Phase(title) => drop(self.phase(&shown(&title))),
            Event::Log(line) => self.log.push(cut(&shown(&line), LINE)),
            Event::AgentQueued(call) => self.called(&call, AgentState::Queued, None, shown),
            // The session is the one that answered in the earlier run: it can be read, and a worktree of its own still be there.
            Event::AgentKept { call, session } => self.called(&call, AgentState::Kept, session, shown),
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
                            agent.error = Some(cut(&shown(&why), LINE));
                            AgentState::Failed
                        }
                    };
                }
            }
        }
    }

    /// The run is in this phase, or an agent of it is. Answers its title as it stands in the list.
    fn phase(&mut self, title: &str) -> String {
        let title = start_of(title, TITLE);
        if self.phases.iter().any(|phase| phase.title == title) {
            return title.to_owned();
        }
        // One place is left for the agents of no phase.
        let title = if self.phases.len() < PHASES { title } else { "" };
        if !self.phases.iter().any(|phase| phase.title == title) {
            self.phases.push(Phase { title: title.to_owned(), detail: None });
        }
        title.to_owned()
    }

    fn called(&mut self, call: &AgentCall, state: AgentState, session_id: Option<String>, shown: &dyn Fn(&str) -> String) {
        let phase = self.phase(&shown(call.phase.as_deref().unwrap_or_default()));
        let label = shown(call.label.as_deref().unwrap_or_else(|| call.prompt.lines().next().unwrap_or_default()));
        let most = if call.label.is_some() { TITLE } else { LABEL };
        self.agents.push(Agent {
            index: call.index,
            label: start_of(&label, most).to_owned(),
            phase,
            state,
            session_id,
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

    /// Where the worktrees of these agents lie.
    pub fn found(&mut self, worktrees: Vec<(u32, String)>) {
        for (index, worktree) in worktrees {
            if let Some(agent) = self.agent(index) {
                agent.worktree = Some(worktree);
            }
        }
    }

    pub fn count(&self, state: AgentState) -> usize {
        self.agents.iter().filter(|agent| agent.state == state).count()
    }

    pub fn shown_lines(lines: &[String]) -> Vec<String> {
        lines.iter().map(|line| cut(line, SHOWN_LINE)).collect()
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
            log: Record::shown_lines(&self.log[self.log.len().saturating_sub(LOG_LINES)..]),
            result: self.result.clone(),
            error: self.error.as_deref().map(|error| cut(error, SHOWN_LINE)),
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
            error: self.error.as_deref().map(|error| cut(error, SHOWN_LINE)),
        }
    }
}
