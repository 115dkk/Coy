//! The script's own thread: the JavaScript engine, what the script can call, and the loop that wakes it.

use std::any::Any;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::io;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;

use boa_engine::Context;
use boa_engine::JsArgs;
use boa_engine::JsError;
use boa_engine::JsNativeError;
use boa_engine::JsObject;
use boa_engine::JsResult;
use boa_engine::JsString;
use boa_engine::JsValue;
use boa_engine::NativeFunction;
use boa_engine::Source;
use boa_engine::builtins::promise::OperationType;
use boa_engine::builtins::promise::Promise;
use boa_engine::builtins::promise::PromiseState;
use boa_engine::builtins::promise::ResolvingFunctions;
use boa_engine::context::HostHooks;
use boa_engine::context::time::FixedClock;
use boa_engine::error::EngineError;
use boa_engine::error::PanicError;
use boa_engine::error::RuntimeLimitError;
use boa_engine::job::Job;
use boa_engine::job::JobExecutor;
use boa_engine::js_string;
use boa_engine::object::FunctionObjectBuilder;
use boa_engine::object::builtins::JsPromise;
use boa_engine::realm::Realm;
use serde_json::Map;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::depth;
use crate::host::AgentCall;
use crate::host::AgentFailure;
use crate::host::Event;
use crate::host::Host;
use crate::journal;
use crate::journal::Earlier;
use crate::journal::Entry;
use crate::journal::Journal;
use crate::journal::Kept;
use crate::journal::Outcome;
use crate::run::Limits;
use crate::run::RunError;
use crate::schema::Schema;
use crate::script::PROGRAM_START;
use crate::values;
use crate::values::Refused;

const PRELUDE: &str = include_str!("prelude.js");
/// What the engine calls the script in a stack trace, so that its lines can be told from the prelude's.
const SCRIPT: &str = "script";

pub(crate) const BUDGET_SPENT: &str = "the token budget of this run is spent, so no more agents are asked";

/// How many errors nobody handled are told at the end of a run.
const UNHANDLED: usize = 5;
/// How many are kept until then. Each can still be handled, and is looked for among the others when it is.
const UNHANDLED_KEPT: usize = 1_000;
/// The longest message of an error, in bytes. A script can throw a text of any length.
const MESSAGE: usize = 4_000;

/// The options of `agent()`.
const OPTIONS: [&str; 8] = ["label", "phase", "schema", "model", "provider", "effort", "agentType", "isolation"];

/// What the script's thread tells the run.
pub(crate) enum Message {
    Event(Event),
    Ask(Ask),
    Done(Result<Value, RunError>),
}

/// An agent to start when its turn comes.
pub(crate) struct Ask {
    pub call: Arc<AgentCall>,
    pub schema: Option<Arc<Schema>>,
}

/// How an agent's call ended.
pub(crate) enum Reply {
    Answered {
        value: Value,
        session: Option<String>,
    },
    /// The script gets `null`.
    Nothing(AgentFailure),
    Threw(String),
}

pub(crate) struct Work {
    pub program: String,
    pub args: Value,
    pub budget: Option<u64>,
    pub limits: Limits,
    pub journal: Box<dyn Journal>,
    pub earlier: Vec<Entry>,
    pub host: Arc<dyn Host>,
    pub closed: Arc<AtomicBool>,
    pub messages: UnboundedSender<Message>,
    pub replied: Receiver<(u32, Reply)>,
}

/// Runs the script on a thread of its own, which tells [`Message::Done`] last.
pub(crate) fn start(work: Work) -> io::Result<()> {
    std::thread::Builder::new().name("ultracode".to_owned()).stack_size(depth::STACK).spawn(move || {
        let messages = work.messages.clone();
        let result = catch_unwind(AssertUnwindSafe(|| conduct(work))).unwrap_or_else(|panic| Err(RunError::Engine(panic_text(&*panic))));
        let _ = messages.send(Message::Done(result));
    })?;
    Ok(())
}

