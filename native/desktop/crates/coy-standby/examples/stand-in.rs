//! Stands in for the desktop in the tests of the gate (`tests/gate.rs`). It goes in as the desktop does, and then does what a file beside its
//! runtime folder says, one word after the other:
//!
//! - `hangs`: it never gets as far as a window. `slow`: it takes three seconds.
//! - `dies`: it ends before anybody can reach it, and leaves a program behind that lives on, as the core does.
//! - `arrives`: its version works, as when the core has taken it.
//! - `locks`: it has the lock and never opens the door, as one that stands still before it gets that far.
//! - `mute`: it takes over from nobody, as a window that stands still.
//! - `joins`: it becomes version 0.1.0, as when the core of that one still works for somebody.
//! - `restarts`: it ends as soon as there is a file `restart`, and starts Coy again.
//! - `gives-way`: it does that as one that waits in the tray, and stays until the next one is there.
//! - `breaks`: it ends before anybody can reach it, every time.
//! - `hurries`: what it waits for has to come within a few seconds. On a computer that is busy, that says something only of one that hangs or is
//!   mute.
//! - `asks`: where one does not answer, it asks for a while and then lets it be. Otherwise it ends that one and starts Coy again.
//!
//! A word with a version after it, as `hangs-0.2.0`, is for that version alone. It is up until there is a file `end`, or one with its number after
//! that word. Called `Coy` it is the starter, and does what `coy-start` does.
#![allow(clippy::zombie_processes, reason = "what it starts outlives it")]

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use coy_home::{FELL_BACK, Home, STARTER};
use coy_standby::{Entered, Gate, Given, Look, become_program};

const PATIENCE: Duration = Duration::from_secs(10);

fn main() {
    let me = std::env::current_exe().expect("the program knows where it lies");
    let runtime = || std::env::var_os("COY_STAND_IN").map(PathBuf::from).expect("a test says where");
    if me.file_name().is_some_and(|name| name == STARTER) {
        // On Windows it is there for a moment beside what it has started, and writes that down only then.
        StandsIn { runtime: runtime(), name: String::new() }.note("the starter");
        return starter(&me);
    }
    if std::env::args().nth(1).as_deref() == Some("--stays") {
        return std::thread::sleep(Duration::from_secs(20));
    }
    let around = Home::around(&me);
    let name = around.as_ref().map_or("unpacked".into(), |(_, version)| version.to_string());
    StandsIn { runtime: runtime(), name }.run(around);
}

/// `coy-start` belongs to another workspace, so this is how it starts a version, without what it does for a program that cannot be started.
fn starter(me: &Path) {
    let home = Home::at(me.parent().expect("a program lies in a folder"));
    let mut held = home.hold(PATIENCE).expect("the state can be changed");
    let start = held.state.next_start(&home).expect("a version is there");
    let fell_back = start.instead_of.map(|version| [FELL_BACK.into(), version.to_string().into()]);
    let mut desktop = Command::new(home.program(&start.version));
    desktop.args(fell_back.into_iter().flatten().chain(std::env::args_os().skip(1)).collect::<Vec<OsString>>());
    #[cfg(unix)]
    {
        held.state.started(std::process::id());
        held.keep().expect("the state can be written");
        drop(held);
        panic!("{}", std::os::unix::process::CommandExt::exec(&mut desktop));
    }
    #[cfg(windows)]
    {
        held.state.started(desktop.spawn().expect("it can be started").id());
        held.keep().expect("the state can be written");
    }
}

struct StandsIn {
    runtime: PathBuf,
    /// Its version, or that it is none of a home.
    name: String,
}

impl StandsIn {
    fn beside(&self, name: &str) -> PathBuf {
        self.runtime.with_extension(name)
    }

    fn does(&self, what: &str) -> bool {
        std::fs::read_to_string(self.beside("does")).unwrap_or_default().split_whitespace().any(|word| word == what || word == format!("{what}-{}", self.name))
    }

    fn note(&self, what: &str) {
        let mut notes = std::fs::File::options().create(true).append(true).open(self.beside("notes")).expect("the notes can be written");
        notes.write_all(format!("{} {what}\n", std::process::id()).as_bytes()).expect("the notes can be written");
    }

