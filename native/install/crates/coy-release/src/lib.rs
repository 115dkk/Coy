//! Gets a newer version of Coy from GitHub and puts it beside the older one (docs/adr/0028). The desktop does it in the background, and the
//! installer puts in what it carries by the same way.
//!
//! ```no_run
//! # fn main() -> Result<(), coy_release::Error> {
//! use coy_release::{Answer, GitHub, Home, Stop, Work};
//! let Some((home, running)) = Home::of_this_program() else { return Ok(()) };
//! let asked = GitHub::new().ask(&home, &running);
//! if let Answer::Newer(release) = asked.answer {
//!     let work = Work::begin(&home)?;
//!     work.take(&release, &Stop::new(), &mut |progress| println!("{progress:?}"))?;
//!     work.tidy()?;
//! }
//! // The next start is of the new version. Ask again after `asked.again`.
//! # Ok(())
//! # }
//! ```
//!
//! In a home that all accounts share the same calls only download, and the setup puts in what came. What has to be done is another thing then:
//!
//! ```no_run
//! # use coy_release::{Home, Work};
//! # let Some((home, running)) = Home::of_this_program() else { return };
//! if let Some(version) = Work::waiting(&home) {
//!     // The person has pressed the button. This waits for as long as Windows asks and the setup works.
//!     let ended = home.put_in_for_all(&running).map(|mut setup| setup.status());
//!     println!("{version}: {ended:?}");
//! }
//! ```
//!
//! Every call here blocks, some of them for minutes, so they belong on a thread of the caller's. The crate starts one thread itself: the system
//! gives no way to end the lookup of a name, so that has a thread of its own, which is left behind when it takes too long.
//!
//! Two programs may do this at the same time. The second is told that the first is at it ([`Error::Busy`]). A program may end at any point of
//! it: what counts is one name of a folder and then one entry in `state.json`, and either is there or not.
mod archive;
mod error;
mod net;
mod proof;
mod releases;
mod room;
#[cfg(any(test, feature = "stand-in"))]
pub mod stand_in;
mod unpack;
mod work;

pub use archive::Archive;
pub use coy_home::{FELL_BACK, Home, PROGRAM, SETUP, STARTER, State, Version, version};
pub use error::Error;
pub use net::{GitHub, Stop};
pub use proof::{Checker, Proven};
pub use releases::{Answer, Asked, Asset, Release};
pub use work::{Progress, Work};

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
