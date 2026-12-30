//! Who wrote a message into a conversation when it was not the person, and what of an automation's run is for the person to read. The core puts
//! a paragraph of its own before what the person wrote for an automation, for the model alone, and has the agent answer with one word when
//! there is nothing to tell.

use mixdog_protocol::UserRowDetails;

use crate::prompt::shown;

/// The whole answer of a run that has nothing to tell (`bots/routine.rs`).
const QUIET: &str = "ROUTINE_QUIET";
/// So begins the core's paragraph, which ends with an empty line.
const HEADER: &str = "[Routine trigger]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sender {
    Automation,
    /// An agent of another session. `title`: that session's, as it was then, where the message tells.
    Session {
        id: String,
        title: Option<String>,
    },
}

/// `None` for the person's own, and for one of which the core does not say more.
pub fn sender(details: &UserRowDetails) -> Option<Sender> {
    if details.routine_trigger.is_some() {
        return Some(Sender::Automation);
    }
    let title = details.from_name.as_deref().map(str::trim).filter(|title| !title.is_empty()).map(str::to_owned);
    details.from_session.clone().map(|id| Sender::Session { id, title })
}

/// The words of a message as a conversation shows them.
pub fn words(text: &str, details: &UserRowDetails) -> String {
    let text = if details.attachments.is_empty() { text.to_owned() } else { shown(text) };
    if details.routine_trigger.is_none() || !text.starts_with(HEADER) {
        return text;
    }
    text.split_once("\n\n").map(|(_, words)| words.trim_start().to_owned()).unwrap_or_default()
}

pub fn says_nothing(reply: &str) -> bool {
    reply.trim() == QUIET
}

#[cfg(test)]
mod tests {
    use mixdog_protocol::UserRowDetails;
    use serde_json::json;

    use super::{Sender, says_nothing, sender, words};

    fn details(value: serde_json::Value) -> UserRowDetails {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_run_shows_what_the_person_wrote_alone() {
        let of_run = details(json!({ "routineTrigger": { "kind": "schedule", "name": "Issues" } }));
        let sent = "[Routine trigger] Your schedule \"Issues\" fired. Local time: 2026-12-25 16:21.\n\nLook at the issues.\n\nSay which matter.";
        assert_eq!(words(sent, &of_run), "Look at the issues.\n\nSay which matter.");
        assert_eq!(words("As it is", &of_run), "As it is");
        assert_eq!(words(sent, &UserRowDetails::default()), sent, "somebody may write such a line");
        assert!(says_nothing(" ROUTINE_QUIET\n") && !says_nothing("ROUTINE_QUIET."));
        assert_eq!(sender(&of_run), Some(Sender::Automation));
    }

    #[test]
    fn another_session_is_named_where_the_message_tells() {
        let of = |title: Option<&str>| Some(Sender::Session { id: "s2".into(), title: title.map(str::to_owned) });
        assert_eq!(sender(&details(json!({ "fromSession": "s2", "fromName": " Release notes " }))), of(Some("Release notes")));
        assert_eq!(sender(&details(json!({ "fromSession": "s2", "fromName": " " }))), of(None));
        assert_eq!(sender(&details(json!({ "fromSession": "s2" }))), of(None));
        assert_eq!(sender(&UserRowDetails::default()), None);
    }
}
