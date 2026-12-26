//! Everything here runs against a GitHub on this computer and a Sigstore that proves what the tests make (`stand_in`). Neither the rules for
//! addresses nor the check of a proof is ever turned off: a test has other roots than a program, and otherwise the same.
mod archives;
mod ask;
mod crash;
mod download;
mod proof;
mod shared;
mod tidy;
mod unpack;

use crate::net::Wire;
use crate::releases::{self, Asset, Release, System};
use crate::room::Room;
use crate::stand_in::server::{Here, Question, Reply, Server, ok, part, redirect, status};
use crate::stand_in::sigstore::{Run, Sigstore};
use crate::{Checker, Error, GitHub, Home, PROGRAM, SETUP, Stop, Version, Work, version};
use archives::{Entry, file, folder, program, tar_gz, zip};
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

/// Bytes that do not get smaller, and are the same each time.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as u8
    })
    .take(length)
    .collect()
}

/// What an archive of this version holds: a desktop, a core of some size, and a folder that is named after what is in it, as PowerShell does it.
fn contents(version: &str, system: System) -> Vec<Entry> {
    let top = system.folder(&v(version));
    vec![
        folder(&top),
        program(&format!("{top}/{PROGRAM}"), format!("the desktop of {version}").as_bytes()),
        file(&format!("{top}/core/assets/a template.pptx"), &noise(3000)),
        program(&format!("{top}/core/coyd"), &noise(700_000)),
        folder(&format!("{top}/core/assets")),
    ]
}

fn pack(system: System, entries: &[Entry]) -> Vec<u8> {
    if system == WINDOWS { zip(entries, false) } else { tar_gz(entries) }
}

/// A version that was released: its files, and what GitHub says about it.
#[derive(Clone)]
struct Released {
    release: Release,
    archive: Vec<u8>,
    proof: Vec<u8>,
}

impl Released {
    fn new(sigstore: &Sigstore, version: &str) -> Self {
        Self::of(sigstore, version, HERE, pack(HERE, &contents(version, HERE)))
    }

    fn of(sigstore: &Sigstore, version: &str, system: System, archive: Vec<u8>) -> Self {
        let name = system.archive(&v(version));
        let proof = sigstore.prove(&Run::that_made(&name, &archive));
        let release = Release {
            version: v(version),
            trial: true,
            archive: Asset { name, size: archive.len() as u64 },
            proof: Asset { name: releases::proof(&v(version)), size: proof.len() as u64 },
        };
        Self { release, archive, proof }
    }

    /// GitHub's answer for each address of this release: it leads to another host, which has the file.
    fn answer(&self, question: &Question) -> Reply {
        let name = question.path.split('?').next().unwrap().rsplit('/').next().unwrap();
        let file = [(&self.release.archive.name, &self.archive), (&self.release.proof.name, &self.proof)].into_iter().find(|(file, _)| *file == name);
        match (&*question.host, file) {
            ("github.com", Some(_)) if question.path == format!("/115dkk/Coy/releases/download/v{}/{name}", self.release.version) => {
                redirect(format!("https://objects.githubusercontent.com/files/{name}?key=secret"))
            }
            ("objects.githubusercontent.com", Some((_, bytes))) => part(question, bytes),
            _ => status(404),
        }
    }

    fn is_archive(&self, question: &Question) -> bool {
        question.host == "objects.githubusercontent.com" && question.path.contains(&self.release.archive.name)
    }
}

/// The work of a program, with the tests' GitHub and Sigstore in place of the real ones.
fn work(home: &Home, here: &Here, sigstore: &Sigstore) -> Work {
    let mut work = Work::begin(home).unwrap();
    work.checker = Checker::with(&sigstore.roots());
    work.wire = wire(here);
    work.room = ENOUGH;
    work
}

/// A test is not to fail because the disk that it runs on is nearly full.
const ENOUGH: Room = Room { kept: 0, every: 100_000, free: |_| Ok(1 << 60) };

fn wire(here: &Here) -> Wire {
    Wire { system: HERE, silence: Duration::from_secs(20), here: Some(here.clone()), ..Wire::default() }
}

fn take(work: &Work, release: &Release) -> Result<(), Error> {
    work.take(release, &Stop::new(), &mut |_| ())
}

/// The version is there, whole, and is the one to be started. Nothing else was left behind.
#[track_caller]
fn assert_taken(trial: &Trial, version: &str) {
    assert_eq!(trial.current(), Some(v(version)));
    let folder = trial.0.version(&v(version));
    assert_eq!(std::fs::read(folder.join(PROGRAM)).unwrap(), format!("the desktop of {version}").as_bytes());
    assert_eq!(std::fs::read(folder.join("core/coyd")).unwrap(), noise(700_000));
    assert_eq!(std::fs::read(folder.join("core/assets/a template.pptx")).unwrap(), noise(3000));
    assert_eq!(names(&folder), ["core", PROGRAM]);
    assert_eq!(trial.downloads(), [""; 0]);
    assert!(trial.versions().iter().all(|name| !name.starts_with('.')), "{:?}", trial.versions());
}
