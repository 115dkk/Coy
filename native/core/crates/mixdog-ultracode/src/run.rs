//! One run, as the core conducts it: which agent works when, what is kept, and how the run ends. The script is in a process of
//! its own (`worker.rs`), and what comes from there is a stranger's: this decides everything, and believes nothing.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::mpsc::Sender;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use mixdog_rt::time::Instant;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::child::Child;
use crate::child::Heard as FromChild;
use crate::child::Order;
use crate::child::say;
use crate::engine::MESSAGE;
use crate::host::AgentAnswer;
use crate::host::AgentCall;
use crate::host::AgentFailure;
use crate::host::Event;
use crate::host::Host;
use crate::journal;
use crate::journal::Earlier;
use crate::journal::Entry;
use crate::journal::Journal;
use crate::journal::Outcome;
use crate::journal::Taken;
use crate::schema;
use crate::script::Script;
use crate::values;
use crate::wire::Begin;
use crate::wire::FromEngine;
use crate::wire::Heard;
use crate::wire::Reply;
use crate::wire::ToEngine;

/// How often an agent is told that its answer does not fit its schema.
const CORRECTIONS: u32 = 2;
/// Bytes of the calls that wait or work, all together. The core holds them.
const HELD: usize = 64 << 20;

const BUDGET_SPENT: &str = "the token budget of this run is spent, so no more agents are asked";

/// What a script may use inside its engine, and what a run may use. What it takes of the machine is bounded by its process
/// ([`Engine`](crate::Engine)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    /// Agents at work at the same time. The others wait in the order they were asked for. 0 counts as 1.
    pub at_once: usize,
    /// Agents in all, those taken from an earlier run among them. Past it `agent()` throws.
    pub agents: u32,
    /// Bytes of one prompt, of one agent's answer, and of the result: at most [`Limits::MOST`].
    pub value_bytes: usize,
    /// Bytes of all log lines and phase titles together. What comes after is not told.
    pub log_bytes: usize,
    /// Iterations of the loops of one function call.
    pub loop_iterations: u64,
    /// Function calls inside one another.
    pub recursion: usize,
    /// Instructions of the whole run. Without a bound here, since the process of a run has a clock for what the two bounds above let
    /// through, and that one starts anew with each thing the script asks for.
    pub instructions: usize,
}

impl Limits {
    pub const MOST: usize = 1 << 20;
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            at_once: 8,
            agents: 1_000,
            value_bytes: Limits::MOST,
            log_bytes: 1 << 20,
            loop_iterations: 1_000_000,
            recursion: 512,
            instructions: usize::MAX,
        }
    }
}

/// Bytes the log still takes.
pub(crate) struct LogRoom(pub usize);

impl LogRoom {
    /// `text` as far as the log still takes it, and `None` once it is full.
    pub fn take(&mut self, mut text: String) -> Option<String> {
        if self.0 == 0 {
            return None;
        }
        let cost = LogRoom::cost(&text);
        if cost > self.0 {
            text.truncate(text.floor_char_boundary(self.0));
            text.push_str(LogRoom::FULL);
            self.0 = 0;
        } else {
            self.0 -= cost;
        }
        Some(text)
    }

    const FULL: &str = " [the log is full: nothing after this is told]";

    /// An empty line is an event too.
    fn cost(text: &str) -> usize {
        text.len().saturating_add(16)
    }
}

/// A script and what it is run with.
pub struct Run {
    /// Its process is already there, and waits.
    pub script: Script,
    /// What the script finds as `args`; `Null` is `undefined` there.
    pub args: Value,
    /// The tokens it may spend, by [`Host::spent`]. At or past it `agent()` throws.
    pub budget: Option<u64>,
    pub limits: Limits,
    pub journal: Box<dyn Journal>,
    /// The entries of the journal this run starts again from, in the order they were kept. The answers of the first calls are taken
    /// from it for as long as each call asks what it asked then; the first that does not, or that has no answer, and every one
    /// after it go to the host. `journal` begins with the same entries.
    pub earlier: Vec<Entry>,
}

/// Why a run has no result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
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
    /// The process of the script needed more memory than it may have.
    #[error("the script needed more than {mebibytes} MiB of memory")]
    Memory { mebibytes: u64 },
    /// It overflowed the stack, in native code: calls of its own inside one another are a [`RunError::Limit`].
    #[error("the script nested calls or values deeper than the engine can follow, as a getter, a `toJSON` or a replacer does that always gives a new object")]
    Depth,
    #[error("the script computed for {seconds} s without asking for an agent")]
    Computed { seconds: u64 },
    /// The process said nothing for so long although it was to say something, and did not end itself.
    #[error("the process of the script did not answer for {seconds} s")]
    Silent { seconds: u64 },
    /// The process ended for a reason of its own, which this names when it is known.
    #[error("the process of the script ended unexpectedly{0}")]
    Died(String),
    /// The engine itself failed.
    #[error("the script engine failed: {0}")]
    Engine(String),
}

