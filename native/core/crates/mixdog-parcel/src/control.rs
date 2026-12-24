//! What a caller can do to a transfer while it runs, and what it sees of it.

use std::time::Duration;

use mixdog_rt::time::Instant;
use tokio::sync::watch;

use crate::wire::MAX_TAIL_BYTES;

/// How far the bytes granted run ahead of the bytes written, when nobody says otherwise.
pub const DEFAULT_WINDOW: u64 = 8 * 1024 * 1024;

/// The bytes in one `Data`. A quarter of what the messages allow: with a small window the receiver then allows the next block while
/// one is on its way, where a block as large as the window would leave the line empty for a round trip each time.
const BLOCK_BYTES: usize = 64 * 1024;

/// How often [`Progress`] changes at most, apart from a change of state.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// The sizes and times of a transfer that are no part of its messages. Only tests choose others.
#[derive(Clone, Copy, Debug)]
pub struct Measures {
    /// The bytes in one `Data`.
    pub block: usize,
    /// The longest last piece that is compared before a transfer goes on.
    pub tail: u64,
    /// The bytes after which what was written becomes what is held.
    pub checkpoint_bytes: u64,
    /// The time after which it does, if fewer bytes came.
    pub checkpoint_after: Duration,
    /// The bytes after which the source's facts are read again.
    pub facts_every: u64,
    /// The time after which the receiving side looks again how much of its disk is free.
    pub room_every: Duration,
}

impl Default for Measures {
    fn default() -> Self {
        Self {
            block: BLOCK_BYTES,
            tail: MAX_TAIL_BYTES,
            checkpoint_bytes: 64 * 1024 * 1024,
            checkpoint_after: Duration::from_secs(2),
            facts_every: 64 * 1024 * 1024,
            room_every: Duration::from_secs(1),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Wish {
    pub(crate) paused: bool,
    pub(crate) window: u64,
    pub(crate) cancelled: bool,
}

/// The caller's hand on a transfer. Every clone moves the same one, before it starts as well as while it runs.
#[derive(Clone, Debug)]
pub struct Control {
    wish: watch::Sender<Wish>,
    measures: Measures,
}

impl Control {
    pub fn new() -> Self {
        Self::of(Measures::default())
    }

    /// A transfer in small steps, so that a test meets every seam with a short file.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_measures(measures: Measures) -> Self {
        Self::of(measures)
    }

    fn of(measures: Measures) -> Self {
        Self { wish: watch::Sender::new(Wish { paused: false, window: DEFAULT_WINDOW, cancelled: false }), measures }
    }

    /// No byte moves after what is under way, for as long as it takes. The connection stays.
    pub fn pause(&self) {
        self.wish.send_modify(|wish| wish.paused = true);
    }

    pub fn go_on(&self) {
        self.wish.send_modify(|wish| wish.paused = false);
    }

    /// On the receiving side, how many bytes may be under way: a small window makes the transfer yield to whatever shares the
    /// line with it, and 0 is a pause. On the sending side it bounds only what is read ahead.
    pub fn set_window(&self, bytes: u64) {
        self.wish.send_modify(|wish| wish.window = bytes);
    }

    /// Ends the transfer on both sides, and the receiver throws away what it holds. Once every byte has arrived it is too late,
    /// and the file lands.
    pub fn cancel(&self) {
        self.wish.send_modify(|wish| wish.cancelled = true);
    }

    pub(crate) fn wishes(&self) -> watch::Receiver<Wish> {
        self.wish.subscribe()
    }

    pub(crate) fn measures(&self) -> Measures {
        self.measures
    }
}

impl Default for Control {
    fn default() -> Self {
        Self::new()
    }
}

/// Where a transfer is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// The two sides find out where to go on.
    #[default]
    Starting,
    Moving,
    /// This side paused it. A side does not hear of the other's pause: nothing moves, and that is all it sees.
    Paused,
    /// Every byte was sent; the receiver puts the file on the disk and names it.
    Finishing,
    /// The file is there.
    Done,
}

/// What a caller shows of a transfer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// The bytes the receiver has written. The sender counts what it has handed to the connection, which is up to a window more.
    pub held: u64,
    pub size: u64,
    pub state: State,
}

/// Says what there is to show, and not more often than anybody can see.
pub(crate) struct Meter {
    out: watch::Sender<Progress>,
    now: Progress,
    said: Progress,
    said_at: Option<Instant>,
}

impl Meter {
    pub(crate) fn new(out: watch::Sender<Progress>) -> Self {
        let said = *out.borrow();
        Self { out, now: said, said, said_at: None }
    }

    pub(crate) fn set(&mut self, now: Progress) {
        self.now = now;
        if now.state != self.said.state || now.size != self.said.size || self.due().is_some_and(|due| due <= Instant::now()) {
            self.say();
        }
    }

    /// When to call [`say`](Self::say), if nothing calls [`set`](Self::set) before.
    pub(crate) fn due(&self) -> Option<Instant> {
        (self.now != self.said).then(|| self.said_at.map_or_else(Instant::now, |at| at + PROGRESS_EVERY))
    }

    pub(crate) fn say(&mut self) {
        self.said = self.now;
        self.said_at = Some(Instant::now());
        self.out.send_replace(self.now);
    }
}