fn panic_text(panic: &(dyn Any + Send)) -> String {
    let text = panic.downcast_ref::<String>().map(String::as_str).or_else(|| panic.downcast_ref::<&str>().copied());
    text.unwrap_or("it panicked").to_owned()
}

/// What the functions of the script reach.
struct Shell {
    program: String,
    host: Arc<dyn Host>,
    closed: Arc<AtomicBool>,
    messages: UnboundedSender<Message>,
    budget: Option<u64>,
    limits: Limits,
    state: RefCell<State>,
}

struct State {
    phase: Option<String>,
    /// The index of the next call.
    next: u32,
    /// The calls the script waits for.
    waiting: HashMap<u32, Waiting>,
    /// Answers from the earlier run that the script has not got yet, by their place in its journal.
    kept: BTreeMap<usize, Entry>,
    earlier: Earlier,
    /// Bytes the log still takes.
    log: usize,
    /// The schemas used so far, by their text: a fan-out asks every agent for the same one.
    schemas: HashMap<String, Arc<Schema>>,
}

struct Waiting {
    digest: String,
    promise: ResolvingFunctions,
    /// The line of the script that asked.
    line: Option<u32>,
}

impl Shell {
    fn of(context: &Context) -> JsResult<Rc<Shell>> {
        let shell = context.get_data::<Rc<Shell>>().cloned().ok_or_else(|| JsError::from(PanicError::new("the engine lost its state")))?;
        // An error of the engine is one the script cannot catch.
        if shell.closed.load(Ordering::Acquire) { Err(PanicError::new("stopped").into()) } else { Ok(shell) }
    }

    fn tell(&self, message: Message) {
        // Nobody listens once the run was dropped, and `closed` says so.
        let _ = self.messages.send(message);
    }

    /// `text` as far as the log still takes it, and `None` once it is full.
    fn charge(&self, mut text: String) -> Option<String> {
        let mut state = self.state.borrow_mut();
        // An empty line is an event too.
        let cost = text.len().saturating_add(16);
        if state.log == 0 {
            return None;
        }
        if cost > state.log {
            text.truncate(text.floor_char_boundary(state.log));
            text.push_str(" [the log is full: nothing after this is told]");
            state.log = 0;
        } else {
            state.log -= cost;
        }
        Some(text)
    }

    fn log(&self, text: String) {
        if let Some(text) = self.charge(text) {
            self.tell(Message::Event(Event::Log(text)));
        }
    }

    /// The call of `agent(prompt, opts)`, without its index. `opts` is JSON by now.
    fn call(&self, prompt: String, opts: &Map<String, Value>) -> Result<(AgentCall, Option<Arc<Schema>>), String> {
        if let Some(unknown) = opts.keys().find(|name| !OPTIONS.contains(&name.as_str())) {
            return Err(format!("agent() has no option `{unknown}`. It has {}", OPTIONS.join(", ")));
        }
        let given = |name: &str| opts.get(name).filter(|value| !value.is_null());
        let text = |name: &str| match given(name) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone()).filter(|text| !text.is_empty())),
            Some(_) => Err(format!("opts.{name} must be a string")),
        };
        let isolated = match given("isolation") {
            None => false,
            Some(Value::String(kind)) if kind == "worktree" => true,
            Some(other) => return Err(format!("opts.isolation can only be 'worktree', and this is {other}")),
        };
        let schema = given("schema").map(|schema| self.schema(schema)).transpose()?;
        let prompt = match &schema {
            Some(schema) => format!("{prompt}\n\n{}", schema.paragraph()),
            None => prompt,
        };
        if prompt.len() > self.limits.value_bytes {
            return Err(format!("the prompt has {} bytes, and at most {} are sent: have the agent read a file instead", prompt.len(), self.limits.value_bytes));
        }
        let state = self.state.borrow();
        let call = AgentCall {
            index: state.next,
            prompt,
            label: text("label")?,
            phase: text("phase")?.or_else(|| state.phase.clone()),
            schema: given("schema").cloned(),
            model: text("model")?,
            provider: text("provider")?,
            effort: text("effort")?,
            agent: text("agentType")?,
            isolated,
        };
        Ok((call, schema))
    }

    fn schema(&self, schema: &Value) -> Result<Arc<Schema>, String> {
        let text = schema.to_string();
        if let Some(known) = self.state.borrow().schemas.get(&text) {
            return Ok(known.clone());
        }
        let schema = Arc::new(Schema::new(schema)?);
        self.state.borrow_mut().schemas.insert(text, schema.clone());
        Ok(schema)
    }
}

