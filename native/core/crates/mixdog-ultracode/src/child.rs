//! The core's side of the process a script runs in: how it starts, its pipes, and what its end means.

use std::io;
use std::io::BufReader;
use std::io::PipeWriter;
use std::io::Read;
use std::io::Write;
use std::process::ExitStatus;
use std::sync::mpsc;
use std::time::Duration;

use mixdog_rt::time::timeout;
use mixdog_spawn::owned::Memory;
use mixdog_spawn::owned::OwnedChild;
use mixdog_spawn::owned::OwnedCommand;
use mixdog_spawn::owned::OwnedPipes;
use mixdog_spawn::owned::Reaped;
use tokio::sync::oneshot;

use crate::journal::Entry;
use crate::journal::Journal;
use crate::run::RunError;
use crate::wire;
use crate::wire::FromEngine;
use crate::wire::Guard;
use crate::wire::ToEngine;
use crate::worker;

/// What a run's process may hold in memory, its stacks apart.
pub(crate) const MEMORY: u64 = 512 << 20;
/// How long a process may take to go by itself, once it was told to or has closed its output.
const LEAVING: Duration = Duration::from_secs(1);
/// How long a killed one is waited for. It is gone in milliseconds, unless the system itself is stuck.
const KILLED: Duration = Duration::from_secs(5);
/// Messages of the engine that wait to be read here. What it says beyond them waits in its process.
const UNREAD: usize = 8;
/// How much of what the process writes on its standard error is read: a panic or the runtime's last words, which come first.
const LAST_WORDS: u64 = 8 << 10;

/// How the process of a run is started, and what it is held to.
#[derive(Clone, Debug)]
pub struct Engine {
    start: Start,
    computing: Duration,
    silence: Duration,
}

#[derive(Clone, Debug)]
enum Start {
    Process(OwnedCommand),
    #[cfg(any(test, feature = "test-support"))]
    Threads,
}

impl Engine {
    /// `command` starts a program that calls [`serve_stdio`](crate::serve_stdio). It is given nothing of this process and at most
    /// 512 MiB of memory.
    pub fn new(command: OwnedCommand) -> Engine {
        let memory = Memory { bytes: MEMORY, stacks: worker::STACKS };
        Engine::of(Start::Process(command.bare().memory(memory)))
    }

    /// The engine on threads of this process, for tests of what stands around a run. Nothing bounds what such a script does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn on_threads() -> Engine {
        Engine::of(Start::Threads)
    }

    fn of(start: Start) -> Engine {
        Engine { start, computing: Duration::from_secs(60), silence: Duration::from_secs(300) }
    }

    /// Processor time a script may take without asking for an agent. The process measures it, and ends itself.
    pub fn computing(self, computing: Duration) -> Engine {
        Engine { computing, ..self }
    }

    /// How long a process that is to say something may say nothing. This ends one that no longer measures itself.
    pub fn silence(self, silence: Duration) -> Engine {
        Engine { silence, ..self }
    }
}

/// What the writing thread does, in this order. The journal is written on it because it may block, and an answer stands there
/// before the script hears it.
pub(crate) enum Order {
    Say(Vec<u8>),
    Journal(Box<dyn Journal>),
    Keep(Entry),
    Void(u32),
}

/// What comes from the process.
#[allow(clippy::large_enum_variant, reason = "a few of them wait at a time")]
pub(crate) enum Heard {
    Said(FromEngine),
    /// It says what no engine says.
    Broke(String),
    /// Its output ended.
    Gone,
}

/// The process of one run. Dropping it kills it.
pub(crate) struct Child {
    /// Dropped to close its input.
    orders: Option<mpsc::Sender<Order>>,
    inbox: tokio::sync::mpsc::Receiver<Heard>,
    /// The first error of the journal.
    unkept: oneshot::Receiver<String>,
    /// Completes when the writing thread has done all it was told to.
    written: oneshot::Receiver<()>,
    /// `None` for one on threads.
    process: Option<OwnedChild>,
    last_words: oneshot::Receiver<String>,
    computing: Duration,
    pub silence: Duration,
}

