//! The sending end without a stream, a clock or a source: a frame goes in, and what to do comes out.

use crate::ended::Ended;
use crate::offer::Facts;
use crate::offer::SIZE_END;
use crate::wire::Frame;
use crate::wire::MAX_TAIL_BYTES;
use crate::wire::Tail;

/// What a frame asks of the sending side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SenderDo {
    /// Nothing more than to look again at what may be read.
    GoOn,
    /// Compare the last piece before `held` with the source, then call [`SenderSide::same`] or end as changed.
    Compare { held: u64, tail: Tail },
    /// The receiver holds nothing: call [`SenderSide::same`].
    Begin,
    /// The file is there.
    Landed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// `Source` was said.
    Offered,
    /// `Resume` came, and the source is compared.
    Comparing,
    /// `Ready` was said.
    Moving,
    /// `End` was said.
    Ended,
    Over,
}

/// The sending end of one connection.
#[derive(Debug)]
pub struct SenderSide {
    size: u64,
    step: Step,
    /// Where the next byte is read.
    at: u64,
    /// The bytes below it may be sent.
    allowed: u64,
}

impl SenderSide {
    /// The end, and its first frame.
    pub fn begin(facts: Facts) -> Result<(Self, Frame), Ended> {
        if facts.size >= SIZE_END {
            return Err(Ended::protocol("the source is larger than any file"));
        }
        Ok((Self { size: facts.size, step: Step::Offered, at: 0, allowed: 0 }, Frame::Source(facts)))
    }

    pub fn heard(&mut self, frame: Frame) -> Result<SenderDo, Ended> {
        match (self.step, frame) {
            (_, Frame::Stop(stop)) => Err(Ended::there(&stop)),
            (_, Frame::Alive) => Ok(SenderDo::GoOn),
            (Step::Offered, Frame::Resume(resume)) => {
                self.step = Step::Comparing;
                self.at = resume.from;
                match resume.tail {
                    _ if resume.from > self.size => Err(Ended::protocol("the receiver holds more than there is")),
                    None if resume.from == 0 => Ok(SenderDo::Begin),
                    Some(tail) if (1..=resume.from.min(MAX_TAIL_BYTES)).contains(&tail.length) => Ok(SenderDo::Compare { held: resume.from, tail }),
                    // Without a piece to compare nobody would notice that the bytes are of another file.
                    _ => Err(Ended::protocol("the receiver does not show what it holds")),
                }
            }
            (Step::Moving | Step::Ended, Frame::Allow(below)) => {
                if below < self.allowed {
                    return Err(Ended::protocol("the receiver takes back what it allowed"));
                }
                self.allowed = below;
                Ok(SenderDo::GoOn)
            }
            // In answer to `Source` too: the file landed on an earlier connection that broke before `Done` was through.
            (Step::Offered | Step::Ended, Frame::Done) => {
                self.step = Step::Over;
                Ok(SenderDo::Landed)
            }
            (_, frame) => Err(Ended::out_of_turn(&frame)),
        }
    }

    /// The receiver holds the beginning of this very source.
    pub fn same(&mut self) -> Frame {
        debug_assert_eq!(self.step, Step::Comparing);
        self.step = Step::Moving;
        self.allowed = self.at;
        Frame::Ready
    }

    /// The next piece to read, at most `block` bytes: its offset and its length. `None` while nothing may be sent.
    pub fn next_piece(&mut self, block: usize) -> Option<(u64, usize)> {
        let below = self.allowed.min(self.size);
        if self.step != Step::Moving || self.at >= below || block == 0 {
            return None;
        }
        let length = usize::try_from(below - self.at).map_or(block, |left| left.min(block));
        let at = self.at;
        self.at += length as u64;
        Some((at, length))
    }

    /// Every piece was given out, and `End` was not said.
    pub fn is_all_read(&self) -> bool {
        self.step == Step::Moving && self.at == self.size
    }

    /// Every byte was sent, and the source is still the one that was offered.
    pub fn whole(&mut self) -> Frame {
        debug_assert!(self.is_all_read());
        self.step = Step::Ended;
        Frame::End
    }

    /// Whether a frame of the receiver is due within the time of a step.
    pub fn waits_for_a_step(&self) -> bool {
        self.step == Step::Offered
    }

    /// Whether bytes move.
    pub fn is_moving(&self) -> bool {
        self.step == Step::Moving
    }

    /// Whether only the receiver's last word is missing.
    pub fn has_ended(&self) -> bool {
        self.step == Step::Ended
    }

    /// The end of the last piece given out, or where the receiver goes on.
    pub fn at(&self) -> u64 {
        self.at
    }

    pub fn size(&self) -> u64 {
        self.size
    }
}
