//! One file from one Coy to another (ADR 0027): of any size, over a stream that is already secured, going on where it stopped
//! after any break. Nothing here knows what a phone, a session or a window is.
//!
//! - [`Offer`]: what one side tells the other of a file. It goes over the conversation, not over the stream of the bytes.
//! - [`wire`]: the messages on that stream.
//! - [`open()`] and [`read_open`]: the first message, which says which offer a connection is for. [`refuse`] and
//!   [`already_landed`] are a listener's short answers to it.
//! - [`send()`] and [`receive()`]: one connection from `Open` to the end, with a [`Source`] or a [`Store`]. Neither dials again:
//!   [`Ended::worth_another_try`] says whether the caller should.
//! - [`Control`] and [`Progress`]: what a caller can do to a transfer, and what it sees of it.
//! - [`give_way`]: the receiving side's rule for a transfer that shares its line with a conversation.
//! - [`Volume`]: how much of a disk files may take. The receiving side goes by it before the first byte and while it writes.
//!
//! Bytes come in order, so what is missing is always the end of the file, and one number says where to go on. Before a transfer
//! goes on, both sides compare the source's facts and the last piece the receiver holds, so bytes of two versions are never
//! mixed. The receiver grants what may be sent from what it has written: neither side ever holds more than the window.
//!
//! No runtime is started and no thread is made: the blocking calls of a source or a store run where the caller's [`Worker`] puts
//! them. The crate builds for Android too.

mod control;
mod ended;
mod ends;
mod job;
mod line;
mod name;
mod offer;
mod open;
mod pace;
mod receive;
mod receiver;
mod send;
mod sender;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod volume;
pub mod wire;

pub use control::Control;
pub use control::DEFAULT_WINDOW;
#[cfg(any(test, feature = "test-support"))]
pub use control::Measures;
pub use control::Progress;
pub use control::State;
pub use ended::Ended;
pub use ended::Side;
pub use ends::Held;
pub use ends::Landed;
pub use ends::Source;
pub use ends::Store;
pub use ends::Worker;
pub use line::ALIVE_AFTER;
pub use line::SILENCE;
pub use name::MAX_NAME_BYTES;
pub use name::MAX_NOTE_CHARS;
pub use name::clean_file_name;
pub use name::clean_note;
pub use name::other_name;
pub use offer::Facts;
pub use offer::From;
pub use offer::MAX_STAMP_CHARS;
pub use offer::Offer;
pub use offer::OfferId;
pub use offer::SIZE_END;
pub use offer::Stamp;
pub use open::STEP;
pub use open::already_landed;
pub use open::open;
pub use open::read_open;
pub use open::refuse;
pub use pace::LEAST_WINDOW;
pub use pace::give_way;
pub use receive::receive;
pub use send::Sent;
pub use send::send;
pub use volume::Volume;
pub use wire::Open;
pub use wire::Role;
pub use wire::Why;
