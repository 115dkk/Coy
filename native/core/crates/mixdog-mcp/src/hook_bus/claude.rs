//! The Claude Code view of a Coy call. Keep the original input for policy and for all
//! non-Claude observers. A projection only owns the fields its inverse can account for.

use std::path::Path;

use serde_json::Value;
use serde_json::json;

use super::after::expand_home;
use super::output::TOOL_IF_EVENTS;
use super::rules::glob_regex;

pub(super) struct Call {
    pub name: String,
    pub input: Value,
    pub(super) inverse: Inverse,
}

pub(super) type Field = (&'static str, &'static [&'static str]);

pub(super) enum Inverse {
    Identity,
    Fields(&'static [Field]),
    Line(usize),
    Questions,
    /// Only a part of the call, or a text made of it: a change of it has no place to go.
    Split,
}

const PATH: Field = ("file_path", &["file_path", "path"]);
const OLD: Field = ("old_string", &["old_string", "old_str"]);
const NEW: Field = ("new_string", &["new_string", "new_str"]);
const EDIT: &[Field] = &[PATH, OLD, NEW, ("replace_all", &["replace_all"])];
const WRITE: &[Field] = &[("file_path", &["path", "file_path"]), ("content", &["contents", "content", "file_text"])];
const OVERWRITE: &[Field] = &[PATH, ("content", &["new_string", "new_str"])];
const BASH: &[Field] = &[
    ("command", &["command"]),
    ("timeout", &["timeout_ms", "timeout"]),
    ("run_in_background", &["background", "run_in_background"]),
    ("description", &["description"]),
];
const READ: &[Field] = &[PATH, ("offset", &["offset"]), ("limit", &["limit"]), ("pages", &["pages"])];
const GREP: &[Field] = &[
    ("pattern", &["pattern"]),
    ("path", &["path"]),
    ("glob", &["glob"]),
    ("output_mode", &["mode"]),
    ("head_limit", &["limit"]),
    ("offset", &["offset"]),
    ("context", &["context"]),
    ("-B", &["-B"]),
    ("-A", &["-A"]),
    ("-o", &["-o"]),
    ("-i", &["-i"]),
    ("multiline", &["multiline"]),
];
const GLOB: &[Field] = &[("pattern", &["pattern"]), ("path", &["path"])];
const AGENT: &[Field] = &[
    ("prompt", &["prompt"]),
    ("subagent_type", &["agent"]),
    ("name", &["tag"]),
    ("isolation", &["isolation"]),
    ("model", &["model"]),
    ("effort", &["effort"]),
];

fn first<'a>(args: &Value, aliases: &'a [&str]) -> &'a str {
    aliases.iter().copied().find(|k| args.get(*k).is_some_and(|v| !v.is_null())).unwrap_or(aliases[0])
}

impl Call {
    pub(super) fn fields(name: &str, args: &Value, fields: &'static [Field], cwd: &Path) -> Self {
        let mut input = json!({});
        for &(key, aliases) in fields {
            let Some(value) = args.get(first(args, aliases)) else { continue };
            input[key] = match key {
                "file_path" if value.is_string() => json!(cwd.join(expand_home(value.as_str().unwrap_or_default())).to_string_lossy()),
                "output_mode" if value == "files" => json!("files_with_matches"),
                _ => value.clone(),
            };
        }
        Self { name: name.into(), input, inverse: Inverse::Fields(fields) }
    }

    /// Apply only changes we can map to an actual Coy field. No round trip through a lossy
    /// representation (for example, dropping an edit's `view`, or the shell's `cwd`).
    pub fn rewrite(&self, original: &Value, update: Value) -> Option<Value> {
        let mut out = original.clone();
        let map = out.as_object_mut()?;
        match self.inverse {
            Inverse::Identity => return Some(update),
            Inverse::Split => return None,
            Inverse::Line(i) => {
                let mut expected = self.input.clone();
                expected["new_string"] = json!(update.get("new_string")?.as_str()?);
                if expected != update {
                    return None;
                }
                *out.get_mut("edits")?.get_mut(i)?.get_mut("text")? = update["new_string"].clone();
            }
            Inverse::Questions => {
                let before = original.get("questions")?.as_array()?;
                let mut questions = update.get("questions")?.as_array()?.clone();
                if questions.len() != before.len() || update.as_object()?.len() != 1 {
                    return None;
                }
                for (q, prev) in questions.iter_mut().zip(before) {
                    let fields = q.as_object_mut()?;
                    if fields.keys().any(|key| !matches!(key.as_str(), "header" | "question" | "multiSelect" | "options")) {
                        return None;
                    }
                    if let Some(multi) = fields.shift_remove("multiSelect") {
                        fields.insert("multi_select".into(), json!(multi.as_bool()?));
                    }
                    if let Some(recommended) = prev.get("recommended") {
                        fields.insert("recommended".into(), recommended.clone());
                    }
                }
                map.insert("questions".into(), Value::Array(questions));
            }
            Inverse::Fields(fields) => {
                if update.as_object()?.keys().any(|k| !fields.iter().any(|(key, _)| *key == k.as_str())) {
                    return None;
                }
                let required: &[&str] = match self.name.as_str() {
                    "Bash" | "apply_patch" => &["command"],
                    "Write" => &["file_path", "content"],
                    "Edit" => &["file_path", "old_string", "new_string"],
                    "Read" => &["file_path"],
                    "Glob" | "Grep" => &["pattern"],
                    "WebFetch" => &["url"],
                    "WebSearch" => &["query"],
                    "Skill" => &["skill"],
                    _ => &[],
                };
                if required.iter().any(|k| !update[*k].is_string()) {
                    return None;
                }
                for &(key, aliases) in fields {
                    if update.get(key) == self.input.get(key) {
                        continue;
                    }
                    if matches!(key, "description" | "args") || (key == "prompt" && self.name == "WebFetch") {
                        return None;
                    }
                    let dest = first(original, aliases);
                    if aliases.iter().any(|k| *k != dest && original.get(*k).is_some_and(|v| !v.is_null())) {
                        return None;
                    }
                    match update.get(key) {
                        None => {
                            map.shift_remove(dest);
                        }
                        Some(value) => {
                            let value = if key == "output_mode" && value == "files_with_matches" { json!("files") } else { value.clone() };
                            map.insert(dest.into(), value);
                        }
                    }
                }
            }
        }
        Some(out)
    }
}

/// The same fan-out appears in several tools (Read allows per-file overrides; Grep
/// takes the product of paths and patterns). A single field of the batch cannot
/// unambiguously rewrite the original argument, even in a one-element array.
fn split(calls: Vec<Call>, key: &str) -> Vec<Call> {
    let mut out = Vec::new();
    for mut call in calls {
        if !call.input[key].is_array() {
            out.push(call);
            continue;
        }
        let Some(Value::Array(items)) = call.input.as_object_mut().and_then(|map| map.shift_remove(key)) else { continue };
        for item in items {
            let mut input = call.input.clone();
            input[key] = item;
            out.push(Call { name: call.name.clone(), input, inverse: Inverse::Split });
        }
    }
    out
}

// The first spelling is Coy's tool name; the others are hook input aliases.
const TOOL_NAMES: &[(&str, &[&str])] = &[
    ("Bash", &["shell", "bash", "run", "runcommand", "terminal", "run_terminal_cmd"]),
    ("Write", &["write", "create_file", "createfile"]),
    ("Edit", &["edit", "strreplace", "str_replace", "str_replace_editor", "search_replace"]),
    ("Read", &["read", "read_file", "readfile"]),
    ("Grep", &["grep"]),
    ("Glob", &["glob"]),
    ("WebFetch", &["web_fetch"]),
    ("WebSearch", &["web_search"]),
    ("Agent", &["agent"]),
    ("Skill", &["Skill", "skill"]),
    ("AskUserQuestion", &["ask_user"]),
    ("SendMessage", &["agent"]),
    ("ListAgents", &["agent"]),
];

pub(crate) fn tool_name(claude: &str) -> Option<&'static str> {
    TOOL_NAMES.iter().find(|(key, _)| *key == claude).map(|(_, names)| names[0])
}