impl Child {
    /// Starts a process and gives it a script to check.
    pub async fn start(engine: &Engine, source: &str) -> io::Result<Child> {
        let (process, pipes) = match &engine.start {
            Start::Process(command) => {
                let (process, pipes) = OwnedChild::spawn(command).await?;
                (Some(process), pipes)
            }
            #[cfg(any(test, feature = "test-support"))]
            Start::Threads => (None, on_threads()?),
        };
        let OwnedPipes { input, output, errors } = pipes;
        let (orders, ordered) = mpsc::channel();
        let (say, inbox) = tokio::sync::mpsc::channel(UNREAD);
        let (tell_unkept, unkept) = oneshot::channel();
        let (tell_written, written) = oneshot::channel();
        let (tell_last_words, last_words) = oneshot::channel();
        let thread = |name: &str| std::thread::Builder::new().name(name.to_owned());
        thread("ultracode-write").spawn(move || {
            write(input, &ordered, tell_unkept);
            let _ = tell_written.send(());
        })?;
        thread("ultracode-read").spawn(move || {
            let mut output = BufReader::with_capacity(64 << 10, output);
            loop {
                let heard = match wire::read(&mut output, wire::LONGEST_LINE) {
                    Ok(Some(message)) => Heard::Said(message),
                    Ok(None) => Heard::Gone,
                    Err(error) => Heard::Broke(error.to_string()),
                };
                let last = !matches!(heard, Heard::Said(_));
                if say.blocking_send(heard).is_err() || last {
                    return;
                }
            }
        })?;
        thread("ultracode-errors").spawn(move || {
            let mut words = Vec::new();
            let _ = (&errors).take(LAST_WORDS).read_to_end(&mut words);
            let _ = tell_last_words.send(String::from_utf8_lossy(&words).into_owned());
            // Read on, or the process blocks once the pipe is full.
            let _ = io::copy(&mut &errors, &mut io::sink());
        })?;
        let child = Child { orders: Some(orders), inbox, unkept, written, process, last_words, computing: engine.computing, silence: engine.silence };
        let guard = Guard { computing: u64::try_from(engine.computing.as_millis()).unwrap_or(u64::MAX), memory: MEMORY };
        child.say(&ToEngine::Read { source: source.to_owned(), guard });
        Ok(child)
    }

    pub fn order(&self, order: Order) {
        if let Some(orders) = &self.orders {
            // The thread lives as long as `orders`.
            let _ = orders.send(order);
        }
    }

    pub fn say(&self, message: &ToEngine) {
        if let Some(orders) = &self.orders {
            say(orders, message);
        }
    }

    /// A second way to say something, for the agents at work.
    pub fn orders(&self) -> Option<mpsc::Sender<Order>> {
        self.orders.clone()
    }

    /// Dropping the future loses nothing.
    pub async fn hear(&mut self) -> Heard {
        self.inbox.recv().await.unwrap_or(Heard::Gone)
    }

    /// Why the process ended although nobody told it to.
    pub async fn fate(&mut self) -> RunError {
        let status = match self.leave().await {
            Some(Reaped::Exited(status)) => Some(status),
            _ => None,
        };
        let words = timeout(LEAVING, &mut self.last_words).await.ok().and_then(Result::ok).unwrap_or_default();
        fate(status, &words, self.computing)
    }

    /// Ends the process, and returns when it is gone and the journal is written, with the first error of that.
    pub async fn end(mut self) -> Option<String> {
        self.inbox.close();
        self.orders = None;
        self.leave().await;
        let _ = (&mut self.written).await;
        self.unkept.try_recv().ok()
    }

    /// Waits for the process to go, and kills it when it does not.
    async fn leave(&self) -> Option<Reaped> {
        let process = self.process.as_ref()?;
        if let Ok(reaped) = timeout(LEAVING, process.reaped().wait()).await {
            return Some(reaped);
        }
        process.kill();
        timeout(KILLED, process.reaped().wait()).await.ok()
    }
}

pub(crate) fn say(orders: &mpsc::Sender<Order>, message: &ToEngine) {
    if let Ok(line) = wire::line(message) {
        let _ = orders.send(Order::Say(line));
    }
}

