//! The two sections that decide about the agents' calls, auto mode's (ADR 0021) and the command lists (ADR 0031), as the `setup` tool reads
//! and changes them. They are the person's, and the person may have an agent write them (the owner's word of 2026-12-25). What would count
//! for nothing is refused with the reason, because a rule that is passed over in silence is worse than none.
use mixdog_protocol::command_rules::CommandList;
use mixdog_protocol::command_rules::IgnoredRule;
use mixdog_protocol::command_rules::RuleFault;
use mixdog_tools::policy::command_rules::Reading;
use mixdog_tools::policy::command_rules::read_rules;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;

use super::Config;
use super::ConfigError;
use super::auto_mode;
use super::command_rules;

/// Both sections as they are saved.
pub fn saved(config: &Config) -> Value {
    let section = |name: &str| config.get(name).filter(Value::is_object).unwrap_or_else(|| json!({}));
    json!({ auto_mode::SECTION: section(auto_mode::SECTION), command_rules::SECTION: section(command_rules::SECTION) })
}

/// Puts `changes` over `saved`: an object key by key, a null takes its key away, and a list takes the place of the whole list.
fn put_over(saved: &mut Value, changes: &Value) {
    let Value::Object(changes) = changes else {
        *saved = changes.clone();
        return;
    };
    if !saved.is_object() {
        *saved = Value::Object(Map::new());
    }
    for (key, change) in changes {
        match change {
            Value::Null => drop(saved.as_object_mut().and_then(|saved| saved.shift_remove(key))),
            change => put_over(&mut saved[key], change),
        }
    }
}

/// The first rule of a list that `changes` names which does not read.
fn misread(changes: &Value, next: &Value, doc: &super::Doc) -> Option<ConfigError> {
    let named = |rule: &&IgnoredRule| !changes[key(rule.list)].is_null();
    let shell = doc.get("agent").and_then(|a| a["shell"]["command"].as_str()).unwrap_or_default();
    let (_, ignored) = read_rules(next, Reading::configured(cfg!(windows), shell.trim()));
    let IgnoredRule { list, index, why } = ignored.iter().find(named)?.clone();
    let place = index.map(|index| format!(".{index}")).unwrap_or_default();
    let expected = match why {
        RuleFault::Shape => "a command as text, or in deny an object with command and message",
        RuleFault::OpenQuote => "a command whose quotes are closed",
        RuleFault::NotOneCommand => "the words of one command, without &&, |, ; or a redirection",
        RuleFault::NoProgram => "a command that begins with its program",
    };
    Some(ConfigError::InvalidParams { path: format!("{}.{}{place}", command_rules::SECTION, key(list)), expected: expected.into() })
}

fn key(list: CommandList) -> &'static str {
    match list {
        CommandList::Allow => "allow",
        CommandList::Deny => "deny",
    }
}

/// How many entries each list of an object has, and everything else as it is.
fn counted(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields.iter().map(|(key, value)| (key.clone(), counted(value))).collect(),
        Value::Array(entries) => json!(entries.len()),
        other => other.clone(),
    }
}

