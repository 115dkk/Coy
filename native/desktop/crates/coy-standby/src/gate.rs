//! What a start becomes: the one Coy of its core, or nothing at all, because another one has taken over.
//!
//! A start that hands over says nothing about its version (docs/adr/0028): it neither worked nor failed. That is written down as soon as somebody
//! else is heard, since a start that waits can be ended by anybody, as by the end of the session. If the other one then ends in place of taking
//! over, the starter decides anew: by now it may have to start another version, or the one before, because this one has failed twice.
use std::fs::File;
use std::io::{self, BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

use coy_home::Home;

use crate::door::{Door, Hears, Visit};
use crate::place::{Call, Line, Listener, Place, process_of};
use crate::process::{become_program, end_other, programs, to_the_front};
use crate::words::{Given, Word};

const LOCK: &str = "desktop.lock";
const SILENT_LOCK: &str = "desktop.silent.lock";

/// So often a start looks again while nobody can be reached yet. That is over in a moment, as a rule.
const AGAIN: Duration = Duration::from_millis(20);
/// A virus scanner may have the lock's file for a moment.
const A_MOMENT: Duration = Duration::from_secs(1);
/// Whoever does not end by themselves when they are stuck has this much longer.
const LONGER: Duration = Duration::from_secs(60);
/// So long one may take to be gone that was ended.
const TO_BE_GONE: Duration = Duration::from_secs(5);

/// What a start has become.
pub enum Entered {
    /// The one Coy of this core, for as long as it has the door.
    First(Door),
    /// Another one has taken over, and this program is not needed any more.
    HandedOver,
    /// Another one is there and does not answer.
    Silent(Silent),
    /// Somebody has the lock and cannot be reached, for longer than any start may take.
    Unreachable,
}

/// The way in, for one start.
#[derive(Clone, Debug)]
pub struct Gate {
    folder: PathBuf,
    home: Option<Home>,
    /// A start that gets no further than this ends by itself.
    pub stuck_after: Duration,
    /// So long one that is up may take to answer. A window that stands still for this long is no longer busy for a moment.
    pub answers_within: Duration,
    knows_no_locks: bool,
}

impl Gate {
    /// `folder` is where the core says how it is reached, and `home` where this Coy lies, if it is an installed one.
    pub fn of(folder: impl Into<PathBuf>, home: Option<Home>) -> Self {
        let (stuck_after, answers_within) = (Duration::from_secs(180), Duration::from_secs(10));
        Self { folder: folder.into(), home, stuck_after, answers_within, knows_no_locks: false }
    }

    /// As in a folder whose file system knows no locks, for a trial.
    pub fn without_locks(self) -> Self {
        Self { knows_no_locks: true, ..self }
    }

    /// Comes back when it is known what this start has become. `hears` gets every later start, on a thread of its own.
    pub fn enter(&self, given: &Given, hears: impl Fn(Visit) + Send + Sync + 'static) -> Entered {
        let hears: Hears = Arc::new(hears);
        if let Err(error) = make_private(&self.folder) {
            log::info!("standby: {}: {error}", self.folder.display());
        }
        let place = Place::of(&self.folder);
        let mut notes = Notes { home: self.home.as_ref(), written: false };
        let mut starts_over = self.home.as_ref().is_some_and(|home| !programs(home).is_empty());
        let (mut waited, mut patience) = (false, self.longest());
        loop {
            let lock = self.lock(LOCK);
            let mine = match place.call() {
                // Whoever answers is there, whoever has the lock.
                Call::Answered(line) => {
                    waited = true;
                    match self.talk(line, given, &mut notes) {
                        Talk::Taken => return Entered::HandedOver,
                        Talk::Silent(line) => return self.silent(line),
                        Talk::Gone => {
                            patience = self.longest();
                            None
                        }
                    }
                }
                Call::Busy => None,
                Call::Nobody => take(&place, lock),
            };
            match mine {
                Some((lock, listener)) if waited && starts_over => {
                    drop((lock, listener));
                    notes.says_nothing();
                    let error = self.start_over(given);
                    log::warn!("standby: Coy could not be started anew, so this one goes on: {error}");
                    starts_over = false;
                }
                Some((lock, listener)) => {
                    let door = Door::new(lock, listener, hears);
                    door.ends_when_stuck(self.stuck_after);
                    return Entered::First(door);
                }
                None if patience.is_zero() => {
                    notes.says_nothing();
                    return Entered::Unreachable;
                }
                None => {
                    waited = true;
                    std::thread::sleep(AGAIN);
                    patience = patience.saturating_sub(AGAIN);
                }
            }
        }
    }

    /// This process becomes what the person would get if they started Coy now. Comes back only if that cannot be done.
    pub fn start_over(&self, given: &Given) -> io::Error {
        let programs = match &self.home {
            Some(home) => programs(home),
            None => std::env::current_exe().into_iter().collect(),
        };
        let mut error = ErrorKind::NotFound.into();
        for program in programs {
            error = become_program(&program, &given.arguments);
        }
        error
    }

    /// Longer than a start can take that ends by itself.
    fn longest(&self) -> Duration {
        self.stuck_after + LONGER
    }

    /// `None` if somebody else has it, and an error where there are no locks.
    fn lock(&self, name: &str) -> io::Result<Option<File>> {
        if self.knows_no_locks {
            return Err(ErrorKind::Unsupported.into());
        }
        match coy_home::patiently(A_MOMENT, || coy_home::lock(&self.folder.join(name), Duration::ZERO)) {
            Ok(lock) => Ok(Some(lock)),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Hands over, and waits until the other one has taken it or is gone.
    fn talk(&self, mut line: Line, given: &Given, notes: &mut Notes) -> Talk {
        let process = process_of(&line);
        // Before the other one hears of it: it comes to the front as soon as it does.
        process.into_iter().for_each(to_the_front);
        if given.say(&mut line).is_err() {
            return Talk::Gone;
        }
        let (hears, words) = channel();
        let listens = move || {
            let mut line = BufReader::new(line);
            while let Some(word) = Word::hear(&mut line) {
                if hears.send(word).is_err() {
                    break;
                }
            }
        };
        if let Err(error) = std::thread::Builder::new().name("coy-hears".into()).spawn(listens) {
            log::warn!("standby: the Coy that runs is not heard: {error}");
        }
        notes.says_nothing();
        let mut patience = self.answers_within;
        loop {
            match wait(&words, patience) {
                Ok(Word::Taken) => return Talk::Taken,
                Ok(Word::Starting) => patience = self.longest(),
                // From here on it has what it needs to answer, or to be gone.
                Ok(Word::Open | Word::Ending) => patience = self.answers_within,
                Err(RecvTimeoutError::Disconnected) => return Talk::Gone,
                Err(RecvTimeoutError::Timeout) => return Talk::Silent(Silent { words, process, _alone: None }),
            }
        }
    }

    /// Ten starts that get no answer are not ten questions. The first one asks, and the others are not needed.
    fn silent(&self, silent: Silent) -> Entered {
        match self.lock(SILENT_LOCK) {
            Ok(None) => Entered::HandedOver,
            alone => Entered::Silent(Silent { _alone: alone.ok().flatten(), ..silent }),
        }
    }
}

enum Talk {
    Taken,
    /// The other one has ended, or is about to.
    Gone,
    Silent(Silent),
}

/// Opens the door if nobody else can have it. `None` means that somebody does.
fn take(place: &Place, lock: io::Result<Option<File>>) -> Option<(Option<File>, Option<Listener>)> {
    match lock {
        Ok(None) => None,
        Ok(lock) => {
            let listener = place.open().inspect_err(|error| log::warn!("standby: later starts cannot reach this Coy: {error}"));
            Some((lock, listener.ok()))
        }
        Err(no_locks) => match place.open_as_the_lock() {
            Ok(listener) => Some((None, Some(listener))),
            Err(error) if error.kind() == ErrorKind::AddrInUse => None,
            // Nothing on this computer says who is there. Coy has to start all the same.
            Err(error) => {
                log::warn!("standby: nothing keeps a second Coy away: {no_locks}, and {error}");
                Some((None, None))
            }
        },
    }
}

/// What this start says about its version, once.
struct Notes<'a> {
    home: Option<&'a Home>,
    written: bool,
}

impl Notes<'_> {
    fn says_nothing(&mut self) {
        let Some(home) = self.home.filter(|_| !std::mem::replace(&mut self.written, true)) else { return };
        // If that cannot be written down, this counts as a start that failed.
        if let Err(error) = home.left_to_another() {
            log::warn!("standby: how this start went is not written down: {error}");
        }
    }
}

/// A Coy that is there and does not answer. As long as this is there, no other start asks the person about it.
pub struct Silent {
    words: Receiver<Word>,
    process: Option<u32>,
    _alone: Option<File>,
}

/// What has become of a Coy that did not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Silent,
    /// It was busy for longer than usual, and has taken over now.
    Taken,
    /// It has ended, and Coy can be started over.
    Gone,
}

