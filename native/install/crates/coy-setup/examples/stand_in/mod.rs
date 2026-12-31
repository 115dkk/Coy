//! What the tests put in the place of GitHub, of a person's folders and of the system. The examples use it, and the library's own tests.
#![allow(dead_code, clippy::unwrap_used, reason = "each of them needs a part of it, and stops with a panic")]

use coy_home::{Home, PROGRAM, SETUP, SignIn, Version, version};
use coy_release::{Asset, Error, Progress, Release, Stop, Work};
use coy_setup::{COMPUTER, CommandState, Entry, Failure, Free, Places, Program, Shortcut, Source, System, Value};
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub fn v(text: &str) -> Version {
    version(text).unwrap()
}

/// Everything that belongs to a person, in one folder: `programs`, `menu`, `desktop`, `person`, and `part`, which is their part of a Coy that all
/// accounts share. `key` is a key of the registry for this test alone.
pub fn places(root: &Path, key: &str) -> Places {
    let person = root.join("person");
    Places {
        command: coy_setup::CommandPlace::on_trial(root, key, false),
        home: Home::at(root.join("programs").join("Coy")),
        menu: root.join("menu"),
        desktop: Some(root.join("desktop")),
        entry: Some(format!(r"Software\Coy tests\{key}\Uninstall\Coy")),
        notifications: Some(format!(r"Software\Coy tests\{key}\AppUserModelId\Coy")),
        leftovers: vec![root.join("left by Coy")],
        sign_in: Some(SignIn::on_trial(root, &format!(r"Software\Coy tests\{key}"))),
        part: Some(root.join("part")),
        data: Some(person.join(".coy")).filter(|data| data.join("data").is_dir()),
        person,
    }
}

/// The same for all accounts of this computer.
pub fn places_for_all(root: &Path, key: &str) -> Places {
    let everybody = root.join("everybody");
    Places {
        command: coy_setup::CommandPlace::on_trial(root, key, true),
        home: Home::for_all_at(everybody.join("Coy")),
        menu: everybody.join("menu"),
        desktop: Some(everybody.join("desktop")),
        entry: Some(format!(r"{COMPUTER}Software\Coy tests\{key}\Uninstall\Coy")),
        notifications: None,
        leftovers: Vec::new(),
        sign_in: None,
        part: None,
        data: None,
        person: if cfg!(windows) { "%USERPROFILE%".into() } else { "/".into() },
    }
}

/// A GitHub that has one version, whose files it makes up. A test can order what goes wrong, once for each time that it is asked.
pub struct Shelf {
    pub newest: Version,
    /// What the desktop of the version is, and its core.
    pub desktop: Vec<u8>,
    pub core: Vec<u8>,
    /// The setup that it brings along, which is what a home for all accounts gets.
    pub setup: Option<Vec<u8>>,
    pub fails: Mutex<Vec<Error>>,
    pub home_of_all: Option<Home>,
    /// How long each part of the work takes, so that somebody can look at it.
    pub takes: Duration,
}

impl Shelf {
    pub fn with(newest: &str) -> Self {
        Self {
            newest: v(newest),
            desktop: b"the desktop".to_vec(),
            core: vec![7; 100_000],
            setup: None,
            fails: Mutex::default(),
            home_of_all: None,
            takes: Duration::ZERO,
        }
    }

