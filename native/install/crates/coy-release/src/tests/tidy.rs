use super::*;
use std::path::Path;
use std::process::{Command, Stdio};

const DAY: u64 = 24 * 60 * 60;

/// The current version has worked for so many seconds.
pub fn works_for(trial: &Trial, seconds: u64) {
    let path = trial.0.root().join("state.json");
    let mut state: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    state["arrived"]["at"] = (coy_home::now() - seconds).into();
    std::fs::write(path, state.to_string()).unwrap();
}

fn tidy(trial: &Trial) -> Vec<String> {
    let left = Work::begin(&trial.0).unwrap().tidy().unwrap();
    left.iter().map(|left| left.file_name().unwrap().to_str().unwrap().to_owned()).collect()
}

#[test]
fn the_version_before_goes_after_a_day() {
    let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
    assert_eq!(tidy(&trial), [""; 0]);
    assert_eq!(trial.versions(), ["0.2.0", "0.3.0"], "nobody needs the one before the one before");
    works_for(&trial, DAY - 60);
    tidy(&trial);
    assert_eq!(trial.versions(), ["0.2.0", "0.3.0"]);
    works_for(&trial, DAY + 60);
    tidy(&trial);
    assert_eq!((trial.versions(), trial.0.state().unwrap().previous()), (vec!["0.3.0".into()], None));
    assert_eq!(Work::begin(&trial.0).unwrap().go_back(), Ok(None), "there is no way back any more");
}

#[test]
fn what_failed_goes_and_what_waits_stays() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    // It was unpacked, and the program ended before it was switched to.
    let waits = trial.0.version(&v("0.4.0"));
    std::fs::create_dir_all(&waits).unwrap();
    for left in [".new-0.5.0", ".gone-0.0.9-0"] {
        std::fs::create_dir_all(trial.0.versions().join(left).join("core")).unwrap();
        std::fs::write(trial.0.versions().join(left).join("core/coyd"), b"").unwrap();
    }
    std::fs::write(trial.0.versions().join("a file of the person"), b"").unwrap();
    assert_eq!(Work::begin(&trial.0).unwrap().go_back(), Ok(Some(v("0.1.0"))));
    assert_eq!(tidy(&trial), [""; 0]);
    assert_eq!(trial.versions(), ["0.1.0", "0.4.0", "a file of the person"], "the person went back from 0.2.0");
}

#[test]
fn nothing_goes_without_a_state() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    for damaged in ["", "{}", "{\"current\": 1}"] {
        std::fs::write(trial.0.root().join("state.json"), damaged).unwrap();
        tidy(&trial);
        assert_eq!(trial.versions(), ["0.1.0", "0.2.0"], "{damaged:?}");
    }
}

/// The setup in the home, and what lies there beside it.
fn setup_of(trial: &Trial) -> (String, Vec<String>) {
    let there = std::fs::read_to_string(trial.0.root().join(SETUP)).unwrap_or_default();
    (there, names(trial.0.root()).into_iter().filter(|name| name.starts_with(SETUP) && name != SETUP).collect())
}

#[test]
fn the_setup_in_the_home_becomes_that_of_the_version_that_works() {
    let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
    let put = |path: &Path, bytes: &str| std::fs::write(path, bytes).unwrap();
    let installed_by = |setup: &str| {
        let mut held = trial.0.hold(Duration::from_secs(5)).unwrap();
        held.state.set_setup(&v(setup));
        held.keep().unwrap();
    };
    tidy(&trial);
    assert_eq!(setup_of(&trial), (String::new(), vec![]), "a version without a setup brings none");
    put(&trial.0.setup(&v("0.3.0")), "of 0.3.0");
    tidy(&trial);
    assert_eq!(setup_of(&trial), (String::new(), vec![]), "somebody has taken it away");

    let copy = trial.0.root().join(SETUP);
    put(&copy, "of 0.1.0");
    // What was left when the one before broke off.
    put(&trial.0.root().join(format!("{SETUP}.new")), "half of 0.3.0, and more of it than there is in the whole");
    installed_by("0.1.0");
    tidy(&trial);
    assert_eq!(setup_of(&trial), ("of 0.3.0".into(), vec![]));
    assert_eq!(trial.0.state().unwrap().setup(), Some(v("0.1.0")), "the starter is still the one of the first setup");
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&copy).unwrap().permissions()) & 0o100, 0o100, "it can be started");

    // A person has started the setup of a newer version, which left this one as it is.
    installed_by("0.4.0");
    put(&copy, "of 0.4.0");
    tidy(&trial);
    assert_eq!(setup_of(&trial).0, "of 0.4.0");
}

