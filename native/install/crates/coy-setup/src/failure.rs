//! Why it did not go on, told apart by what a person can do about it.
use crate::plan::PAGE;
use crate::words::{Words, fill};
use coy_release::Error;
use std::io::ErrorKind;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Getting(Error),
    /// GitHub has neither a newer version nor the one of this setup.
    NoVersion,
    /// The folder for Coy holds something else.
    NotOurs(PathBuf),
    /// Coy works on so many tasks, and nobody has agreed yet that they are stopped.
    Working(usize),
    /// Coy runs and did not close.
    StillOpen,
    NotDeleted(PathBuf),
    NotStarted,
    /// This setup was built without a starter, as those of the tests are. It installs nothing.
    NoStarter,
    /// What all accounts share takes an administrator's rights, and this program has none and got none.
    NoRights,
    /// Coy runs in another account, whose programs nobody can ask to end from here.
    InUse,
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            // Nobody writes to the folder of a version while a program runs from it.
            Error::NotWritable { why: ErrorKind::ResourceBusy, .. } => Self::StillOpen,
            error => Self::Getting(error),
        }
    }
}

impl Failure {
    /// The heading and what to do.
    pub fn say(&self, words: &Words) -> [String; 2] {
        let folder = |[heading, text]: [&str; 2], path: &PathBuf| [heading.to_owned(), fill(text, &[("folder", &path.display().to_string())])];
        match self {
            Self::Getting(Error::NoRoom { folder, missing }) => {
                let [heading, text] = words.no_room;
                [heading.into(), fill(text, &[("folder", &folder.display().to_string()), ("size", &words.at_least(*missing))])]
            }
            Self::Getting(Error::NotWritable { path, .. }) => folder(words.not_writable, path),
            Self::NotOurs(path) => folder(words.not_ours, path),
            Self::NotDeleted(path) => folder(words.not_deleted, path),
            Self::Getting(Error::Unreachable | Error::Stopped) => words.offline.map(Into::into),
            Self::Getting(Error::TooManyQuestions) => words.too_many.map(Into::into),
            Self::Getting(Error::Clock) => words.clock.map(Into::into),
            Self::Getting(Error::Busy) => words.busy.map(Into::into),
            Self::Getting(Error::Damaged) => words.damaged.map(Into::into),
            Self::Getting(Error::Unproven) => words.unproven.map(Into::into),
            Self::Getting(Error::Unfit) => words.too_old.map(Into::into),
            Self::NoVersion => words.no_version.map(Into::into),
            Self::Working(count) => [words.still_open[0].into(), fill(words.work_ends, &[("count", &count.to_string())])],
            Self::StillOpen => words.still_open.map(Into::into),
            Self::NotStarted => words.not_started.map(Into::into),
            Self::NoRights => words.no_rights.map(Into::into),
            Self::InUse => words.in_use.map(Into::into),
            Self::NoStarter => ["This setup installs nothing".into(), format!("It was built without the program that starts Coy. Get one from {PAGE}.")],
        }
    }

    /// Whether the page with the releases is of use, and trying the same again is not.
    pub fn needs_page(&self) -> bool {
        matches!(self, Self::Getting(Error::Unproven | Error::Unfit) | Self::NoVersion | Self::NoStarter)
    }

    /// Something may be wrong with Coy itself, or somebody is up to no good.
    pub fn is_grave(&self) -> bool {
        matches!(self, Self::Getting(Error::Unproven))
    }

    /// How the program ends without a window. winget and administrators tell these numbers apart, so none ever changes its meaning (README.md).
    pub fn code(&self) -> u8 {
        match self {
            Self::Getting(Error::Stopped) => 3,
            Self::Getting(Error::Unreachable) => 10,
            Self::Getting(Error::TooManyQuestions) => 11,
            Self::Getting(Error::Clock) => 12,
            Self::Getting(Error::NoRoom { .. }) => 13,
            Self::Getting(Error::NotWritable { .. }) => 14,
            Self::Getting(Error::Busy) => 15,
            Self::Getting(Error::Damaged) => 16,
            Self::Getting(Error::Unproven) => 17,
            Self::Getting(Error::Unfit) => 18,
            Self::NoVersion => 19,
            Self::NotOurs(_) => 20,
            Self::Working(_) => 21,
            Self::StillOpen => 22,
            Self::NotDeleted(_) => 23,
            Self::NotStarted => 24,
            Self::NoStarter => 25,
            Self::NoRights => 26,
            Self::InUse => 27,
        }
    }
}
