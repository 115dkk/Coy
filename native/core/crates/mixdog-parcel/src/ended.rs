//! How a transfer ends before the file is there.

use std::fmt;
use std::io;

use crate::wire::Frame;
use crate::wire::Stop;
use crate::wire::Why;
use crate::wire::WireError;

/// Which side ended it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// This one.
    Here,
    /// The one at the other end of the stream.
    There,
}

/// Why a transfer ended without its file. What the receiver holds stays, except after `Changed` and `Cancelled`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The connection is gone, or nothing came over it for too long. The text is for a log.
    Broken(String),
    /// One of the sides ended it.
    Stopped { why: Why, by: Side, detail: Option<String> },
}

impl Ended {
    /// Whether to dial again. Everything else needs a person, a new offer or a repaired program first.
    pub fn worth_another_try(&self) -> bool {
        matches!(self, Self::Broken(_) | Self::Stopped { why: Why::Later, .. })
    }

    /// `None` for a broken connection.
    pub fn why(&self) -> Option<Why> {
        match self {
            Self::Broken(_) => None,
            Self::Stopped { why, .. } => Some(*why),
        }
    }

    pub(crate) fn here(why: Why, detail: impl fmt::Display) -> Self {
        Self::Stopped { why, by: Side::Here, detail: Some(detail.to_string()) }
    }

    pub(crate) fn cancelled() -> Self {
        Self::Stopped { why: Why::Cancelled, by: Side::Here, detail: None }
    }

    pub(crate) fn protocol(detail: impl fmt::Display) -> Self {
        Self::here(Why::Protocol, detail)
    }

    pub(crate) fn out_of_turn(frame: &Frame) -> Self {
        Self::protocol(format_args!("{} was not due", frame.name()))
    }

    pub(crate) fn there(stop: &Stop) -> Self {
        Self::Stopped { why: stop.why, by: Side::There, detail: stop.detail().map(str::to_owned) }
    }

    pub(crate) fn broken(error: &io::Error) -> Self {
        Self::Broken(error.to_string())
    }

    /// The store could not take the bytes.
    pub(crate) fn unwritable(error: &io::Error) -> Self {
        let full = matches!(error.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded);
        Self::here(if full { Why::NoSpace } else { Why::Unwritable }, error)
    }

    pub(crate) fn unreadable(error: &io::Error) -> Self {
        Self::here(Why::Unreadable, error)
    }

    /// Whether what the receiver holds is of no more use.
    pub(crate) fn leaves_nothing(&self) -> bool {
        matches!(self.why(), Some(Why::Changed | Why::Cancelled))
    }

    /// What the other side has to hear of it, if it is there and does not know.
    pub(crate) fn last_word(&self) -> Option<Frame> {
        match self {
            Self::Stopped { why, by: Side::Here, detail } => Some(Frame::Stop(Stop::new(*why, detail.as_deref()))),
            _ => None,
        }
    }
}

impl From<WireError> for Ended {
    fn from(error: WireError) -> Self {
        Self::protocol(error)
    }
}

impl fmt::Display for Ended {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (why, by, detail) = match self {
            Self::Broken(detail) => return write!(formatter, "the connection broke: {detail}"),
            Self::Stopped { why, by, detail } => (why, by, detail),
        };
        formatter.write_str(match by {
            Side::Here => "this side ended it: ",
            Side::There => "the other side ended it: ",
        })?;
        formatter.write_str(match why {
            Why::Cancelled => "it was cancelled",
            Why::Later => "not now",
            Why::Changed => "the file changed",
            Why::NoSpace => "there is no room for the file",
            Why::Unreadable => "the file cannot be read",
            Why::Unwritable => "the file cannot be written",
            Why::UnknownOffer => "there is no such offer",
            Why::Protocol => "the messages were not kept to",
        })?;
        detail.as_ref().map_or(Ok(()), |detail| write!(formatter, " ({detail})"))
    }
}

impl std::error::Error for Ended {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_break_and_later_are_worth_another_try() {
        assert!(Ended::Broken(String::new()).worth_another_try());
        let every = [Why::Cancelled, Why::Later, Why::Changed, Why::NoSpace, Why::Unreadable, Why::Unwritable, Why::UnknownOffer, Why::Protocol];
        for why in every {
            assert_eq!(Ended::here(why, "x").worth_another_try(), why == Why::Later, "{why:?}");
        }
    }

    #[test]
    fn a_full_disk_is_told_from_one_that_fails() {
        let why = |kind: io::ErrorKind| Ended::unwritable(&kind.into()).why();
        assert_eq!(why(io::ErrorKind::StorageFull), Some(Why::NoSpace));
        assert_eq!(why(io::ErrorKind::QuotaExceeded), Some(Why::NoSpace));
        // The 4 GiB of FAT are no matter of room.
        assert_eq!(why(io::ErrorKind::FileTooLarge), Some(Why::Unwritable));
        assert_eq!(why(io::ErrorKind::PermissionDenied), Some(Why::Unwritable));
    }
}
