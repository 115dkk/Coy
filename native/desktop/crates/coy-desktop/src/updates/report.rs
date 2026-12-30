//! The part of the desktop's news that a phone can act on.

use coy_presentation::computer_update::{ComputerUpdate, Stand, Trouble};
use coy_release::Error;

use super::state::{Choice, Doing, Kind, Mark, Seen};

pub fn report(seen: &Seen) -> ComputerUpdate {
    use Stand::*;
    let newer = seen.newer.as_ref();
    let (stand, version) = match (seen.kind, seen.doing, seen.mark()) {
        (Kind::NoRelease, ..) => (NoRelease, None),
        (_, Doing::Looking, _) => (Looking, None),
        (_, Doing::Downloading(_), _) => (Downloading, newer),
        (_, Doing::Installing, _) => (Installing, newer),
        (_, _, Some(Mark::Unproven(_))) => (Unproven, seen.trouble.as_ref().and_then(|failure| failure.version.as_ref())),
        (_, _, Some(Mark::Ready(_))) => (Ready, seen.ready.as_ref()),
        _ if seen.waiting.is_some() => (NeedsRights, seen.waiting.as_ref()),
        (_, _, Some(Mark::ByHand(_))) => (ByHand, newer),
        (Kind::Shared, ..) if newer.is_some() => (NeedsRights, newer),
        _ if seen.can_take().is_some() => (Offered, newer),
        _ if newer.is_some() => (ByHand, newer),
        _ if seen.choice == Choice::Never => (Off, None),
        _ if seen.looked_at.is_some() && seen.trouble.is_none() => (Newest, None),
        _ => (Unchecked, None),
    };
    let trouble = match seen.trouble.as_ref().map(|failure| &failure.error) {
        Some(Error::Unreachable | Error::TooManyQuestions) => Some(Trouble::Offline),
        Some(Error::NoRoom { .. }) => Some(Trouble::NoRoom),
        Some(Error::Clock | Error::NotWritable { .. } | Error::Damaged | Error::Unfit) => Some(Trouble::Refused),
        _ if seen.not_put_in.is_some() => Some(Trouble::Refused),
        _ => None,
    };
    ComputerUpdate {
        running: seen.running.to_string(),
        stand,
        version: version.map(ToString::to_string),
        percent: match seen.doing {
            Doing::Downloading(p) => Some(p),
            _ => None,
        },
        restarts: false,
        waits_for: None,
        tasks: 0,
        commands: 0,
        checked_at: seen.looked_at,
        trouble,
    }
}

#[cfg(test)]
mod tests {
    use super::super::state;
    use super::*;
    use coy_release::Version;

    #[test]
    fn what_the_computer_says_of_its_versions() {
        use Stand::*;
        let mut seen = Seen::new(Kind::Installed, Version::new(1, 0, 0), Choice::ByItself);
        let next = Some(Version::new(1, 1, 0));
        assert_eq!(report(&seen).stand, Unchecked);
        seen.looked_at = Some(13);
        assert_eq!(report(&seen).stand, Newest);
        assert_eq!(report(&seen).checked_at, Some(13));
        seen.choice = Choice::Never;
        assert_eq!(report(&seen).stand, Off);
        seen.choice = Choice::ByItself;
        seen.newer = next.clone();
        seen.by_itself_at = Some(999);
        assert_eq!(report(&seen).stand, Offered);
        seen.choice = Choice::Tell;
        assert_eq!(report(&seen).stand, Offered);
        seen.doing = Doing::Looking;
        assert_eq!(report(&seen).stand, Looking);
        seen.doing = Doing::Downloading(37);
        assert_eq!(report(&seen).stand, Downloading);
        assert_eq!(report(&seen).percent, Some(37));
        seen.doing = Doing::Installing;
        assert_eq!(report(&seen).stand, Installing);
        seen.doing = Doing::Nothing;
        seen.kind = Kind::Unpacked;
        assert_eq!(report(&seen).stand, ByHand);
        seen.kind = Kind::Shared;
        assert_eq!(report(&seen).stand, NeedsRights);
        seen.waiting = next.clone();
        seen.without_rights = true;
        assert_eq!(report(&seen).stand, NeedsRights);
        seen.ready = next.clone();
        assert_eq!(report(&seen).stand, Ready);
        assert_eq!(report(&seen).version.as_deref(), Some("1.1.0"));
        for (error, trouble) in [
            (Error::Unreachable, Trouble::Offline),
            (Error::NoRoom { folder: Default::default(), missing: 1 }, Trouble::NoRoom),
            (Error::NotWritable { path: Default::default(), why: std::io::ErrorKind::PermissionDenied }, Trouble::Refused),
        ] {
            seen.trouble = Some(state::Trouble { version: next.clone(), error });
            assert_eq!(report(&seen).trouble, Some(trouble));
        }
        seen.trouble = Some(state::Trouble { version: next, error: Error::Unproven });
        assert_eq!(report(&seen).stand, Unproven);
        seen.kind = Kind::NoRelease;
        assert_eq!(report(&seen).stand, NoRelease);
    }
}
