//! Gets a newer version of Coy from GitHub and puts it beside the older one (docs/adr/0028). The desktop does it in the background, and the
//! installer puts in what it carries by the same way.
//!
//! Every call here blocks, some of them for minutes, so they belong on a thread of the caller's. The crate starts one thread itself: the system
//! gives no way to end the lookup of a name, so that has a thread of its own, which is left behind when it takes too long.
mod archive;
mod error;
mod net;
mod proof;
mod releases;
mod room;

pub use archive::Archive;
pub use coy_home::{FELL_BACK, Home, PROGRAM, STARTER, State, Version, version};
pub use error::Error;
pub use net::{GitHub, Stop};
pub use proof::{Checker, Proven};
pub use releases::{Answer, Asked, Asset, Release};

/// Tests end the process here, as a crash or a power cut would. Nothing of it is in a program.
#[cfg(test)]
fn step(name: &str) {
    if std::env::var_os("COY_TEST_ENDS_AT").is_some_and(|at| at == name) {
        std::process::abort();
    }
}

#[cfg(not(test))]
#[inline(always)]
fn step(_: &str) {}

#[cfg(test)]
mod tests;