#[test]
fn a_version_that_has_not_started_yet_brings_no_setup() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    std::fs::write(trial.0.root().join(SETUP), "of 0.1.0").unwrap();
    std::fs::write(trial.0.setup(&v("0.2.0")), "of 0.2.0").unwrap();
    let mut held = trial.0.hold(Duration::from_secs(5)).unwrap();
    held.state.switch_to(&v("0.1.0"), None);
    held.state.switch_to(&v("0.2.0"), None);
    held.keep().unwrap();
    drop(held);
    tidy(&trial);
    assert_eq!(setup_of(&trial).0, "of 0.1.0");
    trial.0.arrived(&v("0.2.0")).unwrap();
    tidy(&trial);
    assert_eq!(setup_of(&trial).0, "of 0.2.0");
}

/// Puts this program into the folder and starts it there, as the core of an older version that finishes a turn.
pub fn runs_in(folder: &Path) -> std::process::Child {
    let core = folder.join("core").join("coyd").with_extension(std::env::consts::EXE_EXTENSION);
    std::fs::create_dir_all(core.parent().unwrap()).unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), &core).unwrap();
    // Another test may be starting a program just now, which has this file open for a moment (coy-home's tests say more).
    let start = || Command::new(&core).args(["--exact", "tests::tidy::stays_until_it_is_ended", "--ignored"]).stdout(Stdio::null()).spawn();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match start() {
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy && std::time::Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10));
            }
            started => return started.unwrap(),
        }
    }
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn stays_until_it_is_ended() {
    std::thread::sleep(Duration::from_secs(120));
}

#[test]
fn a_version_that_a_program_runs_from_stays_whole() {
    let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
    works_for(&trial, 2 * DAY);
    let mut cores = ["0.1.0", "0.2.0"].map(|version| runs_in(&trial.0.version(&v(version))));
    assert_eq!(tidy(&trial), ["0.2.0", "0.1.0"]);
    assert_eq!(trial.versions(), ["0.1.0", "0.2.0", "0.3.0"]);
    assert!(trial.0.has(&v("0.1.0")) && trial.0.has(&v("0.2.0")), "not even a part of it is gone");
    assert_eq!(trial.0.state().unwrap().previous(), Some(v("0.2.0")), "and the way back is still there");
    for core in &mut cores {
        core.kill().unwrap();
        core.wait().unwrap();
    }
    // Windows needs a moment to let go of the file.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !tidy(&trial).is_empty() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(trial.versions(), ["0.3.0"]);
}

/// The desktop is gone from a version, and its core still finishes a turn. The version is to come anew, or was set aside before.
#[test]
fn a_core_whose_desktop_is_gone_keeps_its_folder() {
    let sigstore = Sigstore::new();
    let released = Released::new(&sigstore, "0.2.0");
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    let folder = trial.0.version(&v("0.2.0"));
    let mut core = runs_in(&folder);
    std::fs::remove_file(folder.join(PROGRAM)).unwrap();
    let put_in = || {
        let path = trial.0.root().join("archive");
        std::fs::write(&path, &released.archive).unwrap();
        let mut work = Work::begin(&trial.0).unwrap();
        (work.checker, work.room) = (Checker::with(&sigstore.roots()), ENOUGH);
        let proven = work.checker.check_for(&released.proof, &v("0.2.0"), HERE).unwrap();
        let archive = crate::Archive::compare(proven, std::fs::File::open(&path).unwrap(), &Stop::new(), &mut |_| ()).unwrap();
        work.put_in(archive, &Stop::new(), &mut |_| ())
    };
    assert!(matches!(put_in(), Err(Error::NotWritable { path, .. }) if path == folder));
    assert_eq!(trial.versions(), ["0.1.0", "0.2.0"]);

    // Windows renames no folder that a program runs from, so there it cannot come to this.
    if cfg!(unix) {
        let aside = trial.0.versions().join(".gone-0.2.0-0");
        std::fs::rename(&folder, &aside).unwrap();
        assert_eq!(tidy(&trial), [".gone-0.2.0-0"]);
        assert!(aside.join("core").join("coyd").is_file(), "it is gone while a program runs from it");
        std::fs::rename(&aside, &folder).unwrap();
    }
    core.kill().unwrap();
    core.wait().unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while put_in().is_err() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(trial.0.has(&v("0.2.0")));
}

