//! A host whose agents say what a test tells them to, when it tells them to.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::SeqCst;

use async_trait::async_trait;
use mixdog_ultracode::AgentAnswer;
use mixdog_ultracode::AgentCall;
use mixdog_ultracode::AgentFailure;
use mixdog_ultracode::Engine;
use mixdog_ultracode::Entry;
use mixdog_ultracode::Event;
use mixdog_ultracode::Host;
use mixdog_ultracode::Journal;
use mixdog_ultracode::Limits;
use mixdog_ultracode::Outcome;
use mixdog_ultracode::OwnedCommand;
use mixdog_ultracode::Run;
use mixdog_ultracode::RunError;
use mixdog_ultracode::Script;
use mixdog_ultracode::run;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

/// What an agent does with a prompt.
pub enum Act {
    Say(String),
    /// Says it once the test opened the gate of this name.
    SayAfter(&'static str, String),
    Fail(&'static str),
    Stop,
    Refuse(&'static str),
    /// Works until it is dropped.
    Never,
}

pub fn say(text: impl Into<String>) -> Act {
    Act::Say(text.into())
}

pub struct Fake {
    act: Box<dyn Fn(&AgentCall) -> Act + Send + Sync>,
    /// What the agents answer when they are corrected, in order.
    pub corrected: Mutex<VecDeque<Result<String, AgentFailure>>>,
    pub complaints: Mutex<Vec<String>>,
    pub calls: Mutex<Vec<AgentCall>>,
    pub spent: AtomicU64,
    /// Tokens one agent costs.
    pub cost: AtomicU64,
    gates: Mutex<HashMap<&'static str, Arc<Semaphore>>>,
    events: watch::Sender<Vec<Event>>,
    pub at_work: AtomicUsize,
    pub most_at_work: AtomicUsize,
}

/// Counts an agent until it is done or dropped.
struct AtWork<'a>(&'a Fake);

impl Drop for AtWork<'_> {
    fn drop(&mut self) {
        self.0.at_work.fetch_sub(1, SeqCst);
    }
}

impl Fake {
    pub fn new(act: impl Fn(&AgentCall) -> Act + Send + Sync + 'static) -> Arc<Fake> {
        Arc::new(Fake {
            act: Box::new(act),
            corrected: Mutex::default(),
            complaints: Mutex::default(),
            calls: Mutex::default(),
            spent: AtomicU64::new(0),
            cost: AtomicU64::new(0),
            gates: Mutex::default(),
            events: watch::Sender::new(Vec::new()),
            at_work: AtomicUsize::new(0),
            most_at_work: AtomicUsize::new(0),
        })
    }

    /// Agents that repeat their prompt.
    pub fn echo() -> Arc<Fake> {
        Fake::new(|call| say(format!("<{}>", call.prompt)))
    }

    fn gate(&self, name: &'static str) -> Arc<Semaphore> {
        self.gates.lock().unwrap().entry(name).or_insert_with(|| Arc::new(Semaphore::new(0))).clone()
    }

    pub fn open(&self, name: &'static str) {
        self.gate(name).add_permits(Semaphore::MAX_PERMITS / 2);
    }

    /// Waits until the events so far are as `enough` wants them.
    pub async fn until(&self, enough: impl Fn(&[Event]) -> bool) {
        self.events.subscribe().wait_for(|events| enough(events)).await.unwrap();
    }

    /// Waits until agent `index` works.
    pub async fn started(&self, index: u32) {
        self.until(|events| events.contains(&Event::AgentStarted { index })).await;
    }

    pub fn events(&self) -> Vec<Event> {
        self.events.borrow().clone()
    }

    pub fn log(&self) -> Vec<String> {
        self.events().into_iter().filter_map(|event| if let Event::Log(line) = event { Some(line) } else { None }).collect()
    }

    pub fn prompts(&self) -> Vec<String> {
        self.calls.lock().unwrap().iter().map(|call| call.prompt.clone()).collect()
    }

