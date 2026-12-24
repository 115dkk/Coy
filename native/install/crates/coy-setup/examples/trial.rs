//! The setup as people have it, on a computer that lies in one folder: `COY_TRIAL` names it, and `COY_TRIAL_KEY` a key of the registry. Shortcuts,
//! the entry and the programs are the system's own, and only GitHub is not: the version it brings is made of `stands_for_coy`. The tests in `tests/`
//! run it, and it can be tried by hand:
//!
//! ```sh
//! cargo build --examples && COY_TRIAL=/tmp/coy-trial cargo run --example trial
//! ```
#![cfg_attr(windows, windows_subsystem = "windows")]

mod stand_in;

use coy_setup::{Setup, ThisSystem, negotiate};
use stand_in::{Shelf, places, v};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    coy_setup::main(|| {
        let set = |name: &str| std::env::var(name).ok();
        let root = PathBuf::from(std::env::var_os("COY_TRIAL").expect("COY_TRIAL names a folder"));
        let program = std::env::current_exe().expect("the program knows where it lies");
        let examples = set("COY_TRIAL_PROGRAMS").map(PathBuf::from).or_else(|| program.parent().map(Path::to_owned))?;
        // Beside the examples where Cargo has built them. In the home, for removing, nobody needs it.
        let coy = std::fs::read(examples.join(format!("stands_for_coy{}", std::env::consts::EXE_SUFFIX))).unwrap_or_default();
        let mut places = places(&root, &set("COY_TRIAL_KEY").unwrap_or_else(|| "by hand".into()));
        if cfg!(not(windows)) {
            // What Linux does not have.
            (places.desktop, places.entry, places.notifications) = (None, None, None);
        }
        std::fs::create_dir_all(&places.person).expect("the folder can be written to");
        let takes = Duration::from_millis(set("COY_TRIAL_TAKES").and_then(|takes| takes.parse().ok()).unwrap_or(0));
        let newest = set("COY_TRIAL_VERSION").unwrap_or_else(|| "0.1.0-pre.2".into());
        Some(Setup {
            version: v("0.1.0-pre.2"),
            starter: coy.clone().into(),
            program,
            places,
            source: Box::new(Shelf { desktop: coy.clone(), core: coy, takes, ..Shelf::with(&newest) }),
            system: Box::new(ThisSystem),
            words: negotiate([&*set("COY_TRIAL_LANGUAGE").unwrap_or_default()]),
        })
    })
}
