//! One run: which agent works when, and how the run ends.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use serde_json::Value;
use tokio::sync::mpsc::unbounded_channel;
use tokio_util::sync::CancellationToken;

use crate::engine;
use crate::engine::Ask;
use crate::engine::Message;
use crate::engine::Reply;
use crate::engine::Work;
use crate::host::AgentAnswer;
use crate::host::AgentCall;
use crate::host::AgentFailure;
use crate::host::Event;
use crate::host::Host;
use crate::journal::Entry;
use crate::journal::Journal;
use crate::schema::Schema;
use crate::script::Script;
use crate::values;

/// How often an agent is told that its answer does not fit its schema.
const CORRECTIONS: u32 = 2;

/// What a run may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Agents at work at the same time. The others wait in the order they were asked for. 0 counts as 1.
    pub at_once: usize,
    /// Agents in all, those taken from an earlier run among them. Past it `agent()` throws.
    pub agents: u32,
    /// Bytes of one prompt, of one agent's answer, and of the result.
    pub value_bytes: usize,
    /// Bytes of all log lines and phase titles together. What comes after is not told.
    pub log_bytes: usize,
    /// Iterations of the loops of one function call.
    pub loop_iterations: u64,
    /// Function calls inside one another.
    pub recursion: usize,
    /// Instructions of the whole run, which end what the two bounds above let through. A release build does about 250 million a second.
    pub instructions: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { at_once: 8, agents: 1_000, value_bytes: 1 << 20, log_bytes: 1 << 20, loop_iterations: 1_000_000, recursion: 512, instructions: 500_000_000 }
    }
}

/// A script and what it is run with.
pub struct Run {
    pub script: Script,
    /// What the script finds as `args`; `Null` is `undefined` there.
    pub args: Value,
    /// The tokens it may spend, by [`Host::spent`]. At or past it `agent()` throws.
    pub budget: Option<u64>,
    pub limits: Limits,
    pub journal: Box<dyn Journal>,
    /// The entries of the journal this run starts again from, in the order they were kept. The answers of the first calls are taken
    /// from it for as long as each call asks what it asked then; the first that does not, or that has no answer, and every one
    /// after it go to the host.
    pub earlier: Vec<Entry>,
}

/// Why a run has no result.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    #[error("the run was stopped")]
    Stopped,
    /// The script threw and did not catch it.
    #[error("{}{message}", at(line))]
    Threw { message: String, line: Option<u32> },
    /// The script did more than [`Limits`] lets it: it was ended, and could not catch it.
    #[error("{}the script {message}", at(line))]
    Limit { message: String, line: Option<u32> },
    /// What the script returned, or `args`, is not a value JSON can hold.
    #[error("{0}")]
    Value(String),
    /// The script waits for a promise that nothing is left to settle.
    #[error("the script waits for a promise that nothing will settle: no agent is at work any more")]
    Stuck,
    /// The engine itself failed.
    #[error("the script engine failed: {0}")]
    Engine(String),
}

fn at(line: &Option<u32>) -> String {
    line.map(|line| format!("line {line}: ")).unwrap_or_default()
}

/// Tells the script's thread that nobody waits for it any more.
struct Closed(Arc<AtomicBool>);

