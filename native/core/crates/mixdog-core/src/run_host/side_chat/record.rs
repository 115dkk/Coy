//! The finished prefix of the stored model context, as words rather than provider messages.

use std::collections::HashMap;

use mixdog_agent::compact::redact::{is_sensitive_key, redact_raw_secret_string};
use mixdog_agent::message::AgentMessage;
use mixdog_agent::project::{is_actual_user_instruction, is_summary_message};
use mixdog_core_api::ids::{ItemId, ThreadId};
use mixdog_core_session::session::SensitiveMarks;
use mixdog_core_session::session::failed_prompt::stripped_content;
use mixdog_protocol::message_class::{is_typed, meta_source};
use mixdog_protocol::text_class::is_internal_transcript_display_text;
use serde_json::{Value, json};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub id: ItemId,
    pub text: String,
    pub tool: bool,
}

/// So many rows say what goes on. A turn with many calls at once has more of them.
const PENDING: usize = 8;

fn calls(row: &Value) -> &[Value] {
    row.get("toolCalls").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
}

/// Live text and early results are drafts, not model rows. A call, though, is committed before it runs. Hold back the
/// whole suffix from the first open call, even when another agent has finished a later call first. An ACP background
/// handoff can still amend its provisional result after the turn ends.
fn finished(rows: &[(ItemId, Value)], working: bool) -> &[(ItemId, Value)] {
    let mut open = HashMap::new();
    let mut end = rows.len();
    let mut input = None;
    for (i, (_, row)) in rows.iter().enumerate() {
        match row["role"].as_str() {
            // Before the first response the input can still acquire turn context or go back to the composer on cancel.
            Some("user") if row.pointer("/meta/transcript/attemptId").is_some() => {
                // A call left without a result by an older interrupted turn isn't running again.
                open.clear();
                input = Some(i);
            }
            Some("assistant") => {
                if !matches!(meta_source(row), Some("skill-selection" | "context-ack")) {
                    input = None;
                }
                for call in calls(row) {
                    if let Some(id) = call["id"].as_str() {
                        open.insert(id, i);
                    }
                }
            }
            Some("tool") => {
                let start = row["toolCallId"].as_str().and_then(|id| open.remove(id));
                if row.pointer("/meta/backgroundPending") == Some(&Value::Bool(true)) {
                    end = end.min(start.unwrap_or(i));
                }
            }
            _ => {}
        }
    }
    if working {
        end = open.into_values().chain(input).fold(end, usize::min);
    }
    &rows[..end]
}

/// The last block retains the stored item id, so the cursor of a complete piece is a real item. Separate the earlier
/// blocks so dropping a tool never drops the agent's words. Escape the reserved namespace for imported ids too.
fn block_id(id: &ItemId, nth: usize) -> ItemId {
    if nth == 0 && !id.as_str().starts_with("side:block:") { id.clone() } else { ItemId::from(format!("side:block:{nth}:{id}")) }
}

pub(super) fn render(rows: &[(ItemId, Value)], sensitive: &dyn SensitiveMarks, thread: &ThreadId, working: bool) -> Vec<Row> {
    words(finished(rows, working), sensitive, thread)
}

/// What goes on now: the last rows that [`render`] holds back while the agent works, an instruction that has no answer yet or a command
/// that still runs. It stands beside one question and is never taken for the record, where the same rows come again once they are final.
pub(super) fn pending(rows: &[(ItemId, Value)], sensitive: &dyn SensitiveMarks, thread: &ThreadId, working: bool) -> String {
    if !working {
        return String::new();
    }
    let rows = words(&rows[finished(rows, working).len()..], sensitive, thread);
    let last = rows.len().saturating_sub(PENDING);
    rows.into_iter().skip(last).map(|row| cut(row.text)).collect::<Vec<_>>().join("\n")
}

