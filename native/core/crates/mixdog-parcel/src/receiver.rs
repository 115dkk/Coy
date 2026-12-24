//! The receiving end without a stream, a clock or a store: a frame goes in, and what to do comes out.

use crate::ended::Ended;
use crate::ends::Held;
use crate::offer::Facts;
use crate::offer::SIZE_END;
use crate::wire::Frame;
use crate::wire::Resume;
use crate::wire::Tail;
use crate::wire::Why;

/// What a frame asks of the receiving side.
#[derive(Debug, PartialEq, Eq)]
pub enum ReceiverDo {
    /// Nothing more than to look again at what may be granted, and whether the file is whole.
    GoOn,
    /// The source is the one that was offered: look at what the store holds and call [`ReceiverSide::found`].
    Look,
    /// Begin at this offset and call [`ReceiverSide::began`].
    Begin(u64),
    /// Write these bytes and call [`ReceiverSide::wrote`].
    Write(Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// `Source` is due.
    Waiting,
    /// The store is asked.
    Looking,
    /// `Resume` was said.
    Resuming,
    /// `Ready` came, and the store begins.
    Beginning,
    Moving,
    /// The store finishes the file.
    Finishing,
}

/// The receiving end of one connection.
#[derive(Debug)]
pub struct ReceiverSide {
    offered: Facts,
    step: Step,
    /// The bytes that came, from the file's start.
    received: u64,
    /// The bytes the store took.
    written: u64,
    /// The bytes below it may come.
    allowed: u64,
    /// `End` came.
    ended: bool,
}

impl ReceiverSide {
    /// `offered` is the source as the receiving side agreed to it.
    pub fn new(offered: Facts) -> Self {
        Self { offered, step: Step::Waiting, received: 0, written: 0, allowed: 0, ended: false }
    }

    pub fn heard(&mut self, frame: Frame) -> Result<ReceiverDo, Ended> {
        match (self.step, frame) {
            (_, Frame::Stop(stop)) => Err(Ended::there(&stop)),
            (_, Frame::Alive) => Ok(ReceiverDo::GoOn),
            (Step::Waiting, Frame::Source(facts)) => {
                if facts.size >= SIZE_END {
                    return Err(Ended::protocol("the source is larger than any file"));
                }
                // The person agreed to that file, of that size.
                if facts != self.offered {
                    return Err(Ended::here(Why::Changed, "it is not what was offered"));
                }
                self.step = Step::Looking;
                Ok(ReceiverDo::Look)
            }
            (Step::Resuming, Frame::Ready) => {
                self.step = Step::Beginning;
                Ok(ReceiverDo::Begin(self.received))
            }
            (Step::Moving, Frame::Data { at, bytes }) if !self.ended => {
                if at != self.received {
                    return Err(Ended::protocol(format_args!("bytes from {at} came where {} was due", self.received)));
                }
                // `allowed` is never above the size, so this bounds both.
                match at.checked_add(bytes.len() as u64).filter(|end| *end <= self.allowed) {
                    None => Err(Ended::protocol("more bytes came than were allowed")),
                    Some(end) => {
                        self.received = end;
                        Ok(ReceiverDo::Write(bytes))
                    }
                }
            }
            (Step::Beginning | Step::Moving, Frame::End) if !self.ended => {
                if self.received != self.offered.size {
                    return Err(Ended::protocol(format_args!("the end came after {} of {} bytes", self.received, self.offered.size)));
                }
                self.ended = true;
                Ok(ReceiverDo::GoOn)
            }
            (_, frame) => Err(Ended::out_of_turn(&frame)),
        }
    }

    /// What the store holds, the last piece of it, and the room it has. The answer says where to go on.
    pub fn found(&mut self, held: Held, tail: Option<Tail>, room: Option<u64>) -> Result<Frame, Ended> {
        debug_assert_eq!(self.step, Step::Looking);
        if held.bytes > 0 && held.facts.as_ref().is_some_and(|facts| *facts != self.offered) {
            return Err(Ended::here(Why::Changed, "what is held is of another version"));
        }
        // Bytes nobody can vouch for count as none.
        let tail = tail.filter(|_| held.facts.is_some() && held.bytes <= self.offered.size);
        let from = if tail.is_some() { held.bytes } else { 0 };
        let missing = self.offered.size - from;
        if let Some(room) = room.filter(|room| *room < missing) {
            return Err(Ended::here(Why::NoSpace, format_args!("{missing} bytes are missing, and there is room for {room}")));
        }
        self.step = Step::Resuming;
        (self.received, self.written, self.allowed) = (from, from, from);
        Ok(Frame::Resume(Resume { from, tail }))
    }

    pub fn began(&mut self) {
        debug_assert_eq!(self.step, Step::Beginning);
        self.step = Step::Moving;
    }

    /// The store took what lies below `end`.
    pub fn wrote(&mut self, end: u64) {
        debug_assert!(self.written <= end && end <= self.received);
        self.written = end;
    }

    /// `Allow`, when `window` bytes more than what is written is more than was allowed before.
    pub fn grant(&mut self, window: u64) -> Option<Frame> {
        let below = self.written.saturating_add(window).min(self.offered.size);
        if self.step != Step::Moving || below <= self.allowed {
            return None;
        }
        self.allowed = below;
        Some(Frame::Allow(below))
    }

    /// Whether the file is whole and the store may finish it. True once.
    pub fn finishes(&mut self) -> bool {
        let whole = self.step == Step::Moving && self.ended && self.written == self.offered.size;
        if whole {
            self.step = Step::Finishing;
        }
        whole
    }

    /// Whether a frame of the sender is due within the time of a step. `Ready` is not: the sender may have a tail to read, and
    /// says `Alive` meanwhile.
    pub fn waits_for_a_step(&self) -> bool {
        self.step == Step::Waiting
    }

    /// Whether bytes move.
    pub fn is_moving(&self) -> bool {
        self.step == Step::Moving
    }

    pub fn written(&self) -> u64 {
        self.written
    }

    pub fn size(&self) -> u64 {
        self.offered.size
    }

    pub(crate) fn offered(&self) -> &Facts {
        &self.offered
    }
}
