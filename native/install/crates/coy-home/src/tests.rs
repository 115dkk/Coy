mod shared;

use super::*;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

const DAY: u64 = 24 * 60 * 60;
/// When the version was made that the tests switch to.
const MADE: u64 = 1_798_135_435;

/// A home of its own for each test, gone when the test is over.
struct Trial(Home);

impl Trial {
    fn with(versions: &[&str]) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("coy-home-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let trial = Self(Home::at(std::env::temp_dir().join(name)));
        std::fs::create_dir_all(trial.0.root()).unwrap();
        versions.iter().for_each(|version| trial.install(version));
        trial
    }

    fn install(&self, version: &str) {
        std::fs::create_dir_all(self.0.version(&v(version))).unwrap();
        std::fs::write(self.0.program(&v(version)), b"").unwrap();
    }

    /// Changes the state and writes it down.
    fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let mut held = self.0.hold(PATIENCE).unwrap();
        let changed = change(&mut held.state);
        held.keep().unwrap();
        changed
    }

    fn state(&self) -> State {
        self.0.state().unwrap()
    }

    fn write(&self, text: &str) {
        std::fs::write(self.0.root().join("state.json"), text).unwrap();
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.0.root().join("state.json")).unwrap()
    }

    /// Starts as the starter does, with a process that has ended by the next start.
    fn start(&self) -> Option<Start> {
        self.change(|state| {
            let start = state.next_start(&self.0);
            state.started(0);
            start
        })
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.root());
    }
}

fn v(text: &str) -> Version {
    version(text).unwrap()
}

fn plain(version: &str) -> Option<Start> {
    Some(Start { version: v(version), instead_of: None })
}

fn back(version: &str, instead_of: &str) -> Option<Start> {
    Some(Start { version: v(version), instead_of: Some(v(instead_of)) })
}

#[test]
fn a_program_lies_in_a_home_only_with_the_state_beside_the_versions() {
    let trial = Trial::with(&["0.1.0-pre.22"]);
    let version = v("0.1.0-pre.22");
    let desktop = trial.0.program(&version);
    assert_eq!(Home::around(&desktop), None, "a folder that looks like one is none yet");
    trial.change(|state| state.switch_to(&version, None));
    assert_eq!(Home::around(&desktop), Some((trial.0.clone(), version.clone())));
    assert_eq!(Home::around(&trial.0.version(&version).join("core").join("coyd")), Some((trial.0.clone(), version)), "the core lies deeper");
    assert_eq!(Home::around(&trial.0.root().join(STARTER)), None, "the starter is of no version");
    assert_eq!(Home::around(&trial.0.root().join("elsewhere").join("0.1.0-pre.22").join(PROGRAM)), None);
    assert_eq!(Home::around(Path::new("coy-0.1.0-pre.22-linux-x64/coy-desktop")), None, "unpacked by hand");
}

#[test]
fn what_is_no_version_gets_no_folder() {
    for no in ["", "..", ".", "1.2", "v1.2.3", "1.2.3+4", "1.2.3/..", "1.2.3-../x", r"1.2.3-a\b", "1.2.3 "] {
        assert_eq!(version(no), None, "{no:?}");
    }
    let trial = Trial::with(&["0.1.0-pre.9", "0.1.0-pre.10", "0.1.0"]);
    std::fs::create_dir(trial.0.versions().join(".new-0.2.0")).unwrap();
    assert_eq!(trial.0.all(), [v("0.1.0"), v("0.1.0-pre.10"), v("0.1.0-pre.9")]);
}

