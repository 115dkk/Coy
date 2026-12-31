//! Where an installed Coy lies, and which of its versions is to be started (docs/adr/0028). The starter, the desktop and the installer have
//! it from here. It knows no network and no archive, because the starter is made of it.
//!
//! ```text
//! Coy                   the starter, the one program that a shortcut names
//! coy-port.exe          the Windows program that listens for phones, at the same path for every version
//! bin/coy               the starter for the terminal
//! state.json            which version is to be started, which was before it, and how the last starts went
//! versions/<version>/   what the archive of that version holds
//! downloads/            what is on its way
//! ```
//!
//! No version ever changes: a new one gets a folder of its own beside the others, and then `state.json` names it. So no running program is
//! replaced, and what was there before is still there.
//!
//! A home can be shared by all accounts of a computer. Then nobody writes there but the setup with an administrator's rights, and its
//! `state.json` says no more than which versions there are. How the last starts went, whether somebody went back, and what they download lies
//! with each person ([`Home::part`]). [`Home::at`] is a home as the one sees it who uses Coy, in either kind, and [`Home::for_all`] the shared
//! one as the setup sees it.
mod disk;
#[cfg(windows)]
mod entry;
#[cfg(windows)]
mod place;
mod running;
mod sign_in;
mod state;

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

pub use disk::{lock, patiently, rename, sync_folder, write_whole};
pub use running::{program as program_of, runs_in};
pub use semver::Version;
pub use sign_in::{SignIn, WAITS};
pub use state::{Arrival, Held, Start, State};

/// The desktop in the folder of a version. A starter that is years old looks for this name in versions that are new, so it stays.
pub const PROGRAM: &str = if cfg!(windows) { "coy-desktop.exe" } else { "coy-desktop" };
/// The Windows program that listens for phones.
pub const PORT: &str = "coy-port.exe";
/// The starter, as it is called where it lies.
pub const STARTER: &str = if cfg!(windows) { "Coy.exe" } else { "Coy" };
/// The command has the same name in the home and in each version.
pub const TERMINAL: &str = if cfg!(windows) { "coy.exe" } else { "coy" };
/// The setup: in the home, for removing Coy, and beside the desktop in the folder of each version. A shared home takes no version without it.
pub const SETUP: &str = if cfg!(windows) { "coy-setup.exe" } else { "coy-setup" };
/// What the starter gives the desktop before all other arguments when it did not start the version that it should have, with that version
/// after it.
pub const FELL_BACK: &str = "--fell-back-from";

/// Where Windows has what it shows of Coy under "Installed apps", for this person alone or for all accounts. The setup writes it.
pub const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Coy";

/// How long somebody waits who wants to change the state while somebody else does. That takes a few milliseconds.
const PATIENCE: Duration = Duration::from_secs(10);

/// In the home, or in this person's part of a shared one. Every desktop holds it for reading as long as it runs, so whoever can have it alone
/// knows that there is none ([`Home::window_lock`]). It has its name from when each window was a program and ended with it.
pub const WINDOW: &str = "window.lock";

const STATE: &str = "state.json";

/// The folder of an installed Coy, as the one sees it who asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    root: PathBuf,
    side: Side,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Side {
    /// Somebody who uses Coy, with the folder of their part of a shared home. This is never found out from what somebody may do: an
    /// administrator uses Coy as well, and then writes to their own part.
    Person(Option<PathBuf>),
    /// The setup, which changes a home for all accounts.
    Computer,
}

