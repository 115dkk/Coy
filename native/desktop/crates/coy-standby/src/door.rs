//! The side of the Coy that runs. Later starts are heard from the moment on that it has the lock, long before there is a window, and are told how
//! far it is. Only the app itself says that it has taken over ([`Visit::taken`]), so one that hangs does not say so.
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::place::{Closer, Line, Listener};
use crate::process::end_at_once;
use crate::words::{Given, Word};

/// What a Coy ends with that got stuck at its start.
pub const STUCK_CODE: i32 = 70;
/// So long the end of the program waits for the thread at the door, and for those that say so to the starts that wait. They do nothing else.
const TO_LET_GO: Duration = Duration::from_millis(500);

/// A later start, which waits until it hears that it is not needed any more.
#[derive(Debug)]
pub struct Visit {
    pub given: Given,
    says: Sender<Says>,
    taken: bool,
}

impl Visit {
    /// The Coy that runs has done what the later start was for.
    pub fn taken(mut self) {
        self.taken = true;
    }
}

impl Drop for Visit {
    /// Whoever drops it cannot do that any more, because the program ends.
    fn drop(&mut self) {
        let _ = self.says.send(Says::Word(if self.taken { Word::Taken } else { Word::Ending }));
    }
}

#[derive(Clone, Copy, Debug)]
enum Says {
    Word(Word),
    /// The line is let go.
    Goodbye,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Starting,
    Open,
    Closed,
}

struct Lines {
    stage: Stage,
    /// Those that have not heard yet that they are not needed.
    open: BTreeMap<u64, Sender<Says>>,
    next: u64,
}

struct Shared {
    lines: Mutex<Lines>,
    /// A line was let go.
    let_go: Condvar,
}

impl Shared {
    fn lines(&self) -> std::sync::MutexGuard<'_, Lines> {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stage(&self) -> Stage {
        self.lines().stage
    }

    /// All that are on a line hear how far it is, and so do those that come later.
    fn is_now(&self, stage: Stage) {
        let mut lines = self.lines();
        if lines.stage == Stage::Closed {
            return;
        }
        lines.stage = stage;
        lines.open.values().for_each(|line| tell(line, stage));
    }

    fn picks_up(&self, line: Sender<Says>) -> u64 {
        let mut lines = self.lines();
        tell(&line, lines.stage);
        let number = lines.next;
        lines.next += 1;
        lines.open.insert(number, line);
        number
    }

    fn hangs_up(&self, number: u64) {
        self.lines().open.remove(&number);
        self.let_go.notify_all();
    }

    /// Everybody who waits has heard that this one ends. Whoever does not hear it takes it for one that has died.
    fn all_have_heard(&self) {
        drop(self.let_go.wait_timeout_while(self.lines(), TO_LET_GO, |lines| !lines.open.is_empty()));
    }
}

fn tell(line: &Sender<Says>, stage: Stage) {
    let says: &[Says] = match stage {
        Stage::Starting => &[Says::Word(Word::Starting)],
        Stage::Open => &[Says::Word(Word::Open)],
        Stage::Closed => &[Says::Word(Word::Ending), Says::Goodbye],
    };
    for says in says {
        let _ = line.send(*says);
    }
}

pub(crate) type Hears = Arc<dyn Fn(Visit) + Send + Sync>;

/// Who has this is the one Coy of its core, until it lets go of it.
pub struct Door {
    shared: Arc<Shared>,
    closer: Option<Closer>,
    /// The thread at the door has let go of it.
    let_go: Receiver<()>,
    lock: Option<File>,
    was_open: AtomicBool,
}

impl Door {
    /// `lock` is `None` where the folder knows no locks, and `listener` where nobody can be heard.
    pub(crate) fn new(lock: Option<File>, listener: Option<Listener>, hears: Hears) -> Self {
        let shared = Arc::new(Shared { lines: Mutex::new(Lines { stage: Stage::Starting, open: BTreeMap::new(), next: 0 }), let_go: Condvar::new() });
        let (lets_go, let_go) = channel();
        let mut closer = None;
        if let Some(listener) = listener {
            closer = listener.closer().inspect_err(|error| log::warn!("standby: the door will not close by itself: {error}")).ok();
            let shared = shared.clone();
            let listens = move || {
                listen(listener, &shared, &hears);
                let _ = lets_go.send(());
            };
            if let Err(error) = std::thread::Builder::new().name("coy-door".into()).spawn(listens) {
                log::warn!("standby: a later start of Coy is not heard: {error}");
            }
        }
        Door { shared, closer, let_go, lock, was_open: AtomicBool::new(false) }
    }

    /// The app is up and can take over from later starts.
    pub fn can_be_reached(&self) {
        self.was_open.store(true, Ordering::Release);
        self.shared.is_now(Stage::Open);
    }

    pub fn was_reachable(&self) -> bool {
        self.was_open.load(Ordering::Acquire)
    }

    /// Ends the program when it cannot be reached after this time. Nothing of it could be used. The lock is free only when it is gone, and only
    /// then the starter goes back to the version before.
    pub(crate) fn ends_when_stuck(&self, after: Duration) {
        let shared = self.shared.clone();
        let watch = move || {
            let step = Duration::from_secs(1);
            // Counted and not compared with a clock: a computer that has slept for a night has not tried for a night.
            for _ in 0..after.as_secs() {
                std::thread::sleep(step);
                if shared.stage() != Stage::Starting {
                    return;
                }
            }
            eprintln!("coy: it did not get as far as a window in {} s, so it ends", after.as_secs());
            end_at_once(STUCK_CODE);
        };
        if let Err(error) = std::thread::Builder::new().name("coy-start".into()).spawn(watch) {
            log::warn!("standby: nothing ends this program if it hangs: {error}");
        }
    }
}

impl Drop for Door {
    /// The next start gets in. Everything that it could find half done is on the disk by now.
    fn drop(&mut self) {
        self.shared.is_now(Stage::Closed);
        if let Some(closer) = &self.closer {
            closer.close();
            let _ = self.let_go.recv_timeout(TO_LET_GO);
        }
        self.shared.all_have_heard();
        // Not only closed: a program that was being started at this moment has the same file open.
        if let Some(lock) = self.lock.take() {
            let _ = lock.unlock();
        }
    }
}

fn listen(mut listener: Listener, shared: &Arc<Shared>, hears: &Hears) {
    loop {
        let line = listener.next();
        if shared.stage() == Stage::Closed {
            return;
        }
        let begun = line.and_then(|line| {
            let (shared, hears) = (shared.clone(), hears.clone());
            std::thread::Builder::new().name("coy-visit".into()).spawn(move || attend(line, &shared, &hears))
        });
        if let Err(error) = begun {
            log::info!("standby: a later start was not heard: {error}");
            // As when no more files can be opened. The start calls again.
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn attend(mut line: Line, shared: &Shared, hears: &Hears) {
    let given = match hear(&line) {
        Ok(given) => given,
        Err(error) => return log::info!("standby: somebody called and was not understood: {error}"),
    };
    let (says, to_say) = channel();
    let number = shared.picks_up(says.clone());
    hears(Visit { given, says, taken: false });
    for says in to_say {
        let Says::Word(word) = says else { break };
        if word.say(&mut line).is_err() || word == Word::Taken {
            break;
        }
    }
    shared.hangs_up(number);
}

fn hear(line: &Line) -> io::Result<Given> {
    Given::hear(&mut BufReader::new(line))
}
