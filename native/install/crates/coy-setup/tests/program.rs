//! The setup as a program of its own (`examples/trial.rs`), with the system's own shortcuts, entry and processes, on a computer that lies in one
//! folder. Only GitHub is not the real one, and Coy is `examples/stands_for_coy.rs`.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Linux starts no program that somebody has open to write it, and a process that another test just starts has open for a moment whatever this
/// one has. So one test after the other.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const VERSION: &str = "0.1.0-pre.2";
/// `Coy.lnk`, or the id of the program's windows.
const SHORTCUT: &str = if cfg!(windows) { "Coy.lnk" } else { "io.github._115dkk.coy.desktop.desktop" };

struct Computer {
    root: PathBuf,
    key: String,
    /// Those that a test has started and that are to be gone with it.
    started: Vec<Child>,
}

impl Computer {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let key = format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().canonicalize().unwrap().join(format!("coy setup 설치-{key}"));
        // Without the prefix that Windows gives to real paths: no person's folder is written like that.
        let root = PathBuf::from(root.to_str().unwrap().trim_start_matches(r"\\?\"));
        for folder in ["temporary", "downloads"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::copy(built("trial"), root.join("downloads").join(exe("coy-setup"))).unwrap();
        Self { root, key, started: Vec::new() }
    }

    fn home(&self) -> PathBuf {
        self.root.join("programs").join("Coy")
    }

    fn version(&self) -> PathBuf {
        self.home().join("versions").join(VERSION)
    }

    fn run(&self, program: &Path, arguments: &[&str]) -> Output {
        let mut setup = Command::new(program);
        setup.args(arguments).env("COY_TRIAL", &self.root).env("COY_TRIAL_KEY", &self.key).env("COY_TRIAL_LANGUAGE", "ko");
        setup.env("COY_TRIAL_PROGRAMS", built("trial").parent().unwrap());
        // What it leaves in the folder for temporary files can be seen here.
        for name in ["TMP", "TEMP", "TMPDIR"] {
            setup.env(name, self.root.join("temporary"));
        }
        // Whoever starts it may stand in the folder that it is to delete.
        let stands_in = if self.home().is_dir() { self.home() } else { self.root.clone() };
        setup.current_dir(stands_in).stdin(Stdio::null()).output().unwrap()
    }

    /// The setup that the person has downloaded.
    fn setup(&self, arguments: &[&str]) -> Output {
        self.run(&self.root.join("downloads").join(exe("coy-setup")), arguments)
    }

    /// The program that "Installed apps" starts.
    fn copy(&self, arguments: &[&str]) -> Output {
        self.run(&self.home().join(exe("coy-setup")), arguments)
    }

    fn install(&self) {
        assert_ended(&self.setup(&["--quiet", "--desktop-shortcut"]), 0);
    }

    /// What is on this computer besides the person's folder and the downloads.
    fn files(&self) -> Vec<String> {
        let (mut found, mut folders) = (Vec::new(), vec![self.root.clone()]);
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() { folders.push(path) } else { found.push(path.strip_prefix(&self.root).unwrap().to_str().unwrap().replace('\\', "/")) }
            }
        }
        found.retain(|file| !file.starts_with("downloads/"));
        found.sort_unstable();
        found
    }

    /// Starts the desktop and the core that lie in the home, and waits until they are there.
    fn opens_coy(&mut self) {
        let (desktop, core) = (self.version().join(exe("coy-desktop")), self.version().join("core").join(exe("coyd")));
        self.started.push(Command::new(&desktop).spawn().unwrap());
        self.started.push(Command::new(&core).arg("serve").spawn().unwrap());
        // On Windows it is asked by its window, which it has to have first.
        until(|| cfg!(unix) || self.version().join("open").exists());
        std::thread::sleep(Duration::from_millis(200));
    }