impl Home {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), side: Side::Person(usual_part()) }
    }

    /// With this person's part of a shared home in another folder than the usual one, for a trial.
    pub fn with_part(self, part: impl Into<PathBuf>) -> Self {
        Self { side: Side::Person(Some(part.into())), ..self }
    }

    /// The home that all accounts of this computer share, as the setup sees it that changes it: `C:\Program Files\Coy`, and `/opt/coy`. That
    /// people cannot write there is what all of it rests on, so the place is always the same one. No variable names it, because a person can set
    /// those.
    pub fn for_all() -> Option<Self> {
        #[cfg(windows)]
        let root = place::program_files()?.join("Coy");
        #[cfg(not(windows))]
        let root = "/opt/coy";
        Some(Self::for_all_at(root))
    }

    /// The same in another place, for a trial.
    pub fn for_all_at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into(), side: Side::Computer }
    }

    /// Whether all accounts share it. Whoever uses Coy changes no version there, but downloads one and has the setup put it in
    /// ([`put_in_for_all`](Self::put_in_for_all)).
    pub fn is_shared(&self) -> bool {
        self.side == Side::Computer || self.for_everybody().is_ok_and(|state| state.is_shared())
    }

    /// Where this person's part of a shared home lies, whether this one is shared or not: `%LOCALAPPDATA%\Coy`, and `~/.local/state/coy` (or
    /// what stands for `~/.local/state`). `None` if the system does not say where the person's files are.
    pub fn part(&self) -> Option<&Path> {
        if let Side::Person(part) = &self.side { part.as_deref() } else { None }
    }

    /// The folder that whoever asks may write to: the home itself, or in a shared one their part of it.
    pub fn own(&self) -> &Path {
        match &self.side {
            Side::Person(Some(part)) if self.is_shared() => part,
            _ => &self.root,
        }
    }

    /// Where Coy lies when the person says nothing else: `%LOCALAPPDATA%\Programs\Coy`, and `~/.local/share/coy` (or what stands for
    /// `~/.local/share` on this computer). Nobody has to be an administrator to write there.
    pub fn usual() -> Option<Self> {
        if cfg!(windows) {
            set("LOCALAPPDATA").map(|local| Self::at(local.join("Programs").join("Coy")))
        } else {
            set("XDG_DATA_HOME").or_else(|| Some(std::env::home_dir()?.join(".local/share"))).map(|share| Self::at(share.join("coy")))
        }
    }

    /// The home that `program` lies in, and the version that it is part of. A Coy that somebody unpacked by hand lies in none: it does not
    /// change itself, it only tells of a new version.
    pub fn around(program: &Path) -> Option<(Self, Version)> {
        program.ancestors().skip(1).find_map(|folder| {
            let version = version(folder.file_name()?.to_str()?)?;
            let versions = folder.parent().filter(|versions| versions.file_name().is_some_and(|name| name.eq_ignore_ascii_case("versions")))?;
            let home = Self::at(versions.parent()?);
            home.state_file().is_file().then_some((home, version))
        })
    }

    /// [`around`](Self::around) for the program that asks.
    pub fn of_this_program() -> Option<(Self, Version)> {
        Self::around(&std::env::current_exe().ok()?)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }

    /// The folder of a version, whether it is there or not.
    pub fn version(&self, version: &Version) -> PathBuf {
        self.versions().join(version.to_string())
    }

    pub fn downloads(&self) -> PathBuf {
        self.own().join("downloads")
    }

    /// The setup that a version brought along.
    pub fn setup(&self, version: &Version) -> PathBuf {
        self.version(version).join(SETUP)
    }

    /// What puts the version in for all accounts that this person has downloaded: the setup of the version that runs, or the one in the home if
    /// that has none. It asks for an administrator's rights itself, and ends with 0 when the version is there, and with 3 when the person has
    /// said no. No program has to end for it, and the caller starts Coy again when it suits. `None` if no setup is there.
    pub fn put_in_for_all(&self, running: &Version) -> Option<Command> {
        let setup = [self.setup(running), self.root.join(SETUP)].into_iter().find(|setup| setup.is_file())?;
        let mut command = Command::new(setup);
        command.args(["--all-accounts", "--take"]).arg(self.downloads());
        Some(command)
    }

    /// The file that every desktop holds for reading as long as it runs, among those of the same person. It is made if it is not there.
    pub fn window_lock(&self) -> io::Result<File> {
        let own = self.own();
        std::fs::create_dir_all(own)?;
        File::options().read(true).write(true).create(true).truncate(false).open(own.join(WINDOW))
    }

    /// The program that is started for a version.
    pub fn program(&self, version: &Version) -> PathBuf {
        self.version(version).join(PROGRAM)
    }

    /// Whether a version can be started. Its folder has its name only when it is whole, but afterwards a virus scanner may have taken the
    /// program out of it.
    pub fn has(&self, version: &Version) -> bool {
        self.program(version).is_file()
    }

    /// The versions whose folders are there, the newest first.
    pub fn all(&self) -> Vec<Version> {
        let folders = std::fs::read_dir(self.versions()).into_iter().flatten().flatten();
        let mut all: Vec<_> = folders.filter_map(|folder| version(folder.file_name().to_str()?)).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all
    }

    /// What is written down now. Somebody else may change it in the next moment: whoever wants to change it asks for [`hold`](Self::hold).
    ///
    /// In a shared home it is the person's own, which begins anew with each version that comes for all accounts. What cannot be read of it is as
    /// if it were not there: the version that all accounts have can be started without it.
    pub fn state(&self) -> io::Result<State> {
        let state = self.for_everybody()?;
        let own = self.own();
        if own == self.root {
            return Ok(state);
        }
        let mut of_the_person = State::read(&own.join(STATE)).unwrap_or_default();
        of_the_person.follow(&state);
        Ok(of_the_person)
    }

    /// What `state.json` in the home itself says. In a shared one that is what an administrator has decided for all accounts.
    pub fn for_everybody(&self) -> io::Result<State> {
        State::read(&self.state_file())
    }

    /// The state, and nobody else changes it until this is dropped. `wait` is for whoever is at it now.
    pub fn hold(&self, wait: Duration) -> io::Result<Held> {
        let own = self.own().to_owned();
        std::fs::create_dir_all(&own)?;
        let lock = lock(&own.join("state.lock"), wait)?;
        let mut state = State::read(&own.join(STATE))?;
        if self.side == Side::Computer {
            state.share();
        } else if own != self.root {
            state.follow(&self.for_everybody()?);
        } else if state.is_shared() {
            // Nobody knows where this person's part would lie, and what is one person's is never written down for all.
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(Held::new(lock, state, own.join(STATE)))
    }

    /// The desktop of this version has reached its core: the version works. The starter goes back to the version before when two starts in a row
    /// ended without it, except for those that say nothing ([`left_to_another`](Self::left_to_another)). If this cannot be written down, it has
    /// to be tried again.
    ///
    /// From the first time on the version has a day to show that it stays that way. The version before is kept until then.
    pub fn arrived(&self, version: &Version) -> io::Result<()> {
        self.arrived_at(version, now())
    }

    fn arrived_at(&self, version: &Version, now: u64) -> io::Result<()> {
        let mut held = self.hold(PATIENCE)?;
        // The person may have started another version than the one that is written down, or an update has changed that since.
        if held.state.current().as_ref() != Some(version) {
            return Ok(());
        }
        held.state.arrive(now, std::process::id());
        held.keep()?;
        // "Installed apps" shows a version, and Coy changes its own. Nothing depends on it. The entry for all accounts is the setup's.
        #[cfg(windows)]
        if !self.is_shared() {
            let _ = entry::shows(ENTRY, &self.root, version);
        }
        Ok(())
    }

    /// This process of the desktop ends because another one runs already, whose version may be another as well, as after an update while Coy is
    /// open. Its own version did not fail, but did not show that it works either: with [`arrived`](Self::arrived) its day would begin before it
    /// ever ran.
    pub fn left_to_another(&self) -> io::Result<()> {
        let mut held = self.hold(PATIENCE)?;
        held.state.not_started(std::process::id());
        held.keep()
    }

    /// Nobody knows any more which version is to be started. What is left of a home without its versions is gone after that.
    pub fn forget(&self) -> io::Result<()> {
        let own = self.own().to_owned();
        [STATE, "state.json.new", "state.lock", WINDOW].into_iter().try_for_each(|name| match std::fs::remove_file(own.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        })
    }

    fn state_file(&self) -> PathBuf {
        self.root.join(STATE)
    }
}

