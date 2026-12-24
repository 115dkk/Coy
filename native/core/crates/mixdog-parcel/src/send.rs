//! The driver of the sending end: the stream, the timers and the reading job around a [`SenderSide`].

use mixdog_rt::time;
use mixdog_rt::time::Instant;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::sync::watch;

use crate::control::Control;
use crate::control::Meter;
use crate::control::Progress;
use crate::control::State;
use crate::control::Wish;
use crate::ended::Ended;
use crate::ends::Source;
use crate::ends::Worker;
use crate::job;
use crate::job::Read;
use crate::job::ReadAnswer;
use crate::job::Reading;
use crate::line::Event;
use crate::line::Line;
use crate::open::STEP;
use crate::open::too_slow;
use crate::sender::SenderDo;
use crate::sender::SenderSide;
use crate::wire::Frame;
use crate::wire::MAX_BLOCK_BYTES;
use crate::wire::Why;

/// The blocks that are read before the ones in front of them are out, so that the disk and the network work at the same time.
const BLOCKS_AHEAD: usize = 4;

/// The receiver has the whole file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sent {
    pub size: u64,
}

/// Sends `source` over `stream`, a connection that is secured and on which `Open` is through. It returns when the receiver has
/// the file, or when the transfer ended without it ([`Ended::worth_another_try`]). Dropping the future ends it at once.
pub async fn send<S>(stream: S, source: Box<dyn Source>, worker: &dyn Worker, control: Control, progress: watch::Sender<Progress>) -> Result<Sent, Ended>
where
    S: AsyncRead + AsyncWrite + Send,
{
    let mut line = Line::new(stream);
    let sent = match job::read(worker, source, control.measures().facts_every) {
        Err(error) => Err(Ended::here(Why::Later, error)),
        Ok(job) => Sending::new(&mut line, job, &control, progress).run().await,
    };
    line.part(sent.as_ref().err().and_then(Ended::last_word)).await;
    sent
}

struct Sending<'a, S> {
    line: &'a mut Line<S>,
    job: Reading,
    /// `None` until the job has read the facts.
    side: Option<SenderSide>,
    wishes: watch::Receiver<Wish>,
    wish: Wish,
    block: usize,
    /// The bytes the job was asked for and has not brought.
    reading: usize,
    /// The job looks at the source for the last time.
    checking: bool,
    /// When a frame of the receiver is due.
    step_until: Option<Instant>,
    meter: Meter,
}

impl<'a, S: AsyncRead + AsyncWrite> Sending<'a, S> {
    fn new(line: &'a mut Line<S>, job: Reading, control: &Control, progress: watch::Sender<Progress>) -> Self {
        let wishes = control.wishes();
        let wish = *wishes.borrow();
        let block = control.measures().block.min(MAX_BLOCK_BYTES);
        Self { line, job, side: None, wishes, wish, block, reading: 0, checking: false, step_until: None, meter: Meter::new(progress) }
    }

    async fn run(mut self) -> Result<Sent, Ended> {
        self.job.order(Read::Facts);
        loop {
            // Read anew every time, so that a wish counts from the moment it is made.
            self.wish = *self.wishes.borrow_and_update();
            if self.wish.cancelled {
                return Err(Ended::cancelled());
            }
            self.go_on();
            let progress_at = self.meter.due();
            let wake = [self.step_until, progress_at].into_iter().flatten().min();
            tokio::select! {
                event = self.line.next() => match event? {
                    Event::Sent => {}
                    Event::Heard(frame) => if self.heard(frame)? {
                        let size = self.side.as_ref().map_or(0, SenderSide::size);
                        self.meter.set(Progress { held: size, size, state: State::Done });
                        return Ok(Sent { size });
                    },
                },
                answer = self.job.answer() => self.answered(answer)?,
                // `control` lives as long as this future, so its channel does not close.
                _ = self.wishes.changed() => {}
                () = time::sleep_until(wake.unwrap_or_else(Instant::now)), if wake.is_some() => {
                    if self.step_until.is_some_and(|until| until <= Instant::now()) {
                        return Err(too_slow());
                    }
                    self.meter.say();
                }
            }
        }
    }

    /// Orders what may be read now, and shows where the transfer is.
    fn go_on(&mut self) {
        let Some(side) = &mut self.side else { return };
        if !self.wish.paused {
            let window = usize::try_from(self.wish.window).unwrap_or(usize::MAX);
            let block = self.block.min(window);
            let ahead = window.min(self.block * BLOCKS_AHEAD);
            while self.reading + self.line.unsent() + block <= ahead
                && let Some((at, length)) = side.next_piece(block)
            {
                self.reading += length;
                self.job.order(Read::Piece { at, length });
            }
        }
        if side.is_all_read() && self.reading == 0 && !self.checking {
            self.checking = true;
            self.job.order(Read::Check);
        }
        let held = side.at() - (self.reading + self.line.unsent()) as u64;
        let state = match () {
            () if side.has_ended() => State::Finishing,
            () if !side.is_moving() => State::Starting,
            () if self.wish.paused => State::Paused,
            () => State::Moving,
        };
        self.meter.set(Progress { held, size: side.size(), state });
    }

    /// Whether the file has landed.
    fn heard(&mut self, frame: Frame) -> Result<bool, Ended> {
        let Some(side) = &mut self.side else {
            return match frame {
                Frame::Alive => Ok(false),
                Frame::Stop(stop) => Err(Ended::there(&stop)),
                frame => Err(Ended::out_of_turn(&frame)),
            };
        };
        match side.heard(frame)? {
            SenderDo::GoOn => {}
            SenderDo::Compare { held, tail } => self.job.order(Read::Compare { held, tail }),
            SenderDo::Begin => self.line.say(side.same()),
            SenderDo::Landed => return Ok(true),
        }
        if !side.waits_for_a_step() {
            self.step_until = None;
        }
        Ok(false)
    }

    fn answered(&mut self, answer: Option<ReadAnswer>) -> Result<(), Ended> {
        let gone = || Ended::here(Why::Unreadable, "the reading ended early");
        match (answer.ok_or_else(gone)?, &mut self.side) {
            (ReadAnswer::Failed(error), _) => return Err(Ended::unreadable(&error)),
            (ReadAnswer::Changed(how), _) => return Err(Ended::here(Why::Changed, how)),
            (ReadAnswer::Facts(facts), side) => {
                let (begun, source) = SenderSide::begin(facts)?;
                self.line.say(source);
                self.step_until = Some(Instant::now() + STEP);
                *side = Some(begun);
            }
            (ReadAnswer::Same, Some(side)) => self.line.say(side.same()),
            (ReadAnswer::Piece { at, bytes }, _) => {
                self.reading -= bytes.len();
                self.line.say(Frame::Data { at, bytes });
            }
            (ReadAnswer::Whole, Some(side)) => self.line.say(side.whole()),
            (ReadAnswer::Same | ReadAnswer::Whole, None) => return Err(gone()),
        }
        Ok(())
    }
}