    fn progress(&self, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error> {
        let of = 201_149_657;
        for tenth in 1..=10 {
            self.shows(Progress::Downloading { done: of / 10 * tenth, of }, stop, seen)?;
        }
        self.shows(Progress::Checking { done: of / 2, of }, stop, seen)?;
        for part in 1..=3 {
            self.shows(Progress::Unpacking { done: part, of: 3 }, stop, seen)?;
        }
        Ok(())
    }

    fn shows(&self, progress: Progress, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error> {
        seen(progress);
        std::thread::sleep(self.takes);
        if stop.is_asked() { Err(Error::Stopped) } else { Ok(()) }
    }

    fn put_in(&self, home: &Home, version: &Version) {
        let folder = home.version(version);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("core")).unwrap();
        let core = Path::new("core").join(format!("coyd{}", std::env::consts::EXE_SUFFIX));
        let setup = self.setup.as_ref().map(|setup| (Path::new(SETUP), setup));
        for (program, bytes) in [(Path::new(PROGRAM), &self.desktop), (&core, &self.core)].into_iter().chain(setup) {
            std::fs::write(folder.join(program), bytes).unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(folder.join(program), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        }
        let mut held = home.hold(Duration::from_secs(5)).unwrap();
        held.state.switch_to(version, None);
        held.keep().unwrap();
    }
}

impl Source for Shelf {
    fn find(&self, from: &Version, failed: &[Version]) -> Result<Option<Release>, Error> {
        std::thread::sleep(self.takes);
        let mut fails = self.fails.lock().unwrap();
        if !fails.is_empty() {
            return Err(fails.remove(0));
        }
        let version = if failed.contains(&self.newest) || self.newest < *from { from.clone() } else { self.newest.clone() };
        let asset = |name: &str| Asset { name: name.into(), size: 1 };
        Ok(Some(Release { version, trial: true, archive: asset("archive"), proof: asset("proof") }))
    }

    fn take(&self, _: &Work, home: &Home, release: &Release, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error> {
        if home.state().unwrap().current().filter(|current| home.has(current)).as_ref() == Some(&release.version) {
            return Ok(());
        }
        self.progress(stop, seen)?;
        self.put_in(home, &release.version);
        Ok(())
    }

    fn take_again(&self, _: &Work, home: &Home, release: &Release, free: Free, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Failure> {
        self.progress(stop, seen)?;
        free()?;
        self.put_in(home, &release.version);
        Ok(())
    }

    /// The file `next` in the folder says which version it is.
    fn take_from(&self, work: &Work, folder: &Path, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<Option<Version>, Error> {
        let Ok(next) = std::fs::read_to_string(folder.join("next")) else { return work.take_from(folder, stop, seen) };
        let home = self.home_of_all.as_ref().expect("a test says where it is");
        let next = v(&next);
        if home.state().unwrap().current().is_some_and(|current| current >= next) {
            return Ok(None);
        }
        self.progress(stop, seen)?;
        self.put_in(home, &next);
        Ok(Some(next))
    }
}

/// A system made of files: a shortcut is one that says where it leads, and so is each key of the registry. What runs is what the test says.
#[derive(Clone)]
pub struct Paper {
    pub folder: PathBuf,
    pub runs: Arc<Mutex<Runs>>,
}

#[derive(Default)]
pub struct Runs {
    pub programs: Vec<Program>,
    pub commands: Vec<PathBuf>,
    /// On how many tasks the core works.
    pub working: usize,
    /// The desktop asks whether it may close, and nobody answers.
    pub stubborn: bool,
    /// The commands that the core got.
    pub asked: Vec<String>,
    /// Those of the programs that run for another account.
    pub of_others: Vec<u32>,
    /// This program has no administrator's rights, and what it was told when it asked for them. Without a word the person says no.
    pub is_nobody: bool,
    pub answers: Vec<Answer>,
}

/// The second program: gets the switches of the first one, and gives back the number that it ends with.
pub type Answer = Box<dyn FnOnce(&[OsString]) -> Option<u8> + Send>;

impl Paper {
    pub fn new(root: &Path) -> Self {
        Self { folder: root.join("registry"), runs: Arc::default() }
    }

    fn key(&self, key: &str) -> PathBuf {
        self.folder.join(key.replace('\\', "."))
    }

    pub fn read(&self, key: &str) -> Option<String> {
        std::fs::read_to_string(self.key(key)).ok()
    }
}

impl System for Paper {
    fn command_state(&self, places: &Places) -> io::Result<CommandState> {
        Ok(if self.runs.lock().unwrap().commands.contains(&places.terminal()) { CommandState::On } else { CommandState::Off })
    }

    fn set_command(&self, places: &Places, on: bool) -> io::Result<()> {
        let mut runs = self.runs.lock().unwrap();
        runs.commands.retain(|path| path != &places.terminal());
        if on {
            runs.commands.push(places.terminal());
        }
        Ok(())
    }

    fn make_shortcut(&self, shortcut: &Shortcut) -> io::Result<()> {
        std::fs::create_dir_all(shortcut.path.parent().unwrap())?;
        std::fs::write(&shortcut.path, shortcut.leads_to.display().to_string())
    }

    fn remove_shortcut(&self, shortcut: &Shortcut) -> io::Result<()> {
        match std::fs::read_to_string(&shortcut.path) {
            Ok(leads_to) if Path::new(&leads_to) == shortcut.leads_to => std::fs::remove_file(&shortcut.path),
            _ => Ok(()),
        }
    }

    fn write_entry(&self, entry: &Entry) -> io::Result<()> {
        let line = |(name, value): &(&str, Value)| match value {
            Value::Text(text) => format!("{name}={text}\n"),
            Value::Number(number) => format!("{name}={number}\n"),
        };
        std::fs::create_dir_all(&self.folder)?;
        std::fs::write(self.key(&entry.key), entry.values.iter().map(line).collect::<String>())
    }

    fn has_key(&self, key: &str) -> bool {
        self.key(key).is_file()
    }

    fn remove_key(&self, key: &str) -> io::Result<()> {
        if self.has_key(key) { std::fs::remove_file(self.key(key)) } else { Ok(()) }
    }

    fn today(&self) -> Option<String> {
        Some("20261224".into())
    }

    fn running(&self, folder: &Path) -> Vec<Program> {
        self.runs.lock().unwrap().programs.iter().filter(|program| program.path.starts_with(folder)).cloned().collect()
    }

    fn close(&self, program: &Program) {
        let mut runs = self.runs.lock().unwrap();
        if !runs.stubborn {
            runs.programs.retain(|there| there != program);
        }
    }

    fn ask_core(&self, coyd: &Path, arguments: &[&str]) -> io::Result<String> {
        let mut runs = self.runs.lock().unwrap();
        runs.asked.push(arguments.join(" "));
        let working = runs.working;
        let stops = arguments.contains(&"--force") || arguments.contains(&"--when-idle") && working == 0;
        if stops {
            runs.programs.retain(|program| program.path != coyd);
        }
        let drain = if arguments.contains(&"stop") { r#"{ "drainId": "d-1", "reason": "userStop" }"# } else { "null" };
        let running = vec![r#"{ "kind": "turn", "title": "a task" }"#; working].join(", ");
        Ok(format!(r#"{{ "state": "serving", "version": "0.1.0", "clients": 1, "running": [{running}], "drain": {drain} }}"#))
    }

    fn start(&self, _: &Shortcut) -> io::Result<()> {
        Ok(())
    }

    fn open(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }

    fn leave(&self, copy: &Path, _: bool) -> io::Result<()> {
        if copy.is_file() { std::fs::remove_file(copy) } else { Ok(()) }
    }

    fn is_own(&self, program: &Program) -> bool {
        !self.runs.lock().unwrap().of_others.contains(&program.id)
    }

    fn is_administrator(&self) -> bool {
        !self.runs.lock().unwrap().is_nobody
    }

    fn as_administrator(&self, _: &Path, arguments: &[OsString]) -> io::Result<Option<u8>> {
        let mut answers = std::mem::take(&mut self.runs.lock().unwrap().answers);
        if answers.is_empty() {
            return Ok(None);
        }
        let answer = answers.remove(0);
        self.runs.lock().unwrap().answers = answers;
        Ok(answer(arguments))
    }

    fn keep_for_the_administrator(&self, _: &Home) -> io::Result<()> {
        Ok(())
    }
}
