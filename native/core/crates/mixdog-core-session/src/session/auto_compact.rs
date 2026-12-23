//! Auto-compact (`compaction.auto`), as the one answer to whether a summary may take the place of a conversation although
//! nobody asked for one (ADR 0026, decision 9). To compact is to forget, and the person decides about that: with it off no
//! path summarises by itself, whatever switch of its own the path has. The button and the command ask, so they still do.
//!
//! It concerns the head of a session and plain chats. A delegated agent and a bot compact by themselves whatever the
//! switch says, as the run's own policy has it (`ConfigRunSeams::compact_settings`).

use mixdog_store::agent_mode::is_agent_owner;
use mixdog_store::agent_mode::session_mode_of;
use mixdog_store::schema::record::Header;
use serde_json::Value;

/// Why a summary that nobody asked for was not written; the reader is the person.
pub const AUTO_COMPACT_OFF: &str = "Auto-compact is off";

/// The answer to a head that schedules a compaction of its own conversation while Auto-compact is off.
pub const HEAD_MAY_NOT_COMPACT: &str =
    "session: Auto-compact is off, so only the user compacts this conversation (the Compact button or /compact). Nothing was scheduled.";

/// Whether the conversation of `header` may be summarised without somebody asking. `saved`: the thread's `compaction` record as
/// the saved configuration has it, where that differs from the header's own (`ManualCompaction::synced_compaction`).
pub fn allowed(header: &Header, saved: Option<&Value>) -> bool {
    let auto = saved.or_else(|| header.get("compaction")).and_then(|compaction| compaction.get("auto"));
    auto != Some(&Value::Bool(false)) || is_agent_owner(header) || session_mode_of(header) == "agent"
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn header(value: Value) -> Header {
        value.as_object().cloned().expect("a header")
    }

    #[test]
    fn only_the_switch_of_a_head_or_a_chat_turns_it_off() {
        let off = json!({ "auto": false });
        assert!(allowed(&header(json!({})), None), "on unless somebody switched it off");
        assert!(!allowed(&header(json!({ "compaction": off })), None));
        // The saved setting is newer than the copy the header holds.
        assert!(!allowed(&header(json!({ "compaction": { "auto": true } })), Some(&off)));
        assert!(allowed(&header(json!({ "compaction": off })), Some(&json!({ "auto": true }))));
        // Agents and bots keep their own rule.
        assert!(allowed(&header(json!({ "owner": "agent", "compaction": off })), None));
        assert!(allowed(&header(json!({ "sessionMode": "agent", "compaction": off })), None));
    }
}
