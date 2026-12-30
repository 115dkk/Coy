use coy_release::{Error, Version, version};
use serde_json::Value;

use super::state::{Doing, Kind, NotPutIn, Seen, Trouble};

pub(crate) fn read(seen: &Seen, scene: &Value) -> Seen {
    let named = |name: &str| scene[name].as_str().and_then(version);
    let time = |name: &str| scene[name].as_i64().map(|minutes| crate::strings::now_ms() + minutes * 60_000);
    let error = |name: &str| match name {
        "busy" => Error::Busy,
        "unreachable" => Error::Unreachable,
        "too-many" => Error::TooManyQuestions,
        "clock" => Error::Clock,
        "no-room" => Error::NoRoom { folder: scene["folder"].as_str().unwrap_or_default().into(), missing: 1_240_000_000 },
        "not-writable" => Error::NotWritable { path: scene["folder"].as_str().unwrap_or_default().into(), why: std::io::ErrorKind::PermissionDenied },
        "damaged" => Error::Damaged,
        "unproven" => Error::Unproven,
        _ => Error::Unfit,
    };
    let newer: Option<Version> = named("newer");
    let waiting = named("waiting");
    let is = |name: &str| scene[name].as_bool().unwrap_or(false);
    Seen {
        kind: match scene["kind"].as_str() {
            Some("unpacked") => Kind::Unpacked,
            Some("no-release") => Kind::NoRelease,
            Some("shared") => Kind::Shared,
            _ => Kind::Installed,
        },
        running: named("running").unwrap_or_else(|| seen.running.clone()),
        doing: match (scene["doing"].as_str(), scene["percent"].as_u64()) {
            (Some("looking"), _) => Doing::Looking,
            (Some("installing"), _) => Doing::Installing,
            (_, Some(percent)) => Doing::Downloading(percent as u8),
            _ => Doing::Nothing,
        },
        ready: named("ready"),
        putting_in: is("putting_in"),
        without_rights: is("without_rights"),
        // The number that the setup ended with, and 0 for one that did not get to its end.
        not_put_in: scene["ended"].as_i64().and_then(|code| {
            let code = i32::try_from(code).ok().filter(|&code| code != 0);
            Some(NotPutIn { version: waiting.clone()?, code })
        }),
        again: named("comes_again"),
        windows: is("windows"),
        previous: named("previous"),
        by_itself_at: time("by_itself"),
        looked_at: time("looked"),
        again_at: time("again"),
        trouble: scene["trouble"].as_str().map(|name| Trouble { version: newer.clone().or(waiting.clone()), error: error(name) }),
        waiting,
        newer,
        ..seen.clone()
    }
}
