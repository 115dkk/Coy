//! Why it did not go on.
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Why it did not go on, told apart by what a person can do about it. What a library or the system said about it is in the log.
///
/// After every one of them the version that was there is still the one to be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Another window or the installer is at it already. Nothing to do: it will be there when that one is through.
    Busy,
    /// The caller asked to stop. What came down so far is kept, and the next time goes on from there.
    Stopped,
    /// GitHub is not there, or does not give what it should. Nothing to do but try later, which goes on from where this stopped.
    Unreachable,
    /// GitHub takes no more questions from this address for a while. Many people can share one.
    TooManyQuestions,
    /// The clock of this computer is wrong, so that neither GitHub's certificate nor the proof can be right. The person has to set it.
    Clock,
    /// The disk that `folder` is on has too little room. So many bytes have to be freed.
    NoRoom { folder: PathBuf, missing: u64 },
    /// Nothing can be written here, for a reason other than room. The person has to see to the folder's rights, or to the disk.
    NotWritable { path: PathBuf, why: io::ErrorKind },
    /// What came down is not what was made. It is thrown away, and the next time gets it anew.
    Damaged,
    /// Nothing shows that Coy's release workflow made this version. It may be false. It may also be right, and this Coy is so old that it cannot
    /// check it any more, which nobody can tell from here. Nothing was unpacked. The person can get it by hand from the release's page.
    Unproven,
    /// Coy's workflow made it, but this Coy cannot unpack it. The person can get it by hand from the release's page.
    Unfit,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("another window or the installer is bringing Coy up to date already"),
            Self::Stopped => f.write_str("stopped, and the next time goes on from here"),
            Self::Unreachable => f.write_str("GitHub cannot be reached; try again later"),
            Self::TooManyQuestions => f.write_str("GitHub takes no more questions from this address for a while; try again later"),
            Self::Clock => f.write_str("the clock of this computer is wrong; set it and try again"),
            Self::NoRoom { folder, missing } => {
                write!(f, "too little room on the disk of {}: free {} MB and try again", folder.display(), missing.div_ceil(1_000_000))
            }
            Self::NotWritable { path, why } => write!(f, "{} cannot be written: {why}", path.display()),
            Self::Damaged => f.write_str("what came down was damaged and is gone; try again"),
            Self::Unproven => f.write_str("nothing shows that Coy's release workflow made this version; get it by hand from its page"),
            Self::Unfit => f.write_str("this Coy cannot unpack that version; get it by hand from its page"),
        }
    }
}

impl std::error::Error for Error {}

/// What it means for a person that the system did not write to `path`.
pub(crate) fn writing(path: &Path) -> impl FnOnce(io::Error) -> Error {
    move |error| {
        log::warn!("{}: {error}", path.display());
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                Error::NoRoom { folder: path.parent().unwrap_or(path).to_owned(), missing: crate::room::KEPT_FREE }
            }
            // The one who has the state or the home did not let go of it.
            io::ErrorKind::WouldBlock => Error::Busy,
            why => Error::NotWritable { path: path.to_owned(), why },
        }
    }
}
