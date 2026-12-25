//! The setup in a terminal, as on Linux: it says what it will do, asks once, and has one line for what goes on.
use crate::arguments::Arguments;
use crate::for_all::Change;
use crate::install::{Found, Step};
use crate::pages::{self, Heard, ROOM};
use crate::remove::Left;
use crate::words::fill;
use crate::{Failure, Setup, log};
use coy_home::Version;
use coy_release::Stop;
use std::io::{self, BufRead as _, IsTerminal as _, Write as _};
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Ctrl+C was pressed.
static STOPS: AtomicBool = AtomicBool::new(false);

pub fn run(setup: &Setup, arguments: &Arguments, for_all: bool) -> ExitCode {
    let words = setup.words;
    let asks = !arguments.yes;
    if asks && !io::stdin().is_terminal() {
        eprintln!("coy-setup: {}", words.needs_yes);
        return ExitCode::from(2);
    }
    if !is_plain(setup.places.home.root()) {
        return failed(setup, &Failure::NotOurs(setup.places.home.root().to_owned()));
    }
    let done = match (for_all, arguments.uninstall) {
        (true, _) => change_for_all(setup, arguments, asks),
        (false, true) => remove(setup, arguments, asks),
        (false, false) => install(setup, arguments, asks),
    };
    // The person's no is 3, and what the second program has said is its own number.
    done.map_or_else(|failure| failed(setup, &failure), ExitCode::from)
}

