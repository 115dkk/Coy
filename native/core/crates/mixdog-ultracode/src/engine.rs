//! The script's own thread, in a process of its own: the JavaScript engine, what the script can call, and the loop that wakes
//! it. Whether an agent works, and what of an earlier run is taken over, the core decides.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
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

use crate::host::AgentCall;
use crate::run::Limits;
use crate::run::LogRoom;
use crate::run::RunError;
use crate::schema::Schema;
use crate::script;
use crate::script::PROGRAM_START;
use crate::values;
use crate::values::Refused;
use crate::wire::Begin;
use crate::wire::FromEngine;
use crate::wire::Heard;
use crate::wire::Reply;
use crate::worker::Link;
use crate::worker::Order;

const PRELUDE: &str = include_str!("prelude.js");
/// What the engine calls the script in a stack trace, so that its lines can be told from the prelude's.
const SCRIPT: &str = "script";

/// How many errors nobody handled are told at the end of a run.
const UNHANDLED: usize = 5;
/// How many are kept until then. Each can still be handled, and is looked for among the others when it is.
const UNHANDLED_KEPT: usize = 1_000;
/// The longest message of an error, in bytes. A script can throw a text of any length.
pub(crate) const MESSAGE: usize = 4_000;

/// The options of `agent()`.
const OPTIONS: [&str; 8] = ["label", "phase", "schema", "model", "provider", "effort", "agentType", "isolation"];

/// Checks the script and runs it once the core says so: what the thread of the engine does.
pub(crate) fn work(source: &str, link: Arc<Link>, orders: &Receiver<Order>) {
    link.watch.busy();
    let checked = script::check(source);
    let (meta, program) = match checked {
        Ok((meta, program)) => (Ok(meta), Some(program)),
        Err(error) => (Err(error), None),
    };
    link.send(&FromEngine::Script(meta));
    link.watch.rests();
    let (Some(program), Ok(Order::Begin(begin))) = (program, orders.recv()) else { return };
    link.watch.busy();
    // Without a result the core is gone, and so is this process soon.
    if let Some(result) = conduct(program, begin, &link, orders) {
        link.send(&FromEngine::Ended(result));
    }
    link.watch.rests();
}

/// What the functions of the script reach.
struct Shell {
    program: String,
    link: Arc<Link>,
    budget: Option<u64>,
    /// Tokens spent, as the core last said.
    spent: Cell<u64>,
    limits: Limits,
    state: RefCell<State>,
}

struct State {
    phase: Option<String>,
    /// The index of the next call.
    next: u32,
    /// The calls the script waits for.
    waiting: HashMap<u32, Waiting>,
    log: LogRoom,
    /// The schemas used so far, by their text: a fan-out asks every agent for the same one.
    schemas: HashMap<String, Arc<Schema>>,
}

struct Waiting {
    promise: ResolvingFunctions,
    /// The line of the script that asked.
    line: Option<u32>,
}

impl Shell {
    fn of(context: &Context) -> JsResult<Rc<Shell>> {
        // An error of the engine is one the script cannot catch.
        context.get_data::<Rc<Shell>>().cloned().ok_or_else(|| PanicError::new("the engine lost its state").into())
    }

    fn log(&self, text: String) {
        let text = self.state.borrow_mut().log.take(text);
        if let Some(text) = text {
            self.link.send(&FromEngine::Log(text));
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
    let (promise, functions) = JsPromise::new_pending(context);
    let line = args.get_or_undefined(2).as_string().and_then(|trace| script_line(&values::rust_text(&trace)));
    let mut state = shell.state.borrow_mut();
    state.next += 1;
    state.waiting.insert(call.index, Waiting { promise: functions, line });
    if let Some(schema) = schema {
        shell.link.expect(call.index, schema);
    }
    shell.link.send(&FromEngine::Ask(call));
    shell.link.watch.told();
    Ok(promise.into())
}

fn enter(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let shell = Shell::of(context)?;
    let mut title = args.get_or_undefined(0).to_string(context).map(|title| values::rust_text(&title))?;
    title.truncate(title.floor_char_boundary(MESSAGE));
    shell.state.borrow_mut().phase = Some(title.clone());
    let title = shell.state.borrow_mut().log.take(title);
    if let Some(title) = title {
        shell.link.send(&FromEngine::Phase(title));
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
    Ok(JsValue::from(Shell::of(context)?.spent.get() as f64))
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

/// Runs the script to its end. `None`: the core is gone.
fn conduct(program: String, begin: Begin, link: &Arc<Link>, orders: &Receiver<Order>) -> Option<Result<Value, RunError>> {
    let Begin { args, budget, spent, limits } = begin;
    let state = State { phase: None, next: 0, waiting: HashMap::new(), log: LogRoom(limits.log_bytes), schemas: HashMap::new() };
    let shell = Rc::new(Shell { program, link: link.clone(), budget, spent: Cell::new(spent), limits, state: RefCell::new(state) });
    let queue = Rc::new(Queue::default());
    let hooks = Rc::new(Hooks::default());
    let mut context = match furnish(&shell, &queue, &hooks, &args) {
        Ok(context) => context,
        Err(error) => return Some(Err(RunError::Engine(error.to_string()))),
    };
    let context = &mut context;
    let main = Source::from_bytes(shell.program.as_bytes()).with_path(Path::new(SCRIPT));
    let main = match context.eval(main) {
        Ok(main) => main.as_promise(),
        Err(error) => return Some(Err(failure(error, &shell, context))),
    };
    let Some(main) = main else { return Some(Err(RunError::Engine("the script did not start".to_owned()))) };
    loop {
        // What the script can still do without an answer.
        while matches!(main.state(), PromiseState::Pending) {
            match queue.step(context) {
                Ok(true) => {}
                Ok(false) => break,
                Err(error) => return Some(Err(failure(error, &shell, context))),
            }
        }
        context.clear_kept_objects();
        match main.state() {
            PromiseState::Pending => {}
            PromiseState::Fulfilled(value) => {
                tell_unhandled(&hooks, &shell, context);
                return Some(result(&value, limits.value_bytes, &shell, context));
            }
            PromiseState::Rejected(error) => return Some(Err(thrown(&error, &shell, context))),
        }
        // One answer at a time, in the order the core gives them, so that a script that did not change asks its next agents in the
        // same order when it runs again.
        link.send(&FromEngine::Waits);
        link.watch.rests();
        let heard = orders.recv();
        link.watch.busy();
        let Ok(Order::Answer(Heard { index, reply, spent })) = heard else { return None };
        shell.spent.set(spent);
        let waiting = shell.state.borrow_mut().waiting.remove(&index);
        if let Some(waiting) = waiting
            && let Err(error) = settle(waiting, reply, context)
        {
            return Some(Err(failure(error, &shell, context)));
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
        Reply::Answered(value) => {
            let value = JsValue::from_json(&value, context)?;
            resolve.call(&JsValue::undefined(), &[value], context)?;
        }
        Reply::Nothing => {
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
