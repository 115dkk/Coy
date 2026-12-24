//! Programs that end in the middle. The other program is this one, with one of the tests at the end of this file.
use super::*;
use std::process::{Command, Stdio};

/// Does what `test` does on this computer, and ends at `step`.
fn program(trial: &Trial, test: &str, step: &str) -> std::process::ExitStatus {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child.args(["--exact", &format!("tests::crash::{test}"), "--ignored"]).stdout(Stdio::null()).stderr(Stdio::null());
    child.env("COY_TEST_ROOT", &trial.root).env("COY_TEST_ENDS_AT", step).status().unwrap()
}

/// It has to be the step that ends it. A test that fails ends with 101.
#[track_caller]
fn crashes(trial: &Trial, test: &str, step: &str) {
    let ended = program(trial, test, step);
    assert!(!ended.success() && ended.code() != Some(101), "it did not end at {step:?}: {ended}");
}

const INSTALLING: [&str; 6] =
    ["the version is in", "a file lies beside its place", "a file is there", "the files are there", "the entry is there", "a shortcut is there"];
const REMOVING: [&str; 5] = ["a shortcut is gone", "the starter is gone", "the versions are gone", "the data are gone", "the entry is gone"];

#[test]
fn after_a_crash_while_installing_the_next_one_ends_it() {
    let whole = Trial::new();
    whole.install().unwrap();
    for step in INSTALLING {
        let trial = Trial::new();
        crashes(&trial, "installs", step);
        // What can be started then is whole, and what is not whole is known as unfinished.
        assert!(trial.home().has(&v("0.1.0-pre.2")), "{step}");
        let ends = trial.files().contains(&"registry/Software.Coy tests.trial.Uninstall.Coy".to_owned());
        assert_eq!(trial.setup.found(), if ends { Found::There(v("0.1.0-pre.2")) } else { Found::Unfinished }, "{step}");
        assert!(program(&trial, "installs", "").success(), "{step}");
        assert_eq!(trial.files(), whole.files(), "{step}");
        // Somebody who thinks better of it gets rid of all of it as well.
        let trial = Trial::new();
        crashes(&trial, "installs", step);
        assert!(program(&trial, "removes", "").success(), "{step}");
        assert_eq!(trial.files(), [""; 0], "{step}");
    }
}

#[test]
fn after_a_crash_while_removing_the_next_one_ends_it() {
    let whole = Trial::new();
    whole.install().unwrap();
    for step in REMOVING {
        let trial = Trial::new();
        trial.install().unwrap();
        crashes(&trial, "removes", step);
        // As long as something of Coy is left, "Installed apps" has it, and the program for removing is there.
        let files = trial.files();
        let has_entry = files.iter().any(|file| file.starts_with("registry/"));
        assert_eq!(has_entry, step != "the entry is gone", "{step}");
        assert!(trial.setup.places.copy().is_file(), "{step}");
        assert!(program(&trial, "removes", "").success(), "{step}");
        assert_eq!(trial.files(), [""; 0], "{step}");
        assert!(!trial.home().root().exists(), "{step}");
        // Or somebody installs it again.
        let trial = Trial::new();
        trial.install().unwrap();
        crashes(&trial, "removes", step);
        assert_ne!(trial.setup.found(), Found::SomebodyElses, "{step}");
        assert!(program(&trial, "installs", "").success(), "{step}");
        assert_eq!(trial.files(), whole.files(), "{step}");
    }
}

/// The other program's computer.
fn there() -> Setup {
    let root = PathBuf::from(std::env::var_os("COY_TEST_ROOT").unwrap());
    setup(&root, &Paper::new(&root), "0.1.0-pre.2", "0.1.0-pre.2")
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn installs() {
    there().install(Some(true), &Stop::new(), &mut |_| ()).unwrap();
}

#[test]
#[ignore = "another test runs it as a program of its own"]
fn removes() {
    there().remove(false, false, &mut |_| ()).unwrap();
}
