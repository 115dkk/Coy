//! The driver of the receiving end: the stream, the timers and the writing job around a [`ReceiverSide`].

use std::collections::VecDeque;
use std::time::Duration;

use mixdog_rt::time;
use mixdog_rt::time::Instant;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::sync::watch;

use crate::control::Control;
use crate::control::Measures;
use crate::control::Meter;
use crate::control::Progress;
use crate::control::State;
use crate::control::Wish;
use crate::ended::Ended;
use crate::ends::Landed;
use crate::ends::Store;
use crate::ends::Worker;
use crate::job;
use crate::job::Write;
use crate::job::WriteAnswer;
use crate::job::Writing;
use crate::line::Event;
use crate::line::Line;
use crate::offer::Facts;
use crate::open::STEP;
use crate::open::too_slow;
use crate::receiver::ReceiverDo;
use crate::receiver::ReceiverSide;
use crate::wire::Frame;
use crate::wire::MAX_BLOCK_BYTES;
use crate::wire::MAX_TAIL_BYTES;
use crate::wire::Why;

/// The blocks the job has at a time: one it writes, and one that waits so that it need not.
const BLOCKS_AT_THE_JOB: usize = 2;

/// How long the store may take to put away what it holds before the caller hears that the transfer ended. The job goes on.
const LEAVING: Duration = Duration::from_secs(15);

/// Receives what was offered as `offered` into `store` over `stream`, a connection that is secured and on which `Open` is
/// through. It returns when the file has its name, or when the transfer ended without it ([`Ended::worth_another_try`]).
///
/// Dropping the future ends it at once: the job ends after the call it is in, and the store stays as its last checkpoint left it.
pub async fn receive<S>(
    stream: S,
    store: Box<dyn Store>,
    offered: Facts,
    worker: &dyn Worker,
    control: Control,
    progress: watch::Sender<Progress>,
) -> Result<Landed, Ended>
where
    S: AsyncRead + AsyncWrite + Send,
{
    let mut line = Line::new(stream);
    let measures = control.measures();
    let job = match job::write(worker, store, measures.tail.min(MAX_TAIL_BYTES), measures.room_every) {
        Ok(job) => job,
        Err(error) => {
            let ended = Ended::here(Why::Later, error);
            line.part(ended.last_word()).await;
            return Err(ended);
        }
    };
    let mut receiving = Receiving::new(&mut line, job, offered, &control, progress);
    match receiving.run().await {
        Ok(landed) => {
            line.part(Some(Frame::Done)).await;
            Ok(landed)
        }
        Err(ended) => {
            let Receiving { store, .. } = receiving;
            tokio::join!(store.leave(!ended.leaves_nothing()), line.part(ended.last_word()));
            Err(ended)
        }
    }
}

struct Receiving<'a, S> {
    line: &'a mut Line<S>,
    store: Storing,
    side: ReceiverSide,
    wishes: watch::Receiver<Wish>,
    wish: Wish,
    /// When a frame of the sender is due.
    step_until: Option<Instant>,
    meter: Meter,
}

/// The writing job, and what is on its way to it.
struct Storing {
    job: Writing,
    measures: Measures,
    /// Blocks the job has not been given. The window bounds them.
    waiting: VecDeque<Vec<u8>>,
    /// Blocks it was given and has not written.
    at_the_job: usize,
    /// The bytes that survive a crash.
    saved: u64,
    /// Since when there are bytes that would not.
    unsaved_since: Option<Instant>,
    /// A checkpoint is ordered.
    saving: bool,
}

impl<'a, S: AsyncRead + AsyncWrite> Receiving<'a, S> {
    fn new(line: &'a mut Line<S>, job: Writing, offered: Facts, control: &Control, progress: watch::Sender<Progress>) -> Self {
        let wishes = control.wishes();
        let wish = *wishes.borrow();
        let store = Storing { job, measures: control.measures(), waiting: VecDeque::new(), at_the_job: 0, saved: 0, unsaved_since: None, saving: false };
        let step_until = Some(Instant::now() + STEP);
        Self { line, store, side: ReceiverSide::new(offered), wishes, wish, step_until, meter: Meter::new(progress) }
    }

    async fn run(&mut self) -> Result<Landed, Ended> {
        loop {
            // Read anew every time, so that a wish counts from the moment it is made.
            self.wish = *self.wishes.borrow_and_update();
            if self.wish.cancelled {
                return Err(Ended::cancelled());
            }
            self.go_on();
            if self.side.finishes() {
                return self.finish().await;
            }
            let (checkpoint_at, progress_at) = (self.store.checkpoint_at(), self.meter.due());
            let wake = [self.step_until, checkpoint_at, progress_at].into_iter().flatten().min();
            tokio::select! {
                event = self.line.next() => if let Event::Heard(frame) = event? {
                    self.heard(frame)?;
                },
                answer = self.store.job.answer() => self.answered(answer)?,
                // `control` lives as long as this future, so its channel does not close.
                _ = self.wishes.changed() => {}
                () = time::sleep_until(wake.unwrap_or_else(Instant::now)), if wake.is_some() => {
                    let now = Instant::now();
                    if self.step_until.is_some_and(|until| until <= now) {
                        return Err(too_slow());
                    }
                    if checkpoint_at.is_some_and(|at| at <= now) {
                        self.store.checkpoint();
                    }
                    if progress_at.is_some_and(|at| at <= now) {
                        self.meter.say();
                    }
                }
            }
        }
    }