    fn has_ended(&mut self) -> Vec<bool> {
        self.started.iter_mut().map(|program| program.try_wait().unwrap().is_some()).collect()
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        for program in &mut self.started {
            let _ = (program.kill(), program.wait());
        }
        #[cfg(windows)]
        for hive in [windows_registry::CURRENT_USER, windows_registry::LOCAL_MACHINE] {
            let _ = hive.remove_tree(format!(r"Software\Coy tests\{}", self.key));
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Cargo builds the examples for the tests, beside the programs.
fn built(name: &str) -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_coy-setup")).parent().unwrap().join("examples").join(exe(name))
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

#[track_caller]
fn assert_ended(output: &Output, code: i32) {
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    assert_eq!(output.status.code(), Some(code), "{}\n{}", said(&output.stdout), said(&output.stderr));
}

fn until(is_so: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(20);
    while !is_so() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    is_so()
}

#[test]
fn it_is_installed_and_removed_without_a_trace() {
    let _one = ONE_AT_A_TIME.lock();
    let computer = Computer::new();
    computer.install();
    let there = computer.files();
    for file in [
        format!("menu/{SHORTCUT}"),
        format!("programs/Coy/{}", exe("Coy")),
        format!("programs/Coy/{}", exe("coy-setup")),
        format!("programs/Coy/versions/{VERSION}/{}", exe("coy-desktop")),
    ] {
        assert!(there.contains(&file), "{file} is not among {there:?}");
    }
    // As winget does it: the program is started, and its number is what counts once it has ended. By then the home is gone, though the program lay
    // in it.
    assert_ended(&computer.copy(&["--uninstall", "--quiet"]), 0);
    assert!(!computer.home().exists(), "{:?}", computer.files());
    let left = || computer.files();
    assert!(until(|| left().is_empty()), "{:?}", left());
    assert!(computer.root.join("downloads").join(exe("coy-setup")).is_file());
    // There is nothing to remove any more, and that is no failure.
    assert_ended(&computer.setup(&["--uninstall", "--quiet"]), 0);
    assert!(computer.files().is_empty(), "{:?}", computer.files());
}

#[test]
fn the_setup_that_was_downloaded_removes_coy_and_stays() {
    let _one = ONE_AT_A_TIME.lock();
    let computer = Computer::new();
    let data = computer.root.join("person").join(".coy").join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("settings.json"), b"{}").unwrap();
    computer.install();
    assert_ended(&computer.setup(&["--uninstall", "--quiet"]), 0);
    assert!(until(|| computer.files().len() == 1), "{:?}", computer.files());
    assert_eq!(computer.files(), ["person/.coy/data/settings.json"], "conversations and settings stay");
    computer.install();
    assert_ended(&computer.copy(&["--uninstall", "--quiet", "--with-data"]), 0);
    assert!(until(|| computer.files().is_empty()), "{:?}", computer.files());
    assert!(computer.root.join("downloads").join(exe("coy-setup")).is_file());
}

#[test]
fn coy_is_closed_first_and_its_tasks_only_if_somebody_said_so() {
    let _one = ONE_AT_A_TIME.lock();
    let mut computer = Computer::new();
    computer.install();
    computer.opens_coy();
    std::fs::write(computer.version().join("core").join("working"), "2").unwrap();
    let before = computer.files();
    assert_ended(&computer.copy(&["--uninstall", "--quiet"]), 21);
    assert_eq!(computer.has_ended(), [false, false], "it goes on with its two tasks");
    assert_eq!(computer.files(), before);
    assert_ended(&computer.setup(&["--repair", "--quiet"]), 21);
    assert_eq!(computer.has_ended(), [false, false]);
    assert_ended(&computer.copy(&["--uninstall", "--quiet", "--end-work"]), 0);
    assert_eq!(computer.has_ended(), [true, true]);
    assert!(until(|| computer.files().is_empty()), "{:?}", computer.files());

    // It is open and does nothing. Then nobody has to be asked.
    let mut computer = Computer::new();
    computer.install();
    computer.opens_coy();
    assert_ended(&computer.setup(&["--repair", "--quiet"]), 0);
    assert_eq!(computer.has_ended(), [true, true]);
    assert!(computer.version().join(exe("coy-desktop")).is_file());
}

#[test]
fn a_switch_that_is_not_known_is_said_and_nothing_is_done() {
    let _one = ONE_AT_A_TIME.lock();
    let computer = Computer::new();
    let output = computer.setup(&["--unistall"]);
    assert_ended(&output, 2);
    assert!(String::from_utf8(output.stderr).unwrap().contains("--unistall is not known"));
    assert_ended(&computer.setup(&["--help"]), 0);
    assert_eq!(computer.files(), [""; 0]);
}

/// Whoever runs the tests may be an administrator, as on GitHub's Windows, or none, as on its Linux. Each finds out a part of it.
#[test]
fn for_all_accounts_it_takes_an_administrators_rights() {
    let _one = ONE_AT_A_TIME.lock();
    let computer = Computer::new();
    let everybody = computer.root.join("everybody").join("Coy");
    let install = computer.setup(&["--all-accounts", "--quiet", "--desktop-shortcut"]);
    if !is_administrator(&computer) {
        assert_ended(&install, 26);
        assert!(String::from_utf8(install.stderr).unwrap().contains("관리자 권한이 필요합니다"));
        assert_eq!(computer.files(), [""; 0], "nothing was changed");
        return;
    }
    assert_ended(&install, 0);
    let there = computer.files();
    for file in [
        format!("everybody/menu/{SHORTCUT}"),
        format!("everybody/Coy/{}", exe("Coy")),
        format!("everybody/Coy/{}", exe("coy-setup")),
        format!("everybody/Coy/versions/{VERSION}/{}", exe("coy-setup")),
    ] {
        assert!(there.contains(&file), "{file} is not among {there:?}");
    }
    assert!(there.iter().all(|file| file.starts_with("everybody/")), "something is a person's: {there:?}");
    #[cfg(unix)]
    assert_eq!(std::fs::read_link(computer.root.join("everybody").join("bin").join("coy")).unwrap(), everybody.join("bin").join("coy"));
    // Without a word about it the setup is about that one now.
    assert_ended(&computer.setup(&["--repair", "--quiet"]), 0);
    // Nobody deletes a person's conversations with these rights.
    assert_ended(&computer.setup(&["--uninstall", "--quiet", "--with-data"]), 2);
    // As winget does it, with the text of the entry under "Installed apps".
    assert_ended(&computer.run(&everybody.join(exe("coy-setup")), &["--uninstall", "--all-accounts", "--quiet"]), 0);
    assert!(until(|| computer.files().is_empty()), "{:?}", computer.files());
    assert!(!everybody.exists());
    // What the program was called when it had left its folder, and its copy. Both lay beside the home, and none in the folder for temporary files.
    assert!(until(|| std::fs::read_dir(computer.root.join("everybody")).unwrap().all(|entry| entry.unwrap().path().is_dir())));
}

#[cfg(unix)]
fn is_administrator(computer: &Computer) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata(&computer.root).unwrap().uid() == 0
}

#[cfg(windows)]
fn is_administrator(computer: &Computer) -> bool {
    windows_registry::LOCAL_MACHINE.create(format!(r"Software\Coy tests\{}", computer.key)).is_ok()
}

/// The very program that a person downloads, and not the one of these tests. It is built without a starter here.
#[test]
fn the_program_itself_starts_and_installs_nothing_without_a_starter() {
    let _one = ONE_AT_A_TIME.lock();
    let setup = |switch: &str| Command::new(env!("CARGO_BIN_EXE_coy-setup")).arg(switch).output().unwrap();
    assert_ended(&setup("--version"), 0);
    if option_env!("COY_SETUP_STARTER").is_none_or(str::is_empty) {
        assert_ended(&setup("--quiet"), 25);
    }
}

/// Somebody has started it as an administrator would, without a terminal, and with nobody to answer.
#[cfg(unix)]
#[test]
fn without_a_terminal_it_says_in_one_line_what_to_do() {
    let _one = ONE_AT_A_TIME.lock();
    let computer = Computer::new();
    let output = computer.setup(&[]);
    assert_ended(&output, 2);
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.lines().count() == 1 && said.contains("--yes"), "{said}");
    assert_eq!(computer.files(), [""; 0]);
    let output = computer.setup(&["--yes"]);
    assert_ended(&output, 0);
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(said.contains(&computer.home().display().to_string()) && said.contains("Coy를 설치했습니다") && !said.contains('\x1b'), "{said}");
    // Coy is there now. It says so, and how to go on.
    let output = computer.setup(&["--yes"]);
    assert_ended(&output, 0);
    assert!(String::from_utf8(output.stdout).unwrap().contains("--uninstall"));
    let output = computer.copy(&["--uninstall", "--yes"]);
    assert_ended(&output, 0);
    assert!(String::from_utf8(output.stdout).unwrap().contains("Coy를 제거했습니다"));
    assert_eq!(computer.files(), [""; 0]);
}

