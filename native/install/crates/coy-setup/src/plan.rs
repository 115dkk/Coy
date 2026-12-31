//! Everything that an installed Coy has besides its versions, as plain data. What installs makes all of it, and what removes takes away the
//! same: there is one list.
use coy_home::{Home, SETUP, STARTER, SignIn, Version};
use std::path::{Path, PathBuf};

/// The id that the desktop gives its windows (`coy-desktop`, main.rs). A shortcut with the same one has its windows and a pinned icon be one.
pub const IDENTITY: &str = "io.github._115dkk.coy.desktop";
/// This program in the home, for removing Coy.
pub const COPY: &str = SETUP;
/// What a key of the registry begins with that is for all accounts. Any other one is below `HKEY_CURRENT_USER`.
pub const COMPUTER: &str = r"HKEY_LOCAL_MACHINE\";
/// Where a person gets Coy by hand.
pub const PAGE: &str = "https://github.com/115dkk/Coy/releases";
/// As the repository names itself. The program is not signed, so Windows shows this name and vouches for nothing.
const PUBLISHER: &str = "115dkk";

/// Where everything goes on this computer, for this person alone or for all accounts. What is for all accounts has nothing of a person's in it, so
/// that the program with an administrator's rights cannot touch any of that.
#[derive(Clone, Debug)]
pub struct Places {
    pub home: Home,
    pub command: crate::CommandPlace,
    /// The person's part of the Start menu, or of the list of programs on Linux, or the one that everybody sees.
    pub menu: PathBuf,
    /// Where a shortcut on the desktop would lie. Linux has none.
    pub desktop: Option<PathBuf>,
    /// The entry under "Installed apps". For all accounts it begins with [`COMPUTER`].
    pub entry: Option<String>,
    /// What the desktop writes down so that Windows shows its notifications by name, in the same place.
    pub notifications: Option<String>,
    /// What else Coy may have put on this computer while it ran.
    pub leftovers: Vec<PathBuf>,
    /// What starts Coy when the person signs in, if they have switched that on.
    pub sign_in: Option<SignIn>,
    /// The person's own part of a Coy that all accounts share (coy-home).
    pub part: Option<PathBuf>,
    /// Conversations, settings, and what was made in tasks that work in no project.
    pub data: Option<PathBuf>,
    /// The person's own folder. Coy starts there: it takes any other for the project that the person wants to work in. A shortcut for all accounts
    /// has a variable in its place, which Windows fills in for whoever uses it.
    pub person: PathBuf,
}

/// A file in the home.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    pub holds: Holds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    Starter,
    Terminal,
    /// This program.
    Setup,
    /// The licences of this program and of what it is made of. The versions have their own.
    Licenses,
    /// Coy's icon. On Windows the starter has it.
    Icon,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub path: PathBuf,
    /// The starter.
    pub leads_to: PathBuf,
    pub icon: PathBuf,
    pub starts_in: PathBuf,
}

/// The entry under "Installed apps".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub values: Vec<(&'static str, Value)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(u32),
}

impl Places {
    pub fn starter(&self) -> PathBuf {
        self.home.root().join(STARTER)
    }

    pub fn terminal(&self) -> PathBuf {
        self.home.root().join("bin").join(coy_home::TERMINAL)
    }

    pub(crate) fn has_bin(&self) -> bool {
        self.home.root().join("bin").symlink_metadata().is_ok_and(|bin| bin.is_dir())
    }

    /// The program that takes Coy away.
    pub fn copy(&self) -> PathBuf {
        self.home.root().join(COPY)
    }

    pub fn files(&self) -> Vec<File> {
        let file = |path, holds| File { path, holds };
        let mut files =
            vec![file(self.starter(), Holds::Starter), file(self.copy(), Holds::Setup), file(self.home.root().join("setup-licenses.txt"), Holds::Licenses)];
        if self.icon() != self.starter() {
            files.push(file(self.icon(), Holds::Icon));
        }
        files.push(file(self.terminal(), Holds::Terminal));
        files
    }

    fn icon(&self) -> PathBuf {
        if cfg!(windows) { self.starter() } else { self.home.root().join("coy.svg") }
    }

    /// The one in the menu, and after it the one on the desktop.
    pub fn shortcuts(&self) -> Vec<Shortcut> {
        // The name of such a file on Linux is the id of the program's windows.
        let name = if cfg!(windows) { "Coy.lnk".to_owned() } else { format!("{IDENTITY}.desktop") };
        let shortcut = |folder: &Path| Shortcut { path: folder.join(&name), leads_to: self.starter(), icon: self.icon(), starts_in: self.person.clone() };
        [Some(&self.menu), self.desktop.as_ref()].into_iter().flatten().map(|folder| shortcut(folder)).collect()
    }

    /// `size` is in bytes, and `day` is today as `20261224`.
    pub fn entry(&self, version: &Version, size: u64, day: Option<String>) -> Option<Entry> {
        let text = |path: PathBuf| path.display().to_string();
        let copy = text(self.copy());
        let whose = if self.home.is_shared() { " --all-accounts" } else { "" };
        let mut values = vec![
            ("DisplayName", Value::Text("Coy".into())),
            // Coy changes its version by itself, and puts this right when it has (coy-home).
            ("DisplayVersion", Value::Text(version.to_string())),
            ("Publisher", Value::Text(PUBLISHER.into())),
            ("DisplayIcon", Value::Text(text(self.icon()))),
            ("InstallLocation", Value::Text(text(self.home.root().to_owned()))),
            ("URLInfoAbout", Value::Text("https://github.com/115dkk/Coy".into())),
            ("UninstallString", Value::Text(format!("\"{copy}\" --uninstall{whose}"))),
            ("QuietUninstallString", Value::Text(format!("\"{copy}\" --uninstall{whose} --quiet"))),
            // In kilobytes.
            ("EstimatedSize", Value::Number(u32::try_from(size / 1024).unwrap_or(u32::MAX))),
            ("NoModify", Value::Number(1)),
            ("NoRepair", Value::Number(1)),
        ];
        values.extend(day.map(|day| ("InstallDate", Value::Text(day))));
        Some(Entry { key: self.entry.clone()?, values })
    }
}

/// The folder with a person's conversations, settings and files of tasks without a project, if it is one: Coy keeps its data in `data` there. It may be named by a variable, and
/// whatever that says, a folder that the person's own lies in is never offered for deleting.
pub(crate) fn is_data(folder: PathBuf, person: &Path) -> Option<PathBuf> {
    let real = folder.canonicalize().ok()?;
    let person = person.canonicalize().unwrap_or_else(|_| person.to_owned());
    let is_a_link = std::fs::symlink_metadata(&folder).ok()?.is_symlink();
    (folder.is_absolute() && !is_a_link && !person.starts_with(&real) && folder.join("data").is_dir()).then_some(folder)
}