#[test]
fn what_is_taken_away_is_coys_and_nothing_else() {
    let trial = Trial::with(&["0.1.0", "0.2.0"]);
    let root = trial.0.root();
    std::fs::create_dir_all(trial.0.downloads()).unwrap();
    std::fs::write(trial.0.downloads().join(releases::part(&HERE.archive(&v("0.3.0")))), b"").unwrap();
    for left in [".new-0.3.0", ".gone-0.0.9-0"] {
        std::fs::create_dir_all(trial.0.versions().join(left).join("core")).unwrap();
    }
    assert!(!Work::was_in(&trial.0), "nobody has worked here yet");
    let mut core = runs_in(&trial.0.version(&v("0.1.0")));
    let take_away = || Work::begin(&trial.0).unwrap().take_away();
    assert!(matches!(take_away(), Err(Error::NotWritable { why: std::io::ErrorKind::ResourceBusy, .. })));
    assert!(trial.0.has(&v("0.1.0")) && trial.0.has(&v("0.2.0")) && Work::was_in(&trial.0), "nothing goes while its core works");
    core.kill().unwrap();
    core.wait().unwrap();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while take_away().is_err() && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(names(root), [""; 0]);

    // What the person has put there stays, wherever that is.
    let trial = Trial::with(&["0.1.0"]);
    let theirs = [trial.0.versions().join("notes.txt"), trial.0.downloads().join("a film.mkv"), trial.0.root().join("a picture.png")];
    std::fs::create_dir_all(trial.0.downloads()).unwrap();
    theirs.iter().for_each(|file| std::fs::write(file, b"theirs").unwrap());
    Work::begin(&trial.0).unwrap().take_away().unwrap();
    assert_eq!(
        (names(trial.0.root()), trial.versions(), trial.downloads()),
        (vec!["a picture.png".into(), "downloads".into(), "versions".into()], vec!["notes.txt".into()], vec!["a film.mkv".into()])
    );
    assert!(!Work::was_in(&trial.0));
}

/// A folder that the system does not let go of. On Linux that takes a person who is not the administrator.
#[test]
fn what_cannot_be_deleted_is_tried_again() {
    let trial = Trial::with(&["0.1.0", "0.2.0", "0.3.0"]);
    let core = trial.0.version(&v("0.1.0")).join("core");
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(core.join("held"), b"").unwrap();
    #[cfg(unix)]
    let held = {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&core, std::fs::Permissions::from_mode(0o555)).unwrap();
        if std::fs::write(core.join("may I"), b"").is_ok() {
            eprintln!("not tried: the administrator may delete everything");
            return;
        }
        core.join("held")
    };
    #[cfg(windows)]
    let held = {
        use std::os::windows::fs::OpenOptionsExt as _;
        // Nobody else may read, write or delete it while it is open here.
        std::fs::File::options().read(true).share_mode(0).open(core.join("held")).unwrap()
    };
    let left = tidy(&trial);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(trial.current(), Some(v("0.3.0")));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // It is there under its new name now.
        let core = trial.0.versions().join(&left[0]).join("core");
        assert!(core.join(held.file_name().unwrap()).is_file());
        std::fs::set_permissions(core, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(windows)]
    drop(held);
    assert_eq!(tidy(&trial), [""; 0]);
    assert_eq!(trial.versions(), ["0.2.0", "0.3.0"]);
}
