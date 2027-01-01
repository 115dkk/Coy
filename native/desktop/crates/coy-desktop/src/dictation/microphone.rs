//! The microphone as this screen needs it, so that a test has one that is none.

use std::time::Duration;

use coy_microphone::Take;
pub use coy_microphone::Trouble;

pub trait Microphone: Send + Sync {
    /// Opens it and begins to record at once. That waits for the first sound, so it is not for the thread of the windows.
    fn open(&self, limit: Duration) -> Result<Box<dyn Capture>, Trouble>;
}

/// A microphone that is open. To drop it throws away what it has heard.
pub trait Capture: Send {
    /// How loud it is, from 0 to 1.
    fn level(&self) -> f32;
    fn length(&self) -> Duration;
    /// It has recorded as much as it may.
    fn is_full(&self) -> bool;
    /// It went away in the middle. What it had heard is still there.
    fn has_failed(&self) -> Option<Trouble>;
    fn finish(self: Box<Self>) -> Heard;
}

/// What was said, in memory alone.
pub struct Heard {
    pub length: Duration,
    /// Nothing but the noise of the room.
    pub is_silent: bool,
    /// Makes the file that the core takes. A long one takes a moment.
    pub file: Box<dyn FnOnce() -> Vec<u8> + Send>,
}

/// The system's default one.
pub struct System;

impl Microphone for System {
    fn open(&self, limit: Duration) -> Result<Box<dyn Capture>, Trouble> {
        coy_microphone::start(limit).map(|take| Box::new(take) as Box<dyn Capture>)
    }
}

impl Capture for Take {
    fn level(&self) -> f32 {
        Take::level(self)
    }

    fn length(&self) -> Duration {
        Take::length(self)
    }

    fn is_full(&self) -> bool {
        Take::is_full(self)
    }

    fn has_failed(&self) -> Option<Trouble> {
        Take::has_failed(self)
    }

    fn finish(self: Box<Self>) -> Heard {
        let recording = Take::finish(*self);
        Heard { length: recording.length(), is_silent: recording.is_silent(), file: Box::new(move || recording.into_wav()) }
    }
}
