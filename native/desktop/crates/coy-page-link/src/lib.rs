//! What the desktop and the engine say to each other about one page, beside its frames (docs/adr/0009).
//!
//! Frames, pointer, keys, the input method and the size go through `coy-frame-channel`. Everything else is a line of JSON over a TCP
//! connection of this computer: [`PageServer`] is the engine's end, [`PageClient`] the desktop's. The core hands the desktop the address and
//! a token for it. Either end may be the newer one, so a message it does not know is skipped.
//!
//! Text goes in once: a letter is either the `text` of a key or what the input method commits, never both. A paste is [`ToEngine::Paste`] and
//! not the key for it.
//!
//! There are two engines ([`Shows`]), one for pages of this computer and one for the web, and [`Shows::place`] decides which addresses each may
//! load. Whoever opens an address that came as [`ToDesktop::Elsewhere`] asks [`side`] whose it is. A desktop that knows the engine of this
//! computer alone asks [`place`]: only [`Place::Elsewhere`] is for the person's browser.
//!
//! Neither tells the other where the frames and the files that were picked lie: each finds the [`Folders`] by itself.
mod address;
mod client;
mod folders;
mod link;
mod message;
mod server;

pub use address::{Place, Shows, Side, Typed, address_typed, at_home, place, side};
pub use client::{Incoming, PageClient};
pub use folders::Folders;
pub use link::{End, LONGEST_LINE, SendError};
pub use message::{Choice, Dialog, DialogKind, Edit, Facts, Files, Menu, Row, ToDesktop, ToEngine};
pub use server::{Heard, PageServer};
