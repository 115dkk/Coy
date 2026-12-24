//! The setup in a terminal, as on Linux: it says what it will do, asks once, and has one line for what goes on.
use crate::arguments::Arguments;
use crate::install::{Found, Step};
use crate::pages::{self, ROOM};
use crate::words::fill;
use crate::{Failure, Setup, log};
use coy_release::Stop;
use std::io::{self, BufRead as _, IsTerminal as _, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Ctrl+C was pressed.
static STOPS: AtomicBool = AtomicBool::new(false);

pub fn run(setup: &Setup, arguments: &Arguments) -> ExitCode {
    let words = setup.words;
    let asks = !arguments.yes;
    if asks && !io::stdin().is_terminal() {
        eprintln!("coy-setup: {}", words.needs_yes);
        return ExitCode::from(2);
    }
    if !is_plain(setup.places.home.root()) {
        return failed(setup, &Failure::NotOurs(setup.places.home.root().to_owned()));
    }
    let done = if arguments.uninstall { remove(setup, arguments, asks) } else { install(setup, arguments, asks) };
    match done {
        Ok(true) => ExitCode::SUCCESS,
        // The person said no.
        Ok(false) => ExitCode::from(3),
        Err(failure) => failed(setup, &failure),
    }
}

fn failed(setup: &Setup, failure: &Failure) -> ExitCode {
    let words = setup.words;
    if failure.code() == 3 {
        eprintln!("{}", words.stopped);
        return ExitCode::from(3);
    }
    let [heading, text] = failure.say(words);
    eprintln!("{heading}\n{text}");
    if failure.needs_page() {
        eprintln!("{}", crate::PAGE);
    }
    if let Some(last) = log::last() {
        eprintln!("\n{}:\n{last}", words.details);
    }
    ExitCode::from(failure.code())
}

fn install(setup: &Setup, arguments: &Arguments, asks: bool) -> Result<bool, Failure> {
    let words = setup.words;
    let folder = setup.places.home.root().display().to_string();
    let place = |text: &str| fill(text, &[("folder", &folder), ("size", &words.size(ROOM))]);
    let found = setup.found();
    if found == Found::SomebodyElses {
        return Err(Failure::NotOurs(setup.places.home.root().to_owned()));
    }
    let mut end_work = arguments.end_work;
    if let Found::There(version) = &found {
        say(&format!("{}\n{}\n{}\n", words.there, fill(words.version, &[("version", &version.to_string())]), place(words.folder)));
        if !arguments.repair {
            say(&format!("{}\n", words.switches));
            return Ok(true);
        }
        say(&format!("{}\n", words.repairing));
        if let Some(working) = setup.is_open() {
            say(&format!("{}\n", words.closes));
            if working > 0 && !end_work {
                say(&format!("{}\n", fill(words.work_ends, &[("count", &working.to_string())])));
                // Somebody who is not asked has not agreed to it either.
                if !asks {
                    return Err(Failure::Working(working));
                }
                end_work = true;
            }
        }
    } else {
        say(&format!("{}\n\n{}\n{}\n{}\n", words.install_title, words.welcome, place(words.folder), place(words.room)));
    }
    if asks && !agrees(words.go_on) {
        return Ok(false);
    }
    let stop = Stop::new();
    listen_for_ctrl_c(&stop);
    let mut line = Line::new(setup);
    let seen = &mut |step| line.shows(step);
    let version = if arguments.repair { setup.repair(end_work, &stop, seen) } else { setup.install(None, &stop, seen) };
    line.ends();
    let version = fill(words.version, &[("version", &version?.to_string())]);
    say(&format!("{}\n{version}\n{}\n{}\n", words.installed, words.in_list, setup.places.starter().display()));
    Ok(true)
}

fn remove(setup: &Setup, arguments: &Arguments, asks: bool) -> Result<bool, Failure> {
    let words = setup.words;
    let data = setup.places.data.as_ref().map(|data| data.display().to_string());
    let place = |text: &str| fill(text, &[("folder", &setup.places.home.root().display().to_string()), ("data", data.as_deref().unwrap_or_default())]);
    let open = setup.is_open();
    let working = open.unwrap_or_default();
    say(&format!("{}\n\n{}\n{}\n", words.remove_title, words.remove_means, place(words.folder)));
    if open.is_some() {
        say(&format!("{}\n", words.closes));
    }
    if working > 0 {
        say(&format!("{}\n", fill(words.work_ends, &[("count", &working.to_string())])));
        if !asks && !arguments.end_work {
            return Err(Failure::Working(working));
        }
    }
    if data.is_some() {
        let stays = format!("{} {}", place(words.data_stays), words.data_switch);
        say(&format!("{}\n", if arguments.with_data { place(words.data_box) } else { stays }));
    }
    if asks && !agrees(words.go_on) {
        return Ok(false);
    }
    let mut line = Line::new(setup);
    let left = setup.remove(arguments.with_data, arguments.end_work || working > 0, &mut |step| line.shows(step));
    line.ends();
    let left = left?.say(words);
    say(&format!("{}\n", [vec![words.removed.to_owned()], left].concat().join("\n")));
    Ok(true)
}

/// Whether a path can be shown at all: one with control characters in it could say something else there.
fn is_plain(path: &Path) -> bool {
    !path.as_os_str().as_bytes().iter().any(u8::is_ascii_control)
}

fn say(text: &str) {
    let _ = io::stdout().write_all(text.as_bytes()).and_then(|()| io::stdout().flush());
}

/// Whatever is not a yes is a no, also the end of what can be read.
fn agrees(question: &str) -> bool {
    say(question);
    let mut answer = String::new();
    let _ = io::stdin().lock().read_line(&mut answer);
    // In Korean `y` is typed as `ㅛ` as long as the keyboard writes Hangul.
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes" | "ㅛ")
}

/// The one line for what goes on. Where nobody looks at a terminal, each step gets a line of its own.
struct Line {
    setup: &'static crate::Words,
    moves: bool,
    shown: String,
}

impl Line {
    fn new(setup: &Setup) -> Self {
        Self { setup: setup.words, moves: io::stdout().is_terminal(), shown: String::new() }
    }

    fn shows(&mut self, step: Step) {
        let words = self.setup;
        let now = match step {
            Step::Asking => words.asking.into(),
            Step::Finishing => words.finishing.into(),
            Step::Closing => words.closing.into(),
            Step::Deleting => words.deleting.into(),
            Step::Bringing(coy_release::Progress::Downloading { of, .. }) if !self.moves => {
                pages::say(coy_release::Progress::Downloading { done: 0, of }, words)
            }
            Step::Bringing(progress) => pages::say(progress, words),
        };
        if now != self.shown {
            say(&if self.moves { format!("\r{now}\x1b[K") } else { format!("{now}\n") });
            self.shown = now;
        }
    }

    fn ends(&mut self) {
        if self.moves && !self.shown.is_empty() {
            say("\r\x1b[K");
        }
    }
}

/// The first Ctrl+C stops the download and leaves nothing else behind, and a second one ends the program at once.
fn listen_for_ctrl_c(stop: &Stop) {
    extern "C" fn pressed(_: libc::c_int) {
        STOPS.store(true, Ordering::SeqCst);
        // SAFETY: a handler may call this, and the system's own action is a valid one.
        unsafe { libc::signal(libc::SIGINT, libc::SIG_DFL) };
    }
    // SAFETY: the handler does nothing that is not allowed in one.
    unsafe { libc::signal(libc::SIGINT, pressed as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    let stop = stop.clone();
    std::thread::spawn(move || {
        while !STOPS.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
        stop.stop();
    });
}
