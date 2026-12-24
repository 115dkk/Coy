//! Where an installed Coy lies, and which of its versions is to be started (docs/adr/0028). The starter, the desktop and the installer have
//! it from here. It knows no network and no archive, because the starter is made of it.
//!
//! ```text
//! Coy                   the starter, the one program that a shortcut names
//! state.json            which version is to be started, which was before it, and how the last starts went
//! versions/<version>/   what the archive of that version holds
//! downloads/            what is on its way
//! ```
//!
//! No version ever changes: a new one gets a folder of its own beside the others, and then `state.json` names it. So no running program is
//! replaced, and what was there before is still there.
mod disk;
#[cfg(windows)]
mod entry;
mod running;
mod state;

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub use disk::{lock, patiently, rename, sync_folder, write_whole};
pub use running::{program as program_of, runs_in};
pub use semver::Version;
pub use state::{Arrival, Held, Start, State};

/// The desktop in the folder of a version. A starter that is years old looks for this name in versions that are new, so it stays.
pub const PROGRAM: &str = if cfg!(windows) { "coy-desktop.exe" } else { "coy-desktop" };
/// The starter, as it is called where it lies.
pub const STARTER: &str = if cfg!(windows) { "Coy.exe" } else { "Coy" };
/// What the starter gives the desktop before all other arguments when it did not start the version that it should have, with that version
/// after it.
pub const FELL_BACK: &str = "--fell-back-from";

/// Where Windows has what it shows of Coy under "Installed apps", for this person alone. The setup writes it.
pub const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Coy";

/// How long somebody waits who wants to change the state while somebody else does. That takes a few milliseconds.
const PATIENCE: Duration = Duration::from_secs(10);

/// In the home. Every window of the desktop holds it for reading, so whoever can have it alone knows that none is open.
pub const WINDOW: &str = "window.lock";

/// The folder of an installed Coy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    root: PathBuf,
}

impl Home {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Where Coy lies when the person says nothing else: `%LOCALAPPDATA%\Programs\Coy`, and `~/.local/share/coy` (or what stands for
    /// `~/.local/share` on this computer). Nobody has to be an administrator to write there.
    pub fn usual() -> Option<Self> {
        let set = |name| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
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
        self.root.join("downloads")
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
    pub fn state(&self) -> io::Result<State> {
        State::read(&self.state_file())
    }

    /// The state, and nobody else changes it until this is dropped. `wait` is for whoever is at it now.
    pub fn hold(&self, wait: Duration) -> io::Result<Held> {
        std::fs::create_dir_all(&self.root)?;
        let lock = lock(&self.root.join("state.lock"), wait)?;
        Ok(Held::new(lock, self.state()?, self.state_file()))
    }

    /// The desktop of this version has reached its core: the version works. Every process of the desktop says so that gets to where it is of
    /// use, also one that only hands over to a window of the same version that is there already. The starter goes back to the version before
    /// when two starts in a row ended without it. If this cannot be written down, it has to be tried again.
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
        // "Installed apps" shows a version, and Coy changes its own. Nothing depends on it.
        #[cfg(windows)]
        let _ = entry::shows(ENTRY, &self.root, version);
        Ok(())
    }

    /// This process of the desktop ends because a window of another version is there, as after an update while Coy is open. Its own version did
    /// not fail, but did not show that it works either: with [`arrived`](Self::arrived) its day would begin before it ever ran.
    pub fn left_to_another(&self) -> io::Result<()> {
        let mut held = self.hold(PATIENCE)?;
        held.state.not_started(std::process::id());
        held.keep()
    }

    /// Nobody knows any more which version is to be started. What is left of a home without its versions is gone after that.
    pub fn forget(&self) -> io::Result<()> {
        ["state.json", "state.json.new", "state.lock", WINDOW].into_iter().try_for_each(|name| match std::fs::remove_file(self.root.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        })
    }

    fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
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