fn write(input: PipeWriter, orders: &mpsc::Receiver<Order>, unkept: oneshot::Sender<String>) {
    let mut input = Some(input);
    let mut journal: Box<dyn Journal> = Box::new(());
    let mut unkept = Some(unkept);
    for order in orders {
        let kept = match order {
            Order::Say(line) => {
                if input.as_mut().is_some_and(|input| input.write_all(&line).is_err()) {
                    // The process is gone, and its output says so. What is still to be kept is kept.
                    input = None;
                }
                Ok(())
            }
            Order::Journal(given) => {
                journal = given;
                Ok(())
            }
            Order::Keep(entry) => journal.keep(&entry),
            Order::Void(index) => journal.void(index),
        };
        if let Err(error) = kept
            && let Some(unkept) = unkept.take()
        {
            let _ = unkept.send(error.to_string());
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
fn on_threads() -> io::Result<OwnedPipes> {
    let (heard, input) = io::pipe()?;
    let (output, said) = io::pipe()?;
    let (errors, _) = io::pipe()?;
    std::thread::Builder::new().name("ultracode-engine".to_owned()).spawn(move || worker::serve(BufReader::new(heard), said, None))?;
    Ok(OwnedPipes { input, output, errors })
}

/// The end of a process in words, from how it exited and what it wrote last. A script that needs too much memory or stack ends it
/// in a way that differs between systems, but the runtime of Rust says the same on all of them.
fn fate(status: Option<ExitStatus>, words: &str, computing: Duration) -> RunError {
    /// How Windows ends a process whose stack is full.
    const STACK_OVERFLOW: u32 = 0xC000_00FD;
    let code = status.and_then(|status| status.code());
    if code == Some(worker::EXIT_COMPUTED) {
        return RunError::Computed { seconds: computing.as_secs() };
    }
    if code == Some(worker::EXIT_MEMORY) || words.contains("memory allocation of ") || words.contains("capacity overflow") {
        return RunError::Memory { mebibytes: MEMORY >> 20 };
    }
    if code == Some(STACK_OVERFLOW as i32) || words.contains("has overflowed its stack") {
        return RunError::Depth;
    }
    if let Some((_, panic)) = words.split_once("panicked at ") {
        // The place is a line of its own.
        let why = panic.split_once('\n').map_or(panic, |(_, why)| why).lines().next().unwrap_or_default();
        return RunError::Engine(why.to_owned());
    }
    RunError::Died(status.map(|status| format!(" ({status})")).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn status(code: i32) -> Option<ExitStatus> {
        Some(std::os::unix::process::ExitStatusExt::from_raw(code << 8))
    }

    #[cfg(windows)]
    fn status(code: i32) -> Option<ExitStatus> {
        Some(std::os::windows::process::ExitStatusExt::from_raw(code as u32))
    }

    #[test]
    fn every_end_has_its_words() {
        let minute = Duration::from_secs(60);
        for (code, words, told) in [
            (worker::EXIT_COMPUTED, "", "the script computed for 60 s without asking for an agent"),
            (worker::EXIT_MEMORY, "", "the script needed more than 512 MiB of memory"),
            (6, "memory allocation of 68719476736 bytes failed", "the script needed more than 512 MiB of memory"),
            (6, "thread 'ultracode' (7) panicked at library/alloc/src/raw_vec.rs:1:2:\ncapacity overflow\n", "the script needed more than 512 MiB of memory"),
            (
                6,
                "\nthread 'ultracode' (7) has overflowed its stack\nfatal runtime error: stack overflow, aborting",
                "the script nested calls or values deeper than",
            ),
            (6, "thread 'ultracode' (7) panicked at src/a.rs:1:2:\nno such thing\nnote: run with", "the script engine failed: no such thing"),
            (9, "", "the process of the script ended unexpectedly (exit"),
        ] {
            let error = fate(status(code), words, minute).to_string();
            assert!(error.starts_with(told), "{code} {words}: {error}");
        }
        assert_eq!(fate(None, "", minute).to_string(), "the process of the script ended unexpectedly");
        #[cfg(windows)]
        assert_eq!(fate(status(0xC000_00FD_u32 as i32), "", minute), RunError::Depth);
    }
}
