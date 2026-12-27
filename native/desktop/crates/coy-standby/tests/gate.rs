//! The gate as a person comes to it: with programs that start, wait, hang and die. `examples/stand-in.rs` stands in for the desktop, and for the
//! starter.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use coy_home::{Home, STARTER, State, Version, version};

/// Linux starts no program that somebody has open to write it, and a process that another test just starts has open for a moment whatever this
/// one has. So nobody copies a program while somebody starts one.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const LONG: Duration = Duration::from_secs(60);

struct Trial {
    folder: tempfile::TempDir,
    runtime: PathBuf,
    home: Option<Home>,
    without_locks: bool,
    children: Vec<Child>,
}

impl Trial {
    /// A Coy that somebody has unpacked by hand.
    fn unpacked() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let runtime = folder.path().join("runtime 폴더");
        Self { folder, runtime, home: None, without_locks: false, children: Vec::new() }
    }

    /// An installed one with these versions. The last one is to be started, and the one before it has worked.
    fn installed(versions: &[&str]) -> Self {
        let mut trial = Self::unpacked();
        let home = Home::at(trial.folder.path().join("home"));
        let _one = ONE_AT_A_TIME.lock();
        std::fs::create_dir_all(home.root()).unwrap();
        std::fs::copy(stand_in(), home.root().join(STARTER)).unwrap();
        for version in versions {
            let version = v(version);
            std::fs::create_dir_all(home.version(&version)).unwrap();
            std::fs::copy(stand_in(), home.program(&version)).unwrap();
            if let Some(before) = home.state().unwrap().current() {
                home.arrived(&before).unwrap();
            }
            switch(&home, &version);
        }
        trial.home = Some(home);
        trial
    }

    fn does(&self, what: &str) {
        std::fs::write(self.runtime.with_extension("does"), what).unwrap();
    }

    fn says(&self, name: &str) {
        std::fs::write(self.runtime.with_extension(name), "").unwrap();
    }

    fn start(&mut self, arguments: &[&str]) {
        let program = self.home.as_ref().map_or_else(stand_in, |home| home.root().join(STARTER));
        let _one = ONE_AT_A_TIME.lock();
        let mut start = Command::new(program);
        start.args(arguments).env("COY_STAND_IN", &self.runtime).env_remove("XDG_ACTIVATION_TOKEN").env_remove("DESKTOP_STARTUP_ID");
        if self.without_locks {
            start.env("COY_STAND_IN_NO_LOCKS", "1");
        }
        self.children.push(start.stdout(Stdio::null()).spawn().unwrap());
    }

    fn start_many(&mut self, starts: usize, arguments: &[&str]) {
        for _ in 0..starts {
            self.start(arguments);
        }
    }

    /// What each process has noted, in the order of time.
    fn notes(&self) -> Vec<(u32, String)> {
        let notes = std::fs::read_to_string(self.runtime.with_extension("notes")).unwrap_or_default();
        notes.lines().filter_map(|line| line.split_once(' ')).map(|(id, note)| (id.parse().unwrap(), note.to_owned())).collect()
    }

    fn count(&self, note: &str) -> usize {
        self.notes().iter().filter(|(_, other)| other == note).count()
    }

    fn until(&self, what: &str, is: impl Fn(&Self) -> bool) {
        let until = Instant::now() + LONG;
        while !is(self) {
            assert!(Instant::now() < until, "{what}: {:#?}", self.notes());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn until_noted(&self, note: &str, times: usize) {
        self.until(&format!("{times} times {note:?}"), |trial| trial.count(note) >= times);
    }

    /// The processes that are there, among all that have ever noted something.
    fn running(&mut self) -> Vec<u32> {
        // On Linux one that has ended is there until somebody has asked after it.
        self.children.iter_mut().for_each(|child| drop(child.try_wait()));
        let mut all: Vec<_> = self.notes().into_iter().map(|(id, _)| id).collect();
        all.sort_unstable();
        all.dedup();
        let folder = self.home.as_ref().map_or_else(|| stand_in().parent().unwrap().to_owned(), |home| home.root().to_owned());
        all.retain(|id| coy_home::runs_in(*id, &folder));
        all
    }

    /// Everybody has come to an end but one. That goes for the starters too, so the state of the home says by now who was started.
    fn until_one_runs(&mut self) -> u32 {
        let until = Instant::now() + LONG;
        loop {
            let running = self.running();
            if let [one] = running[..] {
                return one;
            }
            assert!(Instant::now() < until, "{running:?} run: {:#?}", self.notes());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn state(&self) -> State {
        self.home.as_ref().unwrap().state().unwrap()
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        self.says("end");
        let until = Instant::now() + Duration::from_secs(5);
        while !self.running().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn switch(home: &Home, version: &Version) {
    let mut held = home.hold(Duration::from_secs(10)).unwrap();
    held.state.switch_to(version, None);
    held.keep().unwrap();
}

fn v(text: &str) -> Version {
    version(text).unwrap()
}

/// Cargo builds the examples for the tests, in a folder above them.
fn stand_in() -> PathBuf {
    let name = Path::new("stand-in").with_extension(std::env::consts::EXE_EXTENSION);
    let test = std::env::current_exe().unwrap();
    let mut built = test.ancestors().flat_map(|folder| [folder.join(&name), folder.join("examples").join(&name)]);
    built.find(|path| path.is_file()).expect("cargo test builds the examples")
}

/// What a home says about its versions.
fn known(state: &State) -> String {
    format!("{:?}", (state.current(), state.previous(), state.arrived(), state.failed(), state.starts()))
}

#[test]
fn thirty_starts_beside_one_that_runs_change_nothing() {
    let mut trial = Trial::installed(&["0.1.0", "0.2.0"]);
    trial.does("arrives");
    trial.start(&[]);
    trial.until_noted("up 0.2.0", 1);
    trial.until("it has arrived", |trial| trial.state().arrived().is_some());
    let (before, first) = (known(&trial.state()), trial.until_one_runs());
    trial.start_many(30, &["--open", "a b", ""]);
    trial.until_noted("handed over", 30);
    assert_eq!(trial.until_one_runs(), first);
    assert_eq!((trial.count("took --open|a b|"), trial.count("first 0.2.0")), (30, 1));
    assert_eq!(known(&trial.state()), before);
}

#[test]
fn of_thirty_starts_at_once_one_becomes_coy() {
    for mut trial in [Trial::installed(&["0.1.0", "0.2.0"]), Trial::unpacked()] {
        trial.does("slow arrives");
        trial.start_many(30, &[]);
        trial.until_noted("handed over", 29);
        let one = trial.until_one_runs();
        let firsts: Vec<_> = trial.notes().into_iter().filter(|(_, note)| note.starts_with("first")).collect();
        assert_eq!(firsts.len(), 1, "{firsts:?}");
        assert_eq!(firsts[0].0, one);
        if trial.home.is_some() {
            let state = trial.state();
            assert_eq!((state.arrived().unwrap().by, state.starts(), state.failed()), (one, vec![], vec![]));
        }
    }
}

/// An update has come while Coy is open.
#[test]
fn a_start_of_another_version_hands_over_as_well() {
    let mut trial = Trial::installed(&["0.1.0"]);
    std::fs::create_dir_all(trial.home.as_ref().unwrap().version(&v("0.2.0"))).unwrap();
    std::fs::copy(stand_in(), trial.home.as_ref().unwrap().program(&v("0.2.0"))).unwrap();
    trial.does("arrives");
    trial.start(&[]);
    trial.until("it has arrived", |trial| trial.state().arrived().is_some());
    switch(trial.home.as_ref().unwrap(), &v("0.2.0"));
    for start in 1..=5 {
        trial.start(&[]);
        trial.until_noted("handed over", start);
        trial.until_one_runs();
        let state = trial.state();
        assert_eq!((state.current(), state.arrived(), state.starts()), (Some(v("0.2.0")), None, vec![]), "it neither failed nor worked");
    }
    assert_eq!((trial.count("starts 0.2.0 "), trial.count("first 0.2.0")), (5, 0));
}

/// Coy starts itself again for an update, and the person clicks in the same moment.
#[test]
fn the_next_version_gets_in_while_the_old_program_still_ends() {
    let mut trial = Trial::installed(&["0.1.0", "0.2.0"]);
    trial.does("arrives restarts-0.2.0 mute-0.2.0");
    trial.start(&[]);
    trial.until_noted("up 0.2.0", 1);
    trial.until("it has arrived", |trial| trial.state().arrived().is_some());
    trial.start_many(5, &["--clicked"]);
    trial.until_noted("starts 0.2.0 --clicked", 5);
    switch(trial.home.as_ref().unwrap(), &v("0.1.0"));
    trial.says("restart");
    trial.until_noted("up 0.1.0", 1);
    trial.until_noted("handed over", 5);
    let one = trial.until_one_runs();
    assert_eq!((trial.count("first 0.2.0"), trial.count("first 0.1.0")), (1, 1), "nobody goes on as the old version");
    trial.until("the next one has arrived", |trial| trial.state().arrived().is_some());
    assert_eq!((trial.state().arrived().unwrap().by, trial.state().starts()), (one, vec![]));
}

/// The window of the version before was closed while a task runs, and the person clicks twice after an update. Each start becomes that version
/// by itself, and they must not keep each other from it.
/// Coy waits in the tray while the next version is ready.
fn waits_and_gives_way(does: &str) -> Trial {
    let mut trial = Trial::installed(&["0.1.0"]);
    trial.does(&format!("arrives-0.1.0 restarts gives-way hurries {does}"));
    trial.start(&["--tray"]);
    trial.until_noted("up 0.1.0", 1);
    trial.until("it has arrived", |trial| trial.state().arrived().is_some());
    let home = trial.home.clone().unwrap();
    std::fs::create_dir_all(home.version(&v("0.2.0"))).unwrap();
    {
        let _one = ONE_AT_A_TIME.lock();
        std::fs::copy(stand_in(), home.program(&v("0.2.0"))).unwrap();
    }
    switch(&home, &v("0.2.0"));
    trial.says("restart");
    trial
}

#[test]
fn a_coy_that_waits_becomes_the_next_version() {
    let mut trial = waits_and_gives_way("arrives-0.2.0");
    trial.until_noted("ends", 1);
    trial.until_one_runs();
    assert_eq!((trial.count("starts 0.2.0 --tray"), trial.count("up 0.2.0"), trial.count("took --tray")), (1, 1, 1), "{:#?}", trial.notes());
    assert_eq!((trial.state().current(), trial.state().failed()), (Some(v("0.2.0")), Vec::new()));
    // It has all the time that it wants: nobody needs a window of it.
    std::thread::sleep(Duration::from_secs(8));
    trial.until_one_runs();
}

#[test]
fn a_version_that_does_not_start_is_tried_once_by_a_coy_that_waits() {
    for fails in ["breaks-0.2.0", "hangs-0.2.0"] {
        let mut trial = waits_and_gives_way(fails);
        trial.until_noted("up 0.1.0", 2);
        trial.until_noted("ends", 1);
        trial.until_one_runs();
        assert_eq!((trial.count("starts 0.2.0 --tray"), trial.count("starts 0.1.0 --fell-back-from|0.2.0|--tray")), (1, 1), "{:#?}", trial.notes());
        assert_eq!((trial.state().current(), trial.state().failed()), (Some(v("0.1.0")), vec![v("0.2.0")]), "and it is not tried again");
    }
}

#[test]
fn starts_that_become_another_version_come_to_an_end() {
    let mut trial = Trial::installed(&["0.1.0", "0.2.0"]);
    trial.does("joins-0.2.0 arrives");
    trial.start_many(10, &[]);
    trial.until_noted("up 0.1.0", 1);
    trial.until_noted("handed over", 9);
    let one = trial.until_one_runs();
    assert_eq!((trial.count("first 0.1.0"), trial.count("starts 0.2.0 ")), (1, 10), "nobody has started over");
    assert!(trial.count("first 0.2.0") <= 10);
    let state = trial.state();
    assert_eq!((state.current(), state.arrived(), state.starts()), (Some(v("0.2.0")), None, vec![]), "nothing is known of the next one");
    assert_eq!(trial.notes().into_iter().find(|(_, note)| note == "up 0.1.0").unwrap().0, one);
}

/// The window is closed, and the person thinks better of it in the same moment.
#[test]
fn a_start_that_waited_for_the_end_of_the_first_one_counts_as_any_other() {
    let mut trial = Trial::installed(&["0.1.0", "0.2.0"]);
    trial.does("arrives mute");
    trial.start(&[]);
    trial.until("it has arrived", |trial| trial.state().arrived().is_some());
    let first = trial.until_one_runs();
    trial.start(&["--clicked"]);
    trial.until("it says nothing yet", |trial| trial.count("starts 0.2.0 --clicked") == 1 && trial.state().starts().is_empty());
    trial.does("mute");
    // Only the first one: the other is up in the next moment, and would end as well.
    trial.says(&format!("end {first}"));
    trial.until_noted("up 0.2.0", 2);
    let one = trial.until_one_runs();
    assert_eq!((trial.count("starts 0.2.0 --clicked"), trial.state().starts()), (1, vec![one]), "it is there, and has not arrived yet");
}

/// What it has started lives on, as the core does, and must not hold anything of it.
#[test]
fn when_the_first_one_dies_before_it_can_be_reached_another_takes_over() {
    for mut trial in [Trial::installed(&["0.1.0", "0.2.0"]), Trial::unpacked()] {
        trial.does("dies");
        trial.start_many(6, &[]);
        trial.until_noted("handed over", 4);
        let firsts = trial.notes().into_iter().filter(|(_, note)| note.starts_with("first")).count();
        assert_eq!(firsts, 2);
        trial.until_one_runs();
        if trial.home.is_some() {
            assert_eq!(trial.state().starts().len(), 2, "the one that died, and the one that is there and has not arrived");
        }
    }
}

/// The new version hangs at its start, and a person in a hurry clicks. After two that ended by themselves the version before is there, without
/// another click, and all that waited have led to it.
#[test]
fn a_version_that_hangs_gives_way_to_the_one_before() {
    let mut trial = Trial::installed(&["0.1.0", "0.2.0"]);
    trial.does("hurries hangs-0.2.0 arrives");
    trial.start_many(5, &["--clicked"]);
    trial.until_noted("up 0.1.0", 1);
    trial.until_noted("handed over", 2);
    trial.until_one_runs();
    assert_eq!((trial.count("first 0.2.0"), trial.count("first 0.1.0"), trial.count("handed over")), (2, 1, 2));
    let state = trial.state();
    assert_eq!((state.current(), state.failed(), state.starts()), (Some(v("0.1.0")), vec![v("0.2.0")], vec![]));
    assert!(trial.notes().iter().any(|(_, note)| note == "starts 0.1.0 --fell-back-from|0.2.0|--clicked"));
}

#[test]
fn one_that_hangs_ends_by_itself() {
    let mut trial = Trial::unpacked();
    trial.does("hurries hangs");
    trial.start(&[]);
    assert_eq!(trial.children[0].wait().unwrap().code(), Some(coy_standby::STUCK_CODE));
    trial.does("");
    trial.start(&[]);
    trial.until_noted("up unpacked", 1);
}

#[test]
fn one_that_was_killed_is_in_nobodys_way() {
    let mut trial = Trial::unpacked();
    trial.start(&[]);
    trial.until_noted("up unpacked", 1);
    trial.children[0].kill().unwrap();
    trial.children[0].wait().unwrap();
    trial.start(&[]);
    trial.until_noted("up unpacked", 2);
}

/// It is up, and its window stands still. The person has it ended, and Coy is there again.
#[test]
fn one_that_does_not_answer_is_ended_only_when_the_person_says_so() {
    for mut trial in [Trial::installed(&["0.1.0", "0.2.0"]), Trial::unpacked()] {
        trial.does("hurries mute asks");
        trial.start(&[]);
        trial.until("it is up", |trial| trial.notes().iter().any(|(_, note)| note.starts_with("up")));
        let one = trial.until_one_runs();
        trial.start_many(10, &[]);
        trial.until_noted("leaves it", 1);
        assert_eq!(trial.until_one_runs(), one, "it is still there");
        assert_eq!((trial.count("silent"), trial.count("handed over")), (1, 9), "ten starts are one question");
        trial.does("hurries mute");
        trial.start(&[]);
        trial.until_noted("ended it", 1);
        trial.until("Coy is there again", |trial| trial.notes().iter().filter(|(_, note)| note.starts_with("up")).count() == 2);
        assert_ne!(trial.until_one_runs(), one);
        if trial.home.is_some() {
            assert_eq!(trial.state().starts().len(), 2, "each that got in counts once: {:?}", trial.state());
        }
    }
}

/// It has the lock, and stands still before anybody can call it. Nobody knows which program that is, so the person is told how to end it.
#[test]
fn one_that_cannot_be_reached_is_told_once_and_waited_for() {
    for mut trial in [Trial::installed(&["0.1.0", "0.2.0"]), Trial::unpacked()] {
        trial.does("locks");
        trial.start(&[]);
        trial.until_noted("locks", 1);
        trial.does("hurries");
        trial.start_many(10, &[]);
        trial.until_noted("unreachable", 1);
        trial.until_noted("handed over", 9);
        assert_eq!((trial.count("unreachable"), trial.count("handed over")), (1, 9), "ten starts are one question");
        if trial.home.is_some() {
            assert_eq!(trial.state().starts().len(), 1, "of the ten nobody has failed");
        }
        trial.says("lets go");
        trial.until("Coy is there again", |trial| trial.notes().iter().any(|(_, note)| note.starts_with("up")));
        trial.until_one_runs();
    }
}

#[test]
fn two_folders_do_not_hear_of_each_other() {
    let mut trials = [Trial::unpacked(), Trial::unpacked()];
    for trial in &mut trials {
        trial.start(&["--first"]);
        trial.until_noted("up unpacked", 1);
    }
    for trial in &mut trials {
        trial.start(&["--second"]);
        trial.until_noted("took --second", 1);
        trial.until_noted("handed over", 1);
        assert_eq!(trial.count("first unpacked"), 1);
    }
}

#[test]
fn a_folder_without_locks_has_one_coy_as_well() {
    let mut trial = Trial::unpacked();
    trial.without_locks = true;
    trial.start_many(10, &[]);
    trial.until_noted("handed over", 9);
    trial.until_one_runs();
    trial.says("end");
    trial.until_noted("ends", 1);
    std::fs::remove_file(trial.runtime.with_extension("end")).unwrap();
    // One that finds locks there and one that finds none hear of each other.
    for (start, without_locks) in [false, true, false].into_iter().enumerate() {
        trial.without_locks = without_locks;
        trial.start(&[]);
        trial.until_noted(if start == 0 { "up unpacked" } else { "handed over" }, if start == 0 { 2 } else { 9 + start });
    }
    assert_eq!(trial.count("first unpacked"), 2);
}

/// Programs that tidy up temporary files do not ask who has them open.
#[test]
fn a_lock_that_was_taken_away_lets_nobody_in() {
    let mut trial = Trial::unpacked();
    trial.start(&[]);
    trial.until_noted("up unpacked", 1);
    std::fs::remove_file(trial.runtime.join("desktop.lock")).unwrap();
    for start in 1..=3 {
        trial.start(&[]);
        trial.until_noted("handed over", start);
    }
    assert_eq!(trial.count("first unpacked"), 1);
}

/// The address of a socket has room for about a hundred bytes.
#[test]
fn the_folder_can_lie_deep() {
    let mut trial = Trial::unpacked();
    trial.runtime = trial.folder.path().join("a folder with a long name, ".repeat(4) + "and in it").join("runtime");
    std::fs::create_dir_all(trial.runtime.parent().unwrap()).unwrap();
    trial.start(&[]);
    trial.until_noted("up unpacked", 1);
    trial.start(&["한글"]);
    trial.until_noted("took 한글", 1);
}

#[cfg(unix)]
#[test]
fn nobody_else_can_open_what_lies_there() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut trial = Trial::unpacked();
    trial.start(&[]);
    trial.until_noted("up unpacked", 1);
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let there = ["desktop.lock", "desktop.sock"].map(|name| mode(&trial.runtime.join(name)));
    assert_eq!((mode(&trial.runtime), there), (0o700, [0o600, 0o600]));
    trial.says("end");
    trial.until_noted("ends", 1);
    let left: Vec<_> = std::fs::read_dir(&trial.runtime).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(left, ["desktop.lock"]);
}
