use super::words;
use mixdog_protocol::config::{NotificationDevicePreferences, NotificationEvents, NotificationQuietDays, NotificationScope};
use serde_json::Value;
use std::ops::RangeInclusive;
pub fn read(section: Option<&Value>) -> NotificationDevicePreferences {
    section.and_then(|section| serde_json::from_value(section["devices"]["pc"].clone()).ok()).unwrap_or_default()
}

pub fn scope_name(scope: NotificationScope) -> (&'static str, &'static str) {
    match scope {
        NotificationScope::All => ("all", words::ALL_CONVERSATIONS),
        NotificationScope::Bots => ("bots", words::BOT_CHATS_ONLY),
        NotificationScope::Off => ("off", words::OFF),
    }
}

/// The scopes to choose from. Coy has no bot chats yet: that scope is there for who has it from Mixdog.
pub fn scopes(chosen: NotificationScope) -> Vec<NotificationScope> {
    [NotificationScope::All, NotificationScope::Bots, NotificationScope::Off]
        .into_iter()
        .filter(|scope| *scope != NotificationScope::Bots || chosen == NotificationScope::Bots)
        .collect()
}

/// The events: the setting's name, the title, what it means, and whether it is on.
pub type Event = (&'static str, &'static str, Option<&'static str>, fn(&NotificationEvents) -> bool);

pub const EVENTS: [Event; 4] = [
    ("finished", words::WHEN_A_REPLY_FINISHES, None, |events| events.finished),
    ("question", words::WHEN_A_QUESTION_ARRIVES, Some(words::THE_AGENT_STOPPED_TO_WAIT_FOR_YOUR), |events| events.question),
    ("approval", words::WHEN_AN_APPROVAL_IS_REQUESTED, None, |events| events.approval),
    ("error", words::WHEN_A_TURN_STOPS_ON_AN_ERROR, None, |events| events.error),
];

/// The two times of the quiet hours: the setting's name and what the field is called.
pub const TIMES: [(&str, &str); 2] = [("start", words::QUIET_HOURS_START), ("end", words::QUIET_HOURS_END)];

/// A time of day as the core stores it. A person may leave a zero out or type the colon of an East Asian keyboard; `None` for
/// what is no time.
pub fn clock(typed: &str) -> Option<String> {
    let typed = typed.trim().replace('：', ":");
    let (hours, minutes) = typed.split_once(':')?;
    let number = |text: &str, digits: RangeInclusive<usize>, below: u8| {
        let whole = digits.contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
        text.parse::<u8>().ok().filter(|number| whole && *number < below)
    };
    Some(format!("{:02}:{:02}", number(hours, 1..=2, 24)?, number(minutes, 2..=2, 60)?))
}

pub const DAYS: [(NotificationQuietDays, &str); 3] =
    [(NotificationQuietDays::Every, words::EVERY_DAY), (NotificationQuietDays::Weekdays, words::WEEKDAYS), (NotificationQuietDays::Weekends, words::WEEKENDS)];
