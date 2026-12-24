//! What changes a home: a version comes, is switched to, and the ones before it go.
use crate::error::writing;
use crate::net::{Wire, text};
use crate::room::Room;
use crate::{Archive, Checker, Error, Home, Proven, Release, Stop, Version, releases, step, unpack, version};
use coy_home::{lock, now, rename, sync_folder, write_whole};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use ureq::http::StatusCode;

/// Somebody else changes the state in a few milliseconds.
const PATIENCE: Duration = Duration::from_secs(10);
/// A virus scanner reads all of a new version before it lets anybody rename it, and the core alone has 266 MB.
const SCANNED: Duration = Duration::from_secs(120);
/// A proof has 11 KB.
pub(crate) const PROOF_AT_MOST: u64 = 4 << 20;
/// An unpacked version is three times as large as its archive, and a little room is left for more.
const UNPACKED: u64 = 4;
/// What the folder of a version is called while it is not whole, and when it is on its way out. No version is called like that.
const NOT_YET: &str = ".new-";
const GONE: &str = ".gone-";
/// Held by the one who changes the home. It is the first file in every home and the last one to go.
const LOCK: &str = "work.lock";

/// How far it is, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Downloading { done: u64, of: u64 },
    Checking { done: u64, of: u64 },
    Unpacking { done: u64, of: u64 },
}

pub(crate) type Rename = fn(&Path, &Path, Duration) -> std::io::Result<()>;

/// The right to change a home, which one program at a time has. Starting Coy and saying that it arrived need no such right.
pub struct Work {
    home: Home,
    pub(crate) checker: Checker,
    pub(crate) wire: Wire,
    pub(crate) room: Room,
    /// A program has one way to give a folder another name. A test can have one that fails.
    pub(crate) rename: Rename,
    _lock: File,
}

impl Work {
    /// `Busy` if somebody else has it, who can take as long as a download takes. This waits half a second and no longer: on Linux a process that
    /// this one is just starting has whatever this one has, until it is the other program.
    pub fn begin(home: &Home) -> Result<Self, Error> {
        fs::create_dir_all(home.root()).map_err(writing(home.root()))?;
        let path = home.root().join(LOCK);
        let lock = lock(&path, Duration::from_millis(500)).map_err(writing(&path))?;
        Ok(Self { home: home.clone(), checker: Checker::new(), wire: Wire::default(), room: Room::default(), rename, _lock: lock })
    }

    /// Whether somebody has begun to work in this folder before. Then it is a home, however far they came. A folder with files in it that is none
    /// belongs to somebody else, and nothing is to be put there.
    pub fn was_in(home: &Home) -> bool {
        home.root().join(LOCK).is_file()
    }

