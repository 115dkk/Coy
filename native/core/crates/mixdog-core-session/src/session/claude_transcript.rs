//! The rows of a conversation as Claude Code writes its own transcript: one JSON record a line, one block of an answer or one tool
//! result in each. Scripts that were written for Claude Code read the file a hook is given (`transcript_path`) this way.
//!
//! What Coy does not know is left out and not made up: the usage of a request, the branch, what the interface showed of a result.

use std::collections::HashMap;
use std::path::Path;

use mixdog_agent::project::is_actual_user_instruction;
use mixdog_agent::project::is_summary_message;
use mixdog_js::json_stringify;
use mixdog_js::time::iso_from_ms;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use sha2::Digest;
use sha2::Sha256;

/// What one record needs to know of those before it.
pub(super) struct Records {
    session: String,
    /// The `uuid` of the last record.
    last: Option<String>,
    /// When the last row that says so was made; a row that does not say has the time of the one before it.
    at: i64,
    /// Calls that Claude Code would have made as several, by their id, until their result is there.
    split: HashMap<String, Vec<String>>,
}

fn text<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer).and_then(Value::as_str).filter(|text| !text.is_empty())
}

/// A number in the form of a UUID that is the same each time the row is written.
fn uuid_of(iid: &str, nth: usize) -> String {
    let digest = Sha256::digest(format!("{iid}/{nth}").as_bytes());
    let hex = mixdog_js::hex_encode(&digest[..16]);
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// A part of a message as the Messages API has it.
fn block(part: &Value) -> Value {
    match (part.get("type").and_then(Value::as_str), part.get("data").and_then(Value::as_str)) {
        (Some("text"), _) => json!({ "type": "text", "text": part["text"] }),
        (Some("image"), Some(data)) => {
            json!({ "type": "image", "source": { "type": "base64", "media_type": part["mimeType"], "data": data } })
        }
        _ => part.clone(),
    }
}

/// A row's `content` without the envelope that a tool result may have.
fn content(row: &Value) -> Value {
    let content = row.get("content").map(|content| content.get("content").unwrap_or(content));
    match content {
        Some(Value::Array(parts)) => Value::Array(parts.iter().map(block).collect()),
        Some(Value::Null) | None => json!(""),
        Some(other) => other.clone(),
    }
}

/// What the person wrote, without what Coy put around it for the model.
fn prompt(row: &Value) -> Value {
    let mut content = content(row);
    let around = |key: &str| text(row, &format!("/meta/runtimeUserContext/{key}")).unwrap_or_default();
    let (prefix, suffix) = (around("prefix"), around("suffix"));
    match &mut content {
        Value::String(text) => {
            if let Some(inner) = text.strip_prefix(prefix).and_then(|text| text.strip_suffix(suffix)) {
                *text = inner.to_owned();
            }
        }
        Value::Array(parts) => {
            if !suffix.is_empty() && parts.last().is_some_and(|part| part["text"] == suffix) {
                parts.pop();
            }
            if !prefix.is_empty() && parts.first().is_some_and(|part| part["text"] == prefix) {
                parts.remove(0);
            }
        }
        _ => {}
    }
    content
}

fn stop_reason(row: &Value, calls: bool) -> Value {
    if calls {
        return json!("tool_use");
    }
    match text(row, "/stopReason") {
        Some("stop") => json!("end_turn"),
        Some("length") => json!("max_tokens"),
        Some(other) => json!(other),
        None => Value::Null,
    }
}

impl Records {
    /// `created`: when the session was made, for a first row that does not say when it was.
    pub(super) fn new(session: &str, created: i64) -> Self {
        Self { session: session.to_owned(), last: None, at: created, split: HashMap::new() }
    }

    fn put(&mut self, out: &mut String, cwd: &Path, uuid: String, kind: &str, own: Value) {
        let mut record = Map::new();
        record.insert("parentUuid".into(), json!(self.last));
        record.insert("isSidechain".into(), json!(false));
        record.insert("type".into(), json!(kind));
        if let Value::Object(own) = own {
            record.extend(own);
        }
        record.insert("uuid".into(), json!(uuid));
        record.insert("timestamp".into(), json!(iso_from_ms(self.at)));
        record.insert("userType".into(), json!("external"));
        record.insert("entrypoint".into(), json!("coy"));
        record.insert("cwd".into(), json!(cwd.to_string_lossy()));
        record.insert("sessionId".into(), json!(self.session));
        out.push_str(&json_stringify(&Value::Object(record)));
        out.push('\n');
        self.last = Some(uuid);
    }

    /// Adds the records of the row `iid` to `out`. `cwd` is the folder that a relative path in a tool's input starts from.
    pub(super) fn write(&mut self, out: &mut String, cwd: &Path, iid: &str, row: &Value) {
        let marks = ["/meta/transcript/at", "/createdAt", "/toolTiming/resultCompletedAt"];
        if let Some(at) = marks.iter().find_map(|mark| row.pointer(mark).and_then(Value::as_i64)) {
            self.at = at;
        }
        match row.get("role").and_then(Value::as_str) {
            Some("user") => self.user(out, cwd, iid, row),
            Some("assistant") => self.assistant(out, cwd, iid, row),
            Some("tool") => self.result(out, cwd, iid, row),
            _ => {}
        }
    }

    fn user(&mut self, out: &mut String, cwd: &Path, iid: &str, row: &Value) {
        let read = mixdog_agent::message_row::message_of(row);
        let message = json!({ "role": "user", "content": prompt(row) });
        if read.as_ref().is_ok_and(is_summary_message) {
            let boundary = json!({ "subtype": "compact_boundary", "content": "Conversation compacted", "isMeta": false, "level": "info" });
            self.put(out, cwd, uuid_of(iid, 1), "system", boundary);
            let summary = json!({ "message": message, "isCompactSummary": true, "isVisibleInTranscriptOnly": true });
            return self.put(out, cwd, uuid_of(iid, 0), "user", summary);
        }
        let mut own = json!({ "message": message });
        if !read.as_ref().is_ok_and(is_actual_user_instruction) {
            own["isMeta"] = json!(true);
        }
        self.put(out, cwd, uuid_of(iid, 0), "user", own);
    }

    fn assistant(&mut self, out: &mut String, cwd: &Path, iid: &str, row: &Value) {
        let mut blocks: Vec<Value> = row
            .get("thinkingBlocks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|block| matches!(block["type"].as_str(), Some("thinking" | "redacted_thinking")))
            .cloned()
            .collect();
        match content(row) {
            Value::String(text) if !text.is_empty() => blocks.push(json!({ "type": "text", "text": text })),
            Value::Array(parts) => blocks.extend(parts.into_iter().filter(|part| part["text"] != "")),
            _ => {}
        }
        let calls = row.get("toolCalls").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        for call in calls {
            let id = call["id"].as_str().unwrap_or_default();
            let arguments = match &call["arguments"] {
                Value::String(text) => serde_json::from_str(text).unwrap_or_else(|_| json!({})),
                other => other.clone(),
            };
            let made = mixdog_mcp::hook_bus::claude_calls(call["name"].as_str().unwrap_or_default(), &arguments, cwd);
            let ids: Vec<String> = (0..made.len()).map(|nth| if nth == 0 { id.to_owned() } else { format!("{id}-{}", nth + 1) }).collect();
            blocks.extend(ids.iter().zip(made).map(|(id, (name, input))| json!({ "type": "tool_use", "id": id, "name": name, "input": input })));
            if ids.len() > 1 {
                self.split.insert(id.to_owned(), ids);
            }
        }
        let stop = stop_reason(row, !calls.is_empty());
        for (nth, block) in blocks.into_iter().enumerate() {
            let message = json!({
                "model": text(row, "/meta/transcript/model"),
                "id": text(row, "/meta/transcript/messageId").unwrap_or(iid),
                "type": "message",
                "role": "assistant",
                "content": [block],
                "stop_reason": stop,
                "stop_sequence": null,
            });
            self.put(out, cwd, uuid_of(iid, nth), "assistant", json!({ "message": message }));
        }
    }

    fn result(&mut self, out: &mut String, cwd: &Path, iid: &str, row: &Value) {
        let call = row["toolCallId"].as_str().unwrap_or_default();
        let failed = row["isError"] == true || row["toolKind"] == "error";
        let mut blocks = vec![json!({ "tool_use_id": call, "type": "tool_result", "content": content(row), "is_error": failed })];
        for other in self.split.remove(call).into_iter().flatten().skip(1) {
            blocks.push(json!({ "tool_use_id": other, "type": "tool_result", "content": format!("With the result of {call}."), "is_error": failed }));
        }
        self.put(out, cwd, uuid_of(iid, 0), "user", json!({ "message": { "role": "user", "content": blocks } }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(rows: &[Value]) -> Vec<Value> {
        let (mut records, mut out) = (Records::new("sess_a", 1_798_240_994_443), String::new());
        for (nth, row) in rows.iter().enumerate() {
            records.write(&mut out, Path::new("/work"), &format!("itm_{nth}"), row);
        }
        assert!(records.split.is_empty(), "every call has its result");
        out.lines().map(|line| serde_json::from_str(line).expect("a record a line")).collect()
    }

    #[test]
    fn a_turn_reads_as_claude_code_writes_it() {
        let transcript = json!({ "messageId": "msg_1", "model": "opus", "at": 1_798_240_995_000_i64 });
        let made = records(&[
            json!({ "role": "user", "content": "<ctx>\nfix it", "meta": { "runtimeUserContext": { "prefix": "<ctx>\n", "suffix": "" } } }),
            json!({
                "role": "assistant", "content": "I look.", "meta": { "transcript": transcript },
                "thinkingBlocks": [{ "type": "thinking", "thinking": "hm", "signature": "s" }],
                "toolCalls": [
                    { "id": "c1", "name": "shell", "arguments": { "command": "ls", "timeout_ms": 5 } },
                    { "id": "c2", "name": "read", "arguments": { "file_path": ["a.rs", "b.rs"] } },
                ],
            }),
            json!({ "role": "tool", "toolCallId": "c1", "content": "a.rs", "toolKind": "normal" }),
            json!({ "role": "tool", "toolCallId": "c2", "content": "no such file", "toolKind": "error" }),
            json!({ "role": "assistant", "content": "Done.", "stopReason": "stop" }),
        ]);
        let kinds: Vec<_> = made.iter().map(|record| record["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["user", "assistant", "assistant", "assistant", "assistant", "assistant", "user", "user", "assistant"]);
        assert_eq!(made[0]["message"], json!({ "role": "user", "content": "fix it" }));
        assert_eq!((&made[0]["timestamp"], &made[0]["cwd"], &made[0]["sessionId"]), (&json!("2026-12-25T23:23:14.443Z"), &json!("/work"), &json!("sess_a")));
        assert!(made[0].get("isMeta").is_none());
        let blocks: Vec<_> = made[1..6].iter().map(|record| record["message"]["content"][0].clone()).collect();
        assert_eq!(blocks[0]["thinking"], "hm");
        assert_eq!(blocks[1], json!({ "type": "text", "text": "I look." }));
        assert_eq!(blocks[2], json!({ "type": "tool_use", "id": "c1", "name": "Bash", "input": { "command": "ls", "timeout": 5 } }));
        assert_eq!(blocks[3], json!({ "type": "tool_use", "id": "c2", "name": "Read", "input": { "file_path": Path::new("/work").join("a.rs") } }));
        assert_eq!((&blocks[4]["id"], &blocks[4]["name"]), (&json!("c2-2"), &json!("Read")));
        assert!(made[1..6].iter().all(|record| record["message"]["id"] == "msg_1" && record["message"]["stop_reason"] == "tool_use"));
        assert_eq!(made[6]["message"]["content"], json!([{ "tool_use_id": "c1", "type": "tool_result", "content": "a.rs", "is_error": false }]));
        assert_eq!((&made[7]["message"]["content"][0]["is_error"], &made[7]["message"]["content"][1]["tool_use_id"]), (&json!(true), &json!("c2-2")));
        assert_eq!((&made[8]["message"]["stop_reason"], &made[8]["message"]["id"]), (&json!("end_turn"), &json!("itm_4")));
        for pair in made.windows(2) {
            assert_eq!(pair[1]["parentUuid"], pair[0]["uuid"]);
        }
        let ids: std::collections::HashSet<_> = made.iter().map(|record| record["uuid"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), made.len());
    }

    #[test]
    fn a_summary_and_what_coy_says_are_marked() {
        let made = records(&[
            json!({ "role": "user", "content": "in short", "meta": { "source": "compact-summary" } }),
            json!({ "role": "user", "content": "a task has ended", "meta": { "source": "task-notification" } }),
            json!({ "role": "user", "content": [{ "type": "text", "text": "see" }, { "type": "image", "data": "aGk=", "mimeType": "image/png" }] }),
            json!({ "role": "assistant", "content": "" }),
        ]);
        assert_eq!(made.len(), 4, "an answer without a word has no record");
        assert_eq!((&made[0]["type"], &made[0]["subtype"]), (&json!("system"), &json!("compact_boundary")));
        assert_eq!((&made[1]["isCompactSummary"], &made[1]["message"]["content"]), (&json!(true), &json!("in short")));
        assert_eq!(made[2]["isMeta"], true);
        assert_eq!(made[3]["message"]["content"][1]["source"], json!({ "type": "base64", "media_type": "image/png", "data": "aGk=" }));
    }
}