impl Drop for Closed {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Runs a script to its result.
///
/// The agents are part of this future: when it is dropped, or ends because `cancel` was cancelled or the script returned without
/// waiting for them, they are dropped with it. The script's thread is not waited for then. It ends at its next `await`, call or, if
/// it computes without either, at its bound of instructions.
///
/// In a build with `panic = "abort"`, which a release of the core is, a panic of the JavaScript engine ends the process; only a
/// build that unwinds makes it a [`RunError::Engine`].
pub async fn run(run: Run, host: Arc<dyn Host>, cancel: CancellationToken) -> Result<Value, RunError> {
    if cancel.is_cancelled() {
        return Err(RunError::Stopped);
    }
    if !values::is_shallow(&run.args) {
        return Err(RunError::Value(format!("args nests deeper than {} levels", values::DEPTH)));
    }
    let Run { script, args, budget, limits, journal, earlier } = run;
    let (messages, mut inbox) = unbounded_channel();
    let (replies, replied) = channel();
    let closed = Closed(Arc::default());
    let work = Work { program: script.program(), args, budget, limits, journal, earlier, host: host.clone(), closed: closed.0.clone(), messages, replied };
    engine::start(work).map_err(|error| RunError::Engine(format!("its thread did not start: {error}")))?;

    let mut waiting = VecDeque::<Ask>::new();
    let mut working = FuturesUnordered::new();
    loop {
        while working.len() < limits.at_once.max(1) {
            let Some(ask) = waiting.pop_front() else { break };
            let index = ask.call.index;
            // The budget was there when the script asked, and others spent it while this call waited.
            if budget.is_some_and(|total| host.spent() >= total) {
                let why = engine::BUDGET_SPENT.to_owned();
                host.event(Event::AgentEnded { index, result: Err(AgentFailure::Failed(why.clone())) });
                let _ = replies.send((index, Reply::Threw(why)));
                continue;
            }
            host.event(Event::AgentStarted { index });
            let answer = answer(ask, &*host, limits.value_bytes);
            working.push(async move { (index, answer.await) });
        }
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(RunError::Stopped),
            message = inbox.recv() => match message {
                Some(Message::Event(event)) => host.event(event),
                Some(Message::Ask(ask)) => {
                    host.event(Event::AgentQueued(ask.call.clone()));
                    waiting.push_back(ask);
                }
                Some(Message::Done(result)) => return result,
                None => return Err(RunError::Engine("its thread ended without a result".to_owned())),
            },
            Some((index, reply)) = working.next(), if !working.is_empty() => {
                let result = match &reply {
                    Reply::Answered { .. } => Ok(()),
                    Reply::Nothing(failure) => Err(failure.clone()),
                    Reply::Threw(why) => Err(AgentFailure::Failed(why.clone())),
                };
                host.event(Event::AgentEnded { index, result });
                let _ = replies.send((index, reply));
            }
        }
    }
}

/// One agent, asked until its answer fits.
async fn answer(ask: Ask, host: &dyn Host, most: usize) -> Reply {
    let Ask { call, schema } = ask;
    let mut result = host.agent(&call).await;
    let mut corrections = 0;
    loop {
        let answer = match result {
            Ok(answer) => answer,
            Err(AgentFailure::Refused(why)) => return Reply::Threw(why),
            Err(failure) => return Reply::Nothing(failure),
        };
        let Some(schema) = &schema else {
            return Reply::Answered { value: Value::String(clip(answer.text, most)), session: answer.session };
        };
        let complaint = match read(schema, &answer, most) {
            Ok(value) => return Reply::Answered { value, session: answer.session },
            Err(complaint) => complaint,
        };
        if corrections == CORRECTIONS {
            return Reply::Threw(format!("{} did not answer as its schema wants, after {CORRECTIONS} corrections. {complaint}", name(&call)));
        }
        corrections += 1;
        result = host.correct(&call, &answer, &complaint).await;
    }
}

fn read(schema: &Schema, answer: &AgentAnswer, most: usize) -> Result<Value, String> {
    if answer.text.len() > most {
        return Err(format!(
            "Your last message has {} bytes, and at most {most} are read. Answer in a shorter one.\n\n{}",
            answer.text.len(),
            schema.paragraph()
        ));
    }
    schema.read(&answer.text)
}

fn name(call: &AgentCall) -> String {
    match &call.label {
        Some(label) => format!("agent {} ({label})", call.index),
        None => format!("agent {}", call.index),
    }
}

/// `text` in at most about `most` bytes, and a last line that says so when some is gone.
fn clip(mut text: String, most: usize) -> String {
    let length = text.len();
    if length > most {
        text.truncate(text.floor_char_boundary(most));
        text.push_str(&format!("\n[cut here: the answer has {length} bytes, and at most {most} are kept]"));
    }
    text
}