    /// Gets a release, checks it, unpacks it, and has it started from the next start on. What was done before is not done again, so this is also
    /// how to go on after it was stopped or broke off.
    pub fn take(&self, release: &Release, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error> {
        let current = self.home.state().unwrap_or_default().current().filter(|current| self.home.has(current));
        // Another window was faster since the caller asked.
        if current.is_some_and(|current| current >= release.version) {
            return Ok(());
        }
        if self.home.has(&release.version) {
            // It ended between the last two steps. The proof is still there, unless somebody has tidied up.
            let proven = fs::read(self.home.downloads().join(&release.proof.name)).ok().and_then(|proof| self.prove(&proof, &release.version).ok());
            return self.switch_to(&release.version, proven.map(|proven| proven.made), false);
        }
        let archive = self.download(release, stop, seen)?;
        let put_in = self.put_in(archive, stop, seen);
        if put_in == Err(Error::Damaged) {
            self.clear_downloads(&[]);
        }
        put_in
    }

    /// Downloads a release and compares it with its proof. The proof comes first: nothing is downloaded that would not be taken.
    pub fn download(&self, release: &Release, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<Archive, Error> {
        // Nothing says yet that this number is true.
        if release.archive.size > unpack::LARGE {
            log::warn!("{} is said to have {} bytes", release.archive.name, release.archive.size);
            return Err(Error::Unfit);
        }
        let downloads = self.home.downloads();
        fs::create_dir_all(&downloads).map_err(writing(&downloads))?;
        let part = releases::part(&release.archive.name);
        self.clear_downloads(&[&release.proof.name, &part]);
        let agent = self.wire.agent();
        stop.ends(&agent)?;
        // An agent that was shut down says so in many ways, and they all mean that.
        let stopped = |error| if stop.is_asked() { Error::Stopped } else { error };

        let kept = downloads.join(&release.proof.name);
        let proven = match fs::read(&kept).ok().and_then(|proof| self.prove(&proof, &release.version).ok()) {
            Some(proven) => proven,
            None => {
                let size = release.proof.size.min(PROOF_AT_MOST);
                let proof = self.wire.get_whole(&agent, &release.address(&release.proof), size).map_err(stopped)?;
                let proven = self.prove(&proof, &release.version)?;
                write_whole(&kept, &proof).map_err(writing(&kept))?;
                proven
            }
        };
        step("proven");

        let part = downloads.join(part);
        let size = release.archive.size;
        let mut file = File::options().read(true).write(true).create(true).truncate(false).open(&part).map_err(writing(&part))?;
        let fetched = self.fetch(&agent, &release.address(&release.archive), &mut file, &part, size, stop, seen).map_err(stopped);
        let compared = fetched.and_then(|()| {
            step("downloaded");
            Archive::compare(proven, file, stop, &mut |done| seen(Progress::Checking { done, of: size }))
        });
        if compared.as_ref().is_err_and(|error| *error == Error::Damaged) {
            let _ = fs::remove_file(&part);
            // It may be the proof that belongs to another archive of this name, and then no download would ever be right.
            let _ = fs::remove_file(&kept);
        }
        compared
    }

    /// Unpacks an archive that was compared with its proof, and has its version started from the next start on. The installer comes in here,
    /// with the archive that it carries.
    pub fn put_in(&self, archive: Archive, stop: &Stop, seen: &mut dyn FnMut(Progress)) -> Result<(), Error> {
        let (version, made) = (archive.proven().version.clone(), archive.proven().made);
        let (versions, folder) = (self.home.versions(), self.home.version(&version));
        fs::create_dir_all(&versions).map_err(writing(&versions))?;
        // One that somebody took the desktop out of may be there already, and its core may still finish a turn.
        if in_use(&folder) {
            return Err(writing(&folder)(ErrorKind::ResourceBusy.into()));
        }
        // It is the current one, and its program is gone, which a virus scanner does. That can be put right once. If it happens again, it would go
        // on for ever.
        let was_taken_away = !self.home.has(&version) && self.home.state().unwrap_or_default().current().as_ref() == Some(&version);
        let new = versions.join(format!("{NOT_YET}{version}"));
        let ready = versions.join(format!("{NOT_YET}{version}-ready"));
        [&new, &ready].into_iter().try_for_each(|left| remove(left).map_err(writing(left)))?;
        fs::create_dir(&new).map_err(writing(&new))?;
        let unpacked = unpack::unpack(archive, &new, self.room, stop, &mut |done, of| seen(Progress::Unpacking { done, of }));
        let whole = unpacked.and_then(|()| {
            if new.join(crate::PROGRAM).is_file() {
                return Ok(());
            }
            log::warn!("the archive of {version} has no {}", crate::PROGRAM);
            Err(Error::Unfit)
        });
        if let Err(error) = whole {
            let _ = remove(&new);
            return Err(error);
        }
        step("unpacked");
        // The version may be there already, as when Coy is installed again, and may be the only one. So it keeps its name until no scanner holds
        // the new folder any more, and gets it back if that cannot have it all the same.
        (self.rename)(&new, &ready, SCANNED).map_err(writing(&new))?;
        let aside = self.set_aside(&folder)?;
        step("out of the way");
        if let Err(error) = (self.rename)(&ready, &folder, PATIENCE) {
            let _ = aside.map(|aside| (self.rename)(&aside, &folder, PATIENCE));
            return Err(writing(&folder)(error));
        }
        sync_folder(&versions).map_err(writing(&versions))?;
        step("named");
        self.switch_to(&version, Some(made), was_taken_away)
    }

    fn switch_to(&self, version: &Version, made: Option<u64>, for_the_last_time: bool) -> Result<(), Error> {
        self.change(|state| {
            state.switch_to(version, made);
            if for_the_last_time {
                state.not_again(version);
            }
        })?;
        step("switched");
        self.clear_downloads(&[]);
        Ok(())
    }

    /// Has the version before started from the next start on, because the person wants it so, and says which that is. The one that is left does
    /// not come again by itself. `None` if there is no way back any more.
    pub fn go_back(&self) -> Result<Option<Version>, Error> {
        self.change(|state| state.go_back(&self.home))
    }

    /// Takes away what nobody needs: the version before when the current one has worked for a day, those that did not work, and what was left
    /// when something broke off. Nothing goes that a program still runs from, as the core of an older version does until its turn is over.
    ///
    /// Gives back what should be gone and is not. That is no error: the next time tries it again. Once when Coy has arrived and then every few
    /// hours is often enough.
    pub fn tidy(&self) -> Result<Vec<PathBuf>, Error> {
        let mut left = Vec::new();
        let state = self.home.state().map_err(writing(self.home.root()))?;
        let Some(current) = state.current() else { return Ok(left) };
        for version in self.home.all() {
            let is_previous = state.previous().as_ref() == Some(&version);
            // A newer one that has not failed is there because something ended before it was switched to.
            let waits = version > current && !state.failed().contains(&version);
            if version == current || waits || is_previous && !state.proved_itself(now()) {
                continue;
            }
            let folder = self.home.version(&version);
            if in_use(&folder) {
                log::info!("{} is still in use", folder.display());
                left.push(folder);
                continue;
            }
            // In this order, because the starter must not find the name of a version whose folder is half gone.
            if is_previous && !self.change(|state| (state.proved_itself(now())).then(|| state.forget_previous()).is_some())? {
                continue;
            }
            step("forgotten");
            if self.set_aside(&folder).is_err() {
                left.push(folder);
            }
        }
        step("set aside");
        for (path, name) in entries(&self.home.versions()) {
            if !name.starts_with(NOT_YET) && !name.starts_with(GONE) {
                continue;
            }
            let removed = if in_use(&path) { Err(ErrorKind::ResourceBusy.into()) } else { remove(&path) };
            if let Err(error) = removed {
                log::info!("{} cannot be deleted yet: {error}", path.display());
                left.push(path);
            }
        }
        Ok(left)
    }

    /// Takes every version away with all that Coy knew of them. What a person has put there stays, with the folders that it lies in. As long as
    /// something is left of Coy's, the folder stays a home, so that this can be done once more. Nothing goes while a program runs from there.
    pub fn take_away(self) -> Result<(), Error> {
        let is_ours = |name: &str| version(name).is_some() || name.starts_with(NOT_YET) || name.starts_with(GONE);
        let folders: Vec<_> = entries(&self.home.versions()).into_iter().filter(|(_, name)| is_ours(name)).collect();
        if let Some((busy, _)) = folders.iter().find(|(folder, _)| in_use(folder)) {
            return Err(writing(busy)(ErrorKind::ResourceBusy.into()));
        }
        for (folder, name) in folders {
            // Nobody finds a version that is half gone.
            let folder = if version(&name).is_some() { self.set_aside(&folder)?.unwrap_or(folder) } else { folder };
            step("one version is out of the way");
            coy_home::patiently(PATIENCE, || remove(&folder)).map_err(writing(&folder))?;
        }
        self.clear_downloads(&[]);
        // Only if they are empty: the system deletes no others this way.
        let _ = (fs::remove_dir(self.home.versions()), fs::remove_dir(self.home.downloads()));
        step("no version is there");
        self.home.forget().map_err(writing(self.home.root()))?;
        step("the state is gone");
        let lock = self.home.root().join(LOCK);
        drop(self);
        coy_home::patiently(PATIENCE, || remove(&lock)).map_err(writing(&lock))
    }

    fn prove(&self, proof: &[u8], version: &Version) -> Result<Proven, Error> {
        self.checker.check_for(proof, version, self.wire.system)
    }

    fn change<T>(&self, change: impl FnOnce(&mut crate::State) -> T) -> Result<T, Error> {
        let state = self.home.root().join("state.json");
        let mut held = self.home.hold(PATIENCE).map_err(writing(&state))?;
        let changed = change(&mut held.state);
        held.keep().map_err(writing(&state))?;
        Ok(changed)
    }

    /// Gives a folder a name under which nobody looks for it, and says which. That is one step, and deleting is many.
    fn set_aside(&self, folder: &Path) -> Result<Option<PathBuf>, Error> {
        if !folder.exists() {
            return Ok(None);
        }
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let aside = (0..).map(|number| self.home.versions().join(format!("{GONE}{name}-{number}"))).find(|aside| !aside.exists());
        let aside = aside.expect("there is always a next number");
        (self.rename)(folder, &aside, PATIENCE).map_err(writing(folder))?;
        Ok(Some(aside))
    }

    /// Only what Coy put there: a home can lie in a folder of the person's that has `downloads` already. Nothing depends on it, so what cannot
    /// be deleted stays until the next time.
    fn clear_downloads(&self, but: &[&str]) {
        let is_old = |name: &str| releases::is_a_download(name, self.wire.system) && !but.contains(&name);
        for (path, _) in entries(&self.home.downloads()).into_iter().filter(|(_, name)| is_old(name)) {
            if let Err(error) = fs::remove_file(&path) {
                log::info!("{} cannot be deleted yet: {error}", path.display());
            }
        }
    }

    /// Fills `file` up to `size` bytes from `address`, from where it ends now.
    #[allow(clippy::too_many_arguments, reason = "it is the inner part of one call")]
    fn fetch(
        &self,
        agent: &ureq::Agent,
        address: &str,
        file: &mut File,
        path: &Path,
        size: u64,
        stop: &Stop,
        seen: &mut dyn FnMut(Progress),
    ) -> Result<(), Error> {
        let mut done = file.metadata().map_err(writing(path))?.len();
        // It is at the wrong place, but it cannot be the beginning of this archive.
        if done > size {
            file.set_len(0).map_err(writing(path))?;
            done = 0;
        }
        self.room.is_there(path.parent().unwrap_or(path), size - done + size * UNPACKED)?;
        // Each round is one connection. One that brings something is followed by another, however often they break off. But it begins anew only
        // once: a proxy that knows no parts and breaks off each time would bring the same beginning for ever.
        let mut anew = false;
        while done < size {
            let begin = done;
            let range = format!("bytes={begin}-");
            let headers: &[_] = if begin > 0 { &[("range", range.as_str())] } else { &[] };
            // Always from the first address: the one that it leads to is good for half an hour.
            let answer = self.wire.get(agent, address, headers, None)?;
            let whole = match (answer.status(), text(answer.headers(), "content-range").and_then(content_range)) {
                (StatusCode::PARTIAL_CONTENT, Some((from, whole))) if from == begin => Some(whole),
                (StatusCode::OK | StatusCode::RANGE_NOT_SATISFIABLE | StatusCode::PARTIAL_CONTENT, _) if begin > 0 && anew => {
                    log::info!("{address} cannot be gone on with, and breaks off");
                    return Err(Error::Unreachable);
                }
                (StatusCode::OK, _) => {
                    anew |= begin > 0;
                    done = 0;
                    text(answer.headers(), "content-length").and_then(|length| length.parse().ok())
                }
                (StatusCode::RANGE_NOT_SATISFIABLE | StatusCode::PARTIAL_CONTENT, _) if begin > 0 => {
                    file.set_len(0).map_err(writing(path))?;
                    anew = true;
                    done = 0;
                    continue;
                }
                (status, _) => {
                    log::info!("{address}: {status}");
                    return Err(Error::Unreachable);
                }
            };
            if whole.is_some_and(|whole| whole != size) {
                log::warn!("{address} has {whole:?} bytes, and the release says {size}");
                return Err(Error::Damaged);
            }
            file.set_len(done).and_then(|()| file.seek(SeekFrom::Start(done))).map_err(writing(path))?;
            let from = done;
            let read = self.receive(answer.into_body().into_reader(), file, path, &mut done, size, stop, seen);
            // The next round, or the next start of Coy, finds what is here now.
            file.sync_data().map_err(writing(path))?;
            read?;
            if done < size && done - from < self.wire.least {
                log::info!("{address} brought {} bytes and broke off", done - from);
                return Err(Error::Unreachable);
            }
        }
        Ok(())
    }

    /// Writes down what comes, until it ends or breaks off. Which of the two it was, the number of bytes says.
    #[allow(clippy::too_many_arguments, reason = "it is the inner part of one call")]
    fn receive(
        &self,
        mut from: impl Read,
        file: &mut File,
        path: &Path,
        done: &mut u64,
        size: u64,
        stop: &Stop,
        seen: &mut dyn FnMut(Progress),
    ) -> Result<(), Error> {
        let mut buffer = vec![0; 128 * 1024];
        let (mut since, mut then) = (Instant::now(), *done);
        loop {
            stop.check()?;
            let read = match from.read(&mut buffer) {
                Ok(0) => return Ok(()),
                Ok(read) => read as u64,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => {
                    log::info!("the download broke off after {done} bytes: {error}");
                    return Ok(());
                }
            };
            if read > size - *done {
                log::warn!("{} comes longer than the {size} bytes that the release says", path.display());
                return Err(Error::Damaged);
            }
            self.room.is_still_there(path.parent().unwrap_or(path), *done, read, size - *done - read)?;
            file.write_all(&buffer[..read as usize]).map_err(writing(path))?;
            step("in the middle of the download");
            *done += read;
            seen(Progress::Downloading { done: *done, of: size });
            if since.elapsed() >= self.wire.span {
                if *done - then < self.wire.least {
                    log::info!("the download brings {} bytes in {:?}", *done - then, self.wire.span);
                    return Err(Error::Unreachable);
                }
                (since, then) = (Instant::now(), *done);
            }
        }
    }
}

/// `bytes 100-199/200`: where it begins, and how large the whole file is.
pub(crate) fn content_range(value: &str) -> Option<(u64, u64)> {
    let (range, whole) = value.strip_prefix("bytes ")?.split_once('/')?;
    Some((range.split_once('-')?.0.parse().ok()?, whole.parse().ok()?))
}

/// What is in a folder, or nothing if it is not there.
fn entries(folder: &Path) -> Vec<(PathBuf, String)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| (entry.path(), entry.file_name().to_string_lossy().into_owned())).collect()
}

/// Takes away a file or a folder with all that is in it, and is content if it is not there. No link is followed.
fn remove(path: &Path) -> std::io::Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    removed.or_else(|error| if error.kind() == ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

/// Whether a program from this folder runs, of whatever version and started by whomever.
#[cfg(target_os = "linux")]
fn in_use(folder: &Path) -> bool {
    entries(Path::new("/proc")).iter().filter_map(|(_, name)| name.parse().ok()).any(|process| coy_home::runs_in(process, folder))
}

/// Windows lets nobody write to a program or a library while a process has it. That holds for the processes of everybody, also for those that
/// this one may not look at.
#[cfg(not(target_os = "linux"))]
fn in_use(folder: &Path) -> bool {
    entries(folder).into_iter().any(|(path, _)| {
        let is = |kind: &str| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(kind));
        if path.is_dir() { in_use(&path) } else { (is("exe") || is("dll")) && File::options().write(true).open(&path).is_err() }
    })
}
