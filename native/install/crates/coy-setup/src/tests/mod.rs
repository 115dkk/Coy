//! The setup with a GitHub and a system of the tests' own (`examples/stand_in`). What Windows and Linux make of it is in `tests/`.
mod command;
mod crash;
mod for_all;
mod installing;
mod pages;
mod removing;
#[path = "../../examples/stand_in/mod.rs"]
mod stand_in;

use crate::*;
use coy_home::{Home, SignIn, Version};
use coy_release::{Error, Stop, Work};
use stand_in::{Paper, Shelf, places, v};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// A computer of its own for each test, gone when the test is over.
struct Trial {
    root: PathBuf,
    setup: Setup,
    paper: Paper,
}

impl Trial {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // With a blank and with Korean in it, as the folder of a person may have.
        let root = std::env::temp_dir().join(format!("coy setup 설치-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(root.join("person")).unwrap();
        let paper = Paper::new(&root);
        Self { setup: setup(&root, &paper, "0.1.0-pre.2", "0.1.0-pre.2"), root, paper }
    }

    /// Somebody comes with another setup, or with the same one later.
    fn again(&mut self, own: &str, newest: &str) {
        self.setup = setup(&self.root, &self.paper, own, newest);
    }

    fn install(&self) -> Result<Version, Failure> {
        self.setup.install(Some(true), &Stop::new(), &mut |_| ())
    }

    fn home(&self) -> &Home {
        &self.setup.places.home
    }

    /// Every file on this computer but what is the person's own, by its path.
    fn files(&self) -> Vec<String> {
        let mut found = Vec::new();
        let mut folders = vec![self.root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    found.push(path.strip_prefix(&self.root).unwrap().to_str().unwrap().replace('\\', "/"));
                }
            }
        }
        found.retain(|file| !file.starts_with("downloads/"));
        found.sort_unstable();
        found
    }

    /// Coy keeps the person's conversations here.
    fn has_data(&mut self) -> PathBuf {
        let data = self.setup.places.person.join(".coy");
        std::fs::create_dir_all(data.join("data").join("sessions")).unwrap();
        std::fs::write(data.join("data").join("sessions").join("1.json"), b"{}").unwrap();
        self.setup.places.data = Some(data.clone());
        data
    }

    fn runs(&self, name: &str) -> PathBuf {
        let version = self.home().state().unwrap().current().unwrap();
        let path = self.home().version(&version).join(name);
        let mut runs = self.paper.runs.lock().unwrap();
        let id = 100 + runs.programs.len() as u32;
        runs.programs.push(Program { id, path: path.clone() });
        path
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        #[cfg(windows)]
        let _ = windows_registry::CURRENT_USER.remove_tree(registry(&self.root));
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// What starts at the sign-in is the one thing that Windows keeps outside of the folder: each test has a key of its own for it.
fn registry(root: &Path) -> String {
    format!(r"Software\Coy tests\{}", root.file_name().unwrap().display())
}

/// A setup of version `own`, on a computer whose GitHub has `newest`.
fn setup(root: &Path, paper: &Paper, own: &str, newest: &str) -> Setup {
    let program = root.join("downloads").join("coy-setup.exe");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, format!("the setup of {own}")).unwrap();
    Setup {
        version: v(own),
        starter: format!("the starter of {own}").into_bytes().into(),
        terminal: format!("the terminal of {own}").into_bytes().into(),
        program,
        places: Places { sign_in: Some(SignIn::on_trial(root, &registry(root))), ..places(root, "trial") },
        for_all: None,
        source: Arc::new(Shelf::with(newest)),
        system: Arc::new(paper.clone()),
        words: negotiate(["ko"]),
    }
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}