/// `agent(prompt, opts)`. The prelude calls it from an async function, so an error here rejects the promise the script gets.
fn ask(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let shell = Shell::of(context)?;
    let bad = |message: String| JsError::from(JsNativeError::typ().with_message(message));
    let prompt = args.get_or_undefined(0).as_string().map(|prompt| values::rust_text(&prompt)).filter(|prompt| !prompt.trim().is_empty());
    let Some(prompt) = prompt else { return Err(bad("agent() takes a prompt first: a string that is not empty".to_owned())) };
    let opts = match values::to_json(args.get_or_undefined(1), "opts", shell.limits.value_bytes, context) {
        Ok(None | Some(Value::Null)) => Map::new(),
        Ok(Some(Value::Object(opts))) => opts,
        Ok(Some(_)) => return Err(bad("agent() takes its options as an object: agent(prompt, { label: '...' })".to_owned())),
        Err(Refused::Value(why)) => return Err(bad(why)),
        Err(Refused::Threw(error)) => return Err(error),
    };
    let (call, schema) = shell.call(prompt, &opts).map_err(bad)?;
    let refused = |message: String| JsError::from(JsNativeError::error().with_message(message));
    if call.index >= shell.limits.agents {
        return Err(refused(format!("this run has asked for {} agents, which is as many as it may", shell.limits.agents)));
    }
    let digest = journal::digest(&call);
    let kept = shell.state.borrow_mut().earlier.take(call.index, &digest);
    if kept.is_none() && shell.budget.is_some_and(|total| shell.host.spent() >= total) {
        return Err(refused(BUDGET_SPENT.to_owned()));
    }
    let (promise, functions) = JsPromise::new_pending(context);
    let line = args.get_or_undefined(2).as_string().and_then(|trace| script_line(&values::rust_text(&trace)));
    let mut state = shell.state.borrow_mut();
    state.next += 1;
    state.waiting.insert(call.index, Waiting { digest, promise: functions, line });
    let call = Arc::new(call);
    match kept {
        Some(Kept { place, entry }) => {
            state.kept.insert(place, entry);
            shell.tell(Message::Event(Event::AgentKept(call)));
        }
        None => shell.tell(Message::Ask(Ask { call, schema })),
    }
    Ok(promise.into())
}

fn enter(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let shell = Shell::of(context)?;
    let mut title = args.get_or_undefined(0).to_string(context).map(|title| values::rust_text(&title))?;
    title.truncate(title.floor_char_boundary(MESSAGE));
    shell.state.borrow_mut().phase = Some(title.clone());
    if let Some(title) = shell.charge(title) {
        shell.tell(Message::Event(Event::Phase(title)));
    }
    Ok(JsValue::undefined())
}

fn say(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let shell = Shell::of(context)?;
    let text = args.get_or_undefined(0).to_string(context)?;
    shell.log(values::rust_text(&text));
    Ok(JsValue::undefined())
}

fn spent(_this: &JsValue, _args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    Ok(JsValue::from(Shell::of(context)?.host.spent() as f64))
}

fn is_deep(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let most = args.get_or_undefined(1).to_u32(context)?;
    Ok(JsValue::from(values::is_deeper_than(args.get_or_undefined(0), most as usize, context)?))
}

/// An error of the script in words, for the log.
fn explain(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let shell = Shell::of(context)?;
    let text = match thrown(args.get_or_undefined(0), &shell, context) {
        RunError::Threw { message, line: Some(line) } => format!("{message} (line {line})"),
        other => other.to_string(),
    };
    Ok(js_string!(text).into())
}