/// A folder that a variable names, if it says where that is.
/// A path as `Exec` of a desktop entry has it: in quotation marks, with a backslash before what means something there. All of that is a string
/// once more, in which a backslash is written twice. And a percent sign, which begins a place for a file, is doubled.
pub fn exec(path: &str) -> String {
    let mut quoted = String::from("\"");
    for letter in path.chars() {
        match letter {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend(['\\', '\\', letter]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(letter),
        }
    }
    quoted.push('"');
    quoted
}

fn set(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute())
}

fn usual_part() -> Option<PathBuf> {
    if cfg!(windows) {
        set("LOCALAPPDATA").map(|local| local.join("Coy"))
    } else {
        set("XDG_STATE_HOME").or_else(|| Some(std::env::home_dir()?.join(".local/state"))).map(|state| state.join("coy"))
    }
}

/// A version as Coy writes it. `1.2.3+4` is none: two of them that differ in what follows the plus are neither older nor newer than each
/// other.
pub fn version(text: &str) -> Option<Version> {
    Version::parse(text).ok().filter(|version| version.build.is_empty())
}

/// The clock of this computer, in seconds since 1970. It may be wrong.
pub fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// Tests end the process here, as a crash or a power cut would. Nothing of it is in a program.
#[cfg(test)]
fn step(name: &str) {
    if std::env::var_os("COY_TEST_ENDS_AT").is_some_and(|at| at == name) {
        std::process::abort();
    }
}

#[cfg(not(test))]
#[inline(always)]
fn step(_: &str) {}

#[cfg(test)]
mod tests;