/// Claude Code's name for the Coy tool `name`.
pub(super) fn name_of(name: &str) -> Option<&'static str> {
    TOOL_NAMES.iter().find(|(_, aliases)| aliases.contains(&name)).map(|(key, _)| *key)
}

pub(super) fn project(name: &str, args: &Value, cwd: &Path) -> Vec<Call> {
    let fields = |name: &str, keys: &'static [Field]| Call::fields(name, args, keys, cwd);
    let identity = |name: &str| Call { name: name.to_owned(), input: args.clone(), inverse: Inverse::Identity };
    let Some(claude) = name_of(name) else { return vec![identity(name)] };
    let call = match claude {
        "Bash" => fields(claude, BASH),
        "Write" => fields(claude, WRITE),
        "Edit" => {
            if let Some(items) = args.get("edits").and_then(Value::as_array).filter(|items| !items.is_empty()) {
                let path = fields(claude, &[PATH]).input;
                return items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let mut call = Call::fields(claude, item, EDIT, cwd);
                        if call.input.get("file_path").is_none() {
                            call.input["file_path"] = path["file_path"].clone();
                        }
                        // A tagged view refers to a previous snapshot, not necessarily the
                        // current file. Do not read unapproved file contents to reconstruct it.
                        if call.input.get("old_string").is_none() {
                            call.input["old_string"] = json!("");
                        }
                        if let Some(text) = item.get("text") {
                            call.input["new_string"] = text.clone();
                            call.inverse = Inverse::Line(index);
                        } else {
                            call.inverse = Inverse::Split;
                        }
                        call
                    })
                    .collect();
            }
            if args["op"] == "overwrite" || args[first(args, OLD.1)] == "" || (args.get(first(args, OLD.1)).is_none() && args[first(args, NEW.1)].is_string()) {
                fields("Write", OVERWRITE)
            } else if args["op"] == "move" || args["op"] == "delete" {
                identity(name)
            } else {
                fields(claude, EDIT)
            }
        }
        "Read" => {
            if let Some(items) = args[first(args, PATH.1)].as_array() {
                let mut defaults = args.clone();
                if let Some(map) = defaults.as_object_mut() {
                    map.shift_remove("file_path");
                    map.shift_remove("path");
                }
                return items
                    .iter()
                    .map(|item| {
                        let mut args = defaults.clone();
                        if let Some(map) = item.as_object() {
                            args.as_object_mut().unwrap().extend(map.clone());
                        } else {
                            args["file_path"] = item.clone();
                        }
                        let mut call = Call::fields(claude, &args, READ, cwd);
                        call.inverse = Inverse::Split;
                        call
                    })
                    .collect();
            }
            fields(claude, READ)
        }
        "Grep" => return split(split(vec![fields(claude, GREP)], "path"), "pattern"),
        "Glob" => return split(vec![fields(claude, GLOB)], "pattern"),
        "WebFetch" => return split(vec![fields(claude, &[("url", &["url"]), ("offset", &["startIndex"]), ("prompt", &["prompt"])])], "url"),
        "WebSearch" => return split(vec![fields(claude, &[("query", &["query", "keywords"])])], "query"),
        "Agent" if args["action"] == "spawn" || args.get("action").is_none() => fields(claude, AGENT),
        "Agent" if args["action"] == "send" => fields("SendMessage", &[("to", &["tag", "sessionId"]), ("message", &["message"])]),
        "Agent" if args["action"] == "list" => fields("ListAgents", &[]),
        "Skill" => fields(claude, &[("skill", &["name", "skill"]), ("args", &["args"])]),
        "AskUserQuestion" => {
            let mut questions = args["questions"].clone();
            for q in questions.as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
                q.shift_remove("recommended");
                if let Some(multi) = q.shift_remove("multi_select") {
                    q.insert("multiSelect".into(), multi);
                }
            }
            Call { name: "AskUserQuestion".into(), input: json!({"questions": questions}), inverse: Inverse::Questions }
        }
        _ => identity(name),
    };
    vec![call]
}

