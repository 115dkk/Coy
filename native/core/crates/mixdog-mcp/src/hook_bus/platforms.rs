//! `platforms` in a `command` handler: which program is for which system (ADR 0039).
//!
//! Neither Claude Code nor Codex can say it, so this is Coy's proposal. Both leave a key alone that they do not know, and
//! one hooks file serves everywhere:
//!
//! ```json
//! { "type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/bin/guard", "args": [],
//!   "platforms": { "macos": { "command": "${CLAUDE_PLUGIN_ROOT}/bin/guard-mac" }, "windows-arm64": null } }
//! ```

use serde_json::Value;

const KEY: &str = "platforms";
/// Codex's own key for Windows, in its two spellings.
const CODEX: [&str; 2] = ["commandWindows", "command_windows"];
/// What a value replaces of its handler.
const REPLACED: [&str; 3] = ["command", "args", "shell"];

pub const OS: &str = if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "macos"
} else {
    "linux"
};
pub const ARCH: &str = if cfg!(target_arch = "x86_64") {
    "x64"
} else if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    std::env::consts::ARCH
};

/// The handler as it runs on this system, or `None` when it has nothing for it.
pub fn here(handler: &Value) -> Option<Value> {
    on(handler, OS, ARCH)
}

fn on(handler: &Value, os: &str, arch: &str) -> Option<Value> {
    let named = handler.get(KEY).and_then(Value::as_object);
    let codex = CODEX.iter().find_map(|key| handler.get(*key)).filter(|command| command.is_string());
    if handler.get("type").and_then(Value::as_str) != Some("command") || (named.is_none() && codex.is_none()) {
        return Some(handler.clone());
    }
    let mut out = handler.clone();
    let fields = out.as_object_mut()?;
    for key in [KEY, CODEX[0], CODEX[1]] {
        fields.shift_remove(key);
    }
    let own = named.and_then(|named| named.get(&format!("{os}-{arch}")).or_else(|| named.get(os)));
    if own.is_some_and(Value::is_null) {
        return None;
    }
    for key in REPLACED {
        // Codex's key is the command for Windows wherever `platforms` leaves that out.
        let codex = codex.filter(|_| os == "windows" && key == "command");
        match own.and_then(|own| own.get(key)).or(codex) {
            Some(Value::Null) => drop(fields.shift_remove(key)),
            Some(value) => drop(fields.insert(key.to_owned(), value.clone())),
            None => {}
        }
    }
    fields.get("command").is_some_and(|command| command.as_str().is_some_and(|text| !text.is_empty())).then_some(out)
}

/// The systems that `handler` names a program for, as it names them.
fn systems(handler: &Value) -> Vec<String> {
    let named = handler.get(KEY).and_then(Value::as_object);
    let mut systems: Vec<String> = named.into_iter().flatten().filter(|(_, own)| !own.is_null()).map(|(key, _)| key.clone()).collect();
    let nothing_there = named.and_then(|named| named.get("windows")).is_some_and(Value::is_null);
    if CODEX.iter().any(|key| handler.get(*key).is_some()) && !nothing_there && !systems.iter().any(|key| key.starts_with("windows")) {
        systems.push("windows".to_owned());
    }
    systems
}

/// The handlers of an event map (`{"PreToolUse": [{"matcher", "hooks"}]}`) that have nothing for this system, for the page
/// of the plugins: `{event, matcher, systems}`.
pub fn elsewhere(events: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for (event, groups) in events.as_object().into_iter().flatten() {
        for group in groups.as_array().into_iter().flatten() {
            for handler in group.get("hooks").and_then(Value::as_array).into_iter().flatten().filter(|handler| here(handler).is_none()) {
                let matcher = group.get("matcher").cloned().unwrap_or_default();
                out.push(serde_json::json!({ "event": event, "matcher": matcher, "systems": systems(handler) }));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_most_exact_key_wins_then_the_systems_then_the_handler() {
        let handler = json!({
            "type": "command", "command": "guard", "args": ["--fast"], "timeout": 5,
            "platforms": {
                "windows": { "command": "guard.exe" },
                "windows-arm64": { "command": "guard-arm.exe", "args": [] },
                "macos": { "command": "guard --mac", "args": null, "shell": "bash" },
                "linux-arm64": null,
            },
        });
        let run = |os, arch| on(&handler, os, arch);
        let made = |command: &str, args: &[&str]| Some(json!({ "type": "command", "command": command, "args": args, "timeout": 5 }));
        assert_eq!(run("windows", "x64"), made("guard.exe", &["--fast"]));
        assert_eq!(run("windows", "arm64"), made("guard-arm.exe", &[]));
        assert_eq!(run("linux", "x64"), made("guard", &["--fast"]));
        assert_eq!(run("linux", "arm64"), None, "null says that there is nothing");
        assert_eq!(run("macos", "x64"), Some(json!({ "type": "command", "command": "guard --mac", "timeout": 5, "shell": "bash" })));
    }

    #[test]
    fn a_handler_with_no_program_for_a_system_is_left_out_there() {
        let handler = json!({ "type": "command", "platforms": { "windows-x64": { "command": "guard.exe", "args": [] }, "macos": { "command": "guard" } } });
        assert!(on(&handler, "windows", "x64").is_some() && on(&handler, "macos", "arm64").is_some());
        assert_eq!(on(&handler, "linux", "x64"), None);
        assert_eq!(on(&handler, "windows", "arm64"), None);
        assert_eq!(systems(&handler), ["windows-x64", "macos"]);
        // Without the key nothing is left out: a handler that names no command is somebody's mistake and stays one.
        let bare = json!({ "type": "command" });
        assert_eq!(on(&bare, "linux", "x64"), Some(bare.clone()));
        let prompt = json!({ "type": "prompt", "prompt": "p", "platforms": { "linux": null } });
        assert_eq!(on(&prompt, "linux", "x64"), Some(prompt.clone()), "only a command has a system");
    }

    #[test]
    fn codexs_command_for_windows_is_read_as_the_windows_key() {
        for key in CODEX {
            let handler = json!({ "type": "command", "command": "guard.sh", key: "guard.ps1" });
            assert_eq!(on(&handler, "windows", "arm64").unwrap()["command"], "guard.ps1");
            assert_eq!(on(&handler, "linux", "x64").unwrap(), json!({ "type": "command", "command": "guard.sh" }));
            let alone = json!({ "type": "command", key: "guard.ps1" });
            assert_eq!(on(&alone, "linux", "x64"), None);
            assert_eq!(systems(&alone), ["windows"]);
            let both = json!({ "type": "command", key: "guard.ps1", "platforms": { "windows": { "command": "guard.exe" } } });
            assert_eq!(on(&both, "windows", "x64").unwrap()["command"], "guard.exe");
            // Beside other fields of the system it is the command that they leave out.
            for name in ["windows", "windows-x64"] {
                let beside = json!({ "type": "command", "command": "guard.sh", key: "guard.ps1", "platforms": { name: { "args": ["-Fast"] } } });
                let made = on(&beside, "windows", "x64").unwrap();
                assert_eq!((&made["command"], &made["args"]), (&json!("guard.ps1"), &json!(["-Fast"])));
            }
            let nothing = json!({ "type": "command", "command": "guard.sh", key: "guard.ps1", "platforms": { "windows": null, "linux": null } });
            assert_eq!((on(&nothing, "windows", "x64"), systems(&nothing).len()), (None, 0));
        }
    }
}
