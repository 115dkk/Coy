//! Coy for all accounts of the computer (docs/adr/0028): what the program does that a person has started, which never gets an administrator's
//! rights. It has the computer's part done by a second one, for which the system asks the person, and does the person's part itself: it closes
//! their Coy where that is in the way, and takes away what is theirs. The second program knows nothing of any person (`Places::for_all`).
use crate::arguments::COMPUTERS_PART;
use crate::install::{Found, Step};
use crate::pages::Heard;
use crate::{Failure, Places, Setup};
use coy_release::{Error, Home, Stop, Work};
use std::ffi::OsString;
use std::path::Path;

/// What is to be done with the Coy that all accounts share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Also takes away the Coy that this person has for themselves alone. Where Coy is there for all accounts already, that is all it does.
    Install {
        on_desktop: bool,
    },
    Repair,
    /// `with_data` is about this person's own.
    Remove {
        with_data: bool,
    },
}

/// How the second program ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    Well,
    /// Nothing went wrong, and nothing was done: the person has said no, to the system or to the second program.
    No,
    /// It has said itself what went wrong.
    Badly(u8),
}

impl Setup {
    /// The setup that does the computer's part. It has nothing to do with this person. `None` where the system has no place for that.
    pub fn for_the_computer(&self) -> Option<Self> {
        Some(Self { places: self.for_all.clone()?, for_all: None, ..self.clone() })
    }

    /// Whether a Coy is there for this person alone.
    pub(crate) fn has_its_own(&self) -> bool {
        matches!(self.found(), Found::There(_) | Found::Unfinished)
    }

    /// Whether this setup is about the Coy of all accounts, which it is as soon as there is one. But a program for removing Coy is about the one
    /// that it lies beside.
    pub(crate) fn is_about_all(&self, asked: bool) -> bool {
        let Some(computer) = self.for_the_computer() else { return false };
        let lies_in = |places: &Places| match (self.program.canonicalize(), places.home.root().canonicalize()) {
            (Ok(program), Ok(home)) => program.starts_with(home),
            _ => false,
        };
        asked || lies_in(&computer.places) || !lies_in(&self.places) && matches!(computer.found(), Found::There(_) | Found::Unfinished)
    }

    /// Changes what all accounts share, and does this person's part of it. `end_work` is whether the tasks of their Coy may be stopped.
    pub fn change_for_all(&self, change: Change, end_work: bool, stop: &Stop, seen: &mut dyn FnMut(Step)) -> Result<Heard, Failure> {
        let computer = self.for_the_computer().ok_or(Failure::NoRights)?;
        // The first program may have got further the last time than the person's part, or another account was faster.
        let is_done = match (change, computer.found()) {
            (Change::Install { .. }, Found::There(_)) => true,
            (Change::Remove { .. }, there) => there == Found::Nothing,
            _ => false,
        };
        if !is_done {
            // Nobody replaces or deletes a program that runs, and the second program cannot ask this person's Coy to end.
            if !matches!(change, Change::Install { .. }) {
                seen(Step::Closing);
                computer.close(end_work)?;
            }
            if self.system.is_administrator() {
                match change {
                    Change::Install { on_desktop } => computer.install(Some(on_desktop), stop, seen).map(drop),
                    Change::Repair => computer.repair(end_work, stop, seen).map(drop),
                    Change::Remove { .. } => computer.remove(false, end_work, seen).map(drop),
                }?;
            } else {
                seen(Step::InAnotherWindow);
                let code = match self.has_done(&switches(change))? {
                    Ended::Well => None,
                    Ended::No => Some(3),
                    Ended::Badly(code) => Some(code),
                };
                if let Some(code) = code {
                    return Ok(Heard::Back { code, own: self.found(), all: computer.found() });
                }
            }
        }
        match change {
            Change::Install { .. } => self.give_way(end_work, seen).map(|()| Heard::Installed),
            Change::Repair => Ok(Heard::Installed),
            Change::Remove { with_data } => {
                seen(Step::Deleting);
                self.forget_what_was_shared(computer.places.home.root(), with_data).map(Heard::Removed)
            }
        }
    }

    /// Has the second program put in what Coy has downloaded into `folder`. There is no page of the first one: Coy has started it, says what goes
    /// on, and starts again itself when nothing is in the way.
    pub(crate) fn has_taken(&self, folder: &Path) -> Result<Ended, Failure> {
        let computer = self.for_the_computer().ok_or(Failure::NoRights)?;
        let waits = Work::fetched(folder).ok_or(Failure::NoVersion)?;
        // Nobody is asked for rights that are not needed.
        if computer.places.home.state().unwrap_or_default().current().is_some_and(|current| current >= waits) {
            return Ok(Ended::Well);
        }
        let ended = self.has_done(&["--take".into(), folder.into()]);
        // The second program deletes nothing of a person's, and says that a damaged file is gone. So it goes here, and Coy brings it anew.
        let is_of_no_use = [Error::Damaged, Error::Unproven].map(|error| Failure::Getting(error).code());
        if matches!(ended, Ok(Ended::Badly(code)) if is_of_no_use.contains(&code)) {
            let home = Home::at(computer.places.home.root());
            let home = self.places.part.iter().fold(home, |home, part| home.with_part(part));
            match Work::begin(&home) {
                Ok(work) => work.forget_downloads(),
                Err(error) => log::info!("what was downloaded stays: {error}"),
            }
        }
        ended
    }

    /// Has the second program do the computer's part, and waits for it.
    pub(crate) fn has_done(&self, switches: &[OsString]) -> Result<Ended, Failure> {
        let arguments: Vec<_> = ["--all-accounts".into(), COMPUTERS_PART.into()].into_iter().chain(switches.iter().cloned()).collect();
        match self.system.as_administrator(&self.program, &arguments) {
            Ok(Some(0)) => Ok(Ended::Well),
            Ok(None | Some(3)) => Ok(Ended::No),
            Ok(Some(code)) => {
                log::info!("the second program ended with {code}");
                Ok(Ended::Badly(code))
            }
            Err(error) => {
                log::warn!("the second program did not start: {error}");
                Err(Failure::NoRights)
            }
        }
    }

    /// Takes the Coy away that is there for this person alone. The one for all accounts goes on with their conversations and settings, and with what
    /// Coy has put elsewhere for them.
    fn give_way(&self, end_work: bool, seen: &mut dyn FnMut(Step)) -> Result<(), Failure> {
        if !self.has_its_own() {
            return Ok(());
        }
        let places = Places { data: None, leftovers: Vec::new(), notifications: None, ..self.places.clone() };
        Self { places, for_all: None, ..self.clone() }.remove(false, end_work, seen).map(drop)
    }
}

pub(crate) fn switches(change: Change) -> Vec<OsString> {
    let switch = match change {
        Change::Install { on_desktop } => on_desktop.then_some("--desktop-shortcut"),
        Change::Repair => Some("--repair"),
        Change::Remove { .. } => Some("--uninstall"),
    };
    switch.into_iter().map(OsString::from).collect()
}
