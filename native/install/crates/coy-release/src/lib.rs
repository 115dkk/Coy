//! Gets a newer version of Coy from GitHub and puts it beside the older one (docs/adr/0028). The desktop does it in the background, and the
//! installer puts in what it carries by the same way.
//!
//! Every call here blocks, some of them for minutes, so they belong on a thread of the caller's. The crate starts one thread itself: the system
//! gives no way to end the lookup of a name, so that has a thread of its own, which is left behind when it takes too long.
mod error;
mod net;
mod releases;
mod room;

pub use coy_home::{FELL_BACK, Home, PROGRAM, STARTER, State, Version, version};
pub use error::Error;
pub use net::{GitHub, Stop};
pub use releases::{Answer, Asked, Asset, Release};

#[cfg(test)]
mod tests;
