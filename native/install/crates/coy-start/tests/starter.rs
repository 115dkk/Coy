//! The starter as a person starts it, over versions whose desktop is `examples/stand-in.rs`.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use coy_home::{Home, STARTER, Version, version};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Linux starts no program that somebody has open to write it, and a process that another test just starts has open for a moment whatever this
/// one has. So nobody copies a program while somebody starts one.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Installed(Home);

impl Installed {
    /// A home with the starter and these versions, the last of which is to be started and the one before it is the way back.
    fn with(versions: &[&str]) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // A name with a blank and with Korean in it, as the folder of a person may have one.
        let name = format!("coy start 시작-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let installed = Self(Home::at(std::env::temp_dir().join(name)));
        let _one = ONE_AT_A_TIME.lock();
        std::fs::create_dir_all(installed.0.root()).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_coy-start"), installed.0.root().join(STARTER)).unwrap();
        for version in versions {
            std::fs::create_dir_all(installed.0.version(&v(version))).unwrap();
            std::fs::copy(stand_in(), installed.0.program(&v(version))).unwrap();
            let mut held = installed.0.hold(Duration::from_secs(1)).unwrap();
            held.state.switch_to(&v(version), None);
            held.keep().unwrap();
        }
        installed
    }

    fn beside(&self, version: &str, name: &str) -> PathBuf {
        self.0.version(&v(version)).join(name)
    }

    fn start(&self, arguments: &[&str]) -> Output {
        self.spawn(arguments).wait_with_output().unwrap()
    }

    fn spawn(&self, arguments: &[&str]) -> Child {
        let _one = ONE_AT_A_TIME.lock();
        let mut starter = Command::new(self.0.root().join(STARTER));
        starter.args(arguments).env("COY_START_SAYS_IT_ON_STDERR", "1").env("LC_ALL", "C").stderr(Stdio::piped()).spawn().unwrap()
    }

