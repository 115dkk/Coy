//! Programs that end in the middle, and two at once. The other program is this one, with one of the tests at the end of this file.
use super::*;
use std::process::{Child, Command, Stdio};

/// A server with one release, and what another program has to know of it.
struct Outside {
    server: Server,
    sigstore: Sigstore,
    released: Released,
}

impl Outside {
    fn new() -> Self {
        let sigstore = Sigstore::new();
        let released = Released::new(&sigstore, "0.2.0");
        let server = Server::with({
            let released = released.clone();
            move |question| released.answer(question)
        });
        Self { server, sigstore, released }
    }

    /// A program that does what `test` does in this home and ends at `step`.
    fn program(&self, home: &Home, test: &str, step: &str) -> Child {
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", &format!("tests::crash::{test}"), "--ignored", "--nocapture"]).stdout(Stdio::null()).stderr(Stdio::null());
        child.env("COY_TEST_HOME", home.root()).env("COY_TEST_ENDS_AT", step).env("COY_TEST_SERVER", self.server.here.to_text());
        child.env("COY_TEST_ROOTS", self.sigstore.roots_as_text()).env("COY_TEST_SIZE", self.released.release.archive.size.to_string());
        child.spawn().unwrap()
    }

    fn ends_well(&self, home: &Home, test: &str) -> bool {
        self.program(home, test, "").wait().unwrap().success()
    }

    /// It has to be the step that ends it. One that fails for a reason of its own ends with 101, as every Rust program that panics.
    #[track_caller]
    fn crashes(&self, home: &Home, test: &str, step: &str) {
        let ended = self.program(home, test, step).wait().unwrap();
        assert!(!ended.success() && ended.code() != Some(101), "it did not end at {step:?}: {ended}");
    }
}

#[test]
fn after_a_crash_at_any_step_the_next_program_goes_on() {
    let outside = Outside::new();
    let archive = |asked: &[String]| asked.iter().filter(|asked| asked.starts_with("objects") && asked.contains(HERE.ending)).count();
    // What is to be started after the crash, and how often the archive has to be asked for all in all.
    for (step, after, downloads) in [
        ("proven", "0.1.0", 1),
        ("in the middle of the download", "0.1.0", 2),
        ("downloaded", "0.1.0", 1),
        ("compared", "0.1.0", 1),
        ("in the middle of a file", "0.1.0", 1),
        ("unpacked", "0.1.0", 1),
        ("named", "0.1.0", 1),
        ("switched", "0.2.0", 1),
    ] {
        let trial = Trial::with(&["0.1.0"]);
        outside.crashes(&trial.0, "takes", step);
        assert_eq!(trial.current(), Some(v(after)), "{step}");
        assert!(trial.0.has(&v(after)), "{step}: what is to be started has to be there");
        // Whoever tidies up in between takes nothing away that is still of use.
        work(&trial.0, &outside.server.here, &outside.sigstore).tidy().unwrap();
        assert!(outside.ends_well(&trial.0, "takes"), "{step}");
        work(&trial.0, &outside.server.here, &outside.sigstore).tidy().unwrap();
        // The one that was switched to has nothing to do any more, and leaves its download to the next update.
        if step == "switched" {
            assert_eq!(trial.current(), Some(v("0.2.0")));
        } else {
            assert_taken(&trial, "0.2.0");
        }
        let asked = outside.server.paths();
        assert_eq!(archive(&asked), downloads, "{step}: {asked:?}");
        assert_eq!(trial.0.state().unwrap().previous(), Some(v("0.1.0")), "{step}");
    }
}