fn words(rows: &[(ItemId, Value)], sensitive: &dyn SensitiveMarks, thread: &ThreadId) -> Vec<Row> {
    // A tool can mark a value while we read an earlier row containing it. The first pass in that case is not safe to send.
    loop {
        let version = sensitive.version(thread);
        let mut out = Vec::new();
        for (id, row) in rows {
            let role = row["role"].as_str();
            let (label, words) = match role {
                Some("user") => {
                    let words = content(&stripped_content(row));
                    let Some(label) = user_label(row, &words) else { continue };
                    (label, words)
                }
                Some("assistant") if meta_source(row) != Some("context-ack") => ("[agent]", content(&row["content"])),
                Some("tool") => ("[result]", content(&row["content"])),
                _ => continue,
            };
            // Project only what can be shown. Keep names on calls: the session masks even a one-character fill in its
            // own fields. Strip runtime boundaries *before* this projection, as redaction can change the boundary text.
            let tools = if role == Some("assistant") { calls(row) } else { &[] };
            let projected;
            let (words, tools) = if version == 0 {
                (words.as_str(), tools)
            } else {
                let visible = json!({ "content": words, "toolCalls": tools });
                projected = sensitive.redacted(thread, std::slice::from_ref(&visible));
                let Some(safe) = projected.first() else { continue };
                (safe["content"].as_str().unwrap_or_default(), calls(safe))
            };
            let mask = |text: &str| sensitive.redact_text(thread, text);
            let text = redact_raw_secret_string(&mask(words));
            let result = role == Some("tool");
            let ack = label == "[agent]" && text.trim() == "." && tools.is_empty();
            if result || (!text.trim().is_empty() && !ack) {
                let body = if result { cut(text) } else { text };
                out.push(Row { id: block_id(id, tools.len()), text: format!("{label} {body}"), tool: result });
            }
            for (index, call) in tools.iter().enumerate() {
                let name = redact_raw_secret_string(&mask(call["name"].as_str().unwrap_or("tool")));
                let args = cut(mask(&arguments(&call["arguments"])));
                let text = format!("[agent used {name}] {args}");
                out.push(Row { id: block_id(id, tools.len() - index - 1), text, tool: true });
            }
        }
        if version == sensitive.version(thread) {
            return out;
        }
    }
}

fn user_label(row: &Value, words: &str) -> Option<&'static str> {
    if row.pointer("/meta/transcript/retryContinuation") == Some(&Value::Bool(true)) {
        return None;
    }
    if is_typed(row) || meta_source(row) == Some("import") {
        return Some("[person]");
    }
    match meta_source(row) {
        Some("compact-summary") => return Some("[summary]"),
        None | Some("steering") => {}
        _ => return None,
    }
    let message = AgentMessage::user(words);
    if is_summary_message(&message) {
        Some("[summary]")
    } else if is_actual_user_instruction(&message) && !is_internal_transcript_display_text(words) {
        Some("[person]")
    } else {
        None
    }
}

/// Only visible content, never provider replay, thoughts, binary data, attachment paths or the runtime's files note.
fn content(value: &Value) -> String {
    let value = value.get("content").unwrap_or(value);
    if let Some(text) = value.as_str() {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut after_media = false;
    for part in value.as_array().into_iter().flatten() {
        let file = || part["filename"].as_str().or_else(|| part["name"].as_str()).filter(|name| !name.is_empty()).unwrap_or("[file]");
        let (text, media) = match part["type"].as_str() {
            Some("image") => ("[picture]", true),
            Some("file") => (file(), true),
            Some("text") if !part["attachmentReference"].is_null() => continue,
            Some("text") if part["textKind"] == "file" || part["attachmentRef"].is_string() => (file(), true),
            Some("text") => (part["text"].as_str().unwrap_or_default(), false),
            _ => (part.as_str().unwrap_or_default(), false),
        };
        if text.is_empty() {
            continue;
        }
        // Adjacent text blocks may split a marked value. Join them before redaction.
        if !out.is_empty() && (media || after_media) {
            out.push('\n');
        }
        out.push_str(text);
        after_media = media;
    }
    out
}

/// A stored call may already be JSON text. Redact decoded strings before escaping and preserve JSON quoting for masked fields.
fn arguments(value: &Value) -> String {
    fn scrub(value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(redact_raw_secret_string(text)),
            Value::Array(items) => Value::Array(items.iter().map(scrub).collect()),
            Value::Object(fields) => {
                // A bridge can store the wire call around a sensitive fill rather than the execution call that marked it.
                let fill = fields.get("sensitive") == Some(&Value::Bool(true));
                Value::Object(
                    fields
                        .iter()
                        .map(|(key, value)| {
                            let private = is_sensitive_key(key) || (fill && matches!(key.as_str(), "text" | "value" | "fields"));
                            let next = if private { Value::String("[redacted]".into()) } else { scrub(value) };
                            (redact_raw_secret_string(key), next)
                        })
                        .collect(),
                )
            }
            _ => value.clone(),
        }
    }
    match value {
        Value::Null => "{}".into(),
        Value::String(raw) => serde_json::from_str::<Value>(raw).map_or_else(|_| scrub(value), |parsed| scrub(&parsed)).to_string(),
        _ => scrub(value).to_string(),
    }
}

fn cut(text: String) -> String {
    let length = text.chars().count();
    if length <= 980 {
        return text;
    }
    let head = text.char_indices().nth(600).expect("over 980 characters").0;
    let tail = text.char_indices().rev().nth(299).expect("over 980 characters").0;
    format!("{}[... {} characters left out ...]{}", &text[..head], length - 900, &text[tail..])
}