/// What the engine asks of its embedder.
#[derive(Default)]
struct Hooks {
    /// Promises that were rejected with nobody to hear of it.
    unhandled: RefCell<Vec<JsObject>>,
}

impl HostHooks for Hooks {
    fn ensure_can_compile_strings(&self, _: Realm, _: &[JsString], _: &JsString, _: bool, _: &mut Context) -> JsResult<()> {
        Err(JsNativeError::typ().with_message("a script cannot make code out of text: eval and Function are not available").into())
    }

    fn promise_rejection_tracker(&self, promise: &JsObject<Promise>, operation: OperationType, _: &mut Context) {
        let promise = promise.clone().upcast();
        let mut unhandled = self.unhandled.borrow_mut();
        match operation {
            OperationType::Reject if unhandled.len() < UNHANDLED_KEPT => unhandled.push(promise),
            OperationType::Reject => {}
            OperationType::Handle => unhandled.retain(|other| !JsObject::equals(other, &promise)),
        }
    }

    /// The same everywhere, for the reason `Date.now()` is not there.
    fn local_timezone_offset_seconds(&self, _: i64) -> i32 {
        0
    }

    fn max_buffer_size(&self, _: &mut Context) -> u64 {
        64 << 20
    }
}

/// The jobs promises make, in order. The engine offers one that spins while a future is pending; here none ever is.
#[derive(Default)]
struct Queue {
    jobs: RefCell<VecDeque<Job>>,
}

impl Queue {
    /// Runs one job; `false` when there is none.
    fn step(&self, context: &mut Context) -> JsResult<bool> {
        let job = self.jobs.borrow_mut().pop_front();
        match job {
            Some(Job::PromiseJob(job)) => job.call(context)?,
            Some(Job::GenericJob(job)) => job.call(context)?,
            Some(_) => JsValue::undefined(),
            None => return Ok(false),
        };
        Ok(true)
    }
}

impl JobExecutor for Queue {
    fn enqueue_job(self: Rc<Self>, job: Job, _: &mut Context) {
        // The other kinds are timers, futures and the finalizers of garbage, which a script has no way to ask for.
        if matches!(job, Job::PromiseJob(_) | Job::GenericJob(_)) {
            self.jobs.borrow_mut().push_back(job);
        }
    }

    fn run_jobs(self: Rc<Self>, context: &mut Context) -> JsResult<()> {
        while self.step(context)? {}
        Ok(())
    }
}

/// Runs the script to its end.
fn conduct(work: Work) -> Result<Value, RunError> {
    let Work { program, args, budget, limits, mut journal, earlier, host, closed, messages, replied } = work;
    let state = State {
        phase: None,
        next: 0,
        waiting: HashMap::new(),
        kept: BTreeMap::new(),
        earlier: Earlier::new(earlier),
        log: limits.log_bytes,
        schemas: HashMap::new(),
    };
    let shell = Rc::new(Shell { program, host, closed, messages, budget, limits, state: RefCell::new(state) });
    let queue = Rc::new(Queue::default());
    let hooks = Rc::new(Hooks::default());
    let mut keeper = Keeper { journal: &mut *journal, failed: false };

    let result = (|| {
        let mut context = furnish(&shell, &queue, &hooks, &args).map_err(|error| RunError::Engine(error.to_string()))?;
        let context = &mut context;
        let main = Source::from_bytes(shell.program.as_bytes()).with_path(Path::new(SCRIPT));
        let main = context.eval(main).map_err(|error| failure(error, &shell, context))?;
        let main = main.as_promise().ok_or_else(|| RunError::Engine("the script did not start".to_owned()))?;
        loop {
            // What the script can still do without an answer.
            while matches!(main.state(), PromiseState::Pending) {
                if !queue.step(context).map_err(|error| failure(error, &shell, context))? {
                    break;
                }
                if shell.closed.load(Ordering::Acquire) {
                    return Err(RunError::Stopped);
                }
            }
            context.clear_kept_objects();
            match main.state() {
                PromiseState::Pending => {}
                PromiseState::Fulfilled(value) => {
                    tell_unhandled(&hooks, &shell, context);
                    return result(&value, limits.value_bytes, &shell, context);
                }
                PromiseState::Rejected(error) => return Err(thrown(&error, &shell, context)),
            }
            // One answer at a time, and those of the earlier run in the order it heard them. So a script that did not change asks
            // its next agents in the same order as then, and their indexes are the same.
            let kept = shell.state.borrow_mut().kept.pop_first();
            let (index, reply) = match kept {
                Some((_, Entry { index, outcome: Outcome::Answer { value, session }, .. })) => (index, Reply::Answered { value, session }),
                Some(_) => continue,
                None if shell.state.borrow().waiting.is_empty() => return Err(RunError::Stuck),
                None => replied.recv().map_err(|_| RunError::Stopped)?,
            };
            let waiting = shell.state.borrow_mut().waiting.remove(&index);
            if let Some(waiting) = waiting {
                keeper.keep(index, &waiting.digest, &reply, &shell);
                settle(waiting, reply, context).map_err(|error| failure(error, &shell, context))?;
            }
        }
    })();
    // The answers of agents that were done before the run was: a run that starts again may want them.
    for (index, reply) in replied.try_iter() {
        let waiting = shell.state.borrow_mut().waiting.remove(&index);
        if let Some(waiting) = waiting {
            keeper.keep(index, &waiting.digest, &reply, &shell);
        }
    }
    result
}

