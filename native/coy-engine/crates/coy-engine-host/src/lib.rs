//! The engine host without its engine (docs/adr/0009): it joins the core as a client that serves one request, gives every page a link and a
//! frame channel, and decides which addresses a page may go to. The engine stands behind [`Engine`] and [`Page`]: Servo in `coy-engine`, and
//! one that draws by itself in `examples/stand-in`, with which the desktop and the core are built.
mod confine;
mod core;
mod engine;
mod host;
pub mod keys;
pub mod pixels;
pub mod self_test;
mod start;
#[cfg(test)]
mod tests;

// The stand-in names this crate as a program outside it does.
#[cfg(test)]
extern crate self as coy_engine_host;

use std::io;
use std::time::Duration;

pub use confine::{Confined, confine};
pub use coy_page_link::{Choice, DialogKind, Edit, Facts, Files, Menu, Row, ToDesktop};
pub use engine::{Engine, EngineError, Page, Painted, Size, Tell, Waker};
pub use start::Start;

/// How long an engine may take to close its pages once the core is gone. The program is to be gone after five seconds.
const GRACE: Duration = Duration::from_secs(4);

/// Runs an engine for the core that wrote its start line to standard input, until the connection to that core ends. Call it on the main
/// thread, from which the engine is then used, and before anything else: the process goes behind its fence first.
pub fn serve<E: Engine>(build: impl FnOnce(&Start, Waker) -> Result<E, EngineError>) -> Result<(), String> {
    let line = Start::line(io::stdin().lock())?;
    let start = Start::of(&line)?;
    let Confined { folders, fence } = confine(&start.profile, line.as_bytes()).map_err(|error| format!("the engine's folders: {error}"))?;
    // One line for the core's log, which goes by the first word.
    match fence {
        Ok(how) => eprintln!("INFO the engine is behind its fence: {how}"),
        Err(why) => eprintln!("WARN the engine has no fence, so a page that takes it over could do what the person can: {why}"),
    }
    let queue = host::queue();
    let waker = Waker::new(queue.0.clone());
    // The claim says that pages can be opened, so the engine is there before it.
    let engine = build(&start, waker.clone()).map_err(|error| error.0)?;
    let core = core::Core::connect(&start, queue.0.clone(), GRACE, || {
        eprintln!("the engine did not close in time");
        std::process::exit(1);
    })?;
    match host::Host::new(engine, core, waker, queue, folders.frames(), host::LIMITS).run() {
        core::End::Closed => Ok(()),
        core::End::Refused(why) => Err(why),
    }
}