/// The names and inputs under which Claude Code would have made this Coy call, in order; at least one.
pub fn claude_calls(name: &str, args: &Value, cwd: &Path) -> Vec<(String, Value)> {
    let calls: Vec<_> = project(name, args, cwd).into_iter().map(|call| (call.name, call.input)).collect();
    if calls.is_empty() { vec![(name.to_owned(), args.clone())] } else { calls }
}

fn matches_command(pattern: &str, text: &str) -> bool {
    let Some(re) = glob_regex(pattern) else { return false };
    let matches = |cmd: &str| re.is_match(cmd) || pattern.strip_suffix(" *") == Some(cmd);
    if matches(text) {
        return true;
    }
    // Permission rules inspect compound commands and leading variable assignments.
    text.split([';', '&', '|', '\n', '(', ')', '`']).any(|fragment| {
        let mut command = fragment.trim();
        while let Some((word, rest)) = command.split_once(char::is_whitespace) {
            if word != "env" && !word.contains('=') {
                break;
            }
            command = rest.trim_start();
        }
        !command.is_empty() && matches(command)
    })
}

pub(super) fn condition(condition: Option<&Value>, event: &str, payload: &Value) -> bool {
    let Some(condition) = condition.filter(|v| !v.is_null()) else { return true };
    let Some(rule) = condition.as_str().map(str::trim) else { return false };
    if !TOOL_IF_EVENTS.contains(&event) {
        return false;
    }
    let name = payload["tool_name"].as_str().unwrap_or_default();
    let (tool, arg) = match rule.split_once('(') {
        None => (rule, None),
        Some((tool, rest)) => (tool.trim(), rest.strip_suffix(')').map(str::trim)),
    };
    if tool != "*" && tool != name && !(tool.starts_with("mcp__") && glob_regex(tool).is_some_and(|r| r.is_match(name))) {
        return false;
    }
    let Some(pattern) = arg else { return !rule.contains('(') };
    let input = &payload["tool_input"];
    match name {
        "Bash" => matches_command(pattern, input["command"].as_str().unwrap_or_default()),
        "WebFetch" => input["url"].as_str().and_then(|u| url::Url::parse(u).ok()).is_some_and(|url| {
            let host = url.host_str().unwrap_or_default();
            glob_regex(pattern.strip_prefix("domain:").unwrap_or(pattern)).is_some_and(|r| r.is_match(host))
        }),
        "Agent" | "Skill" => {
            glob_regex(pattern).is_some_and(|r| r.is_match(input[if name == "Agent" { "subagent_type" } else { "skill" }].as_str().unwrap_or_default()))
        }
        _ => {
            let path = input["file_path"].as_str().or_else(|| input["path"].as_str()).unwrap_or_default();
            let cwd = Path::new(payload["cwd"].as_str().unwrap_or_default());
            let relative = Path::new(path).strip_prefix(cwd).unwrap_or(Path::new(path)).to_string_lossy().replace('\\', "/");
            let pattern = pattern.strip_prefix("./").unwrap_or(pattern);
            let (pattern, path) = if let Some(abs) = pattern.strip_prefix("//") {
                (abs, path.trim_start_matches('/'))
            } else {
                (pattern.trim_start_matches('/'), relative.as_str())
            };
            glob_regex(pattern).is_some_and(|r| r.is_match(path)) || pattern.strip_prefix("**/").and_then(glob_regex).is_some_and(|r| r.is_match(path))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_conditions_and_updates_use_the_projected_shape() {
        let args = json!({"cwd":"sub", "command":"true && LANG=C git status", "background":true, "timeout_ms":5000});
        let mut calls = project("shell", &args, Path::new("/tmp"));
        let call = calls.pop().unwrap();
        let payload = json!({"tool_name":call.name, "tool_input":call.input});
        assert_eq!(call.input, json!({"command":"true && LANG=C git status", "timeout":5000, "run_in_background":true}));
        assert!(condition(Some(&json!("Bash(git *)")), "PreToolUse", &payload));
        assert!(!condition(Some(&json!("Bash(git *)")), "Stop", &payload));
        assert!(!condition(Some(&json!("Read")), "PreToolUse", &payload));
        assert_eq!(call.rewrite(&args, json!({"command":"date", "timeout":100})), Some(json!({"cwd":"sub", "command":"date", "timeout_ms":100})));
        assert!(call.rewrite(&args, json!({"command":"date", "unknown":true})).is_none());
    }

    #[test]
    fn edits_distinguish_replacement_line_changes_and_whole_file_writes() {
        let cwd = Path::new("/workspace");
        assert_eq!(project("edit", &json!({"file_path":"a.md","new_str":"content"}), cwd)[0].name, "Write");
        let args = json!({"file_path":"a.md", "old_string":"", "new_string":"content"});
        let call = project("edit", &args, cwd).pop().unwrap();
        assert_eq!(call.name, "Write");
        assert_eq!(call.input, json!({"file_path":cwd.join("a.md"), "content":"content"}));
        assert_eq!(
            call.rewrite(&args, json!({"file_path":cwd.join("a.md"), "content":"new"})),
            Some(json!({"file_path":"a.md", "old_string":"", "new_string":"new"}))
        );
        let args = json!({"file_path":"a.md", "view":"A", "edits":[{"after":0,"text":"abc"}, {"lines":[2],"text":"old"}]});
        let calls = project("edit", &args, cwd);
        let mut update = calls[1].input.clone();
        update["new_string"] = json!("revised");
        let mut expected = args.clone();
        expected["edits"][1]["text"] = json!("revised");
        assert_eq!(calls[1].rewrite(&args, update.clone()), Some(expected));
        update["file_path"] = json!("other");
        assert!(calls[1].rewrite(&args, update).is_none());
    }

    #[test]
    fn read_grep_and_questions_follow_the_tool_schemas() {
        let cwd = Path::new("/workspace");
        let calls = project("read", &json!({"file_path":["a", {"file_path":"b", "offset":5}], "offset":2}), cwd);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].input["offset"], 2);
        assert_eq!(calls[1].input["offset"], 5);
        let calls = project("grep", &json!({"pattern":["a","b"], "path":["src","doc"], "mode":"files", "limit":1}), cwd);
        assert_eq!(calls.len(), 4);
        assert_eq!(calls[2].input, json!({"pattern":"a", "path":"doc", "output_mode":"files_with_matches", "head_limit":1}));
        let args = json!({"questions":[{"question":"Choose", "multi_select":true, "recommended":0}]});
        let call = project("ask_user", &args, cwd).pop().unwrap();
        assert_eq!(call.name, "AskUserQuestion");
        assert_eq!(call.input, json!({"questions":[{"question":"Choose", "multiSelect":true}]}));
        assert_eq!(call.rewrite(&args, call.input.clone()), Some(args.clone()));
        for name in ["mcp__db__read", "office"] {
            let call = project(name, &args, cwd).pop().unwrap();
            assert_eq!(call.name, name);
            assert_eq!(call.input, args);
        }
    }
}
