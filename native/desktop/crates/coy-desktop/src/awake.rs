//! The computer does not go to sleep by itself while its core works (Mixdog's agent-awake.ts and core-work.ts). A turn or an
//! agent holds it for as long as it runs, a background command for two hours. The display may still turn off, and the person
//! can always put the computer to sleep. Settings, General switches it off.

use std::time::Duration;

use gpui_kit::{App, Task};
use serde_json::Value;

use crate::strings::t;

/// How long a background command counts as work, from its own start: a forgotten server must not keep a laptop on battery
/// awake for good.
const COMMAND_HOLD_MS: i64 = 2 * 60 * 60 * 1000;

/// The switch in Settings: its title and what it is for.
pub const SETTING: (&str, &str) = ("Keep system awake while working", "Prevent sleep while agents work so long runs don’t stall.");

/// What there is to stay awake for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Work {
    #[default]
    None,
    /// Background commands alone, the newest of which counts until then (epoch ms).
    Until(i64),
    /// A turn or an agent.
    Running,
}

impl Work {
    /// From whether a session works, and the core's `hostShellJobs` section.
    pub fn of(session: bool, commands: Option<&Value>, now_ms: i64) -> Work {
        if session {
            return Work::Running;
        }
        let commands = commands.and_then(|section| section["jobs"].as_array());
        let until = commands.into_iter().flatten().filter_map(|command| command["startedAt"].as_i64()).max().map(|start| start + COMMAND_HOLD_MS);
        until.filter(|until| *until > now_ms).map_or(Work::None, Work::Until)
    }
}

/// Holds the computer awake for the work it was last told of.
#[derive(Default)]
pub struct Awake {
    work: Work,
    /// Has the system's promise; to drop it is to let go.
    holding: Option<Task<()>>,
}

impl Awake {
    pub fn set(&mut self, work: Work, now_ms: i64, cx: &App) {
        if work == self.work {
            return;
        }
        self.work = work;
        let left = match work {
            Work::None => {
                self.holding = None;
                return;
            }
            Work::Until(until) => Some(Duration::from_millis(until.saturating_sub(now_ms).max(0) as u64)),
            Work::Running => None,
        };
        let asked = cx.prevent_idle_sleep(&t(cx, SETTING.0));
        // The new promise is asked for before the old one goes.
        self.holding = Some(cx.spawn(async move |cx| {
            let _promise = match asked.await {
                Ok(promise) => promise,
                Err(error) => return log::info!("the system does not let Coy keep it awake: {error:#}"),
            };
            match left {
                Some(left) => cx.background_executor().timer(left).await,
                None => std::future::pending().await,
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};
    use serde_json::json;

    use super::{COMMAND_HOLD_MS, SETTING, Work};

    #[test]
    fn a_session_holds_for_as_long_as_it_works_and_a_command_for_two_hours() {
        let commands = json!({ "count": 2, "jobs": [{ "startedAt": 1_000 }, { "startedAt": 5_000 }], "orphaned": [] });
        assert_eq!(Work::of(true, Some(&commands), 6_000), Work::Running);
        assert_eq!(Work::of(false, Some(&commands), 6_000), Work::Until(5_000 + COMMAND_HOLD_MS));
        assert_eq!(Work::of(false, Some(&commands), 5_000 + COMMAND_HOLD_MS), Work::None);
        assert_eq!(Work::of(false, Some(&json!({ "count": 0, "jobs": [], "orphaned": [] })), 6_000), Work::None);
        assert_eq!(Work::of(false, None, 6_000), Work::None);
    }

    #[test]
    fn the_setting_is_named_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for text in [SETTING.0, SETTING.1, "General"] {
            assert_ne!(ko.t(text), text);
        }
    }
}
