//! Removing: Coy is closed as a person would close it, then goes all that was installed, and at last this program. "Installed apps" keeps its
//! entry until the versions are gone, so whatever breaks off can be done to its end from there.
use crate::install::{Found, beside};
use crate::plan::Holds;
use crate::system::Program;
use crate::{Failure, Setup, Step, step};
use coy_home::{STARTER, patiently};
use coy_release::{Error, Home, Work};
use serde_json::Value;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The core writes down what it has before it ends, and stops the programs that it has started.
const PATIENCE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 45 });
/// The core and the desktop are gone, and something else still runs that nobody can ask, as `coy` in a terminal.
const LEFT_ALONE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
const SCANNED: Duration = Duration::from_secs(10);

/// What is still there after all was removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// The home, because a person has put something into it.
    pub folder: Option<PathBuf>,
    /// Conversations, settings, and what was made in tasks that work in no project.
    pub data: Option<PathBuf>,
    /// They were there, and are gone.
    pub data_gone: bool,
}

/// What the core says about itself.
#[derive(Debug, Default, PartialEq, Eq)]
struct Core {
    /// How many tasks it works on.
    running: usize,
    /// It has been told to end, and this is by which name that can be taken back.
    drain: Option<String>,
}

impl Core {
    fn read(says: &str) -> Option<Self> {
        let says: Value = serde_json::from_str(says).ok()?;
        let drain = says.pointer("/drain/drainId").and_then(Value::as_str).map(str::to_owned);
        Some(Self { running: says.get("running")?.as_array()?.len(), drain })
    }
}

impl Setup {
    /// The programs of Coy that run from the home. One that somebody has unpacked by hand is none of them. In a home that all accounts share they
    /// are those of this account: the core of another one hears nothing of what this one says.
    fn running(&self) -> Vec<Program> {
        let mut running = self.system.running(&self.places.home.versions());
        if self.is_for_all() {
            // The setup itself can lie in the folder of a version.
            running.retain(|program| self.system.is_own(program) && !program.is("coy-setup"));
        }
        running
    }

    /// `InUse` if a program of another account runs from this folder of a shared home. Nobody can ask it to end from here. Only an administrator
    /// sees such programs, and whoever is none changes nothing there.
    pub(crate) fn nobody_else_runs(&self, folder: &Path) -> Result<(), Failure> {
        let is_somebody_elses = |program: &Program| !self.system.is_own(program);
        match self.system.running(folder).iter().find(|program| self.is_for_all() && is_somebody_elses(program)) {
            Some(program) => {
                log::warn!("{} runs for another account ({})", program.path.display(), program.id);
                Err(Failure::InUse)
            }
            None => Ok(()),
        }
    }

    /// Something still runs from a shared home. If nothing of this account does, it belongs to another one.
    pub(crate) fn who_runs(&self, failure: Failure) -> Failure {
        if failure == Failure::StillOpen && self.is_for_all() && self.running().is_empty() { Failure::InUse } else { failure }
    }

    /// Whether a program of Coy runs, and how many tasks it works on.
    pub fn is_open(&self) -> Option<usize> {
        let running = self.running();
        let core = running.iter().find(|program| program.is("coyd")).and_then(|core| self.ask(core, &["status"]));
        (!running.is_empty()).then(|| core.unwrap_or_default().running)
    }

    fn ask(&self, core: &Program, command: &[&str]) -> Option<Core> {
        let arguments: Vec<_> = ["ctl", "--json"].into_iter().chain(command.iter().copied()).collect();
        match self.system.ask_core(&core.path, &arguments) {
            Ok(says) => Core::read(&says),
            Err(error) => {
                log::warn!("the core does not answer {command:?}: {error}");
                None
            }
        }
    }