fn at(line: &Option<u32>) -> String {
    line.map(|line| format!("line {line}: ")).unwrap_or_default()
}

/// The agents' answers on their way to being compared with their schemas, which the process of the script does.
struct Checks {
    orders: Option<Sender<Order>>,
    open: Mutex<HashMap<u32, oneshot::Sender<Result<Value, String>>>>,
}

impl Checks {
    fn open(&self) -> std::sync::MutexGuard<'_, HashMap<u32, oneshot::Sender<Result<Value, String>>>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The value in an answer to `call`, or a complaint for its agent. Without an answer the process is gone, and the run ends.
    async fn read(&self, call: &AgentCall, text: String) -> Result<Value, String> {
        let (tell, told) = oneshot::channel();
        self.open().insert(call.index, tell);
        if let Some(orders) = &self.orders {
            say(orders, &ToEngine::Check { index: call.index, text });
        }
        match told.await {
            Ok(result) => result,
            Err(_) => std::future::pending().await,
        }
    }
}

/// How an agent's call ended.
enum Ended {
    Answered {
        value: Value,
        session: Option<String>,
    },
    /// The script gets `null`.
    Nothing(AgentFailure),
    Threw(String),
}

/// Runs a script to its result.
///
/// The agents are part of this future: when it is dropped, or ends because `cancel` was cancelled or the script returned without
/// waiting for them, they are dropped with it, and so is the script's process. When it returns, that process is gone and the
/// journal is written.
pub async fn run(run: Run, host: Arc<dyn Host>, cancel: CancellationToken) -> Result<Value, RunError> {
    let Run { script, args, budget, limits, journal, earlier } = run;
    let mut child = script.child;
    child.order(Order::Journal(journal));
    let result = if cancel.is_cancelled() {
        Err(RunError::Stopped)
    } else if !values::is_shallow(&args) {
        Err(RunError::Value(format!("args nests deeper than {} levels", values::DEPTH)))
    } else {
        let limits = Limits { value_bytes: limits.value_bytes.min(Limits::MOST), ..limits };
        child.say(&ToEngine::Begin(Begin { args, budget, spent: host.spent(), limits }));
        let conductor = Conductor {
            host: &*host,
            budget,
            limits,
            next: 0,
            log: limits.log_bytes.saturating_add(LogRoom::FULL.len() + 16),
            earlier: Earlier::new(earlier),
            kept: BTreeMap::new(),
            refused: VecDeque::new(),
            waiting: VecDeque::new(),
            digests: HashMap::new(),
            held: 0,
            settled: VecDeque::new(),
        };
        conductor.conduct(&mut child, &cancel).await
    };
    if let Some(error) = child.end().await {
        host.event(Event::Log(format!("the journal could not be written, so a run that starts again from here asks for these answers anew: {error}")));
    }
    result
}

struct Conductor<'a> {
    host: &'a dyn Host,
    budget: Option<u64>,
    limits: Limits,
    /// The index of the next call.
    next: u32,
    /// What the log may still cost.
    log: usize,
    earlier: Earlier,
    /// Answers of the earlier run that the script has not got yet, by their place in its journal.
    kept: BTreeMap<usize, Entry>,
    /// Calls that throw without an agent having been asked for.
    refused: VecDeque<(u32, String)>,
    waiting: VecDeque<Arc<AgentCall>>,
    /// Of the calls that wait or work, or whose end the script has not heard.
    digests: HashMap<u32, String>,
    /// Bytes of the calls that wait or work.
    held: usize,
    /// Calls that ended and whose end the script has not heard, in the order they ended.
    settled: VecDeque<(u32, Ended)>,
}

/// Why the process is no longer to be believed.
fn broke(why: &str) -> RunError {
    RunError::Engine(format!("its process said what no engine says: {why}"))
}

/// What `call` takes while the core holds it.
fn size(call: &AgentCall) -> usize {
    let AgentCall { index: _, prompt, label, phase, schema, model, provider, effort, agent, isolated: _ } = call;
    let texts = [label, phase, model, provider, effort, agent].into_iter().flatten().map(String::len).sum::<usize>();
    prompt.len() + texts + schema.as_ref().map_or(0, |schema| schema.to_string().len())
}