#[cfg(unix)]
#[test]
fn the_entry_in_the_list_of_programs_starts_coy() {
    use std::os::unix::fs::PermissionsExt as _;
    let _one = ONE_AT_A_TIME.lock();
    let computer = Computer::new();
    computer.install();
    let entry = std::fs::read_to_string(computer.root.join("menu").join(SHORTCUT)).unwrap();
    let starter = computer.home().join("Coy");
    assert!(entry.contains(&format!("\nExec=\"{}\"\n", starter.display())), "{entry}");
    let icon = entry.lines().find_map(|line| line.strip_prefix("Icon=")).unwrap();
    assert!(std::fs::read_to_string(icon).unwrap().starts_with("<svg"));
    let terminal = computer.home().join("bin").join("coy");
    assert_eq!(std::fs::read_link(computer.root.join("person").join(".local").join("bin").join("coy")).unwrap(), terminal);
    for program in [starter, terminal, computer.home().join("coy-setup")] {
        assert_eq!(std::fs::metadata(program).unwrap().permissions().mode() & 0o777, 0o755);
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use coy_setup::{IDENTITY, read_shortcut};
    use std::process::ExitStatus;
    use windows_registry::CURRENT_USER;

    #[test]
    fn a_shortcut_leads_to_the_starter_and_has_the_desktops_id() {
        let _one = ONE_AT_A_TIME.lock();
        let computer = Computer::new();
        computer.install();
        for folder in ["menu", "desktop"] {
            let (leads_to, identity) = read_shortcut(&computer.root.join(folder).join(SHORTCUT)).unwrap();
            assert_eq!((leads_to, identity.as_deref()), (computer.home().join("Coy.exe"), Some(IDENTITY)), "{folder}");
        }
        // One of the same name that leads elsewhere is the person's own.
        std::fs::remove_file(computer.root.join("desktop").join(SHORTCUT)).unwrap();
        std::fs::write(computer.root.join("desktop").join(SHORTCUT), b"no shortcut at all").unwrap();
        assert_ended(&computer.copy(&["--uninstall", "--quiet"]), 0);
        assert!(until(|| computer.files().len() == 1), "{:?}", computer.files());
        assert_eq!(computer.files(), [format!("desktop/{SHORTCUT}")]);
    }

    #[test]
    fn installed_apps_has_an_entry_that_removes_it() {
        let _one = ONE_AT_A_TIME.lock();
        let computer = Computer::new();
        computer.install();
        let path = format!(r"Software\Coy tests\{}\Uninstall\Coy", computer.key);
        let key = CURRENT_USER.open(&path).unwrap();
        let text = |name: &str| key.get_string(name).unwrap();
        assert_eq!((&*text("DisplayName"), &*text("DisplayVersion"), &*text("Publisher")), ("Coy", VERSION, "115dkk"));
        assert_eq!(text("InstallLocation"), computer.home().display().to_string());
        assert!(key.get_u32("EstimatedSize").unwrap() > 0 && key.get_u32("NoModify").unwrap() == 1);
        assert_eq!(text("InstallDate").len(), 8);
        // Windows runs the text as it stands there.
        let quiet = text("QuietUninstallString");
        let (program, arguments) = quiet.strip_prefix('"').unwrap().split_once("\" ").unwrap();
        assert_eq!(text("UninstallString"), format!("\"{program}\" --uninstall"));
        drop(key);
        assert_ended(&computer.run(Path::new(program), &arguments.split(' ').collect::<Vec<_>>()), 0);
        assert!(CURRENT_USER.open(&path).is_err());
    }

    /// As a virus scanner has it: others may read the file, and nobody may move or delete it.
    #[test]
    fn it_removes_itself_also_while_a_scanner_reads_it() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const ONLY_READ: u32 = 1;
        let _one = ONE_AT_A_TIME.lock();
        let computer = Computer::new();
        computer.install();
        let program = computer.home().join("coy-setup.exe");
        let open = || std::fs::File::options().read(true).share_mode(ONLY_READ).open(&program);
        assert!(until(|| open().is_ok()));
        let scanned = open().unwrap();
        let scans = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(4));
            drop(scanned);
        });
        assert_ended(&computer.copy(&["--uninstall", "--quiet"]), 0);
        scans.join().unwrap();
        assert!(until(|| computer.files().is_empty()), "{:?}", computer.files());
    }

    /// Every page of the dialog, shown one after the other by a program that presses the buttons. The pictures are for whoever looks at a run:
    /// they lie in `target/tmp/pages`.
    #[test]
    fn the_dialog_shows_every_page() {
        let _one = ONE_AT_A_TIME.lock();
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pages");
        let _ = std::fs::remove_dir_all(&folder);
        let mut walks = Command::new(built("pages")).arg(&folder).args(["ko", "en", "de"]).spawn().unwrap();
        let begun = Instant::now();
        let ended: Option<ExitStatus> = loop {
            match walks.try_wait().unwrap() {
                Some(ended) => break Some(ended),
                None if begun.elapsed() > Duration::from_secs(600) => break None,
                None => std::thread::sleep(Duration::from_millis(200)),
            }
        };
        if ended.is_none() {
            walks.kill().unwrap();
        }
        assert!(ended.is_some_and(|ended| ended.success()), "{ended:?}");
        let pictures = std::fs::read_dir(&folder).unwrap().count();
        assert!(pictures >= 3 * 38, "there are {pictures} pictures");
    }
}

