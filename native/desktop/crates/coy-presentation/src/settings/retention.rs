use super::words;
use mixdog_protocol::config::keys;
use serde_json::Value;
/// The choices, as the core has them (`SESSION_AUTO_ARCHIVE_DAY_CHOICES`, `SESSION_AUTO_DELETE_DAY_CHOICES`); it refuses others.
pub const ARCHIVE_AFTER: [i64; 6] = [0, 1, 7, 14, 30, 90];
pub const DELETE_AFTER: [i64; 4] = [0, 7, 30, 90];

pub const ARCHIVE: &str = words::AUTO_ARCHIVE_INACTIVE_SESSIONS;
pub const DELETE: &str = words::DELETE_ARCHIVED_SESSIONS_AFTER;

pub fn label(days: i64) -> &'static str {
    match days {
        0 => words::NEVER,
        1 => words::AFTER_1_DAY,
        7 => words::AFTER_7_DAYS,
        14 => words::AFTER_14_DAYS,
        30 => words::AFTER_30_DAYS,
        _ => words::AFTER_90_DAYS,
    }
}

/// What the core keeps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// Days, 0 for never. `None` for a stored value that is none of the choices: the core then archives and deletes nothing.
    pub archive: Option<i64>,
    pub delete: Option<i64>,
    pub copies: bool,
}

impl Kept {
    /// From the stored values by their path. One that is missing has its default.
    pub fn read(stored: &Value) -> Self {
        let days = |path: &str, choices: &[i64]| match stored.get(path) {
            None => Some(0),
            Some(days) => days.as_i64().filter(|days| choices.contains(days)),
        };
        Kept {
            archive: days(keys::DESKTOP_SESSION_AUTO_ARCHIVE_DAYS, &ARCHIVE_AFTER),
            delete: days(keys::DESKTOP_SESSION_AUTO_DELETE_DAYS, &DELETE_AFTER),
            copies: stored.get(keys::DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS).is_none_or(|copies| *copies == true),
        }
    }

    pub fn deletes(self) -> bool {
        self.delete.is_some_and(|days| days > 0)
    }
}