impl Conductor<'_> {
    async fn conduct(mut self, child: &mut Child, cancel: &CancellationToken) -> Result<Value, RunError> {
        let checks = Checks { orders: child.orders(), open: Mutex::default() };
        let result = self.go(child, &checks, cancel).await;
        // The answers of agents that were done before the run was: a run that starts again may want them.
        for (index, outcome) in std::mem::take(&mut self.settled) {
            self.keep(child, index, &outcome);
        }
        result
    }

    async fn go(&mut self, child: &mut Child, checks: &Checks, cancel: &CancellationToken) -> Result<Value, RunError> {
        let mut working = FuturesUnordered::new();
        // Whether the script waits for an answer, and when the process last said something.
        let mut waits = false;
        let mut heard_at = Instant::now();
        let silence = child.silence;
        loop {
            while working.len() < self.limits.at_once.max(1) {
                let Some(call) = self.waiting.pop_front() else { break };
                let index = call.index;
                // The budget was there when the script asked, and others spent it while this call waited.
                if self.is_spent() {
                    let why = BUDGET_SPENT.to_owned();
                    self.settle(index, size(&call), Ended::Threw(why));
                    continue;
                }
                self.host.event(Event::AgentStarted { index });
                let (host, most) = (self.host, self.limits.value_bytes);
                working.push(async move { (index, size(&call), answer(&call, host, checks, most).await) });
            }
            if waits {
                match self.next_answer(child) {
                    Some((index, reply)) => {
                        child.say(&ToEngine::Answer(Heard { index, reply, spent: self.host.spent() }));
                        waits = false;
                        heard_at = Instant::now();
                    }
                    // Nothing waits here either: there would have been room for it.
                    None if working.is_empty() => return Err(RunError::Stuck),
                    None => {}
                }
            }
            let owes = !waits || !checks.open().is_empty();
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(RunError::Stopped),
                heard = child.hear() => {
                    heard_at = Instant::now();
                    match heard {
                        FromChild::Said(FromEngine::Waits) if !waits => waits = true,
                        FromChild::Said(FromEngine::Ended(result)) if !waits => return self.accept(result),
                        FromChild::Said(FromEngine::Checked { index, result }) => {
                            let tell = checks.open().remove(&index).ok_or_else(|| broke("an answer was checked twice"))?;
                            let _ = tell.send(result);
                        }
                        FromChild::Said(message) if !waits => self.hear(child, message)?,
                        FromChild::Said(_) => return Err(broke("it went on without an answer")),
                        FromChild::Broke(why) => return Err(broke(&why)),
                        FromChild::Gone => return Err(child.fate().await),
                    }
                }
                Some((index, size, outcome)) = working.next(), if !working.is_empty() => self.settle(index, size, outcome),
                () = mixdog_rt::time::sleep_until(heard_at + silence), if owes => {
                    return Err(RunError::Silent { seconds: silence.as_secs() });
                }
            }
        }
    }

    fn is_spent(&self) -> bool {
        self.budget.is_some_and(|total| self.host.spent() >= total)
    }

    /// Something the script did.
    fn hear(&mut self, child: &Child, message: FromEngine) -> Result<(), RunError> {
        match message {
            FromEngine::Phase(title) => {
                self.charge(&title)?;
                self.host.event(Event::Phase(title));
            }
            FromEngine::Log(line) => {
                self.charge(&line)?;
                self.host.event(Event::Log(line));
            }
            FromEngine::Ask(call) => self.ask(child, call)?,
            _ => return Err(broke("something out of its turn")),
        }
        Ok(())
    }

    /// The engine counts the same, so only a broken one goes past it.
    fn charge(&mut self, line: &str) -> Result<(), RunError> {
        self.log = self.log.checked_sub(LogRoom::cost(line)).ok_or_else(|| broke("more log lines than it may"))?;
        Ok(())
    }

    fn ask(&mut self, child: &Child, call: AgentCall) -> Result<(), RunError> {
        let (index, size) = (call.index, size(&call));
        if index != self.next || index >= self.limits.agents {
            return Err(broke("a call that is not the next one"));
        }
        if call.prompt.trim().is_empty() || call.prompt.len() > self.limits.value_bytes || size > 3 * Limits::MOST {
            return Err(broke("a call of a size there is not"));
        }
        self.next += 1;
        let digest = journal::digest(&call);
        match self.earlier.take(index, &digest) {
            Taken::Kept(place, entry) => {
                let session = if let Outcome::Answer { session, .. } = &entry.outcome { session.clone() } else { None };
                self.kept.insert(place, entry);
                self.host.event(Event::AgentKept { call: Arc::new(call), session });
                return Ok(());
            }
            Taken::Ended => child.order(Order::Void(index)),
            Taken::None => {}
        }
        if self.is_spent() {
            self.refused.push_back((index, BUDGET_SPENT.to_owned()));
        } else if self.held + size > HELD {
            let why = format!("the prompts of the agents that wait take more than {} MiB together: have the agents read files instead", HELD >> 20);
            self.refused.push_back((index, why));
        } else {
            self.held += size;
            self.digests.insert(index, digest);
            let call = Arc::new(call);
            self.host.event(Event::AgentQueued(call.clone()));
            self.waiting.push_back(call);
        }
        Ok(())
    }

    fn settle(&mut self, index: u32, size: usize, outcome: Ended) {
        let result = match &outcome {
            Ended::Answered { .. } => Ok(()),
            Ended::Nothing(failure) => Err(failure.clone()),
            Ended::Threw(why) => Err(AgentFailure::Failed(why.clone())),
        };
        self.held -= size;
        self.host.event(Event::AgentEnded { index, result });
        self.settled.push_back((index, outcome));
    }

    /// The answer the script hears next, which is in the journal then: those of the earlier run in the order it heard them, before
    /// all others. So a script that did not change asks its next agents in the same order as then, and their indexes are the same.
    fn next_answer(&mut self, child: &Child) -> Option<(u32, Reply)> {
        if let Some((index, why)) = self.refused.pop_front() {
            return Some((index, Reply::Threw(why)));
        }
        if let Some((_, Entry { index, outcome: Outcome::Answer { value, .. }, .. })) = self.kept.pop_first() {
            return Some((index, Reply::Answered(value)));
        }
        let (index, outcome) = self.settled.pop_front()?;
        self.keep(child, index, &outcome);
        Some((
            index,
            match outcome {
                Ended::Answered { value, .. } => Reply::Answered(value),
                Ended::Nothing(_) => Reply::Nothing,
                Ended::Threw(why) => Reply::Threw(why),
            },
        ))
    }

    fn keep(&mut self, child: &Child, index: u32, outcome: &Ended) {
        let Some(digest) = self.digests.remove(&index) else { return };
        let outcome = match outcome {
            Ended::Answered { value, session } => Outcome::Answer { value: value.clone(), session: session.clone() },
            Ended::Nothing(AgentFailure::Stopped) => Outcome::Failed("stopped".to_owned()),
            Ended::Nothing(AgentFailure::Failed(why) | AgentFailure::Refused(why)) | Ended::Threw(why) => Outcome::Failed(why.clone()),
        };
        child.order(Order::Keep(Entry { index, digest, outcome }));
    }

    /// The end as the engine tells it, with what only the core can say of it left out.
    fn accept(&self, result: Result<Value, RunError>) -> Result<Value, RunError> {
        let short = |mut text: String| {
            text.truncate(text.floor_char_boundary(MESSAGE));
            text
        };
        match result {
            Ok(value) if values::is_shallow(&value) => Ok(value),
            Ok(_) => Err(broke("a result that nests too deep")),
            Err(RunError::Threw { message, line }) => Err(RunError::Threw { message: short(message), line }),
            Err(RunError::Limit { message, line }) => Err(RunError::Limit { message: short(message), line }),
            Err(RunError::Value(why)) => Err(RunError::Value(short(why))),
            Err(RunError::Engine(why)) => Err(RunError::Engine(short(why))),
            Err(_) => Err(broke("an end that is not its own to tell")),
        }
    }
}