/// What the setup does for all accounts, from a folder that a person has. It is the same work in a home of one's own.
#[test]
fn after_a_crash_while_it_takes_from_a_folder_the_next_one_goes_on() {
    let outside = Outside::new();
    for (step, after) in [
        ("in the middle of the copy", "0.1.0"),
        ("copied", "0.1.0"),
        ("in the middle of a file", "0.1.0"),
        ("out of the way", "0.1.0"),
        ("named", "0.1.0"),
        ("switched", "0.2.0"),
    ] {
        let trial = Trial::with(&["0.1.0"]);
        let folder = trial.0.root().join("theirs");
        std::fs::create_dir(&folder).unwrap();
        let theirs = [(&outside.released.release.archive.name, &outside.released.archive), (&outside.released.release.proof.name, &outside.released.proof)];
        theirs.iter().for_each(|(name, bytes)| std::fs::write(folder.join(name), bytes).unwrap());
        outside.crashes(&trial.0, "takes_from", step);
        assert_eq!(trial.current(), Some(v(after)), "{step}");
        assert!(trial.0.has(&v(after)), "{step}: what is to be started has to be there");
        assert!(outside.ends_well(&trial.0, "takes_from"), "{step}");
        work(&trial.0, &outside.server.here, &outside.sigstore).tidy().unwrap();
        assert_eq!((trial.current(), trial.versions()), (Some(v("0.2.0")), vec!["0.1.0".into(), "0.2.0".into()]), "{step}");
        // The one that has nothing to do any more leaves the copy to the next.
        assert!(trial.downloads().is_empty() || step == "switched", "{step}: {:?}", trial.downloads());
        assert_eq!(names(&folder).len(), 2, "{step}: what is the person's stays");
    }
}

/// The version is there already, without its desktop. Its folder has gone out of the way, and the new one has not got the name yet.
#[test]
fn after_a_crash_between_the_old_folder_and_the_new_one_it_goes_on() {
    let outside = Outside::new();
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    std::fs::remove_file(trial.0.program(&v("0.2.0"))).unwrap();
    outside.crashes(&trial.0, "takes", "out of the way");
    assert!(!trial.0.version(&v("0.2.0")).exists() && trial.0.has(&v("0.1.0")));
    assert_eq!(trial.0.state().unwrap().next_start(&trial.0).unwrap().version, v("0.1.0"), "there is one that starts");
    assert!(outside.ends_well(&trial.0, "takes"));
    work(&trial.0, &outside.server.here, &outside.sigstore).tidy().unwrap();
    assert_taken(&trial, "0.2.0");
}

#[test]
fn after_a_crash_while_tidying_the_next_one_goes_on() {
    let outside = Outside::new();
    for step in ["forgotten", "set aside"] {
        let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
        outside.crashes(&trial.0, "tidies", step);
        assert!(trial.0.has(&v("0.3.0")) && trial.0.has(&v("0.2.0")), "{step}");
        assert!(outside.ends_well(&trial.0, "tidies"));
        assert_eq!(trial.versions(), ["0.2.0", "0.3.0"], "{step}");

        // The day is over, so the version before goes too: first the way back to it, and then its folder.
        let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
        tidy::works_for(&trial, 2 * 24 * 60 * 60);
        outside.crashes(&trial.0, "tidies", step);
        assert_eq!(trial.0.state().unwrap().previous(), None, "{step}: nobody goes back to a folder that is half gone");
        assert!(trial.0.has(&v("0.3.0")), "{step}");
        assert!(outside.ends_well(&trial.0, "tidies"));
        assert_eq!(trial.versions(), ["0.3.0"], "{step}");
    }
    let trial = Trial::with(&["0.1.0"]);
    let copy = trial.0.root().join(SETUP);
    std::fs::write(&copy, "an older one").unwrap();
    std::fs::write(trial.0.setup(&v("0.1.0")), "the one of 0.1.0").unwrap();
    outside.crashes(&trial.0, "tidies", "the setup lies beside the old one");
    assert_eq!(std::fs::read(&copy).unwrap(), b"an older one");
    assert!(outside.ends_well(&trial.0, "tidies"));
    assert_eq!(std::fs::read(&copy).unwrap(), b"the one of 0.1.0");
}

#[test]
fn after_a_crash_while_taking_away_it_is_still_a_home_and_the_next_one_goes_on() {
    let outside = Outside::new();
    for step in ["one version is out of the way", "no version is there", "the state is gone"] {
        let trial = Trial::with(&["0.1.0", "0.2.0"]);
        outside.crashes(&trial.0, "takes_away", step);
        assert!(Work::was_in(&trial.0), "{step}");
        assert!(trial.versions().iter().all(|name| name.starts_with(".gone-") || trial.0.has(&v(name))), "{step}: {:?}", trial.versions());
        assert!(outside.ends_well(&trial.0, "takes_away"), "{step}");
        assert_eq!(names(trial.0.root()), [""; 0], "{step}");
    }
}

