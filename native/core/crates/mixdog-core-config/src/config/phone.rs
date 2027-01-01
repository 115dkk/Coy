//! Coy: what a paired phone changes of the configuration (ADR 0042). What a person sets in the window on the computer they set from their
//! phone as well. Node's relay wrote a few keys and left the rest to the desktop; the keys that Coy's own pages write come on top here.
//! Who may come in is no part of the configuration: it stays with the computer (ADR 0023).

use mixdog_protocol::ConfigWriteMode;
use mixdog_protocol::config::keys;
use serde_json::Value;

use super::ConfigEdit;

/// The sections of Coy's own. Besides being written whole they take a change of a part, so that a phone with another version than the
/// computer leaves alone what it does not know.
const SECTIONS: [&str; 4] = [super::auto_mode::SECTION, super::command_rules::SECTION, super::ultracode::SECTION, mixdog_ai::service::common_context::SECTION];

/// How long conversations are kept (Settings, Storage).
const KEPT: [&str; 3] = [keys::DESKTOP_SESSION_AUTO_ARCHIVE_DAYS, keys::DESKTOP_SESSION_AUTO_DELETE_DAYS, keys::DESKTOP_SESSION_AUTO_DELETE_CHECKPOINTS];

pub(super) fn is_section(path: &str) -> bool {
    SECTIONS.contains(&path)
}

pub(super) fn may_write(edit: &ConfigEdit) -> bool {
    let path = edit.path.as_str();
    match edit.mode {
        ConfigWriteMode::Replace => is_section(path) || KEPT.contains(&path),
        ConfigWriteMode::MergePatch => is_section(path),
        _ => false,
    }
}

/// RFC 7396: what `patch` names is as it says, `null` takes it out, and the rest stays. A list is one value.
pub(super) fn merge(stored: Option<&Value>, patch: &Value) -> Result<Value, String> {
    if !patch.is_object() {
        return Err("an object with what changes".into());
    }
    let mut next = stored.filter(|stored| stored.is_object()).cloned().unwrap_or_else(|| Value::Object(Default::default()));
    apply(&mut next, patch);
    Ok(next)
}

fn apply(target: &mut Value, patch: &Value) {
    let Some(changes) = patch.as_object() else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Default::default());
    }
    let Some(fields) = target.as_object_mut() else { return };
    for (name, change) in changes {
        if change.is_null() {
            fields.shift_remove(name);
        } else {
            apply(fields.entry(name.clone()).or_insert(Value::Null), change);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_of_a_part_leaves_the_rest_and_a_null_takes_out() {
        let stored = json!({ "enabled": false, "rules": { "allow": ["a"], "deny": ["b"] }, "of_a_later_version": 1 });
        let merged = merge(Some(&stored), &json!({ "enabled": true, "rules": { "allow": ["c"], "deny": null } })).unwrap();
        assert_eq!(merged, json!({ "enabled": true, "rules": { "allow": ["c"] }, "of_a_later_version": 1 }));
        assert_eq!(merge(None, &json!({ "a": { "b": null, "c": 1 } })).unwrap(), json!({ "a": { "c": 1 } }));
        assert_eq!(merge(Some(&json!("hand-written")), &json!({ "a": 1 })).unwrap(), json!({ "a": 1 }));
        assert!(merge(Some(&stored), &json!(["a"])).is_err());
    }

    #[test]
    fn a_phone_writes_what_the_pages_of_settings_write_and_no_more() {
        let edit = |path: &str, mode| ConfigEdit { path: path.into(), value: json!({}), mode };
        for path in SECTIONS {
            assert!(may_write(&edit(path, ConfigWriteMode::MergePatch)) && may_write(&edit(path, ConfigWriteMode::Replace)), "{path}");
        }
        assert!(may_write(&edit("desktop.sessionAutoDeleteDays", ConfigWriteMode::Replace)));
        for path in ["remote.enabled", "remote", "toolPolicy.mode", "desktop.browserPermissions", "autoMode.enabled", "desktop"] {
            assert!(!may_write(&edit(path, ConfigWriteMode::Replace)) && !may_write(&edit(path, ConfigWriteMode::MergePatch)), "{path}");
        }
    }
}