/// One agent, asked until its answer fits.
async fn answer(call: &AgentCall, host: &dyn Host, checks: &Checks, most: usize) -> Ended {
    let mut result = host.agent(call).await;
    let mut corrections = 0;
    loop {
        let answer = match result {
            Ok(answer) => answer,
            Err(AgentFailure::Refused(why)) => return Ended::Threw(why),
            Err(failure) => return Ended::Nothing(failure),
        };
        let Some(schema) = &call.schema else {
            return Ended::Answered { value: Value::String(clip(answer.text, most)), session: answer.session };
        };
        let read = if answer.text.len() > most { Err(too_long(&answer, most, schema)) } else { checks.read(call, answer.text.clone()).await };
        let complaint = match read {
            Ok(value) => return Ended::Answered { value, session: answer.session },
            Err(complaint) => complaint,
        };
        if corrections == CORRECTIONS {
            return Ended::Threw(format!("{} did not answer as its schema wants, after {CORRECTIONS} corrections. {complaint}", name(call)));
        }
        corrections += 1;
        result = host.correct(call, &answer, &complaint).await;
    }
}

fn too_long(answer: &AgentAnswer, most: usize, schema: &Value) -> String {
    let length = answer.text.len();
    format!("Your last message has {length} bytes, and at most {most} are read. Answer in a shorter one.\n\n{}", schema::paragraph(&schema.to_string()))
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