#[test]
fn a_version_that_does_not_arrive_twice_gives_way_to_the_one_before() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    assert_eq!(trial.start(), plain("0.1.0"));
    trial.0.arrived(&v("0.1.0")).unwrap();
    trial.change(|state| state.switch_to(&v("0.2.0"), Some(MADE)));
    assert_eq!(trial.start(), plain("0.2.0"));
    assert_eq!(trial.start(), plain("0.2.0"));
    assert_eq!(trial.start(), back("0.1.0", "0.2.0"));
    let state = trial.state();
    assert_eq!((state.current(), state.previous(), state.failed()), (Some(v("0.1.0")), None, vec![v("0.2.0")]));
    // It stays there when that one works.
    trial.0.arrived(&v("0.1.0")).unwrap();
    assert_eq!(trial.start(), plain("0.1.0"));
    assert_eq!(trial.state().current(), Some(v("0.1.0")));
}

/// The new version was ended twice because it took long, and the older one cannot read what it left behind.
#[test]
fn when_both_versions_fail_each_gets_its_turn() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    trial.0.arrived(&v("0.1.0")).unwrap();
    trial.change(|state| state.switch_to(&v("0.2.0"), Some(MADE)));
    let turns: Vec<_> = (0..8).map(|_| trial.start().unwrap().version.to_string()).collect();
    assert_eq!(turns, ["0.2.0", "0.2.0", "0.1.0", "0.1.0", "0.2.0", "0.2.0", "0.1.0", "0.1.0"], "and not the one that fails for ever");
    assert_eq!(trial.start(), back("0.2.0", "0.1.0"));
    trial.0.arrived(&v("0.2.0")).unwrap();
    assert_eq!(trial.start(), plain("0.2.0"));
    assert!(!trial.state().failed().contains(&v("0.2.0")), "{:?}", trial.state());
    // A version that is alone is started whatever it did.
    let trial = Trial::with(&["0.1.0"]);
    (0..5).for_each(|_| assert_eq!(trial.start(), plain("0.1.0")));
}

#[test]
fn a_version_that_arrives_once_starts_counting_anew() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    trial.change(|state| state.switch_to(&v("0.2.0"), None));
    for _ in 0..4 {
        assert_eq!(trial.start(), plain("0.2.0"));
        trial.0.arrived(&v("0.1.0")).unwrap();
        assert_eq!(trial.state().starts().len(), 1, "another version says nothing about this one");
        trial.0.arrived(&v("0.2.0")).unwrap();
        assert_eq!(trial.state().starts().len(), 0);
    }
}

/// An update came while Coy was open, and the person clicks to see the window again. That window is of the version before.
#[test]
fn a_start_that_leaves_the_person_to_an_older_window_says_nothing() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    trial.change(|state| state.switch_to(&v("0.2.0"), None));
    let click = || {
        assert_eq!(trial.change(|state| state.next_start(&trial.0)), plain("0.2.0"));
        trial.change(|state| state.started(std::process::id()));
        trial.0.left_to_another().unwrap();
        trial.state()
    };
    for _ in 0..5 {
        let state = click();
        assert_eq!((state.starts(), state.arrived()), (vec![], None), "it neither failed nor worked");
    }
    // It speaks for itself alone, also when one that has ended had the same number.
    trial.change(|state| state.started(std::process::id()));
    assert_eq!(click().starts(), [std::process::id()]);
    trial.0.left_to_another().unwrap();
    trial.start();
    assert_eq!(click().starts(), [0]);
}

/// Linux starts no program that somebody has open to write it, and a process that another test just starts has open for a moment whatever this
/// one has. So nobody copies a program while somebody starts one.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn spawn(command: &mut Command) -> Child {
    let _one = ONE_AT_A_TIME.lock();
    command.spawn().unwrap()
}

/// This test as a program that lies there and runs.
fn runs_as(program: &Path) -> Child {
    {
        let _one = ONE_AT_A_TIME.lock();
        std::fs::copy(std::env::current_exe().unwrap(), program).unwrap();
    }
    spawn(Command::new(program).args(["--exact", "tests::stays_until_it_is_ended", "--ignored"]).stdout(Stdio::null()))
}