/// Writes the journal, and tells its first error only.
struct Keeper<'a> {
    journal: &'a mut dyn Journal,
    failed: bool,
}

impl Keeper<'_> {
    fn keep(&mut self, index: u32, digest: &str, reply: &Reply, shell: &Shell) {
        let outcome = match reply {
            Reply::Answered { value, session } => Outcome::Answer { value: value.clone(), session: session.clone() },
            Reply::Nothing(AgentFailure::Stopped) => Outcome::Failed("stopped".to_owned()),
            Reply::Nothing(AgentFailure::Failed(why) | AgentFailure::Refused(why)) | Reply::Threw(why) => Outcome::Failed(why.clone()),
        };
        if let Err(error) = self.journal.keep(&Entry { index, digest: digest.to_owned(), outcome })
            && !std::mem::replace(&mut self.failed, true)
        {
            shell.log(format!("the journal could not be written, so a run that starts again from here asks for these answers anew: {error}"));
        }
    }
}

/// An engine with what a script finds around it.
fn furnish(shell: &Rc<Shell>, queue: &Rc<Queue>, hooks: &Rc<Hooks>, args: &Value) -> JsResult<Context> {
    let mut context = Context::builder()
        .host_hooks(hooks.clone())
        .job_executor(queue.clone())
        .clock(Rc::new(FixedClock::from_millis(0)))
        .can_block(false)
        .instructions_remaining(shell.limits.instructions)
        .build()?;
    let limits = context.runtime_limits_mut();
    limits.set_loop_iteration_limit(shell.limits.loop_iterations);
    limits.set_recursion_limit(shell.limits.recursion);
    // The arguments of a call go through this stack, so `list.push(...items)` needs as much of it as there are items.
    limits.set_stack_size_limit(1 << 20);
    context.insert_data(shell.clone());

    let prelude = context.eval(Source::from_bytes(PRELUDE).with_path(Path::new("ultracode")))?;
    let native = |function, context: &Context| JsValue::from(FunctionObjectBuilder::new(context.realm(), NativeFunction::from_fn_ptr(function)).build());
    let given = [
        native(ask, &context),
        native(enter, &context),
        native(say, &context),
        native(spent, &context),
        native(is_deep, &context),
        native(explain, &context),
        shell.budget.map_or(JsValue::null(), |total| JsValue::from(total as f64)),
        if args.is_null() { JsValue::undefined() } else { JsValue::from_json(args, &mut context)? },
    ];
    let prelude = prelude.as_callable().ok_or_else(|| JsError::from(PanicError::new("the prelude is no function")))?;
    prelude.call(&JsValue::undefined(), &given, &mut context)?;
    // As `Script::read` parsed it.
    context.strict(true);
    Ok(context)
}

