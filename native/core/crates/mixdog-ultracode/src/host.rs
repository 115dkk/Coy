//! What a script asks of the world.

use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

/// Runs the agents of a script and hears what happens.
#[async_trait]
pub trait Host: Send + Sync {
    /// One agent, from its prompt to its last text. Dropping the future stops the agent.
    async fn agent(&self, call: &AgentCall) -> Result<AgentAnswer, AgentFailure>;

    /// The agent of `call` answered something that is not what its schema wants. `complaint` says what is wrong, in words for
    /// the agent, and goes to that same agent if it can still be asked. Dropping the future stops the agent.
    async fn correct(&self, call: &AgentCall, answer: &AgentAnswer, complaint: &str) -> Result<AgentAnswer, AgentFailure>;

    /// Called in the order things happen, from the task that polls the run: it must not block.
    fn event(&self, event: Event);

    /// Tokens the run spent so far. The script sees what this was when it last heard an answer.
    fn spent(&self) -> u64;
}

/// One call of `agent()`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentCall {
    /// Its place among the calls of the run, from 0.
    pub index: u32,
    /// What the agent is told, the paragraph about its schema included.
    pub prompt: String,
    pub label: Option<String>,
    /// `opts.phase`, or the phase the script was in.
    pub phase: Option<String>,
    /// The JSON Schema of the answer. The engine checks it; the host needs it only if its provider can enforce one.
    pub schema: Option<Value>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub effort: Option<String>,
    /// `opts.agentType`: which kind of agent.
    pub agent: Option<String>,
    /// `opts.isolation: 'worktree'`: the agent works in a worktree of its own.
    pub isolated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentAnswer {
    /// The last text the agent wrote.
    pub text: String,
    /// The session it worked in. The engine only writes it into the journal.
    pub session: Option<String>,
}

/// Why an agent has no answer. The script gets `null`, but for a call that was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentFailure {
    /// A person stopped it.
    Stopped,
    Failed(String),
    /// The call asked for something there is none of, such as a model or a kind of agent: `agent()` throws this sentence, because the
    /// script is what has to change.
    Refused(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The script went on to this phase.
    Phase(String),
    Log(String),
    /// An agent was asked for and waits for its turn.
    AgentQueued(Arc<AgentCall>),
    AgentStarted {
        index: u32,
    },
    /// It has its answer, or has none. A call that ends without having started ran out of budget while it waited.
    AgentEnded {
        index: u32,
        result: Result<(), AgentFailure>,
    },
    /// The answer came from the journal of an earlier run. No agent works for this call; `session` is the one that did then.
    AgentKept {
        call: Arc<AgentCall>,
        session: Option<String>,
    },
}
