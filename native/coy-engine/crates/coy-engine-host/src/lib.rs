//! The engine host without its engine (docs/adr/0009): it joins the core as a client that serves pages, gives each desktop a link and a
//! frame channel, and decides which addresses a page may go to. The core runs it twice, for pages of this computer and for the web
//! (docs/adr/0030), and tells each which one it is. The engine stands behind [`Engine`] and [`Page`]: Servo in `coy-engine`, and
//! one that draws by itself in `examples/stand-in`, with which the desktop and the core are built.
mod agent;
mod confine;
mod core;
mod engine;
mod gaps;
mod host;
pub mod keys;
pub mod pixels;
mod proof;
mod scroll;
pub mod self_test;
mod start;
#[cfg(test)]
mod tests;
#[cfg(feature = "the-web")]
pub mod trial;

// The stand-in names this crate as a program outside it does.
#[cfg(test)]
extern crate self as coy_engine_host;

use std::io;
use std::time::Duration;

pub use agent::script::Ask;
pub use confine::{Confined, confine, for_child};
pub use coy_page_link::{Choice, DialogKind, Edit, Extent, Facts, Files, Menu, Missing, Row, Shows, ToDesktop, Why};
pub use engine::{Engine, EngineError, Page, Painted, Size, Tell, Waker};
pub use gaps::Gaps;
pub use proof::prove;
pub use scroll::Scroll;
pub use start::Start;

/// How long an engine may take to close its pages once the core is gone. The program is to be gone after five seconds.
const GRACE: Duration = Duration::from_secs(4);

/// Runs an engine for the core that wrote its start line to standard input, until the connection to that core ends. Call it on the main
/// thread, from which the engine is then used, and before anything else: the process goes behind its fence first.
pub fn serve<E: Engine>(build: impl FnOnce(&Start, Waker) -> Result<E, EngineError>) -> Result<(), String> {
    let line = Start::line(io::stdin().lock())?;
    let start = Start::of(&line)?;
    let confined = confine::with_kind(&start.profile, start.fence_kind(), line.as_bytes()).map_err(|error| format!("the engine's folders: {error}"))?;
    #[cfg(windows)]
    if let Err(why) = &confined.fence {
        return Err(format!("the engine could not be fenced: {why}"));
    }
    eprintln!("{}", said_of(&confined.fence, start.shows)?);
    run(start, confined.folders, build)
}

/// The engine of the web whose child alone sees pages. `build` must put it behind its fence and say what that fence is made of.
pub fn serve_child<E: Engine>(build: impl FnOnce(&Start, Waker) -> Result<(E, String), EngineError>) -> Result<(), String> {
    let start = Start::read(io::stdin().lock())?;
    if start.shows != Shows::Web {
        return Err("this engine shows only the web".into());
    }
    let (folders, _lock) = for_child(&start.profile).map_err(|error| format!("the engine's folders: {error}"))?;
    run(start, folders, |start, waker| {
        let (engine, how) = build(start, waker)?;
        eprintln!("INFO the engine is behind its fence: {how}");
        Ok(engine)
    })
}

fn run<E: Engine>(start: Start, folders: coy_page_link::Folders, build: impl FnOnce(&Start, Waker) -> Result<E, EngineError>) -> Result<(), String> {
    let queue = host::queue();
    let waker = Waker::new(queue.0.clone());
    // The claim says that pages can be opened, so the engine is there before it.
    let mut engine = build(&start, waker.clone()).map_err(|error| error.0)?;
    if start.shows == Shows::Web {
        engine.prove()?;
    }
    let core = core::Core::connect(&start, queue.0.clone(), GRACE, || {
        eprintln!("the engine did not close in time");
        std::process::exit(1);
    })?;
    match host::Host::new(start.kind, engine, core, waker, queue, folders.frames(), host::LIMITS).run() {
        core::End::Closed => Ok(()),
        core::End::Refused(why) => Err(why),
    }
}

/// One line for the core's log, which goes by the first word. The engine of the web does not go on without a fence: this is the reason then.
fn said_of(fence: &Result<String, String>, shows: Shows) -> Result<String, String> {
    match fence {
        Ok(how) => Ok(format!("INFO the engine is behind its fence: {how}")),
        Err(why) if shows == Shows::Web => Err(format!("the engine has no fence, and without one it does not show the web: {why}")),
        Err(why) => Ok(format!("WARN the engine has no fence, so a page that takes it over could do what the person can: {why}")),
    }
}