/// Gives the script the answer to one call.
fn settle(waiting: Waiting, reply: Reply, context: &mut Context) -> JsResult<()> {
    let ResolvingFunctions { resolve, reject } = &waiting.promise;
    match reply {
        Reply::Answered { value, .. } => {
            let value = JsValue::from_json(&value, context)?;
            resolve.call(&JsValue::undefined(), &[value], context)?;
        }
        Reply::Nothing(_) => {
            resolve.call(&JsValue::undefined(), &[JsValue::null()], context)?;
        }
        Reply::Threw(why) => {
            let error = JsNativeError::error().with_message(why).into_opaque(context);
            if let Some(line) = waiting.line {
                // The error is made long after the call that it is about.
                let stack = js_string!(format!("    at agent ({SCRIPT}:{line}:1)\n"));
                error.create_data_property_or_throw(js_string!("stack"), stack, context)?;
            }
            reject.call(&JsValue::undefined(), &[error.into()], context)?;
        }
    }
    Ok(())
}

/// What the script returned, as JSON.
fn result(value: &JsValue, most: usize, shell: &Shell, context: &mut Context) -> Result<Value, RunError> {
    match values::to_json(value, "the result", most, context) {
        Ok(value) => Ok(value.unwrap_or(Value::Null)),
        Err(Refused::Value(why)) => Err(RunError::Value(why)),
        Err(Refused::Threw(error)) => Err(failure(error, shell, context)),
    }
}

/// An error of an agent nobody waited for would otherwise be lost without a word.
fn tell_unhandled(hooks: &Hooks, shell: &Shell, context: &mut Context) {
    let unhandled = std::mem::take(&mut *hooks.unhandled.borrow_mut());
    for promise in unhandled.into_iter().take(UNHANDLED) {
        if let Ok(promise) = JsPromise::from_object(promise)
            && let PromiseState::Rejected(error) = promise.state()
        {
            shell.log(format!("an error nobody waited for: {}", thrown(&error, shell, context)));
        }
    }
}

/// An error that came out of the engine: of the engine itself, or one the script let through.
fn failure(error: JsError, shell: &Shell, context: &mut Context) -> RunError {
    if shell.closed.load(Ordering::Acquire) {
        return RunError::Stopped;
    }
    let limits = &shell.limits;
    let message = match error.as_engine() {
        Some(EngineError::RuntimeLimit(RuntimeLimitError::LoopIteration)) => {
            format!("went through a loop more than {} times in one function call", limits.loop_iterations)
        }
        Some(EngineError::RuntimeLimit(RuntimeLimitError::Recursion)) => format!("called functions more than {} deep", limits.recursion),
        Some(EngineError::RuntimeLimit(RuntimeLimitError::StackSize)) => {
            "handed over more arguments, or nested its calls deeper, than there is room for".to_owned()
        }
        Some(EngineError::NoInstructionsRemain) => format!("computed for more than {} instructions", limits.instructions),
        Some(EngineError::Panic(panic)) => return RunError::Engine(panic.message().to_owned()),
        None => {
            return match error.into_opaque(context) {
                Ok(value) => thrown(&value, shell, context),
                Err(error) => RunError::Engine(error.to_string()),
            };
        }
    };
    RunError::Limit { message, line: script_line(&error.to_string()) }
}