    fn run(&self, around: Option<(Home, coy_home::Version)>) {
        let name = &self.name;
        let given = Given::of_this_start();
        let words = |given: &Given| given.arguments.iter().map(|argument| argument.to_string_lossy()).collect::<Vec<_>>().join("|");
        self.note(&format!("starts {name} {}", words(&given)));
        let mut gate = Gate::of(&self.runtime, around.clone());
        if self.does("hurries") {
            [gate.stuck_after, gate.reached_within, gate.answers_within] = [6, 8, 2].map(Duration::from_secs);
        }
        if std::env::var_os("COY_STAND_IN_NO_LOCKS").is_some() {
            gate = gate.without_locks();
        }
        if self.does("locks") {
            let _ = std::fs::remove_file(self.beside("does"));
            std::fs::create_dir_all(&self.runtime).expect("the folder can be made");
            let _lock = coy_home::lock(&self.runtime.join("desktop.lock"), PATIENCE).expect("nobody else has it");
            self.note("locks");
            while !self.beside("lets go").exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
            return;
        }
        let (to, visits) = channel();
        let door = match gate.enter(&given, move |visit| drop(to.send(visit))) {
            Entered::First(door) => door,
            Entered::HandedOver => return self.note("handed over"),
            Entered::Silent(silent) if !silent.can_be_ended() => {
                self.note("unreachable");
                while silent.look() != Look::Gone {
                    std::thread::sleep(Duration::from_millis(20));
                }
                panic!("{}", gate.start_over(&given));
            }
            Entered::Silent(silent) => {
                self.note("silent");
                if self.does("asks") {
                    std::thread::sleep(Duration::from_secs(4));
                    return self.note("leaves it");
                }
                silent.end().expect("it can be ended");
                while silent.look() != Look::Gone {
                    std::thread::sleep(Duration::from_millis(20));
                }
                self.note("ended it");
                panic!("{}", gate.start_over(&given));
            }
        };
        self.note(&format!("first {name}"));
        if self.does("joins") {
            // It asks the core first.
            std::thread::sleep(Duration::from_millis(50));
            drop(door);
            let (home, _) = around.expect("only an installed one joins another");
            home.left_to_another().expect("the state can be written");
            let other = coy_home::version("0.1.0").expect("that is a version");
            panic!("{}", become_program(&home.program(&other), &given.arguments));
        }
        if self.does("dies") {
            let _ = std::fs::remove_file(self.beside("does"));
            let mut stays = Command::new(std::env::current_exe().expect("the program knows where it lies"));
            stays.arg("--stays").stderr(Stdio::null()).spawn().expect("it can be started");
            std::process::exit(1);
        }
        if self.does("breaks") {
            std::process::exit(1);
        }
        if self.does("hangs") {
            std::thread::sleep(Duration::from_secs(60));
        }
        if self.does("slow") {
            std::thread::sleep(Duration::from_secs(3));
        }
        door.can_be_reached();
        self.note(&format!("up {name}"));
        if let Some((home, version)) = around.as_ref().filter(|_| self.does("arrives")) {
            home.arrived(version).expect("the state can be written");
        }
        let until = Instant::now() + Duration::from_secs(120);
        let ends = [self.beside("end"), self.beside(&format!("end {}", std::process::id()))];
        while !ends.iter().any(|end| end.exists()) && Instant::now() < until {
            if self.does("restarts") && self.beside("restart").exists() {
                let _ = std::fs::remove_file(self.beside("restart"));
                if self.does("gives-way") {
                    gate.give_way(door);
                    return self.note("ends");
                }
                drop(door);
                let (home, _) = around.expect("only an installed one is started again");
                Command::new(&coy_standby::programs(&home)[0]).arg("--again").spawn().expect("it can be started");
                // It still ends while the next one starts.
                std::thread::sleep(Duration::from_secs(1));
                return self.note("ends");
            }
            if self.does("mute") {
                std::thread::sleep(Duration::from_millis(20));
            } else if let Ok(visit) = visits.recv_timeout(Duration::from_millis(20)) {
                self.note(&format!("took {}", words(&visit.given)));
                visit.taken();
            }
        }
        drop(door);
        self.note("ends");
    }
}
