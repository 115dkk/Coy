//! For trials by hand: what the screen shows of newer versions, from a file, and a GitHub of one's own (`coy-release`, `stand-in-github`). The
//! feature `updates-trial` has it, and no release is built with that.

#![allow(clippy::disallowed_methods, reason = "a trial may wait")]

use std::path::PathBuf;

use coy_release::stand_in::StandIn;
use gpui_kit::{Context, Task};
use serde_json::Value;

use super::Updates;

fn file(name: &str) -> Option<String> {
    let path = std::env::var_os(name)?;
    std::fs::read_to_string(&path).inspect_err(|error| eprintln!("{}: {error}", PathBuf::from(&path).display())).ok()
}

/// The GitHub that `COY_TRIAL_GITHUB` names.
pub fn github() -> Option<StandIn> {
    file("COY_TRIAL_GITHUB").map(|text| StandIn::from_text(&text))
}

/// What `COY_TRIAL_SCENE` says, over what is so.
pub fn scene() -> Option<Value> {
    Some(serde_json::from_str(&file("COY_TRIAL_SCENE")?).expect("the scene is JSON"))
}

/// Shows the next scene when the file has another one.
pub fn follow(mut last: Value, cx: &mut Context<Updates>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
            let shown = this.update(cx, |updates, cx| {
                if let Some(next) = scene().filter(|next| *next != last) {
                    updates.seen = super::scene::read(&updates.seen, &next);
                    last = next;
                    cx.notify();
                }
            });
            if shown.is_err() {
                break;
            }
        }
    })
}
