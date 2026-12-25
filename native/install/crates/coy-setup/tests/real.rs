//! Coy for all accounts where it really goes: `C:\Program Files\Coy`, the entry under "Installed apps", the common Start menu and desktop. Only GitHub
//! is not the real one (`examples/trial.rs`). Nobody wants that on their own computer, so it runs on GitHub's, whose account is an administrator and
//! is asked nothing by Windows.
//!
//! What it takes two people for is not here: the question for the rights, and a Coy that runs for somebody else. The README says how to try that.
#![cfg(windows)]
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use coy_home::{ENTRY, Home};
use coy_setup::{IDENTITY, Program, System as _, ThisSystem, read_shortcut};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};
use windows_registry::LOCAL_MACHINE;

/// Says so where it is not tried, so that nobody takes the one for the other.
fn is_a_runner() -> bool {
    let is_one = std::env::var("GITHUB_ACTIONS").is_ok_and(|set| set == "true");
    if !is_one {
        eprintln!("not tried: this would change the computer, and it is not one of GitHub's");
    }
    is_one
}

fn built(name: &str) -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_coy-setup")).parent().unwrap().join("examples").join(format!("{name}.exe"))
}

fn set(name: &str) -> PathBuf {
    std::env::var_os(name).unwrap().into()
}

struct Runner(PathBuf);

impl Runner {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("coy-real-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(built("trial"), folder.join("coy-setup-win32-x64.exe")).unwrap();
        Self(folder)
    }

    fn run(&self, program: &Path, arguments: &[&str], newest: &str) -> Output {
        let mut setup = Command::new(program);
        setup.args(arguments).env("COY_TRIAL", &self.0).env("COY_TRIAL_REAL", "1").env("COY_TRIAL_VERSION", newest);
        setup.env("COY_TRIAL_PROGRAMS", built("trial").parent().unwrap());
        // A person can set these for the programs that they start, and the place must not follow them.
        for name in ["ProgramFiles", "ProgramW6432"] {
            setup.env(name, &self.0);
        }
        setup.stdin(Stdio::null()).output().unwrap()
    }

    #[track_caller]
    fn setup(&self, arguments: &[&str], newest: &str) {
        assert_ended_well(&self.run(&self.0.join("coy-setup-win32-x64.exe"), arguments, newest));
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[track_caller]
fn assert_ended_well(output: &Output) {
    assert!(output.status.success(), "{}\n{}", output.status, String::from_utf8_lossy(&output.stderr));
}

fn until(is_so: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(60);
    while !is_so() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    is_so()
}

#[test]
fn it_is_installed_updated_and_removed_for_all_accounts() {
    if !is_a_runner() {
        return;
    }
    let runner = Runner::new();
    let programs = set("ProgramFiles");
    let home = Home::for_all().unwrap();
    assert_eq!(home.root(), programs.join("Coy"));
    let shortcuts = [set("ProgramData").join(r"Microsoft\Windows\Start Menu\Programs\Coy.lnk"), set("PUBLIC").join(r"Desktop\Coy.lnk")];
    runner.setup(&["--all-accounts", "--quiet", "--desktop-shortcut"], "0.1.0-pre.2");
    let state = home.state().unwrap();
    assert!(home.is_shared() && state.is_shared() && home.has(&state.current().unwrap()));
    assert!(Home::usual().is_some_and(|own| !own.root().exists()), "nothing is for this account alone");

    let text = |name: &str| LOCAL_MACHINE.open(ENTRY).unwrap().get_string(name).unwrap();
    assert_eq!((text("DisplayVersion"), text("InstallLocation")), ("0.1.0-pre.2".into(), home.root().display().to_string()));
    for shortcut in &shortcuts {
        let (leads_to, identity) = read_shortcut(shortcut).unwrap();
        assert_eq!((leads_to, identity.as_deref()), (home.root().join("Coy.exe"), Some(IDENTITY)), "{}", shortcut.display());
    }
    // Windows gives these rights to what is made there. Nobody but an administrator may change any of it.
    for path in [home.root().to_owned(), home.root().join("Coy.exe"), home.root().join("state.json"), home.program(&state.current().unwrap())] {
        let said = Command::new("icacls").arg(&path).output().unwrap();
        let said = String::from_utf8_lossy(&said.stdout).into_owned();
        let of_people = |line: &&str| [r"BUILTIN\Users:", "Everyone:", r"NT AUTHORITY\Authenticated Users:"].iter().any(|who| line.contains(who));
        let may_write = |line: &str| ["(F)", "(M)", "(W)", "WD", "AD"].iter().any(|right| line.rsplit(':').next().unwrap().contains(right));
        assert!(!said.lines().filter(of_people).any(may_write), "{said}");
    }

    // A person's Coy has brought the next version, as the stand-in has it.
    let downloads = runner.0.join("downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::write(downloads.join("next"), "0.1.0-pre.3").unwrap();
    let running = home.setup(&state.current().unwrap());
    let taking = ["--all-accounts", "--quiet", "--take", downloads.to_str().unwrap()];
    assert_ended_well(&runner.run(&running, &taking, "0.1.0-pre.3"));
    let state = home.state().unwrap();
    assert_eq!((state.current().unwrap().to_string(), state.previous().unwrap().to_string()), ("0.1.0-pre.3".into(), "0.1.0-pre.2".into()));
    assert_eq!(text("DisplayVersion"), "0.1.0-pre.3");

    // As Windows and winget start it. The program deletes itself without a restart, and leaves nothing beside its folder.
    let quiet = text("QuietUninstallString");
    let (program, arguments) = quiet.strip_prefix('"').unwrap().split_once("\" ").unwrap();
    assert_ended_well(&runner.run(Path::new(program), &arguments.split(' ').collect::<Vec<_>>(), "0.1.0-pre.3"));
    assert!(!home.root().exists() && LOCAL_MACHINE.open(ENTRY).is_err());
    assert!(shortcuts.iter().all(|shortcut| !shortcut.exists()));
    let left = || std::fs::read_dir(&programs).unwrap().filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().starts_with("coy-setup")).count();
    assert!(until(|| left() == 0), "a program is left in {}", programs.display());
}

/// The first process of Windows belongs to no person, and an administrator sees it.
#[test]
fn a_process_of_somebody_else_is_known_as_that() {
    if !is_a_runner() {
        return;
    }
    let program = |id| Program { id, path: PathBuf::new() };
    assert!(ThisSystem.is_administrator());
    assert!(ThisSystem.is_own(&program(std::process::id())) && !ThisSystem.is_own(&program(4)));
}
