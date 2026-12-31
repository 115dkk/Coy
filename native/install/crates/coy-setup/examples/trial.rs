//! The setup as people have it, on a computer that lies in one folder: `COY_TRIAL` names it, and `COY_TRIAL_KEY` a key of the registry. Shortcuts,
//! the entry and the programs are the system's own, and only GitHub is not: the version it brings is made of `stands_for_coy`. The tests in `tests/`
//! run it, and it can be tried by hand:
//!
//! ```sh
//! cargo build --examples && COY_TRIAL=/tmp/coy-trial cargo run --example trial
//! ```
//!
//! With `COY_TRIAL_REAL=1` everything goes where the setup of a release puts it, `/opt/coy` and `C:\Program Files\Coy` among it. That is for a computer
//! that one throws away, as a runner is. `COY_TRIAL_STARTER` and `COY_TRIAL_DESKTOP` name programs in place of the ones that stand for them.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod stand_in;

use coy_setup::{Places, Setup, ThisSystem, negotiate};
use stand_in::{Shelf, places, places_for_all, v};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

fn main() -> ExitCode {
    coy_setup::main(|| {
        let set = |name: &str| std::env::var(name).ok();
        let root = PathBuf::from(std::env::var_os("COY_TRIAL").expect("COY_TRIAL names a folder"));
        let program = std::env::current_exe().expect("the program knows where it lies");
        let examples = set("COY_TRIAL_PROGRAMS").map(PathBuf::from).or_else(|| program.parent().map(Path::to_owned))?;
        // Beside the examples where Cargo has built them. In the home, for removing, nobody needs it.
        let coy = std::fs::read(examples.join(format!("stands_for_coy{}", std::env::consts::EXE_SUFFIX))).unwrap_or_default();
        let or_that = |name: &str| set(name).map(|path| std::fs::read(path).expect("the program is there")).unwrap_or_else(|| coy.clone());
        let (places, for_all) = if set("COY_TRIAL_REAL").is_some() {
            (Places::usual()?, Places::for_all()?)
        } else {
            let key = set("COY_TRIAL_KEY").unwrap_or_else(|| "by hand".into());
            let there = [places(&root, &key), places_for_all(&root, &key)];
            // What Linux does not have.
            let there = there.map(|there| if cfg!(windows) { there } else { Places { desktop: None, entry: None, notifications: None, ..there } });
            std::fs::create_dir_all(&there[0].person).expect("the folder can be written to");
            there.into()
        };
        let takes = Duration::from_millis(set("COY_TRIAL_TAKES").and_then(|takes| takes.parse().ok()).unwrap_or(0));
        let newest = set("COY_TRIAL_VERSION").unwrap_or_else(|| "0.1.0-pre.2".into());
        let source = Shelf {
            desktop: or_that("COY_TRIAL_DESKTOP"),
            core: coy.clone(),
            // This very program is what each version brings along.
            setup: std::fs::read(&program).ok(),
            home_of_all: Some(for_all.home.clone()),
            takes,
            ..Shelf::with(&newest)
        };
        Some(Setup {
            version: v("0.1.0-pre.2"),
            starter: or_that("COY_TRIAL_STARTER").into(),
            terminal: or_that("COY_TRIAL_TERMINAL").into(),
            program,
            places,
            for_all: Some(for_all),
            source: Arc::new(source),
            system: Arc::new(ThisSystem),
            words: negotiate([&*set("COY_TRIAL_LANGUAGE").unwrap_or_default()]),
        })
    })
}