/// The person clicks again because the first start takes long, or while the window is there.
#[test]
fn a_start_beside_one_that_runs_is_no_failure() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    let mut running = runs_as(&trial.0.version(&v("0.2.0")).join("running").with_extension(std::env::consts::EXE_EXTENSION));
    trial.change(|state| {
        state.switch_to(&v("0.1.0"), None);
        state.switch_to(&v("0.2.0"), None);
        [0, running.id(), 0, 0].into_iter().for_each(|start| state.started(start));
    });
    assert_eq!(trial.start(), plain("0.2.0"), "one of them is on its way");
    trial.change(|state| {
        state.arrive(MADE, running.id());
        [0, 0, 0].into_iter().for_each(|start| state.started(start));
    });
    assert_eq!(trial.start(), plain("0.2.0"), "the window is there");
    running.kill().unwrap();
    running.wait().unwrap();
    assert_eq!(trial.start(), back("0.1.0", "0.2.0"));
}

/// On Linux the starter becomes the desktop, and until then it is still the starter. From a slow disk that takes a while.
#[test]
fn a_starter_that_has_not_become_the_desktop_yet_is_no_failure() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    let mut starter = runs_as(&trial.0.root().join(STARTER));
    trial.change(|state| {
        state.switch_to(&v("0.1.0"), None);
        state.switch_to(&v("0.2.0"), None);
        state.started(starter.id());
    });
    // Somebody in a hurry.
    for _ in 0..20 {
        assert_eq!(trial.start(), plain("0.2.0"));
    }
    starter.kill().unwrap();
    starter.wait().unwrap();
    assert_eq!(trial.start(), back("0.1.0", "0.2.0"));
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn stays_until_it_is_ended() {
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_version_whose_program_is_gone_is_passed_over_but_not_given_up() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    trial.change(|state| state.switch_to(&v("0.2.0"), None));
    std::fs::remove_file(trial.0.program(&v("0.2.0"))).unwrap();
    (0..3).for_each(|_| assert_eq!(trial.start(), back("0.1.0", "0.2.0")));
    assert_eq!(trial.state().failed(), []);
    trial.install("0.2.0");
    assert_eq!(trial.state().current(), Some(v("0.2.0")));
}

#[test]
fn without_a_state_the_newest_version_is_started() {
    let trial = Trial::with(&["0.1.0-pre.9", "0.1.0-pre.10"]);
    for damaged in [None, Some(""), Some("{\"current\": \"0.1"), Some("[]"), Some("{\"current\": 7}"), Some("{\"current\": \"../../bin\"}")] {
        let _ = std::fs::remove_file(trial.0.root().join("state.json"));
        damaged.into_iter().for_each(|text| trial.write(text));
        assert_eq!(trial.start(), plain("0.1.0-pre.10"), "{damaged:?}");
        assert_eq!(trial.state().current(), Some(v("0.1.0-pre.10")));
    }
    assert_eq!(Trial::with(&[]).start(), None);
}

/// With the state it is lost, too, that the newest one does not work here.
#[test]
fn without_a_state_there_is_a_way_back() {
    let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
    trial.write("");
    assert_eq!([trial.start(), trial.start()], [plain("0.3.0"), plain("0.3.0")]);
    assert_eq!(trial.state().previous(), Some(v("0.2.0")), "nobody tidies it away before the newest one has shown that it works");
    assert_eq!(trial.start(), back("0.2.0", "0.3.0"));
}

/// A virus scanner took the program out of the version that worked, and all that is left is one that did not.
#[test]
fn one_that_failed_is_started_only_if_there_is_no_other() {
    let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
    trial.change(|state| {
        state.switch_to(&v("0.2.0"), None);
        state.add_failed("0.3.0");
    });
    std::fs::remove_file(trial.0.program(&v("0.2.0"))).unwrap();
    assert_eq!(trial.start(), back("0.1.0", "0.2.0"));
    std::fs::remove_file(trial.0.program(&v("0.1.0"))).unwrap();
    assert_eq!(trial.start(), back("0.3.0", "0.2.0"));
}

