//! The one file that a person downloads: it installs Coy for them alone, puts it right, and takes it away again (docs/adr/0028, decision 6).
//!
//! The parts that decide something know neither a window nor a registry: `plan` is what there is to make, and `install` and `remove` make it and
//! take it away. Behind the seam `system` lies Linux (`linux`).
// The stand-ins of the tests are shared with the examples, which know this library by its name.
#[cfg(test)]
extern crate self as coy_setup;

mod failure;
mod install;
#[cfg(not(windows))]
mod linux;
mod plan;
mod remove;
mod system;
mod words;

pub use failure::Failure;
pub use install::{Found, Free, FromGitHub, Source, Step};
pub use plan::{COPY, Entry, File, Holds, IDENTITY, PAGE, Places, Shortcut, Value};
pub use remove::Left;
pub use system::{Program, System};
pub use words::{ALL as LANGUAGES, Words, negotiate};

#[cfg(not(windows))]
pub use linux::ThisSystem;

use coy_home::Version;
use std::borrow::Cow;
use std::path::PathBuf;

/// The root package manifest, whose version the release workflow sets before it builds anything (the desktop reads it the same way).
const PACKAGE: &str = include_str!("../../../../../package.json");
/// The starter that the build handed over in `COY_SETUP_STARTER`, or nothing (build.rs).
const STARTER: &[u8] = include_bytes!(env!("COY_SETUP_STARTER_FILE"));

/// What a setup works with. The program has one of these, [`usual`](Self::usual), and a test has others.
pub struct Setup {
    pub version: Version,
    /// The program that a shortcut names. A setup without one installs nothing.
    pub starter: Cow<'static, [u8]>,
    /// This program, which is put into the home for removing.
    pub program: PathBuf,
    pub places: Places,
    pub source: Box<dyn Source>,
    pub system: Box<dyn System>,
    pub words: &'static Words,
}

impl Setup {
    /// `None` if the system does not say where this person's files are.
    pub fn usual() -> Option<Self> {
        Some(Self {
            version: own_version(),
            starter: Cow::Borrowed(STARTER),
            program: std::env::current_exe().ok()?,
            places: Places::usual()?,
            source: Box::new(FromGitHub),
            system: Box::new(ThisSystem),
            words: words::negotiate(languages().iter().map(String::as_str)),
        })
    }
}

fn own_version() -> Version {
    let manifest: serde_json::Value = serde_json::from_str(PACKAGE).expect("the root package.json can be read");
    manifest["version"].as_str().and_then(coy_home::version).expect("the root package.json has a version")
}

/// The languages of the person's system, the one that they like best first.
fn languages() -> Vec<String> {
    linux::languages()
}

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
