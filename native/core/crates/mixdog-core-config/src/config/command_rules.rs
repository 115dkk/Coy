//! Top-level `commandRules` (ADR 0031): the commands that always run and the ones that never run. This file of the person's is the only
//! place they come from: no project, plugin or tool of an agent has a way to add one.
use std::sync::Mutex;
use std::sync::PoisonError;

use mixdog_protocol::command_rules::CommandRules;
use mixdog_protocol::command_rules::IgnoredRule;
use mixdog_tools::policy::command_rules::Reading;
use mixdog_tools::policy::command_rules::session_rules;
use serde_json::Value;

pub use mixdog_protocol::command_rules::SECTION;

/// The rules that were told to count for nothing. The settings are read for every call of a tool, and one line is enough.
static TOLD: Mutex<Vec<IgnoredRule>> = Mutex::new(Vec::new());

/// Both lists. A rule that does not read is left out and logged, and switches no other off.
pub fn settings(doc: &super::Doc) -> CommandRules {
    let (rules, ignored) = session_rules(doc.get(SECTION).unwrap_or(&Value::Null), Reading::of_this_computer());
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    if *told != ignored {
        for IgnoredRule { list, index, why } in &ignored {
            tracing::warn!(?list, ?index, ?why, "a rule of commandRules counts for nothing");
        }
        *told = ignored;
    }
    rules
}

/// The forbidden commands alone, for when the settings file cannot be read: what was forbidden stays so, and nothing is allowed by a
/// list that nobody can see.
pub fn forbidden(doc: &super::Doc) -> CommandRules {
    CommandRules { deny: settings(doc).deny, ..CommandRules::default() }
}