/// A window and the installer, or four windows. One of them does it, and the others say so or find it done.
#[test]
fn several_at_once_do_it_once() {
    let outside = Outside::new();
    let trial = Trial::with(&["0.1.0"]);
    let mut programs: Vec<_> = (0..4).map(|_| outside.program(&trial.0, "takes", "")).collect();
    let ended: Vec<_> = programs.iter_mut().map(|program| program.wait().unwrap().code().unwrap()).collect();
    assert!(ended.contains(&0) && ended.iter().all(|code| [0, BUSY].contains(code)), "{ended:?}");
    assert_taken(&trial, "0.2.0");
    assert_eq!(outside.server.paths().len(), 4, "more than one has downloaded");
}

#[test]
fn a_second_one_is_told_that_the_first_is_at_it() {
    let trial = Trial::new();
    let first = Work::begin(&trial.0).unwrap();
    assert_eq!(Work::begin(&trial.0).err(), Some(Error::Busy));
    // The desktop starts and arrives meanwhile.
    trial.0.arrived(&v("0.1.0")).unwrap();
    drop(first);
    Work::begin(&trial.0).unwrap();
}

/// The disk takes no more in the middle of a file. The system says so for a process that may write no larger files, too.
#[cfg(target_os = "linux")]
#[test]
fn when_nothing_more_can_be_written_all_stays_as_it_was() {
    let outside = Outside::new();
    let trial = Trial::with(&["0.1.0"]);
    // The archive fits, and the core in it does not.
    let limit = outside.released.archive.len() as u64 - 1000;
    let mut program = outside.program(&trial.0, "takes_with_small_files", &limit.to_string());
    assert_eq!(program.wait().unwrap().code(), Some(NOT_WRITABLE));
    assert_eq!((trial.current(), trial.versions()), (Some(v("0.1.0")), vec!["0.1.0".into()]));
    assert!(outside.ends_well(&trial.0, "takes"));
    assert_taken(&trial, "0.2.0");
}

const BUSY: i32 = 40;
#[cfg(target_os = "linux")]
const NOT_WRITABLE: i32 = 41;

/// The other program's work, as the one that started it says.
fn there() -> (Work, Release) {
    let set = |name: &str| std::env::var(name).unwrap();
    let home = Home::at(set("COY_TEST_HOME"));
    let mut work = Work::begin(&home).unwrap_or_else(|error| {
        assert_eq!(error, Error::Busy);
        std::process::exit(BUSY)
    });
    work.checker = Checker::with(&sigstore_verify::trust_root::TrustedRoot::from_json(&set("COY_TEST_ROOTS")).unwrap());
    work.wire = wire(&Here::from_text(&set("COY_TEST_SERVER")));
    work.room = ENOUGH;
    let version = v("0.2.0");
    let archive = Asset { name: HERE.archive(&version), size: set("COY_TEST_SIZE").parse().unwrap() };
    let release = Release { trial: true, archive, proof: Asset { name: releases::proof(&version), size: 100_000 }, version };
    (work, release)
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn takes() {
    let (work, release) = there();
    take(&work, &release).unwrap();
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn takes_from() {
    let (work, _) = there();
    let folder = std::path::PathBuf::from(std::env::var_os("COY_TEST_HOME").unwrap()).join("theirs");
    work.take_from(&folder, &Stop::new(), &mut |_| ()).unwrap();
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn tidies() {
    there().0.tidy().unwrap();
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn takes_away() {
    there().0.take_away().unwrap();
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "another test runs it as a program of its own"]
fn takes_with_small_files() {
    let (work, release) = there();
    let limit = std::env::var("COY_TEST_ENDS_AT").unwrap().parse().unwrap();
    // SAFETY: the limit is a whole value, and the signal that would end the process is not wanted.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
        libc::setrlimit(libc::RLIMIT_FSIZE, &libc::rlimit { rlim_cur: limit, rlim_max: limit });
    }
    let taken = take(&work, &release);
    std::process::exit(if matches!(taken, Err(Error::NotWritable { .. })) { NOT_WRITABLE } else { 1 });
}
