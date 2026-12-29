//! The fence around the engine's process (docs/adr/0029). A page that takes the engine over has the rights of its process, so the process gives
//! up every right that showing pages does not need, before it shows one: [`enter`]. Whether it worked is not taken on trust. The process then
//! tries each thing that it must not be able to do: [`Fenced::proven`].
//!
//! - **Linux**: the process closes itself in, with Landlock (which files) and a filter for system calls (everything else). `linux/`.
//! - **Windows**: a process keeps the rights that it was started with, so the program is started once more with fewer. `windows/`.
//! - Any other system has no fence, and [`enter`] says so.
//!
//! What every engine needs (the system's libraries, fonts, certificates and the name server's address) this crate knows. What is this one's
//! alone comes in [`Grounds`].
mod bait;
#[cfg(target_os = "linux")]
#[path = "linux/fonts.rs"]
pub mod fonts;
#[cfg_attr(target_os = "linux", path = "linux/mod.rs")]
#[cfg_attr(windows, path = "windows/mod.rs")]
#[cfg_attr(not(any(target_os = "linux", windows)), path = "elsewhere.rs")]
mod system;
// Of Windows, but nothing in it needs Windows.
#[cfg(all(test, not(windows)))]
#[path = "windows/entries.rs"]
mod entries;

use std::fmt;
use std::path::PathBuf;

pub use bait::{Bait, Try};

/// Which engine a process belongs to (docs/adr/0030 and 0040). They run side by side for the same person, but a page in one must not reach another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// The one for pages of this computer.
    #[default]
    Here,
    Web,
    Gecko,
    Agent,
    AgentGecko,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::Here, Self::Web, Self::Gecko, Self::Agent, Self::AgentGecko];

    pub fn folder(self) -> &'static str {
        match self {
            Self::Here => "",
            Self::Web => "web",
            Self::Gecko => "gecko",
            Self::Agent => "agent",
            Self::AgentGecko => "agent-gecko",
        }
    }

    fn root(self, profile: &std::path::Path) -> Option<&std::path::Path> {
        let parent = profile.parent()?;
        // A trial may run outside the core's tree. Never change unrelated folders there.
        if self == Self::Here {
            Some(parent)
        } else if parent.ends_with(self.folder()) {
            parent.parent()
        } else {
            None
        }
    }

    pub fn siblings(self, profile: &std::path::Path) -> Vec<PathBuf> {
        let Some(root) = self.root(profile) else { return vec![] };
        Self::ALL
            .into_iter()
            .filter(|&other| other != self)
            .flat_map(|other| {
                let base = root.join(other.folder());
                ["profile", "frames", "picked"].map(|name| base.join(name))
            })
            .collect()
    }
}

/// Windows junctions can point elsewhere without being symbolic links.
pub fn linked(folder: &std::path::Path) -> std::io::Result<bool> {
    let about = std::fs::symlink_metadata(folder)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        Ok(about.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    Ok(about.is_symlink())
}

/// The folders that this engine may reach beside what every engine needs. Each has to exist.
#[derive(Clone, Debug, Default)]
pub struct Grounds {
    /// On Windows the engines share the person's session, so the folders of each deny the others by name.
    /// On Linux a process has the folders that it names here and no others.
    pub kind: Kind,
    /// It reads what is in them.
    pub read: Vec<PathBuf>,
    /// It does there what it likes. The folder that holds the first of them is where a file lies that it must not be able to read
    /// ([`Bait`]), so that folder is not to be in any of the three lists.
    pub write: Vec<PathBuf>,
    /// It makes files there that another program has in its memory too. It may do what it likes but make one shorter: whoever has the file in its
    /// memory is ended by the system when it reads a part that is gone.
    pub share: Vec<PathBuf>,
    /// The folders of the other engines. Windows adds missing denials before launch. The process tries every folder.
    pub others: Vec<PathBuf>,
}

/// The process has no more rights than it needs. There is no way back, so nothing happens when this is dropped.
#[derive(Debug)]
pub struct Fenced {
    how: String,
    bait: Bait,
}

impl Fenced {
    /// Tries each thing that this process must not be able to do, and says which it could do. One is too many: whoever asks takes the process
    /// for one without a fence then.
    pub fn proven(&self) -> Vec<Try> {
        self.bait.tries()
    }
}

/// What the fence is made of, for a log.
impl fmt::Display for Fenced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.how)
    }
}

/// There is no fence, or not all of one, for this reason in words for a log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfenced(pub String);

impl fmt::Display for Unfenced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unfenced {}

/// Goes behind the fence. To be called while the process has one thread, and before it opens anything: what is open stays open, so the fence
/// closes all but the standard streams.
///
/// On Windows the process that the core has started does not come back from this if all goes well. It starts the program once more, behind the fence,
/// with the same arguments and in the system's folder, and ends with it. In that second process the call returns. If the second one does not get as
/// far, it is ended, and the first one comes back without a fence.
pub fn enter(grounds: &Grounds) -> Result<Fenced, Unfenced> {
    enter_after(grounds, &[])
}

/// [`enter`] for a program that has read something from its standard input before, and all that it gets: on Windows the second process finds that
/// there again, and then the end.
pub fn enter_after(grounds: &Grounds, read: &[u8]) -> Result<Fenced, Unfenced> {
    let unfit = |path: &&PathBuf| !path.is_absolute() || !path.is_dir();
    if let Some(path) = grounds.read.iter().chain(&grounds.write).chain(&grounds.share).find(unfit) {
        return Err(Unfenced(format!("{} is no folder that there is", path.display())));
    }
    system::prepare()?;
    let bait = Bait::laid(grounds).map_err(|error| Unfenced(format!("there is nothing to try the fence with: {error}")))?;
    system::enter(grounds, &bait, read).map(|how| Fenced { how, bait })
}

/// [`enter`] for a process that becomes `program` next. That one can be started behind this fence, again and again, and no other can.
#[cfg(all(target_os = "linux", feature = "around"))]
pub fn enter_around(grounds: &Grounds, program: &std::path::Path) -> Result<(), Unfenced> {
    system::prepare()?;
    system::enter_around(grounds, program).map(drop)
}

/// `program` behind the fence, or behind a part of it, until it ends: gives the code that it ends with. It may start others.
#[cfg(all(windows, feature = "around"))]
pub use system::{How, around, held};

#[cfg(windows)]
pub use system::child::{Child, start_child};
/// Gecko starts processes of its own. The one on Linux enters just before it becomes the program.
#[cfg(target_os = "linux")]
pub use system::enter_child;
