//! The runner examines a published cluster, not the remains of an interrupted init.
#![cfg(any(target_os = "linux", windows))]
#![allow(clippy::disallowed_methods, reason = "the runner's tests: the files of their own children")]

use std::path::{Path, PathBuf};

use super::{Budget, Report, Setup, child_side, run, test_path};

/// Shares no case here comes near, except those a case sets.
const AMPLE: Budget = Budget { start: 30, child: 120, ending: 30, clusters: 60, descendants: 30 };

fn this(name: &str) -> String {
    test_path(module_path!(), name)
}

fn current_thread() -> tokio::runtime::Builder {
    tokio::runtime::Builder::new_current_thread()
}

fn setup(budget: Budget, pg_ctl: Option<(PathBuf, PathBuf)>) -> Setup {
    Setup { budget, pg_ctl }
}

/// A data directory (one holding `PG_VERSION`) at `parts` under `dir`.
#[allow(clippy::disallowed_methods, reason = "test: a data directory's marker")]
fn pgdata_at(dir: &Path, parts: &[&str]) -> PathBuf {
    let pgdata = parts.iter().fold(dir.to_owned(), |path, part| path.join(part));
    std::fs::create_dir_all(&pgdata).unwrap();
    std::fs::write(pgdata.join("PG_VERSION"), "16\n").unwrap();
    pgdata
}

fn fake_pg_ctl(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    #[cfg(windows)]
    let path = {
        let path = dir.join("pg_ctl.cmd");
        std::fs::write(&path, "@exit /b 1\r\n").unwrap();
        path
    };
    #[cfg(unix)]
    let path = {
        use std::os::unix::fs::PermissionsExt as _;
        let path = dir.join("pg_ctl");
        std::fs::write(&path, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    };
    Some((path, dir.to_owned()))
}

/// Removes a directory a report kept (a test's own cleanup, after its assertions read it).
#[allow(clippy::disallowed_methods, reason = "test: removes the directory the run kept")]
fn clean(report: &Report) {
    if report.dir.exists() {
        std::fs::remove_dir_all(&report.dir).unwrap();
    }
}

/// What an init the child's stop ended leaves in its staging directory (`pgdata.init`) is not a cluster: a `postmaster.pid` its bootstrap backend
/// created and never filled, which `pg_ctl status` cannot decide (exit 1, "the PID file is empty"), is not asked about, and the directory is removed.
#[test]
fn the_staging_directory_of_an_ended_init_is_not_examined() {
    const NAME: &str = "the_staging_directory_of_an_ended_init_is_not_examined";
    if child_side(current_thread(), |dir| async move {
        let staging = pgdata_at(&dir, &["data", "pgdata.init"]);
        std::fs::write(staging.join("postmaster.pid"), "").unwrap();
    }) {
        return;
    }
    let fake = tempfile::tempdir().unwrap();
    let report = run(&this(NAME), &setup(AMPLE, fake_pg_ctl(fake.path())));
    let shown = report.to_string();
    clean(&report);
    assert!(report.failures.is_empty() && report.removed, "{shown}");
}

/// The published data directory beside a staging one is still examined: the same undecided status fails it and keeps the test's directory, and
/// the staging directory is named nowhere.
#[test]
fn the_data_directory_beside_a_staging_one_is_still_examined() {
    const NAME: &str = "the_data_directory_beside_a_staging_one_is_still_examined";
    if child_side(current_thread(), |dir| async move {
        pgdata_at(&dir, &["data", "pgdata.init"]);
        pgdata_at(&dir, &["data", "pgdata"]);
    }) {
        return;
    }
    let fake = tempfile::tempdir().unwrap();
    let report = run(&this(NAME), &setup(AMPLE, fake_pg_ctl(fake.path())));
    let shown = report.to_string();
    let pgdata = report.dir.join("data").join("pgdata");
    let kept = report.dir.exists();
    clean(&report);
    assert!(
        report.failures.iter().any(|failure| failure.contains(&format!("{} is not proven stopped: its state cannot be decided", pgdata.display()))),
        "{shown}"
    );
    assert!(!shown.contains("pgdata.init"), "{shown}");
    assert!(kept && !report.removed, "{shown}");
}