    fn answer(&self, text: String) -> AgentAnswer {
        AgentAnswer { text, session: Some("session".to_owned()) }
    }
}

#[async_trait]
impl Host for Fake {
    async fn agent(&self, call: &AgentCall) -> Result<AgentAnswer, AgentFailure> {
        self.calls.lock().unwrap().push(call.clone());
        self.most_at_work.fetch_max(self.at_work.fetch_add(1, SeqCst) + 1, SeqCst);
        let _at_work = AtWork(self);
        let text = match (self.act)(call) {
            Act::Say(text) => text,
            Act::SayAfter(gate, text) => {
                self.gate(gate).acquire().await.unwrap().forget();
                text
            }
            Act::Fail(why) => return Err(AgentFailure::Failed(why.to_owned())),
            Act::Stop => return Err(AgentFailure::Stopped),
            Act::Refuse(why) => return Err(AgentFailure::Refused(why.to_owned())),
            Act::Never => std::future::pending().await,
        };
        self.spent.fetch_add(self.cost.load(SeqCst), SeqCst);
        Ok(self.answer(text))
    }

    async fn correct(&self, _call: &AgentCall, _answer: &AgentAnswer, complaint: &str) -> Result<AgentAnswer, AgentFailure> {
        self.complaints.lock().unwrap().push(complaint.to_owned());
        let next = self.corrected.lock().unwrap().pop_front();
        next.expect("no correction was expected").map(|text| self.answer(text))
    }

    fn event(&self, event: Event) {
        self.events.send_modify(|events| events.push(event));
    }

    fn spent(&self) -> u64 {
        self.spent.load(SeqCst)
    }
}

/// A journal a test can read while the run still writes it.
#[derive(Clone, Default)]
pub struct Notes(pub Arc<Mutex<Vec<Entry>>>);

impl Notes {
    /// One that begins with the answers of the run before, as [`Journal`] wants it.
    pub fn after(earlier: &[Entry]) -> Notes {
        Notes(Arc::new(Mutex::new(earlier.iter().filter(|entry| matches!(entry.outcome, Outcome::Answer { .. })).cloned().collect())))
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.0.lock().unwrap().clone()
    }
}

impl Journal for Notes {
    fn keep(&mut self, entry: &Entry) -> io::Result<()> {
        self.0.lock().unwrap().push(entry.clone());
        Ok(())
    }

    fn void(&mut self, from: u32) -> io::Result<()> {
        self.0.lock().unwrap().retain(|entry| entry.index < from);
        Ok(())
    }
}

/// The engine as the core starts it: a process of its own.
pub fn engine() -> Engine {
    Engine::new(OwnedCommand::new(mixdog_testkit::bin_exe!("ultracode_worker")))
}

pub async fn read(source: &str) -> Script {
    Script::read(&engine(), source).await.unwrap_or_else(|error| panic!("{error}\n{source}"))
}

/// `body` after a `meta` that takes line 1.
pub fn source(body: &str) -> String {
    format!("export const meta = {{ name: 'test', description: 'A test' }}\n{body}")
}

/// A run of `body` with nothing else given.
pub async fn plain(body: &str) -> Run {
    plain_on(&engine(), body).await
}

pub async fn plain_on(engine: &Engine, body: &str) -> Run {
    let source = source(body);
    let script = Script::read(engine, &source).await.unwrap_or_else(|error| panic!("{error}\n{source}"));
    Run { script, args: Value::Null, budget: None, limits: Limits::default(), journal: Box::new(()), earlier: Vec::new() }
}

pub async fn go(host: &Arc<Fake>, body: &str) -> Result<Value, RunError> {
    run(plain(body).await, host.clone(), CancellationToken::new()).await
}

/// The result of `body`, for scripts that ask no agent.
pub async fn value(body: &str) -> Value {
    go(&Fake::echo(), body).await.unwrap_or_else(|error| panic!("{error}\n{body}"))
}

/// The error `body` ends with, as a person reads it.
pub async fn error(body: &str) -> String {
    match go(&Fake::echo(), body).await {
        Ok(value) => panic!("no error, but {value}\n{body}"),
        Err(error) => error.to_string(),
    }
}
