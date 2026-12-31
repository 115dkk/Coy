//! Installing: the version first, by the same way as an update (coy-release), and then what makes it a program of this computer. Every step
//! leaves something that the next run goes on from, so installing once more is also how to repair.
use crate::plan::{File, Holds};
use crate::{Failure, Setup, step};
use coy_home::{Version, patiently, sync_folder};
use coy_release::{Error, GitHub, Home, Progress, Release, Stop, Work};
use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::Path;
use std::time::{Duration, Instant};

/// The setup that a person has just closed may still be on its way out.
const ON_ITS_WAY_OUT: Duration = Duration::from_secs(5);
/// A virus scanner reads a new program before it lets go of it.
const SCANNED: Duration = Duration::from_secs(30);
/// What an icon on the menu needs on Linux.
const ICON: &[u8] = include_bytes!("../../../icon/coy.svg");
const LICENSES: &str = concat!(
    include_str!("../../../../../LICENSE"),
    "\n\n",
    include_str!("../../../../../LICENSES/rust-crates-install-NOTICE.txt"),
    "\n\nMIT.txt\n=======\n\n",
    include_str!("../../../../../LICENSES/MIT.txt"),
    "\n\nApache-2.0.txt\n==============\n\n",
    include_str!("../../../../../LICENSES/Apache-2.0.txt"),
);

/// What goes on now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Asking,
    Bringing(Progress),
    /// The version is in. From here on it takes a moment, and nothing is left to stop.
    Finishing,
    Closing,
    Deleting,
    /// The system asks for an administrator's rights, and then a second program does the work.
    InAnotherWindow,
}

/// What the folder for Coy holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// Coy was not installed to the end, or not removed to the end, or a part of it is gone.
    Unfinished,
    There(Version),
    /// Files that are not Coy's. Nothing is to be put beside them: what is called like an older version there would be tidied away one day.
    SomebodyElses,
}