#[test]
fn what_another_version_wrote_stays() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    trial.write(r#"{"current": "0.2.0", "previous": "0.1.0", "channel": {"name": "slow"}, "arrived": "in a form of 2031", "starts": {"a": 1}}"#);
    assert_eq!(trial.start(), plain("0.2.0"));
    assert!(trial.text().contains(r#""name": "slow""#), "{}", trial.text());
    assert!(trial.text().contains("in a form of 2031"), "{}", trial.text());
    trial.0.arrived(&v("0.2.0")).unwrap();
    assert!(trial.text().contains(r#""name": "slow""#), "{}", trial.text());
}

#[test]
fn the_way_back_leads_to_a_version_that_worked() {
    let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    trial.0.arrived(&v("0.1.0")).unwrap();
    trial.change(|state| state.switch_to(&v("0.2.0"), None));
    trial.change(|state| state.switch_to(&v("0.3.0"), None));
    assert_eq!(trial.state().previous(), Some(v("0.1.0")), "nobody ever started 0.2.0");
    trial.0.arrived(&v("0.3.0")).unwrap();
    assert_eq!(trial.change(|state| state.go_back(&trial.0)), Some(v("0.1.0")));
    assert_eq!(trial.state().failed(), [v("0.3.0")], "or it would be the next update");
    assert_eq!(trial.change(|state| state.go_back(&trial.0)), None);
    trial.change(|state| state.switch_to(&v("0.3.0"), None));
    assert_eq!(trial.state().failed(), [], "the person asked for it again");
}

#[test]
fn a_day_is_a_day_also_when_the_clock_is_wrong() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    let begin = || trial.change(|state| (state.switch_to(&v("0.1.0"), None), state.switch_to(&v("0.2.0"), Some(MADE)))).0;
    let arrive = |now| trial.0.arrived_at(&v("0.2.0"), now).unwrap();
    let over = |now| trial.state().proved_itself(now);

    begin();
    assert!(!over(MADE + 9 * DAY), "it never arrived");
    arrive(MADE + 60);
    assert!(!over(MADE + DAY));
    arrive(MADE + 3600);
    assert!(over(MADE + 60 + DAY), "a second start does not begin the day anew");

    // Yesterday it worked, and today's start is still on its way. If that fails, the version before is needed.
    begin();
    arrive(MADE);
    trial.start();
    assert!(!over(MADE + 2 * DAY));
    arrive(MADE + 2 * DAY);
    assert!(over(MADE + 2 * DAY));

    // The battery of the clock is empty: it says 1970, and then the network puts it right.
    begin();
    arrive(100);
    assert!(!over(MADE + 60));
    assert!(!over(MADE + 9 * DAY));
    arrive(MADE + 9 * DAY);
    assert!(over(MADE + 10 * DAY));

    // It was years ahead, and then it is put right.
    begin();
    arrive(MADE + 900 * DAY);
    assert!(!over(MADE + 2 * DAY));
    arrive(MADE + 2 * DAY);
    assert!(over(MADE + 3 * DAY));
}

/// A virus scanner has the state for a moment, and nobody else may even read it. Without it the starter would start whatever is newest, and a
/// desktop that cannot say that it arrived counts as one that failed.
#[cfg(windows)]
#[test]
fn a_state_that_somebody_holds_is_waited_for() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    for name in ["state.json", "state.json.new"] {
        let path = trial.0.root().join(name);
        let held = std::fs::File::options().read(true).write(true).create(true).truncate(false).share_mode(0).open(path).unwrap();
        let lets_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        assert_eq!(trial.start(), plain("0.1.0"), "{name}");
        trial.0.arrived(&v("0.1.0")).unwrap();
        lets_go.join().unwrap();
    }
}

/// Runs a test of this file as a program of its own, which ends at `step`.
fn child(test: &str, home: &Home, step: &str) -> Command {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", test, "--ignored"]).env("COY_TEST_HOME", home.root()).env("COY_TEST_ENDS_AT", step).stdout(Stdio::null()).stderr(Stdio::null());
    child
}

fn home_of_the_child() -> Home {
    Home::at(std::env::var_os("COY_TEST_HOME").unwrap())
}

#[test]
fn a_crash_leaves_the_old_state_or_the_new_one() {
    for (step, after) in [("half of the state is written", "0.1.0"), ("the state lies beside the old one", "0.1.0"), ("the state has its name", "0.2.0")] {
        let trial = Trial::with(&["0.1.0", "0.2.0"]);
        trial.change(|state| state.switch_to(&v("0.1.0"), None));
        // A test that fails for a reason of its own ends with 101.
        let ended = spawn(&mut child("tests::switches", &trial.0, step)).wait().unwrap();
        assert!(!ended.success() && ended.code() != Some(101), "it did not end at {step:?}: {ended}");
        assert_eq!(trial.state().current(), Some(v(after)), "{step}");
        // And whoever comes next is not kept from working by what is left.
        assert!(spawn(&mut child("tests::switches", &trial.0, "")).wait().unwrap().success());
        assert_eq!(trial.state().current(), Some(v("0.2.0")));
    }
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn switches() {
    let mut held = home_of_the_child().hold(PATIENCE).unwrap();
    held.state.switch_to(&v("0.2.0"), Some(MADE));
    held.keep().unwrap();
}

#[test]
fn nothing_is_lost_when_many_write_at_once() {
    let trial = Trial::with(&["0.1.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    let mut children: Vec<_> = (0..4).map(|_| spawn(&mut child("tests::adds_ten", &trial.0, ""))).collect();
    assert!(children.iter_mut().all(|child| child.wait().unwrap().success()));
    assert_eq!(serde_json::from_str::<serde_json::Value>(&trial.text()).unwrap()["failed"].as_array().unwrap().len(), 40);
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn adds_ten() {
    let home = home_of_the_child();
    for turn in 0..10 {
        let mut held = home.hold(PATIENCE).unwrap();
        held.state.add_failed(&format!("1.{}.{turn}", std::process::id()));
        held.keep().unwrap();
    }
}

#[test]
fn the_setup_is_remembered_whatever_becomes_of_the_versions() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    assert_eq!(trial.state().setup(), None);
    trial.change(|state| state.set_setup(&v("0.1.0")));
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    trial.change(|state| state.switch_to(&v("0.2.0"), None));
    trial.change(|state| state.go_back(&trial.0)).unwrap();
    assert_eq!((trial.state().setup(), trial.state().current()), (Some(v("0.1.0")), Some(v("0.1.0"))));
}

#[test]
fn a_home_that_is_forgotten_has_no_state_and_nothing_else_is_gone() {
    let trial = Trial::with(&["0.1.0"]);
    trial.change(|state| state.switch_to(&v("0.1.0"), None));
    std::fs::write(trial.0.root().join("state.json.new"), b"half").unwrap();
    std::fs::write(trial.0.root().join("a file of the person"), b"").unwrap();
    (0..2).for_each(|_| trial.0.forget().unwrap());
    let mut left: Vec<_> = std::fs::read_dir(trial.0.root()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    left.sort_unstable();
    assert_eq!(left, ["a file of the person", "versions"]);
}

#[test]
fn a_lock_waits_and_then_says_so() {
    let trial = Trial::with(&[]);
    let held = trial.0.hold(PATIENCE).unwrap();
    assert_eq!(trial.0.hold(Duration::from_millis(50)).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    let home = trial.0.clone();
    let waits = std::thread::spawn(move || home.hold(PATIENCE).map(drop));
    std::thread::sleep(Duration::from_millis(50));
    drop(held);
    waits.join().unwrap().unwrap();
}
