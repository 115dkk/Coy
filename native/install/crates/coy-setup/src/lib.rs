//! The one file that a person downloads: it installs Coy for them alone, puts it right, and takes it away again (docs/adr/0028, decision 6).
//!
//! The parts that decide something know neither a window nor a registry: `plan` is what there is to make, `install` and `remove` make it and
//! take it away, `pages` is what a person sees and presses. Behind the seam `system` lies Windows (`windows`) or Linux (`linux`), and in front of
//! the pages there is a dialog or a terminal.
//!
//! The program is `main.rs`, which adds nothing. What the tests need besides it is in `examples`, so the program has no switch for them.
// The stand-ins of the tests are shared with the examples, which know this library by its name.
#[cfg(test)]
extern crate self as coy_setup;

mod arguments;
mod failure;
mod install;
#[cfg(not(windows))]
mod linux;
mod log;
mod pages;
mod plan;
mod remove;
mod system;
#[cfg(not(windows))]
mod terminal;
#[cfg(windows)]
mod windows;
mod words;

pub use arguments::Arguments;
pub use failure::Failure;
pub use install::{Found, Free, FromGitHub, Source, Step};
pub use pages::{Act, Bar, Button, Ending, Heard, Job, Pages, Tone, View, Wish};
pub use plan::{COPY, Entry, File, Holds, IDENTITY, PAGE, Places, Shortcut, Value};
pub use remove::Left;
pub use system::{Program, System};
#[cfg(windows)]
pub use windows::{Dialog, ThisSystem, Watcher, press, read_shortcut};
pub use words::{ALL as LANGUAGES, Words, negotiate};

#[cfg(not(windows))]
pub use linux::ThisSystem;

use coy_home::Version;
use coy_release::Stop;
use std::borrow::Cow;
use std::path::PathBuf;
use std::process::ExitCode;

/// The root package manifest, whose version the release workflow sets before it builds anything (the desktop reads it the same way).
const PACKAGE: &str = include_str!("../../../../../package.json");
/// The starter that the build handed over in `COY_SETUP_STARTER`, or nothing (build.rs).
const STARTER: &[u8] = include_bytes!(env!("COY_SETUP_STARTER_FILE"));

/// What a setup works with. The program has one of these, [`usual`](Self::usual), and a test has others.
pub struct Setup {
    pub version: Version,
    /// The program that a shortcut names. A setup without one installs nothing.
    pub starter: Cow<'static, [u8]>,
    /// This program, which is put into the home for removing.
    pub program: PathBuf,
    pub places: Places,
    pub source: Box<dyn Source>,
    pub system: Box<dyn System>,
    pub words: &'static Words,
}

impl Setup {
    /// `None` if the system does not say where this person's files are.
    pub fn usual() -> Option<Self> {
        Some(Self {
            version: own_version(),
            starter: Cow::Borrowed(STARTER),
            program: std::env::current_exe().ok()?,
            places: Places::usual()?,
            source: Box::new(FromGitHub),
            system: Box::new(ThisSystem),
            words: words::negotiate(languages().iter().map(String::as_str)),
        })
    }

    /// Does what a button has asked for, and says how it came out.
    pub fn work(&self, job: &Job, stop: &Stop, heard: &mut dyn FnMut(Heard)) {
        log::forget();
        let mut seen = |step| heard(Heard::Step(step));
        let done = match job {
            Job::Install { on_desktop } => self.install(Some(*on_desktop), stop, &mut seen).map(|_| Heard::Installed),
            Job::Repair { end_work } => self.repair(*end_work, stop, &mut seen).map(|_| Heard::Installed),
            Job::Remove { with_data, end_work } => self.remove(*with_data, *end_work, &mut seen).map(Heard::Removed),
        };
        heard(done.unwrap_or_else(Heard::Failed));
    }

    /// Starts Coy.
    pub fn start(&self) -> std::io::Result<()> {
        self.system.start(&self.places.shortcuts()[0])
    }

    /// Without a window and without a question.
    fn quiet(&self, arguments: &Arguments) -> Result<(), Failure> {
        let (stop, seen) = (Stop::new(), &mut |_| ());
        if arguments.uninstall {
            self.remove(arguments.with_data, arguments.end_work, seen).map(drop)
        } else if arguments.repair {
            self.repair(arguments.end_work, &stop, seen).map(drop)
        } else {
            // Nobody has been asked. A shortcut that is there is made anew.
            self.install(arguments.desktop_shortcut.then_some(true), &stop, seen).map(drop)
        }
    }
}

fn own_version() -> Version {
    let manifest: serde_json::Value = serde_json::from_str(PACKAGE).expect("the root package.json can be read");
    manifest["version"].as_str().and_then(coy_home::version).expect("the root package.json has a version")
}

/// The languages of the person's system, the one that they like best first.
fn languages() -> Vec<String> {
    #[cfg(windows)]
    return windows::languages();
    #[cfg(not(windows))]
    linux::languages()
}

/// The program. `setup` is `None` where the system does not say where the person's files are.
pub fn main(setup: impl FnOnce() -> Option<Setup>) -> ExitCode {
    log::install();
    #[cfg(windows)]
    if let Some(ended) = windows::before_all() {
        return ended;
    }
    let arguments = match Arguments::read(std::env::args_os().skip(1)) {
        Ok(arguments) => arguments,
        Err(unknown) => {
            eprintln!("coy-setup: {unknown}\n\n{}", arguments::HELP);
            return ExitCode::from(2);
        }
    };
    if arguments.help || arguments.version {
        use std::io::Write as _;
        let said = if arguments.help { arguments::HELP.to_owned() } else { format!("coy-setup {}\n", own_version()) };
        let _ = std::io::stdout().write_all(said.as_bytes());
        return ExitCode::SUCCESS;
    }
    let Some(setup) = setup() else {
        eprintln!("coy-setup: this system does not say where your files are");
        return ExitCode::FAILURE;
    };
    // Windows deletes no folder that somebody stands in, and this program may have been started in the one that it is to delete.
    let _ = std::env::set_current_dir(&setup.places.person);
    #[cfg(windows)]
    {
        let ended = if arguments.quiet { in_silence(&setup, &arguments) } else { windows::run(setup, &arguments) };
        windows::after_all();
        ended
    }
    #[cfg(not(windows))]
    if arguments.quiet { in_silence(&setup, &arguments) } else { terminal::run(&setup, &arguments) }
}

/// What went wrong stands on the standard error, and in the number that the program ends with.
fn in_silence(setup: &Setup, arguments: &Arguments) -> ExitCode {
    let Err(failure) = setup.quiet(arguments) else { return ExitCode::SUCCESS };
    let [heading, text] = failure.say(setup.words);
    eprintln!("coy-setup: {heading}\n{text}\n{}", log::last().unwrap_or_default());
    ExitCode::from(failure.code())
}

/// Tests end the process here, as a crash or a power cut would. Nothing of it is in a program.
#[cfg(test)]
fn step(name: &str) {
    if std::env::var_os("COY_TEST_ENDS_AT").is_some_and(|at| at == name) {
        std::process::abort();
    }
}

#[cfg(not(test))]
#[inline(always)]
fn step(_: &str) {}

#[cfg(test)]
mod tests;
