//! What a start becomes: the one Coy of its core, or nothing at all, because another one has taken over.
//!
//! A start that hands over says nothing about its version (docs/adr/0028): it neither worked nor failed. That is written down as soon as somebody
//! else is heard, since a start that waits can be ended by anybody, as by the end of the session. If the other one ends in place of taking over,
//! this one goes in and counts again.
//!
//! Sometimes the starter has to decide anew which version that is: when the other one has died without a word, because then its version may have
//! failed twice and the one before has its turn, and when the home names another version by now.
use std::fs::File;
use std::io::{self, BufReader, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

use coy_home::{FELL_BACK, Home, Version, WAITS};

use crate::door::{Door, Hears, Visit};
use crate::place::{Call, Line, Listener, Place, process_of};
use crate::process::{become_program, end_other, programs, to_the_front};
use crate::words::{Given, Word};

const LOCK: &str = "desktop.lock";
const SILENT_LOCK: &str = "desktop.silent.lock";

/// So often a start looks again while nobody can be reached yet. That is over in a moment, as a rule.
const AGAIN: Duration = Duration::from_millis(20);
/// A virus scanner may have a file for a moment, and another start the state of the home.
const A_MOMENT: Duration = Duration::from_secs(1);
/// So often a Coy that has given way looks whether the next one is there, and so long nobody may be seen before it takes that for failed.
const LOOKS: Duration = Duration::from_millis(200);
const NOBODY: Duration = Duration::from_secs(30);

/// What a start has become.
pub enum Entered {
    /// The one Coy of this core, for as long as it has the door.
    First(Door),
    /// Another one has taken over, and this program is not needed any more.
    HandedOver,
    /// Another one is there and does not answer, or has the lock and cannot be reached.
    Silent(Silent),
}

/// The way in, for one start.
#[derive(Clone, Debug)]
pub struct Gate {
    folder: PathBuf,
    around: Option<(Home, Version)>,
    /// A start that is not up after this ends by itself, not counting the time that the computer sleeps. It is more than a hundred times what a
    /// start takes, because a virus scanner may read the whole program first, from a slow disk that is busy with other things.
    pub stuck_after: Duration,
    /// Somebody may have the lock for this long and not be reached. That is longer than a start can take that ends by itself.
    pub reached_within: Duration,
    /// So long one that is up may take to answer. A window that stands still for this long is no longer busy for a moment.
    pub answers_within: Duration,
    knows_no_locks: bool,
}

impl Gate {
    /// `folder` is where the core says how it is reached, and `around` where this Coy lies and which version it is, if it is an installed one.
    pub fn of(folder: impl Into<PathBuf>, around: Option<(Home, Version)>) -> Self {
        let [stuck_after, reached_within, answers_within] = [180, 240, 10].map(Duration::from_secs);
        Self { folder: folder.into(), around, stuck_after, reached_within, answers_within, knows_no_locks: false }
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
        let mut notes = Notes::begin(self.around.as_ref());
        let (mut died, mut starts_over) = (false, self.around.as_ref().is_some_and(|(home, _)| !programs(home).is_empty()));
        let mut patience = self.reached_within;
        loop {
            let lock = self.lock(LOCK);
            let mine = match place.call() {
                // Whoever answers is there, whoever has the lock.
                Call::Answered(line) => match self.talk(line, given, &mut notes) {
                    Talk::Taken => return Entered::HandedOver,
                    Talk::Silent(line, process) => return self.silent(Some(line), process),
                    Talk::Gone { without_a_word } => {
                        died = without_a_word;
                        patience = self.reached_within;
                        None
                    }
                },
                Call::Busy => None,
                Call::Nobody if starts_over && matches!(lock, Ok(Some(_))) && (died || notes.another_version()) => {
                    drop(lock);
                    notes.says_nothing();
                    let error = self.start_over(given);
                    log::warn!("standby: Coy could not be started anew, so this one goes on: {error}");
                    starts_over = false;
                    None
                }
                Call::Nobody => take(&place, lock),
            };
            match mine {
                Some((lock, listener)) => {
                    notes.counts_again();
                    let door = Door::new(lock, listener, hears);
                    door.ends_when_stuck(self.stuck_after);
                    return Entered::First(door);
                }
                None if patience.is_zero() => {
                    notes.says_nothing();
                    return self.silent(None, None);
                }
                None => {
                    std::thread::sleep(AGAIN);
                    patience = patience.saturating_sub(AGAIN);
                }
            }
        }
    }

    /// This process becomes what the person would get if they started Coy now. Comes back only if that cannot be done.
    pub fn start_over(&self, given: &Given) -> io::Error {
        let programs = match &self.around {
            Some((home, _)) => programs(home),
            None => std::env::current_exe().into_iter().collect(),
        };
        let mut error = ErrorKind::NotFound.into();
        for program in programs {
            error = become_program(&program, &given.arguments);
        }
        error
    }

    /// The Coy of this home that waits without a window gives way to the version that the home names now, which is to wait as well. Nobody sees
    /// whether that one starts, so this process stays until it does. If it does not, the home goes back to the version before, once, and that one
    /// waits again.
    pub fn give_way(&self, door: Door) {
        let Some((home, _)) = &self.around else { return };
        let next = named(self.around.as_ref());
        drop(door);
        let start = |before: &[&str]| {
            let start = |program: &PathBuf| Command::new(program).args(before).arg(WAITS).spawn();
            let started = programs(home).iter().map(start).find_map(Result::ok);
            if started.is_none() {
                log::error!("standby: Coy could not be started again");
            }
            started
        };
        if start(&[]).is_some_and(|started| self.is_followed(started)) {
            return;
        }
        let went_back = home.hold(A_MOMENT * 10).and_then(|mut held| {
            // Somebody may have started Coy since, and the starter have seen to it.
            let is_still = held.state.current() == next;
            let before = if is_still { held.state.go_back(home) } else { None };
            held.keep().map(|()| before)
        });
        match (went_back, next) {
            (Ok(Some(before)), Some(next)) => {
                log::warn!("standby: {next} did not start, so {before} waits again");
                start(&[FELL_BACK, &next.to_string()]);
            }
            (went_back, _) => {
                log::warn!("standby: the next version did not start, and there is no way back: {went_back:?}");
                start(&[]);
            }
        }
    }

    /// Whether another Coy comes up after this one. It is asked as a later start would, which wants no window.
    fn is_followed(&self, mut started: Child) -> bool {
        let place = Place::of(&self.folder);
        let given = Given { arguments: vec![WAITS.into()], ..Given::default() };
        let (mut nobody, mut patience) = (Duration::ZERO, NOBODY);
        while nobody < patience {
            match place.call() {
                Call::Answered(line) => match self.talk(line, &given, &mut Notes::begin(None)) {
                    Talk::Taken | Talk::Silent(..) => return true,
                    // Somebody was there and has ended. Another one may take their place at once.
                    Talk::Gone { .. } => (nobody, patience) = (Duration::ZERO, A_MOMENT),
                },
                Call::Nobody if matches!(self.lock(LOCK), Ok(Some(_)) | Err(_)) => nobody += LOOKS,
                Call::Nobody | Call::Busy => nobody = Duration::ZERO,
            }
            // On Linux the starter becomes the version itself. On Windows it ends as soon as it has started that.
            if cfg!(unix) && started.try_wait().is_ok_and(|ended| ended.is_some()) {
                patience = A_MOMENT;
            }
            std::thread::sleep(LOOKS);
        }
        false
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
            return Talk::Gone { without_a_word: false };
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
        let (mut last, mut patience) = (None, self.answers_within);
        loop {
            let word = match wait(&words, patience) {
                Ok(word) => word,
                Err(RecvTimeoutError::Disconnected) => return Talk::Gone { without_a_word: matches!(last, Some(Word::Starting | Word::Open)) },
                Err(RecvTimeoutError::Timeout) => return Talk::Silent(words, process),
            };
            patience = match word {
                Word::Taken => return Talk::Taken,
                Word::Starting => self.reached_within,
                // From here on it has what it needs to answer, or to be gone.
                Word::Open | Word::Ending => self.answers_within,
            };
            last = Some(word);
        }
    }

    /// Ten starts that get no answer are not ten questions. The first one asks, and the others are not needed.
    fn silent(&self, words: Option<Receiver<Word>>, process: Option<u32>) -> Entered {
        match self.lock(SILENT_LOCK) {
            Ok(None) => Entered::HandedOver,
            alone => Entered::Silent(Silent { words, process, gate: self.clone(), _alone: alone.ok().flatten() }),
        }
    }
}

enum Talk {
    Taken,
    /// The other one has ended. If it did not say so before, it has died.
    Gone {
        without_a_word: bool,
    },
    Silent(Receiver<Word>, Option<u32>),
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

/// What this start says about its version.
struct Notes<'a> {
    around: Option<&'a (Home, Version)>,
    /// The version that the home named when this start began.
    named: Option<Version>,
    says_nothing: bool,
}

impl<'a> Notes<'a> {
    fn begin(around: Option<&'a (Home, Version)>) -> Self {
        Self { around, named: named(around), says_nothing: false }
    }

    /// Coy has changed its version since.
    fn another_version(&self) -> bool {
        named(self.around) != self.named
    }

    fn says_nothing(&mut self) {
        let Some((home, _)) = self.around.filter(|_| !std::mem::replace(&mut self.says_nothing, true)) else { return };
        // If that cannot be written down, this counts as a start that failed.
        if let Err(error) = home.left_to_another() {
            log::warn!("standby: how this start went is not written down: {error}");
        }
    }

    /// It does say something after all, as when the starter had just begun it.
    fn counts_again(&mut self) {
        let Some((home, version)) = self.around.filter(|_| std::mem::replace(&mut self.says_nothing, false)) else { return };
        let counted = home.hold(A_MOMENT).and_then(|mut held| {
            if held.state.current().as_ref() == Some(version) {
                held.state.started(std::process::id());
            }
            held.keep()
        });
        if let Err(error) = counted {
            log::warn!("standby: that this start counts is not written down: {error}");
        }
    }
}

fn named(around: Option<&(Home, Version)>) -> Option<Version> {
    around?.0.state().ok()?.current()
}

/// A Coy that is there and does not answer. As long as this is there, no other start asks the person about it.
pub struct Silent {
    /// `None` for one that nobody can call.
    words: Option<Receiver<Word>>,
    process: Option<u32>,
    gate: Gate,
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
    /// Whether it is known which program that is.
    pub fn can_be_ended(&self) -> bool {
        self.process.is_some()
    }

    pub fn look(&self) -> Look {
        let Some(words) = &self.words else {
            // Nobody else says that it is gone.
            return if let Ok(Some(_)) = self.gate.lock(LOCK) { Look::Gone } else { Look::Silent };
        };
        loop {
            match words.try_recv() {
                Ok(Word::Taken) => return Look::Taken,
                Ok(_) => {}
                Err(TryRecvError::Empty) => return Look::Silent,
                Err(TryRecvError::Disconnected) => return Look::Gone,
            }
        }
    }

    /// Ends the other one, which is [`Look::Gone`] a moment later. What it had not written down is lost, and its core goes on.
    pub fn end(&self) -> io::Result<()> {
        // As long as the line is there, the number means the same process.
        if self.look() == Look::Gone { Ok(()) } else { end_other(self.process.ok_or(ErrorKind::NotFound)?) }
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
