//! A compaction that the person asked for (`thread/compact/start`). Its answer comes at its end, which can be minutes later, and the core
//! answers one that failed as it does one that was done. In the conversation it tells only of one that found nothing to do, or that waits for
//! the end of the turn.

use mixdog_app_server_client::Json;

/// Why it failed. Whoever stopped it knows that it did not come to its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotCompacted {
    /// In the words of the provider that was to write the summary, where one was asked.
    pub why: Option<String>,
}

impl NotCompacted {
    pub fn read(answer: &Json) -> Option<Self> {
        let error = answer["error"].as_str().filter(|error| !error.is_empty() && !was_stopped(error))?;
        // "Compact failed on {{route}}: {{reason}}"
        let why = error.strip_prefix("Compact failed on ").and_then(|rest| rest.split_once(": ")).map(|(_, why)| why.trim().to_owned());
        Some(Self { why })
    }
}

/// Stop was pressed, or the session was closed or deleted under it (`cancel::session_closed`).
fn was_stopped(error: &str) -> bool {
    error.strip_prefix("Session \"").is_some_and(|rest| rest.contains("\" closed: "))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::NotCompacted;

    #[test]
    fn a_failure_is_told_from_what_is_done_or_was_stopped() {
        for answer in [
            json!(null),
            json!({ "changed": true, "error": null }),
            json!({ "changed": false }),
            json!({ "changed": false, "scheduled": true }),
            json!({ "changed": false, "error": "Session \"t\" closed: runtime abort (reason=user-cancel)" }),
            json!({ "changed": false, "error": "Session \"t\" closed: closeSession (reason=deleted)" }),
        ] {
            assert_eq!(NotCompacted::read(&answer), None, "{answer}");
        }
        let failed = |error: &str| NotCompacted::read(&json!({ "changed": false, "error": error })).unwrap().why;
        assert_eq!(failed("Compact failed on Anthropic OAuth claude: Overloaded: try again").as_deref(), Some("Overloaded: try again"));
        assert_eq!([failed("Compact failed on Anthropic OAuth claude."), failed("compact: the conversation changed")], [None, None]);
    }
}