/// The computer's part, with an administrator's rights. The first program has said what comes and has asked. An administrator who has started this
/// one gets all of it here.
pub fn run_second(computer: &Setup, arguments: &Arguments) -> ExitCode {
    if !arguments.computers_part && arguments.take.is_none() {
        return run(computer, arguments, false);
    }
    let stop = Stop::new();
    listen_for_ctrl_c(&stop);
    let mut line = Line::new(computer);
    let seen = &mut |step| line.shows(step);
    let done = match &arguments.take {
        Some(folder) => computer.take(folder, &stop, seen).map(drop),
        None if arguments.uninstall => computer.remove(false, arguments.end_work, seen).map(drop),
        None if arguments.repair => computer.repair(arguments.end_work, &stop, seen).map(drop),
        None => computer.install(None, &stop, seen).map(drop),
    };
    line.ends();
    done.map_or_else(|failure| failed(computer, &failure), |()| ExitCode::SUCCESS)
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

fn install(setup: &Setup, arguments: &Arguments, asks: bool) -> Result<u8, Failure> {
    let words = setup.words;
    let found = setup.found();
    if found == Found::SomebodyElses {
        return Err(Failure::NotOurs(setup.places.home.root().to_owned()));
    }
    let mut end_work = arguments.end_work;
    if let Found::There(version) = &found {
        say_there(setup, version);
        if !arguments.repair {
            say(&format!("{}\n", words.switches));
            return Ok(0);
        }
        say(&format!("{}\n", words.repairing));
        end_work |= say_open(setup, setup.is_open(), end_work, asks)?;
    } else {
        say_what_comes(setup);
        if !setup.is_for_all() {
            say(&format!("{}\n", words.rights(false)));
        }
    }
    if asks && !agrees(words.go_on) {
        return Ok(3);
    }
    let stop = Stop::new();
    listen_for_ctrl_c(&stop);
    let mut line = Line::new(setup);
    let seen = &mut |step| line.shows(step);
    let version = if arguments.repair { setup.repair(end_work, &stop, seen) } else { setup.install(None, &stop, seen) };
    line.ends();
    say_installed(setup, &version?);
    Ok(0)
}

fn remove(setup: &Setup, arguments: &Arguments, asks: bool) -> Result<u8, Failure> {
    let words = setup.words;
    let means = if setup.is_for_all() { words.remove_for_all } else { words.remove_means };
    say(&format!("{}\n\n{means}\n{}\n", words.remove_title, folder(setup)));
    let end_work = say_open(setup, setup.is_open(), arguments.end_work, asks)?;
    say_data(setup, arguments.with_data);
    if asks && !agrees(words.go_on) {
        return Ok(3);
    }
    let mut line = Line::new(setup);
    let left = setup.remove(arguments.with_data, end_work, &mut |step| line.shows(step));
    line.ends();
    say_removed(setup, &left?);
    Ok(0)
}

/// Somebody without an administrator's rights wants it for all accounts. `sudo` asks for them, and this program does the person's part.
fn change_for_all(setup: &Setup, arguments: &Arguments, asks: bool) -> Result<u8, Failure> {
    let words = setup.words;
    let computer = setup.for_the_computer().ok_or(Failure::NoRights)?;
    let (found, has_its_own) = (computer.found(), setup.has_its_own());
    let change = match arguments {
        Arguments { uninstall: true, with_data, .. } => Change::Remove { with_data: *with_data },
        Arguments { repair: true, .. } => Change::Repair,
        _ => Change::Install { on_desktop: false },
    };
    let is_there = matches!(found, Found::There(_));
    match (&found, change) {
        (Found::SomebodyElses, _) => return Err(Failure::NotOurs(computer.places.home.root().to_owned())),
        (_, Change::Remove { .. }) => say(&format!("{}\n\n{}\n{}\n", words.remove_title, words.remove_for_all, folder(&computer))),
        (Found::There(version), _) => {
            say_there(&computer, version);
            match change {
                Change::Repair => say(&format!("{}\n", words.repairing)),
                _ if has_its_own => say(&format!("{}\n", words.own_too)),
                _ => {
                    say(&format!("{}\n", words.switches));
                    return Ok(0);
                }
            }
        }
        _ => say_what_comes(&computer),
    }
    let is_installing = matches!(change, Change::Install { .. });
    if is_installing && !is_there {
        say(&format!("{}\n", words.rights(true)));
    }
    // What is in the way of this person's Coys.
    let open = if !is_installing {
        computer.is_open()
    } else if has_its_own {
        say(&format!("{}\n", words.gives_way));
        setup.is_open()
    } else {
        None
    };
    let end_work = say_open(setup, open, arguments.end_work, asks)?;
    if arguments.uninstall {
        say_data(setup, arguments.with_data);
    }
    if asks && !agrees(words.go_on) {
        return Ok(3);
    }
    let stop = Stop::new();
    listen_for_ctrl_c(&stop);
    let mut line = Line::new(setup);
    let heard = setup.change_for_all(change, end_work, &stop, &mut |step| line.shows(step));
    line.ends();
    match heard? {
        Heard::Back { code, .. } => return Ok(code),
        Heard::Removed(left) => say_removed(setup, &left),
        _ => {
            if let Found::There(version) = computer.found() {
                say_installed(&computer, &version);
            }
        }
    }
    Ok(0)
}

fn folder(setup: &Setup) -> String {
    fill(setup.words.folder, &[("folder", &setup.places.home.root().display().to_string())])
}

fn say_there(setup: &Setup, version: &Version) {
    let words = setup.words;
    let which = if setup.is_for_all() { format!("{}\n", words.there_for_all) } else { String::new() };
    say(&format!("{}\n{which}{}\n{}\n", words.there, fill(words.version, &[("version", &version.to_string())]), folder(setup)));
}

fn say_what_comes(setup: &Setup) {
    let words = setup.words;
    say(&format!("{}\n\n{}\n{}\n{}\n", words.install_title, words.welcome, folder(setup), fill(words.room, &[("size", &words.size(ROOM))])));
}

fn say_installed(setup: &Setup, version: &Version) {
    let words = setup.words;
    let version = fill(words.version, &[("version", &version.to_string())]);
    say(&format!("{}\n{version}\n{}\n{}\n", words.installed, words.in_list, setup.places.starter().display()));
}

/// What is closed, and on how many tasks it works. Gives back whether those may be stopped: whoever says yes after this has agreed to it, and
/// somebody who is not asked has not.
fn say_open(setup: &Setup, open: Option<usize>, end_work: bool, asks: bool) -> Result<bool, Failure> {
    let (words, working) = (setup.words, open.unwrap_or_default());
    if open.is_some() {
        say(&format!("{}\n", words.closes));
    }
    if working > 0 {
        say(&format!("{}\n", fill(words.work_ends, &[("count", &working.to_string())])));
        if !asks && !end_work {
            return Err(Failure::Working(working));
        }
    }
    Ok(end_work || working > 0)
}

/// What becomes of the person's conversations and settings, if there are any.
fn say_data(setup: &Setup, goes: bool) {
    let words = setup.words;
    if let Some(data) = &setup.places.data {
        let place = |text: &str| fill(text, &[("data", &data.display().to_string())]);
        say(&format!("{}\n", if goes { place(words.data_box) } else { format!("{} {}", place(words.data_stays), words.data_switch) }));
    }
}

fn say_removed(setup: &Setup, left: &Left) {
    say(&format!("{}\n", [vec![setup.words.removed.to_owned()], left.say(setup.words)].concat().join("\n")));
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
            // It writes in this terminal, too, and `sudo` asks there.
            Step::InAnotherWindow => return self.ends(),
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
        if self.moves && !std::mem::take(&mut self.shown).is_empty() {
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
