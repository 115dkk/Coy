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

/// Validate only the incoming list. Older entries may not read and are still the person's.
pub(super) async fn allow(config: &super::Config, requested: &Value) -> Result<Value, super::ConfigError> {
    use mixdog_tools::policy::command_rules::read_rules;
    use serde_json::json;
    let invalid = || super::ConfigError::InvalidParams { path: "rules".into(), expected: "one to twenty nonempty command rules".into() };
    let entries = requested.as_array().filter(|list| (1..=20).contains(&list.len())).ok_or_else(invalid)?;
    let size = entries.len();
    let incoming = json!({"allow":entries});
    let shared = config.shared.clone();
    super::on_lane(config.lanes.write, move |lane| {
        let mut added = Vec::new();
        let (_, section) = shared.update_viewed(
            lane,
            &[],
            false,
            |doc| {
                let shell = doc.get("agent").and_then(|agent| agent["shell"]["command"].as_str()).unwrap_or_default();
                let (rules, _) = read_rules(&incoming, Reading::configured(cfg!(windows), shell.trim()));
                if rules.allow.len() != size {
                    return Err(invalid());
                }
                let section = doc.entry(SECTION).or_insert(Value::Null);
                if !section.is_null() && !section.is_object() {
                    return Err(invalid());
                }
                if section["allow"].is_null() {
                    section["allow"] = json!([]);
                }
                let list = section["allow"].as_array_mut().ok_or_else(invalid)?;
                for rule in rules.allow {
                    if !list.iter().any(|value| value.as_str().is_some_and(|old| old.trim() == rule)) {
                        list.push(Value::String(rule.clone()));
                        added.push(rule);
                    }
                }
                Ok(())
            },
            |doc| doc.get(SECTION).cloned().unwrap_or_default(),
        )?;
        Ok(json!({"added":added, "section":section}))
    })
    .await?
}
