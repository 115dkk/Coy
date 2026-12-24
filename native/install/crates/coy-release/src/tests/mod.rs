//! Everything here runs against [`server`], a GitHub on this computer, and [`sigstore`], which proves what the tests make. Neither the rules for
//! addresses nor the check of a proof is ever turned off: a test has other roots than a program, and otherwise the same.
mod ask;
mod proof;
mod server;
mod sigstore;

use crate::net::Wire;
use crate::releases::{self, Asset, Release, System};
use crate::{Checker, Error, GitHub, Home, Version, version};
pub(crate) use server::Here;
use server::{Reply, Server, ok, redirect, status};
use sigstore::{Run, Sigstore};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const LINUX: System = System { key: "linux-x64", ending: "tar.gz" };
const WINDOWS: System = System { key: "win32-x64", ending: "zip" };
/// The one that a test uses that is not about archives. Windows gets its programs into the archive under their names there.
const HERE: System = if cfg!(windows) { WINDOWS } else { LINUX };

fn v(text: &str) -> Version {
    version(text).unwrap()
}

/// A home of its own for each test, gone when the test is over.
struct Trial(Home);

impl Trial {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("coy-release-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let trial = Self(Home::at(std::env::temp_dir().join(name)));
        std::fs::create_dir_all(trial.0.root()).unwrap();
        trial
    }

    /// With versions that are there already, the last of which is to be started and works.
    fn with(versions: &[&str]) -> Self {
        let trial = Self::new();
        for version in versions {
            std::fs::create_dir_all(trial.0.version(&v(version))).unwrap();
            std::fs::write(trial.0.program(&v(version)), b"").unwrap();
            let mut held = trial.0.hold(Duration::from_secs(5)).unwrap();
            held.state.switch_to(&v(version), None);
            held.keep().unwrap();
            drop(held);
            trial.0.arrived(&v(version)).unwrap();
        }
        trial
    }

    fn current(&self) -> Option<Version> {
        self.0.state().unwrap().current()
    }

    fn downloads(&self) -> Vec<String> {
        names(&self.0.downloads())
    }

    fn versions(&self) -> Vec<String> {
        names(&self.0.versions())
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0.root());
    }
}

fn names(folder: &std::path::Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries.map(|entry| entry.file_name().into_string().unwrap()).collect();
    names.sort_unstable();
    names
}

fn wire(here: &Here) -> Wire {
    Wire { system: HERE, silence: Duration::from_secs(20), here: Some(here.clone()), ..Wire::default() }
}