    /// Has Coy end, the core by its own command and the desktop by closing its windows. The core stops its work only with `end_work`; without
    /// it, `Working` says that somebody has to be asked.
    pub(crate) fn close(&self, end_work: bool) -> Result<(), Failure> {
        let until = Instant::now() + PATIENCE;
        let mut left_alone = None;
        let mut asked = Vec::new();
        loop {
            let mut running = self.running();
            if running.is_empty() {
                return Ok(());
            }
            // The core comes first. It writes down where its tasks stand, and a desktop that sees it end does not start another.
            running.sort_by_key(|program| !program.is("coyd"));
            for program in running.iter().filter(|program| !asked.contains(&program.id)).cloned().collect::<Vec<_>>() {
                if program.is("coyd") {
                    let mode = if end_work { "--force" } else { "--when-idle" };
                    let core = self.ask(&program, &["stop", mode, "--reason", "userStop"]);
                    if let Some(Core { running: working @ 1.., drain }) = core
                        && !end_work
                    {
                        if let Some(drain) = drain {
                            self.ask(&program, &["cancel-drain", "--drain-id", &drain]);
                        }
                        return Err(Failure::Working(working));
                    }
                } else if program.is("coy-desktop") {
                    self.system.close(&program);
                }
                asked.push(program.id);
            }
            if running.iter().any(|program| program.is("coyd") || program.is("coy-desktop")) {
                left_alone = None;
            } else {
                left_alone.get_or_insert_with(Instant::now);
            }
            if Instant::now() > until || left_alone.is_some_and(|since| since.elapsed() > LEFT_ALONE) {
                running.iter().for_each(|program| log::warn!("{} still runs ({})", program.path.display(), program.id));
                return Err(Failure::StillOpen);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Takes away all that was installed, and only `with_data` also what the person has of their own in Coy's data folder.
    pub fn remove(&self, with_data: bool, end_work: bool, seen: &mut dyn FnMut(Step)) -> Result<Left, Failure> {
        self.may_change()?;
        seen(Step::Closing);
        self.nobody_else_runs(&self.places.home.versions())?;
        self.close(end_work)?;
        seen(Step::Deleting);
        let home = &self.places.home;
        let is_ours = self.found() != Found::SomebodyElses;
        // Without a home there is nothing to hold, and holding one makes it.
        let work = if is_ours && home.root().is_dir() { Some(self.begin()?) } else { None };
        // Whoever has started Coy since keeps all of it, and not only the versions.
        self.nobody_else_runs(&home.versions())?;
        for shortcut in self.places.shortcuts() {
            self.system.remove_shortcut(&shortcut).map_err(deleting(&shortcut.path))?;
            step("a shortcut is gone");
        }
        self.starts_no_more(&self.places.starter())?;
        // A name that leads nowhere is no reason to keep Coy.
        if let Err(error) = self.system.set_command(&self.places, false) {
            log::warn!("the command coy could not be taken away: {error}");
        }
        if let Some(work) = work {
            // The starter first, so that nobody starts what is half gone.
            for file in self.places.files().iter().filter(|file| file.holds != Holds::Setup) {
                if file.holds == Holds::Terminal && !self.places.has_bin() {
                    continue;
                }
                for path in [&file.path, &beside(&file.path)] {
                    // A folder with the command's name was never installed by Coy.
                    if file.holds != Holds::Terminal || !path.is_dir() {
                        remove(path).map_err(deleting(path))?;
                    }
                }
            }
            let _ = fs::remove_dir(home.root().join("bin"));
            step("the starter is gone");
            #[cfg(any(windows, test))]
            crate::port::remove(home.root(), SCANNED).map_err(deleting(&home.root().join(coy_home::PORT)))?;
            work.take_away().map_err(not_taken_away).map_err(|failure| self.who_runs(failure))?;
        }
        step("the versions are gone");
        self.take_leftovers()?;
        let mut left = self.forget_the_data(with_data)?;
        step("the data are gone");
        for key in [&self.places.notifications, &self.places.entry].into_iter().flatten() {
            self.system.remove_key(key).map_err(deleting(Path::new(key)))?;
        }
        step("the entry is gone");
        if is_ours {
            let copy = self.places.copy();
            let _ = remove(&beside(&copy));
            self.system.leave(&copy, self.is_for_all()).map_err(deleting(&copy))?;
            // Only if it is empty.
            let _ = patiently(SCANNED, || fs::remove_dir(home.root()));
        }
        left.folder = what_is_left(home.root());
        Ok(left)
    }

    /// What Coy has put elsewhere while it ran. Some of it lies in the folder that is this person's part of a shared Coy, which goes if it is empty then.
    fn take_leftovers(&self) -> Result<(), Failure> {
        self.places.leftovers.iter().try_for_each(|path| remove(path).map_err(deleting(path)))?;
        self.places.part.iter().for_each(|part| drop(fs::remove_dir(part)));
        Ok(())
    }

    /// This Coy does not start any more when the person signs in.
    fn starts_no_more(&self, starter: &Path) -> Result<(), Failure> {
        self.places.sign_in.iter().try_for_each(|sign_in| sign_in.switch_off(starter).map_err(deleting(starter)))
    }

    /// What the person has done with Coy goes only `with_data`.
    fn forget_the_data(&self, with_data: bool) -> Result<Left, Failure> {
        let data = self.places.data.as_ref().filter(|data| data.is_dir());
        if let Some(data) = data.filter(|_| with_data) {
            remove(data).map_err(deleting(data))?;
        }
        Ok(Left { folder: None, data: data.filter(|_| !with_data).cloned(), data_gone: with_data && data.is_some() })
    }

    /// The Coy of all accounts is gone from `home`, and this takes away what this person had of it. What other people have stays with them.
    pub(crate) fn forget_what_was_shared(&self, home: &Path, with_data: bool) -> Result<Left, Failure> {
        if let Some(part) = self.places.part.as_ref().filter(|part| part.is_dir()) {
            // It has the form of a home without versions, and goes as one does.
            let work = Work::begin(&Home::at(part))?;
            work.take_away().map_err(not_taken_away)?;
            let _ = patiently(SCANNED, || fs::remove_dir(part));
        }
        self.starts_no_more(&home.join(STARTER))?;
        // A Coy that this person has for themselves alone goes on with these.
        if !self.has_its_own() {
            self.take_leftovers()?;
            self.places.notifications.iter().try_for_each(|key| self.system.remove_key(key).map_err(deleting(Path::new(key))))?;
        }
        Ok(Left { folder: what_is_left(home), ..self.forget_the_data(with_data)? })
    }
}

/// The folder, if somebody has put something into it that is not Coy's. An empty one that somebody looks into just now is no matter.
fn what_is_left(folder: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(folder).ok()?;
    #[cfg(any(windows, test))]
    let entries = entries.filter(|entry| !entry.as_ref().is_ok_and(crate::port::is_file));
    entries.into_iter().next().map(|_| folder.to_owned())
}

fn not_taken_away(error: Error) -> Failure {
    match error.into() {
        Failure::Getting(Error::NotWritable { path, .. }) => Failure::NotDeleted(path),
        failure => failure,
    }
}

/// Takes away a file or a folder with all that is in it. No link is followed, and it is no matter if nothing is there.
fn remove(path: &Path) -> io::Result<()> {
    patiently(SCANNED, || {
        let removed = match fs::symlink_metadata(path) {
            Ok(found) if found.is_dir() => fs::remove_dir_all(path),
            Ok(_) => fs::remove_file(path),
            Err(error) => Err(error),
        };
        removed.or_else(|error| if error.kind() == ErrorKind::NotFound { Ok(()) } else { Err(error) })
    })
}

fn deleting(path: &Path) -> impl FnOnce(io::Error) -> Failure {
    move |error| {
        log::warn!("{}: {error}", path.display());
        Failure::NotDeleted(path.to_owned())
    }
}