/// Changes one of the sections. The answer has it as it is saved now and as it was, with the number of entries in the place of each list:
/// whoever has sent a list sees from it whether something was left out.
pub async fn change(config: &Config, section: &'static str, changes: &Value) -> Result<Value, ConfigError> {
    if !changes.as_object().is_some_and(|changes| !changes.is_empty()) {
        return Err(ConfigError::InvalidParams { path: section.into(), expected: "an object with what is to change".into() });
    }
    let before = saved(config)[section].clone();
    let changes = changes.clone();
    config
        .update(move |doc| {
            let mut next = doc.get(section).cloned().unwrap_or(Value::Null);
            put_over(&mut next, &changes);
            if section == command_rules::SECTION
                && let Some(refused) = misread(&changes, &next, doc)
            {
                return Err(refused);
            }
            doc.insert(section.into(), next);
            Ok(())
        })
        .await?;
    Ok(json!({ section: counted(&saved(config)[section]), "before": counted(&before) }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use mixdog_core_api::mock::MockStatePublisher;

    use super::super::ConfigLanes;
    use super::*;

    async fn config(folder: &std::path::Path, text: &Value) -> Config {
        let file = folder.join("mixdog-config.json");
        std::fs::write(&file, text.to_string()).unwrap();
        let tokens = mixdog_rt::testing::tokens();
        let lanes = ConfigLanes { read: tokens.interactive_io, write: tokens.durability_io };
        Config::open(file, Arc::new(MockStatePublisher::default()), lanes).await.unwrap().0
    }

    #[tokio::test]
    async fn auto_modes_rules_change_list_by_list_and_all_else_of_the_section_stays() {
        let dir = tempfile::tempdir().unwrap();
        let auto = json!({ "enabled": false, "judge": { "provider": "p", "model": "m" }, "rules": { "allow": ["build"], "softDeny": ["post"] }, "later": 1 });
        let config = config(dir.path(), &json!({ "autoMode": auto, "theme": "dark" })).await;
        let rules: Vec<String> = (0..109).map(|n| format!("규칙 {n}")).collect();
        let changes = json!({ "rules": { "softDeny": rules, "hardDeny": ["pay"] }, "judge": { "model": null } });
        let told = change(&config, auto_mode::SECTION, &changes).await.unwrap();
        assert_eq!(told["autoMode"]["rules"], json!({ "allow": 1, "softDeny": 109, "hardDeny": 1 }));
        assert_eq!(told["before"]["rules"], json!({ "allow": 1, "softDeny": 1 }));
        let held = saved(&config);
        assert_eq!(held["autoMode"]["rules"]["softDeny"][108], "규칙 108");
        assert_eq!(held["autoMode"]["judge"], json!({ "provider": "p" }));
        assert_eq!((&held["autoMode"]["enabled"], &held["autoMode"]["later"], &held["commandRules"]), (&json!(false), &json!(1), &json!({})));
        let read = auto_mode::settings(&config.full()).rules;
        assert_eq!((read.allow.len(), read.soft_deny.len(), read.hard_deny.len()), (1, 109, 1), "the core reads them so");
        let on_disk: Value = serde_json::from_slice(&std::fs::read(dir.path().join("mixdog-config.json")).unwrap()).unwrap();
        assert_eq!((&on_disk["theme"], on_disk["autoMode"]["rules"]["softDeny"].as_array().unwrap().len()), (&json!("dark"), 109));
    }

    #[tokio::test]
    async fn allowing_commands_preserves_bad_entries_and_refuses_the_whole_invalid_batch() {
        let dir = tempfile::tempdir().unwrap();
        let section = json!({"allow":[3,"bad && rule"," ls "],"deny":[false,"rm"],"extra":42});
        let config = config(dir.path(), &json!({"commandRules":section,"theme":"dark"})).await;
        let rules = json!(["ls", " cargo test ", "cargo test", "git status"]);
        let result = command_rules::allow(&config, &rules).await.unwrap();
        let expected = json!({"allow":[3,"bad && rule"," ls ","cargo test","git status"],"deny":[false,"rm"],"extra":42});
        assert_eq!(result, json!({"added":["cargo test","git status"], "section":expected}));
        assert_eq!(command_rules::allow(&config, &rules).await.unwrap(), json!({"added":[],"section":expected}));
        let file = dir.path().join("mixdog-config.json");
        let before = std::fs::read(&file).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&before).unwrap()["theme"], "dark");
        for bad in [json!([]), json!(["ok", ""]), json!([" "]), json!(["ls", "one; two"]), json!(["'open"]), json!([5]), json!(vec!["ok"; 21])] {
            let result = command_rules::allow(&config, &bad).await;
            assert!(matches!(result, Err(ConfigError::InvalidParams { .. })), "{bad}");
            assert_eq!(std::fs::read(&file).unwrap(), before);
        }
        assert_eq!(saved(&config)["commandRules"], expected);
    }

    #[tokio::test]
    async fn a_command_rule_that_would_count_for_nothing_is_refused_with_its_place_and_nothing_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        // The broken entry is an old one, of a list that the change does not name.
        let config = config(dir.path(), &json!({ "commandRules": { "allow": [3, "npm test"] } })).await;
        let deny = json!([{ "command": "git push --force", "message": "Ask me." }, "rm -rf"]);
        let told = change(&config, command_rules::SECTION, &json!({ "deny": deny })).await.unwrap();
        assert_eq!(told, json!({ "commandRules": { "allow": 2, "deny": 2 }, "before": { "allow": 2 } }));
        for (list, entry, place) in [("deny", json!("a && b"), "commandRules.deny.1"), ("allow", json!({}), "commandRules.allow.1")] {
            let error = change(&config, command_rules::SECTION, &json!({ list: ["ls", entry] })).await.unwrap_err();
            assert!(matches!(&error, ConfigError::InvalidParams { path, .. } if path == place), "{error:?}");
        }
        assert_eq!(saved(&config)["commandRules"]["deny"], deny);
        for nothing in [json!({}), json!([]), Value::Null] {
            assert!(change(&config, command_rules::SECTION, &nothing).await.is_err());
        }
    }
}
