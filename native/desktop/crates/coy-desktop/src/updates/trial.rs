//! For trials by hand: what the screen shows of newer versions, from a file, and a GitHub of one's own (`coy-release`, `stand-in-github`). The
//! feature `updates-trial` has it, and no release is built with that.

#![allow(clippy::disallowed_methods, reason = "a trial may wait")]

use std::path::PathBuf;

use coy_release::stand_in::StandIn;
use coy_release::{Error, Version, version};
use gpui_kit::{Context, Task};
use serde_json::Value;

use super::Updates;
use super::state::{Doing, Kind, NotPutIn, Seen, Trouble};

fn file(name: &str) -> Option<String> {
    let path = std::env::var_os(name)?;
    std::fs::read_to_string(&path).inspect_err(|error| eprintln!("{}: {error}", PathBuf::from(&path).display())).ok()
}

/// The GitHub that `COY_TRIAL_GITHUB` names.
pub fn github() -> Option<StandIn> {
    file("COY_TRIAL_GITHUB").map(|text| StandIn::from_text(&text))
}

/// What `COY_TRIAL_SCENE` says, over what is so.
pub fn scene(seen: &Seen) -> Option<Seen> {
    let scene: Value = serde_json::from_str(&file("COY_TRIAL_SCENE")?).expect("the scene is JSON");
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
    Some(Seen {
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
    })
}

/// Shows the next scene when the file has another one.
pub fn follow(cx: &mut Context<Updates>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
            let shown = this.update(cx, |updates, cx| {
                if let Some(scene) = scene(&updates.seen).filter(|scene| *scene != updates.seen) {
                    updates.seen = scene;
                    cx.notify();
                }
            });
            if shown.is_err() {
                break;
            }
        }
    })
}