    /// What the desktop of a version was given at each of its starts. On Windows the starter is gone before the desktop is through.
    fn given(&self, version: &str, starts: usize) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let lines = std::fs::read_to_string(self.beside(version, "given")).unwrap_or_default();
            let given: Vec<_> = lines.lines().filter_map(|line| Some(line.split_once(' ')?.1.to_owned())).collect();
            if given.len() >= starts || Instant::now() > until {
                return given;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The processes that count as starts have ended, so the next start sees them as such.
    fn until_nothing_runs(&self, version: &str) {
        let until = Instant::now() + Duration::from_secs(20);
        let folder = self.0.version(&v(version));
        while self.0.state().unwrap().starts().into_iter().any(|start| coy_home::runs_in(start, &folder)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.root());
    }
}

fn v(text: &str) -> Version {
    version(text).unwrap()
}

/// Cargo builds the examples for the tests, beside the programs.
fn stand_in() -> PathBuf {
    let built = Path::new(env!("CARGO_BIN_EXE_coy-start")).parent().unwrap().join("examples").join("stand-in");
    built.with_extension(std::env::consts::EXE_EXTENSION)
}

#[test]
fn it_starts_the_version_with_what_it_was_given() {
    let installed = Installed::with(&["0.1.0", "0.2.0"]);
    std::fs::write(installed.beside("0.2.0", "does"), "arrives").unwrap();
    let arguments = ["--open", r#"C:\a folder\"quoted"\"#, "", "한글", "--", "a b"];
    let output = installed.start(&arguments);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(installed.given("0.2.0", 1), [arguments.join("|")]);
    let until = Instant::now() + Duration::from_secs(20);
    while installed.0.state().unwrap().arrived().is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(installed.0.state().unwrap().starts().len(), 0);
    assert_eq!(installed.given("0.1.0", 0).len(), 0);
}

#[test]
fn after_two_starts_that_did_not_arrive_it_goes_back_and_says_so() {
    let installed = Installed::with(&["0.1.0", "0.2.0"]);
    for start in 1..=2 {
        assert!(installed.start(&["--first"]).status.success());
        assert_eq!(installed.given("0.2.0", start).len(), start);
        assert_eq!(installed.0.state().unwrap().starts().len(), start);
        installed.until_nothing_runs("0.2.0");
    }
    std::fs::write(installed.beside("0.1.0", "does"), "arrives").unwrap();
    assert!(installed.start(&["--then"]).status.success());
    assert_eq!(installed.given("0.1.0", 1), ["--fell-back-from|0.2.0|--then"]);
    assert!(installed.start(&["--after"]).status.success());
    assert_eq!(installed.given("0.1.0", 2), ["--fell-back-from|0.2.0|--then", "--after"], "it says so once");
    assert_eq!(installed.0.state().unwrap().failed(), [v("0.2.0")]);
}

#[test]
fn a_program_that_the_system_does_not_start_is_passed_over_at_once() {
    let installed = Installed::with(&["0.1.0", "0.2.0"]);
    // Longer than any header, so that Windows does not take it for a program of 16 bits.
    std::fs::write(installed.0.program(&v("0.2.0")), [0_u8; 4096]).unwrap();
    assert!(installed.start(&["a"]).status.success());
    assert_eq!(installed.given("0.1.0", 1), ["--fell-back-from|0.2.0|a"]);
    let state = installed.0.state().unwrap();
    assert_eq!((state.current(), state.starts().len()), (Some(v("0.2.0")), 1), "it is tried once more");
}

#[test]
fn it_says_what_to_do_when_there_is_nothing_to_start() {
    let installed = Installed::with(&[]);
    let output = installed.start(&[]);
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(said.contains("install it again") && said.contains(&installed.0.root().display().to_string()), "{said}");
    // Somebody copied it to the desktop instead of making a shortcut. It leaves nothing behind there.
    let there: Vec<_> = std::fs::read_dir(installed.0.root()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(there, [STARTER]);

    let installed = Installed::with(&["0.1.0"]);
    std::fs::write(installed.0.program(&v("0.1.0")), [0_u8; 4096]).unwrap();
    let output = installed.start(&[]);
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(said.contains("Coy 0.1.0 could not be started"), "{said}");
}

/// The state cannot be changed, because somebody holds it and does not let go.
#[test]
fn it_starts_also_when_it_can_write_nothing_down() {
    let installed = Installed::with(&["0.1.0"]);
    let _held = installed.0.hold(Duration::from_secs(1)).unwrap();
    assert!(installed.start(&["a"]).status.success());
    assert_eq!(installed.given("0.1.0", 1), ["a"]);
}

/// The same home for two accounts, each of which has its files elsewhere. The starter finds that by the variable that names them.
#[test]
fn in_a_shared_home_each_person_has_their_own_way_back() {
    let installed = Installed::with(&["0.1.0", "0.2.0"]);
    // The setup with an administrator's rights has made it, and nobody else writes there.
    std::fs::remove_file(installed.0.root().join("state.json")).unwrap();
    for version in ["0.1.0", "0.2.0"] {
        let mut held = Home::for_all_at(installed.0.root()).hold(Duration::from_secs(1)).unwrap();
        held.state.switch_to(&v(version), None);
        held.keep().unwrap();
    }
    std::fs::write(installed.beside("0.1.0", "does"), "arrives").unwrap();
    let decided = || std::fs::read_to_string(installed.0.root().join("state.json")).unwrap();
    let before = decided();
    let files = |person: &str| installed.0.root().join("people").join(person);
    let starts = |person: &str| {
        let _one = ONE_AT_A_TIME.lock();
        let mut starter = Command::new(installed.0.root().join(STARTER));
        starter.env(if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_STATE_HOME" }, files(person)).stderr(Stdio::piped()).output().unwrap()
    };
    let part = |person: &str| installed.0.clone().with_part(files(person).join(if cfg!(windows) { "Coy" } else { "coy" }));
    for start in 1..=2 {
        assert!(starts("one").status.success());
        assert_eq!(installed.given("0.2.0", start).len(), start);
        assert_eq!(part("one").state().unwrap().starts().len(), start);
        installed.until_nothing_runs("0.2.0");
    }
    assert!(starts("one").status.success());
    assert_eq!(installed.given("0.1.0", 1), ["--fell-back-from|0.2.0"]);
    assert_eq!(part("one").state().unwrap().current(), Some(v("0.1.0")));
    // The other one has never started Coy, and gets what everybody has.
    assert!(starts("other").status.success());
    assert_eq!((installed.given("0.2.0", 3).len(), part("other").state().unwrap().starts().len()), (3, 1));
    assert_eq!(decided(), before);
}

#[cfg(unix)]
#[test]
fn it_becomes_the_program() {
    let installed = Installed::with(&["0.1.0"]);
    let mut starter = installed.spawn(&[]);
    starter.wait().unwrap();
    let given = std::fs::read_to_string(installed.beside("0.1.0", "given")).unwrap();
    assert!(given.starts_with(&format!("{} ", starter.id())), "{given}");
}
