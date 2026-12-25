//! One Coy for each core (docs/adr/0033). The first start holds a lock in the folder where the core says how it is reached, and every later one
//! hands over what it was started with and ends.
//!
//! ```text
//! desktop.lock          held by the Coy that runs, for as long as it runs
//! desktop.sock          where it can be reached; on Windows that is a pipe, which has its name from the folder
//! desktop.silent.lock   held by the start that tells the person that the Coy that runs does not answer
//! ```
//!
//! A start goes by two things at once: whether the lock is free, and whether somebody answers. Somebody who answers is there, also when a
//! program that tidies up temporary files has taken the lock away from under them. If nobody answers and the lock is held, somebody is on their
//! way, and a start waits for them however long that takes: it never becomes a second Coy because it has lost its patience.
//!
//! [`Gate`] decides what a start becomes, [`Door`] is the side of the one that runs, and [`words`] is what the two say to each other. They may
//! be of different versions, so that only ever grows.
//!
//! A Coy that runs without a window is seen by its icon ([`tray`]).
mod door;
mod gate;
#[cfg_attr(unix, path = "place/unix.rs")]
#[cfg_attr(windows, path = "place/windows.rs")]
mod place;
mod process;
pub mod tray;
pub mod words;

pub use door::{Door, STUCK_CODE, Visit};
pub use gate::{Entered, Gate, Look, Silent};
pub use process::{become_program, end_other, programs};
pub use words::Given;