impl Silent {
    pub fn look(&self) -> Look {
        loop {
            match self.words.try_recv() {
                Ok(Word::Taken) => return Look::Taken,
                Ok(_) => {}
                Err(TryRecvError::Empty) => return Look::Silent,
                Err(TryRecvError::Disconnected) => return Look::Gone,
            }
        }
    }

    /// Ends the other one, and comes back when it is gone. What it was typing at is lost, and its core goes on.
    pub fn end(&self) -> io::Result<()> {
        // As long as the line is there, the number means the same process.
        if self.look() != Look::Gone {
            end_other(self.process.ok_or(ErrorKind::NotFound)?)?;
        }
        loop {
            match wait(&self.words, TO_BE_GONE) {
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => return Err(ErrorKind::TimedOut.into()),
            }
        }
    }
}

/// The next word, if it comes in this time. Counted and not compared with a clock, which may go on while the computer sleeps.
fn wait(words: &Receiver<Word>, mut patience: Duration) -> Result<Word, RecvTimeoutError> {
    loop {
        let step = patience.min(Duration::from_secs(1));
        match words.recv_timeout(step) {
            Err(RecvTimeoutError::Timeout) if patience > step => patience -= step,
            heard => return heard,
        }
    }
}

/// The folder as the core makes it (`mixdog-daemon-lifecycle`), which may not have been there yet.
fn make_private(folder: &Path) -> io::Result<()> {
    let mut make = std::fs::DirBuilder::new();
    make.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder)
}

/// A name that all starts give a folder, for what does not lie in one. It never changes, or two versions would not find each other.
pub(crate) fn name_of(folder: &Path) -> String {
    // The same folder by another way, as by a link or by a short name of Windows, has the same name.
    let folder = folder.canonicalize().or_else(|_| std::path::absolute(folder)).unwrap_or_else(|_| folder.to_owned());
    // FNV-1a. Whoever wants two folders to have the same name can hand over to the wrong Coy of their own.
    let number = folder.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |number, byte| (number ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    format!("coy-desktop-{number:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_one_name_whichever_way_leads_there() {
        let folder = tempfile::tempdir().unwrap();
        let inside = folder.path().join("inside");
        std::fs::create_dir(&inside).unwrap();
        assert_eq!(name_of(&inside.join("..")), name_of(folder.path()));
        assert_ne!(name_of(&inside), name_of(folder.path()));
        #[cfg(unix)]
        assert_eq!(name_of(Path::new("/")), "coy-desktop-af63a24c860189fe", "a version of years ago calls by this name");
    }
}