/// What the script threw, in words.
fn thrown(value: &JsValue, shell: &Shell, context: &mut Context) -> RunError {
    let mut line = None;
    let mut message = match value.as_object().filter(|object| object.is::<boa_engine::builtins::error::Error>()) {
        Some(error) => {
            // Any of these may be a getter of the script: what throws, or is no text, is left out.
            let mut text = |name: JsString| error.get(name, context).ok().and_then(|value| value.as_string().map(|text| values::rust_text(&text)));
            let trace = text(js_string!("stack")).unwrap_or_default();
            line = script_line(&trace);
            let name = text(js_string!("name")).filter(|name| name != "Error");
            let message = text(js_string!("message")).filter(|message| !message.is_empty());
            match (name, message) {
                (Some(name), Some(message)) => {
                    if let Some(unknown) = message.strip_suffix(" is not defined") {
                        line = line_of_name(&shell.program, unknown, place(&trace).map_or(1, |(line, _)| line));
                    }
                    format!("{name}: {message}{}", missing(&message))
                }
                (None, Some(message)) => message,
                (Some(name), None) => name,
                (None, None) => "the script threw an error without a message".to_owned(),
            }
        }
        None => match value.as_string() {
            Some(text) => values::rust_text(&text),
            None => match values::to_json(value, "it", MESSAGE, context) {
                Ok(Some(value)) => format!("the script threw {value}"),
                _ => "the script threw a value that is no error".to_owned(),
            },
        },
    };
    message.truncate(message.floor_char_boundary(MESSAGE));
    RunError::Threw { message, line }
}

/// The line of the script a stack trace starts from.
///
/// The engine knows the place of calls, property accesses, assignments and `throw`. For anything else (a loop, a name) it gives the
/// start of the function it is in, and that of the whole script says nothing.
fn script_line(trace: &str) -> Option<u32> {
    place(trace).filter(|place| *place != PROGRAM_START).map(|(line, _)| line)
}

/// The first place in the script that a stack trace names, as a line and a column.
fn place(trace: &str) -> Option<(u32, u32)> {
    // A frame without a place (the constructor a class did not write) is `(script:?:?)`.
    trace.split(&format!("({SCRIPT}:")).skip(1).find_map(|place| {
        let (line, column) = place.split_once(')')?.0.split_once(':')?;
        Some((line.parse().ok()?, column.parse().ok()?))
    })
}

/// The first line from `start` on that has `name` as a word.
fn line_of_name(source: &str, name: &str, start: u32) -> Option<u32> {
    let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
    let has_name = |line: &str| {
        line.match_indices(name).any(|(at, _)| !line[..at].ends_with(is_part) && !line[..at].ends_with('.') && !line[at + name.len()..].starts_with(is_part))
    };
    source.lines().zip(1..).skip(start.saturating_sub(1) as usize).find(|(line, _)| has_name(line)).map(|(_, number)| number)
}

/// Why a name a script may expect is not there.
fn missing(message: &str) -> &'static str {
    match message.strip_suffix(" is not defined") {
        Some("require" | "module" | "exports") => ". A script cannot load anything: it reaches the world only through its agents",
        Some("fetch" | "XMLHttpRequest" | "WebSocket") => ". A script has no network: have an agent fetch it",
        Some("process" | "Bun" | "Deno" | "Buffer" | "fs" | "path" | "__dirname") => {
            ". A script has no files and no system: have an agent do it, or hand it over in args"
        }
        Some("setTimeout" | "setInterval" | "setImmediate" | "queueMicrotask") => ". A script has no timers: await its agents instead",
        Some("eval" | "Function") => ". A script cannot make code out of text",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_comes_from_the_first_frame_of_the_script() {
        let trace = "TypeError: no (native)\n    at agent (ultracode:98:5)\n    at f (script:3:11)\n    at <main> (script:9:2)";
        assert_eq!(script_line(trace), Some(3));
        assert_eq!(script_line("Error: no\n    at <main> (script:1:14)"), None, "the start of the script is no place");
        assert_eq!(script_line("Error: no\n    at <main> (script:?:?)"), None);
        assert_eq!(script_line("Error: no"), None);
    }

    #[test]
    fn a_name_is_found_as_a_word() {
        let source = "const x = {}\nx.gone = agone\nreturn gone + gone\ngone";
        assert_eq!(line_of_name(source, "gone", 1), Some(3));
        assert_eq!(line_of_name(source, "gone", 4), Some(4));
        assert_eq!(line_of_name(source, "none", 1), None);
    }
}
