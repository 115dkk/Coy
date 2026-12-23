//! The process a script runs in: this program started once more, for one run (`coyd ultracode-worker`).
//!
//! What a script does in native code cannot be bounded case by case: it can overflow the stack, take all the memory there is,
//! or compute for hours in one regular expression. So it does that in a process of its own, which has nothing of the core's
//! and whose end is the end of one run. The core talks to it over its standard streams ([`crate::wire`]).
//!
//! The first thread reads what the core says, and the end of that is the end of the process, whatever the others do. One thread
//! has the JavaScript engine, one compares answers with their schemas, and one watches the time they take.

use std::collections::HashMap;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::mpsc;
use std::time::Duration;

use mixdog_spawn::owned::hold_to_parent;

use crate::engine;
use crate::schema::Schema;
use crate::watch::Over;
use crate::watch::Watch;
use crate::wire;
use crate::wire::Begin;
use crate::wire::FromEngine;
use crate::wire::Heard;
use crate::wire::ToEngine;

/// The core closed the input.
pub(crate) const EXIT_DONE: i32 = 0;
/// A thread did not start.
pub(crate) const EXIT_FAILED: i32 = 1;
/// The input is not what a core says.
pub(crate) const EXIT_MALFORMED: i32 = 2;
/// The process would outlive the core ([`hold_to_parent`]), so it did nothing.
pub(crate) const EXIT_UNCONTAINED: i32 = 3;
/// [`wire::Guard::computing`] is over.
pub(crate) const EXIT_COMPUTED: i32 = 4;
/// [`wire::Guard::memory`] is over.
pub(crate) const EXIT_MEMORY: i32 = 5;

/// Address space, not memory: a thread only takes the pages it touches. Boa's parser, its compiler and much of its library
/// recurse on the native stack.
const STACK: usize = 256 << 20;
/// Of the thread that compares answers with schemas. Both nest at most [`crate::values::DEPTH`] levels.
const CHECK_STACK: usize = 16 << 20;
/// What the stacks of all threads reserve, with room for what the system gives those that ask for nothing.
pub(crate) const STACKS: u64 = (STACK + CHECK_STACK + (32 << 20)) as u64;

/// Runs one script for the core that started this process, and ends the process.
pub fn serve_stdio() -> ! {
    leave(match hold_to_parent() {
        Ok(()) => serve(BufReader::new(std::io::stdin()), std::io::stdout(), Some(leave_for)),
        Err(_) => EXIT_UNCONTAINED,
    })
}

fn leave_for(over: Over) {
    leave(match over {
        Over::Computing => EXIT_COMPUTED,
        Over::Memory => EXIT_MEMORY,
    })
}

/// Ends the process at once: what the program and its libraries do at an ordinary exit would run beside a script that is in the
/// middle of something.
fn leave(code: i32) -> ! {
    #[cfg(unix)]
    // SAFETY: no preconditions.
    unsafe {
        libc::_exit(code)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        use windows_sys::Win32::System::Threading::TerminateProcess;
        // SAFETY: the pseudo-handle of this process is always valid.
        unsafe { TerminateProcess(GetCurrentProcess(), code as u32) };
        std::process::abort()
    }
}

/// What the threads share.
pub(crate) struct Link {
    output: Mutex<Box<dyn Write + Send>>,
    pub watch: Watch,
    /// The schemas of the calls that have one.
    schemas: Mutex<HashMap<u32, Arc<Schema>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    pub fn send(&self, message: &FromEngine) {
        let Ok(line) = wire::line(message) else { return };
        let mut output = lock(&self.output);
        // A core that is gone hears nothing, and the end of the input says that it is.
        let _ = output.write_all(&line).and_then(|()| output.flush());
    }

    /// Answers to call `index` are compared with `schema`.
    pub fn expect(&self, index: u32, schema: Arc<Schema>) {
        lock(&self.schemas).insert(index, schema);
    }

    fn check(&self, index: u32, text: &str) {
        let schema = lock(&self.schemas).get(&index).cloned();
        let result = match schema {
            Some(schema) => schema.read(text),
            None => Err("nothing was to be checked".to_owned()),
        };
        self.send(&FromEngine::Checked { index, result });
    }
}

/// What the thread of the JavaScript engine waits for.
pub(crate) enum Order {
    Begin(Begin),
    Answer(Heard),
}

/// Runs the script that `input` brings until the input ends, and answers the exit code. `over` is called when the process has
/// broken a bound of its own.
pub(crate) fn serve(mut input: impl BufRead, output: impl Write + Send + 'static, over: Option<fn(Over)>) -> i32 {
    let link = Arc::new(Link { output: Mutex::new(Box::new(output)), watch: Watch::default(), schemas: Mutex::default() });
    let (source, guard) = match wire::read(&mut input, u64::MAX) {
        Ok(Some(ToEngine::Read { source, guard })) => (source, guard),
        Ok(None) => return EXIT_DONE,
        _ => return EXIT_MALFORMED,
    };
    let (orders, ordered) = mpsc::channel();
    let (checks, asked) = mpsc::channel::<(u32, String)>();
    let thread = |name: &str| std::thread::Builder::new().name(name.to_owned());
    let started = [
        over.map_or(Ok(()), |over| {
            let link = link.clone();
            thread("ultracode-watch").spawn(move || over(link.watch.patrol(Duration::from_millis(guard.computing), guard.memory))).map(drop)
        }),
        thread("ultracode-check")
            .stack_size(CHECK_STACK)
            .spawn({
                let link = link.clone();
                move || {
                    for (index, text) in asked {
                        link.watch.busy();
                        link.check(index, &text);
                        link.watch.rests();
                    }
                }
            })
            .map(drop),
        thread("ultracode").stack_size(STACK).spawn(move || engine::work(&source, link, &ordered)).map(drop),
    ];
    if started.iter().any(Result::is_err) {
        return EXIT_FAILED;
    }
    loop {
        // A thread that has ended hears nothing any more: the script is over, or the process is about to be.
        let _ = match wire::read(&mut input, u64::MAX) {
            Ok(Some(ToEngine::Begin(begin))) => orders.send(Order::Begin(begin)).is_ok(),
            Ok(Some(ToEngine::Answer(heard))) => orders.send(Order::Answer(heard)).is_ok(),
            Ok(Some(ToEngine::Check { index, text })) => checks.send((index, text)).is_ok(),
            Ok(None) => return EXIT_DONE,
            Ok(Some(ToEngine::Read { .. })) | Err(_) => return EXIT_MALFORMED,
        };
    }
}