/// Where versions come from: GitHub, and in a test a folder.
pub trait Source: Send + Sync {
    /// The newest version for somebody who has `from`, or that one itself.
    fn find(&self, from: &Version, failed: &[Version]) -> Result<Option<Release>, Error>;
    /// Puts it in, if it is not there.
    fn take(&self, work: &Work, home: &Home, release: &Release, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error>;
    /// Puts it in also if it is there. `free` has the programs closed that run from its folder.
    fn take_again(&self, work: &Work, home: &Home, release: &Release, free: Free, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Failure>;
    /// Puts in what lies in a folder, if that is newer than what is there.
    fn take_from(&self, work: &Work, folder: &Path, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<Option<Version>, Error> {
        work.take_from(folder, stop, seen)
    }
}

pub type Free<'a> = &'a mut dyn FnMut() -> Result<(), Failure>;

pub struct FromGitHub;

impl Source for FromGitHub {
    fn find(&self, from: &Version, failed: &[Version]) -> Result<Option<Release>, Error> {
        GitHub::new().to_install(from, failed)
    }

    fn take(&self, work: &Work, _: &Home, release: &Release, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error> {
        work.take(release, stop, seen)
    }

    fn take_again(&self, work: &Work, _: &Home, release: &Release, free: Free, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Failure> {
        let archive = work.download(release, stop, seen)?;
        free()?;
        Ok(work.put_in(archive, stop, seen)?)
    }
}

impl Setup {
    pub fn found(&self) -> Found {
        let home = &self.places.home;
        if !Work::was_in(home) {
            // What is left when a crash comes at the very end of removing is this program itself.
            let is_ours = |name: &std::ffi::OsStr| {
                let is = |file: &File| {
                    file.path.parent() == Some(home.root()) && (file.path.file_name() == Some(name) || beside(&file.path).file_name() == Some(name))
                };
                #[cfg(any(windows, test))]
                if crate::port::ours(name) {
                    return true;
                }
                self.places.files().iter().any(is)
            };
            // A file has the name of the folder.
            if home.root().is_file() {
                return Found::SomebodyElses;
            }
            // If there is a folder and it cannot be read, the first step says so.
            let mut entries = fs::read_dir(home.root()).into_iter().flatten();
            let all_ours = entries.all(|entry| entry.is_ok_and(|entry| is_ours(&entry.file_name())));
            return if all_ours { Found::Nothing } else { Found::SomebodyElses };
        }
        let current = home.state().unwrap_or_default().current().filter(|current| home.has(current));
        // Older installations had no terminal starter.
        let whole = self.places.files().iter().all(required_file_is_there) && self.places.entry.as_ref().is_none_or(|key| self.system.has_key(key));
        current.filter(|_| whole).map_or(Found::Unfinished, Found::There)
    }

    /// Whether this is about the Coy that all accounts share.
    pub(crate) fn is_for_all(&self) -> bool {
        self.places.home.is_shared()
    }

    /// Brings the newest version and makes the rest. If it is there already, only the rest is made. `on_desktop` is whether there is to be a
    /// shortcut on the desktop; without a word on it, one that is there is made anew.
    pub fn install(&self, on_desktop: Option<bool>, stop: &Stop, seen: &mut dyn FnMut(Step)) -> Result<Version, Failure> {
        self.bring(on_desktop, true, seen, &mut |work, seen| {
            seen(Step::Asking);
            let release = self.find(stop)?;
            Ok(self.source.take(work, &self.places.home, &release, stop, &mut |progress| seen(Step::Bringing(progress)))?)
        })
    }

    /// The same, and the version comes anew also if it is there. `end_work` is whether Coy's running tasks may be stopped for that.
    pub fn repair(&self, end_work: bool, stop: &Stop, seen: &mut dyn FnMut(Step)) -> Result<Version, Failure> {
        self.bring(None, false, seen, &mut |work, seen| {
            seen(Step::Asking);
            let release = self.find(stop)?;
            let folder = self.places.home.version(&release.version);
            let is_there = folder.exists();
            // Before the download, too: nobody waits for that to hear of this.
            self.nobody_else_runs(&folder)?;
            let mut free = || if is_there { self.nobody_else_runs(&folder).and_then(|()| self.close(end_work)) } else { Ok(()) };
            self.source.take_again(work, &self.places.home, &release, &mut free, stop, &mut |progress| seen(Step::Bringing(progress)))
        })
    }

    /// Puts in what a person's Coy has downloaded into `folder`, for all accounts. If nothing there is newer than what is there, that is done
    /// already: another account was faster.
    pub fn take(&self, folder: &Path, stop: &Stop, seen: &mut dyn FnMut(Step)) -> Result<Version, Failure> {
        self.bring(None, false, seen, &mut |work, seen| {
            let taken = self.source.take_from(work, folder, stop, &mut |progress| seen(Step::Bringing(progress)))?;
            let is_there = self.places.home.state().unwrap_or_default().current().is_some();
            if taken.is_some() || is_there { Ok(()) } else { Err(Failure::NoVersion) }
        })
    }

    #[allow(clippy::type_complexity, reason = "it is the one part in which the three above differ")]
    fn bring(
        &self,
        on_desktop: Option<bool>,
        installing: bool,
        seen: &mut dyn FnMut(Step),
        take: &mut dyn FnMut(&Work, &mut dyn FnMut(Step)) -> Result<(), Failure>,
    ) -> Result<Version, Failure> {
        let home = &self.places.home;
        if self.starter.is_empty() || self.terminal.is_empty() {
            return Err(Failure::NoStarter);
        }
        self.may_change()?;
        if self.found() == Found::SomebodyElses {
            return Err(Failure::NotOurs(home.root().to_owned()));
        }
        if self.is_for_all() {
            self.system.keep_for_the_administrator(home).map_err(|error| match error.kind() {
                ErrorKind::InvalidData => {
                    log::warn!("{}: {error}", home.root().display());
                    Failure::NotOurs(home.root().to_owned())
                }
                _ => writing(home.root())(error),
            })?;
        }
        let work = self.begin()?;
        let first = installing && !self.places.starter().is_file() && home.state().is_ok_and(|state| state.current().is_none());
        take(&work, seen).map_err(|failure| self.who_runs(failure)).inspect_err(|_| {
            // Nothing is left of an attempt but what was downloaded.
            let _ = fs::remove_dir(home.versions());
        })?;
        // It may be another version than the one that was found: the person had a newer one than there is now.
        let version = home.state().unwrap_or_default().current().ok_or(Failure::NoVersion)?;
        seen(Step::Finishing);
        step("the version is in");
        self.make(&version, on_desktop, first)?;
        // In a home for one account Coy does this itself, a day after.
        if self.is_for_all() {
            match work.tidy() {
                Ok(left) => left.iter().for_each(|left| log::info!("{} stays until the next time", left.display())),
                Err(error) => log::warn!("nothing was tidied up: {error}"),
            }
        }
        Ok(version)
    }

    /// What all accounts share is changed with an administrator's rights or not at all.
    pub(crate) fn may_change(&self) -> Result<(), Failure> {
        if self.is_for_all() && !self.system.is_administrator() { Err(Failure::NoRights) } else { Ok(()) }
    }

    fn find(&self, stop: &Stop) -> Result<Release, Failure> {
        let state = self.places.home.state().unwrap_or_default();
        let current = state.current().filter(|current| self.places.home.has(current));
        // This setup can be older than what is there.
        let from = current.into_iter().chain([self.version.clone()]).max().expect("there is one at least");
        let found = self.source.find(&from, &state.failed());
        if stop.is_asked() {
            return Err(Error::Stopped.into());
        }
        found?.ok_or(Failure::NoVersion)
    }

    /// The right to change the home. Somebody who closes the setup and starts it again at once does not hear of another one.
    pub(crate) fn begin(&self) -> Result<Work, Failure> {
        let until = Instant::now() + ON_ITS_WAY_OUT;
        loop {
            match Work::begin(&self.places.home) {
                Err(Error::Busy) if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
                begun => return Ok(begun?),
            }
        }
    }

    fn make(&self, version: &Version, on_desktop: Option<bool>, first: bool) -> Result<(), Failure> {
        let home = &self.places.home;
        #[cfg(any(windows, test))]
        if self.is_for_all() {
            crate::port::install(home, version).map_err(writing(&home.root().join(coy_home::PORT)))?;
        }
        let files = self.places.files();
        let there = home.state().unwrap_or_default().setup();
        // An old setup from the downloads folder leaves what a newer one has put there.
        let is_newer = there.is_none_or(|there| there <= self.version) || !files.iter().all(required_file_is_there);
        for file in &files {
            let needed = match file.holds {
                Holds::Terminal => !file.path.is_file(),
                Holds::Setup => self.is_for_all(),
                _ => false,
            };
            if is_newer || needed {
                match self.write(file, version) {
                    Err(error) if file.holds == Holds::Terminal => log::warn!("{}: {error}", file.path.display()),
                    Ok(()) if first && file.holds == Holds::Terminal => self.enable_command(),
                    written => written.map_err(writing(&file.path))?,
                }
                step("a file is there");
            }
        }
        if is_newer {
            let mut held = home.hold(Duration::from_secs(10)).map_err(writing(home.root()))?;
            held.state.set_setup(&self.version);
            held.keep().map_err(writing(home.root()))?;
        }
        step("the files are there");
        // Before the shortcuts: from here on it can be removed.
        if let Some(entry) = self.places.entry(version, size(&home.version(version)), self.system.today()) {
            self.system.write_entry(&entry).map_err(writing(Path::new(&entry.key)))?;
        }
        step("the entry is there");
        for (index, shortcut) in self.places.shortcuts().iter().enumerate() {
            if index > 0 && !on_desktop.unwrap_or_else(|| shortcut.path.is_file()) {
                continue;
            }
            match self.system.make_shortcut(shortcut) {
                // Internet cafés and companies let nobody change the desktop. Coy is installed all the same, and is in the menu.
                Err(error) if index > 0 => log::warn!("{}: {error}", shortcut.path.display()),
                made => made.map_err(writing(&shortcut.path))?,
            }
            step("a shortcut is there");
        }
        Ok(())
    }

    pub(crate) fn write(&self, file: &File, version: &Version) -> io::Result<()> {
        let own;
        let bytes = match file.holds {
            Holds::Terminal => {
                let bin = file.path.parent().ok_or(ErrorKind::InvalidInput)?;
                // Never follow a bin link into somebody else's folder.
                fs::create_dir_all(bin)?;
                if !self.places.has_bin() || file.path.is_symlink() || beside(&file.path).is_symlink() {
                    return Err(ErrorKind::InvalidInput.into());
                }
                &self.terminal[..]
            }
            Holds::Starter => &self.starter[..],
            Holds::Licenses => LICENSES.as_bytes(),
            Holds::Icon => ICON,
            // It is read and written, not copied by the system: that would take the mark along that Windows gives to what comes from the
            // Internet, and it would warn of this program each time.
            //
            // For all accounts it is the one that the version has brought along, whose proof was looked at. This program lies in a folder of a
            // person's, who could put another file in its place by now, and that one would get an administrator's rights the next time.
            Holds::Setup => {
                own = if self.is_for_all() { fs::read(self.places.home.setup(version))? } else { fs::read(&self.program)? };
                &own
            }
        };
        if fs::read(&file.path).is_ok_and(|there| there == bytes) {
            return Ok(());
        }
        let replaced = replace(&file.path, bytes, matches!(file.holds, Holds::Starter | Holds::Setup | Holds::Terminal));
        // Somebody has the older program for removing open, which does as well.
        if replaced.is_err() && file.holds == Holds::Setup && file.path.is_file() {
            let _ = fs::remove_file(beside(&file.path));
            return Ok(());
        }
        replaced
    }
}

fn required_file_is_there(file: &File) -> bool {
    file.holds == Holds::Terminal || file.path.is_file()
}

/// The file is there whole or as it was before. Windows replaces no program that runs, and the starter runs for a moment only.
fn replace(path: &Path, bytes: &[u8], runs: bool) -> io::Result<()> {
    let new = beside(path);
    let mut options = fs::File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if runs { 0o755 } else { 0o644 });
    #[cfg(not(unix))]
    let _ = runs;
    let mut file = patiently(SCANNED, || options.open(&new))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    step("a file lies beside its place");
    coy_home::rename(&new, path, SCANNED)?;
    path.parent().map_or(Ok(()), sync_folder)
}

/// Where a file lies until it is whole.
pub(crate) fn beside(path: &Path) -> std::path::PathBuf {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".new");
    beside.into()
}

fn size(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.metadata().map_or(0, |found| if found.is_dir() { size(&entry.path()) } else { found.len() })).sum()
}

pub(crate) fn writing(path: &Path) -> impl FnOnce(io::Error) -> Failure {
    move |error| {
        log::warn!("{}: {error}", path.display());
        match error.kind() {
            ErrorKind::WouldBlock => Error::Busy.into(),
            why => Failure::Getting(Error::NotWritable { path: path.to_owned(), why }),
        }
    }
}