    /// Grants what may come now, and shows where the transfer is.
    fn go_on(&mut self) {
        self.store.feed();
        if !self.wish.paused
            && let Some(allow) = self.side.grant(self.wish.window)
        {
            self.line.say(allow);
        }
        let state = match () {
            () if !self.side.is_moving() => State::Starting,
            () if self.wish.paused => State::Paused,
            () => State::Moving,
        };
        self.show(state);
    }

    fn show(&mut self, state: State) {
        self.meter.set(Progress { held: self.side.written(), size: self.side.size(), state });
    }

    fn heard(&mut self, frame: Frame) -> Result<(), Ended> {
        match self.side.heard(frame)? {
            ReceiverDo::GoOn => {}
            ReceiverDo::Look => self.store.job.order(Write::Look),
            ReceiverDo::Begin(from) => {
                self.store.saved = from;
                self.store.job.order(Write::Begin { facts: self.side.offered().clone(), from });
            }
            ReceiverDo::Write(bytes) => self.store.take(bytes),
        }
        if !self.side.waits_for_a_step() {
            self.step_until = None;
        }
        Ok(())
    }

    fn answered(&mut self, answer: Option<WriteAnswer>) -> Result<(), Ended> {
        match answer.ok_or_else(gone)? {
            WriteAnswer::Failed(error) => return Err(Ended::unwritable(&error)),
            WriteAnswer::Found { held, tail, room } => self.line.say(self.side.found(held, tail, room)?),
            WriteAnswer::Began => self.side.began(),
            WriteAnswer::Wrote(end) => {
                self.side.wrote(end);
                self.store.wrote(end);
            }
            WriteAnswer::Saved(end) => self.store.has_saved(end, self.side.written()),
            WriteAnswer::Landed(_) | WriteAnswer::Left => {}
        }
        Ok(())
    }

    /// Every byte is here and the source stands by them. Whatever happens to the line or is wished for now, the file lands.
    async fn finish(&mut self) -> Result<Landed, Ended> {
        self.show(State::Finishing);
        self.store.job.order(Write::Finish);
        let mut listening = true;
        loop {
            tokio::select! {
                answer = self.store.job.answer() => match answer.ok_or_else(gone)? {
                    WriteAnswer::Landed(landed) => {
                        self.show(State::Done);
                        return Ok(landed);
                    }
                    WriteAnswer::Failed(error) => return Err(Ended::unwritable(&error)),
                    _ => {}
                },
                // Only so that the sender keeps hearing `Alive`.
                event = self.line.next(), if listening => listening = event.is_ok(),
            }
        }
    }
}

fn gone() -> Ended {
    Ended::here(Why::Unwritable, "the writing ended early")
}

impl Storing {
    /// A sender may cut its bytes into the smallest pieces, each of which costs more than the bytes in it. They are joined to
    /// blocks, so that the window bounds the memory whatever comes.
    fn take(&mut self, bytes: Vec<u8>) {
        let block = self.measures.block.min(MAX_BLOCK_BYTES);
        match self.waiting.back_mut() {
            Some(last) if last.len() + bytes.len() <= block => {
                last.reserve_exact(block - last.len());
                last.extend_from_slice(&bytes);
            }
            _ => self.waiting.push_back(bytes),
        }
    }

    fn feed(&mut self) {
        while self.at_the_job < BLOCKS_AT_THE_JOB
            && let Some(bytes) = self.waiting.pop_front()
        {
            self.at_the_job += 1;
            self.job.order(Write::Bytes(bytes));
        }
    }

    fn wrote(&mut self, end: u64) {
        self.at_the_job -= 1;
        self.unsaved_since.get_or_insert_with(Instant::now);
        if end - self.saved >= self.measures.checkpoint_bytes {
            self.checkpoint();
        }
    }

    fn checkpoint(&mut self) {
        if !self.saving {
            self.saving = true;
            self.job.order(Write::Checkpoint);
        }
    }

    /// When the next checkpoint is due, if no block brings it on before.
    fn checkpoint_at(&self) -> Option<Instant> {
        self.unsaved_since.filter(|_| !self.saving).map(|since| since + self.measures.checkpoint_after)
    }

    fn has_saved(&mut self, end: u64, written: u64) {
        self.saving = false;
        self.saved = end;
        self.unsaved_since = (written > end).then(Instant::now);
    }

    /// Keeps what came, or throws it away.
    async fn leave(mut self, keep: bool) {
        if keep {
            for bytes in self.waiting.drain(..) {
                self.job.order(Write::Bytes(bytes));
            }
        }
        self.job.order(Write::Leave { keep });
        let left = async { while self.job.answer().await.is_some_and(|answer| !matches!(answer, WriteAnswer::Left)) {} };
        let _ = time::timeout(LEAVING, left).await;
    }
}