#[test]
fn the_desktop_can_ask_and_switch_without_a_question() {
    let _one = ONE_AT_A_TIME.lock();
    let computer = Computer::new();
    let check = |action, expected: &[u8]| {
        let output = computer.copy(&["--command", action]);
        assert_ended(&output, 0);
        assert_eq!(output.stdout, expected);
        assert!(output.stderr.is_empty());
    };
    computer.install();
    check("state", b"on\n");
    check("off", b"");
    check("off", b"");
    check("state", b"off\n");
    let file = computer.home().join("bin").join(exe("coy"));
    std::fs::remove_file(&file).unwrap();
    check("on", b"");
    check("on", b"");
    assert!(file.is_file());
    check("state", b"on\n");
    assert_ended(&computer.copy(&["--uninstall", "--quiet"]), 0);
    assert_eq!(computer.setup(&["--command", "state"]).stdout, b"off\n");
}

#[cfg(unix)]
#[test]
fn a_foreign_link_stays_even_when_its_target_is_missing() {
    let _one = ONE_AT_A_TIME.lock();
    let computer = Computer::new();
    let bin = computer.root.join("person").join(".local").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let link = bin.join("coy");
    let other = computer.root.join("other").join("coy");
    std::os::unix::fs::symlink(&other, &link).unwrap();
    let installed = computer.setup(&["--yes"]);
    assert_ended(&installed, 0);
    assert!(String::from_utf8(installed.stderr).unwrap().contains("taken"));
    let state = computer.copy(&["--command", "state"]);
    assert_ended(&state, 0);
    assert_eq!(state.stdout, b"taken\n");
    assert_ended(&computer.copy(&["--command", "on"]), 14);
    assert_ended(&computer.copy(&["--command", "off"]), 0);
    assert_ended(&computer.copy(&["--quiet", "--uninstall"]), 0);
    assert_eq!(std::fs::read_link(link).unwrap(), other);
}
