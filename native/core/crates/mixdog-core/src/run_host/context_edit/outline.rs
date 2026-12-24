//! What the head may take out of its context, as a list it can decide from without reading any of it (ADR 0026, decision 6).

use std::collections::{HashMap, HashSet};

use mixdog_core_api::ids::ItemId;
use serde_json::{Value, json};

use mixdog_core_session::session::context_edit::parts::{Part, name_of, role, taken_out, text_of};

/// A part smaller than this many tokens is not worth a line of the list.
const WORTH_A_LINE: u64 = 200;
/// The list names the largest parts, no more than this.
const LINES: usize = 300;
/// How much of an argument, and of a first line, the list quotes.
const QUOTED: usize = 120;

/// One part the head may take out.
#[derive(Clone, PartialEq, Debug)]
pub struct Entry {
    /// What the list calls it: its number.
    pub id: String,
    /// Where its row is in the context.
    pub at: usize,
    pub part: Part,
    /// The name its original is found by ([`name_of`]).
    pub name: String,
    pub tool: String,
    /// The call's own argument, or empty for an answer.
    pub what: String,
    pub tokens: u64,
    pub bytes: usize,
    pub said_at: Option<i64>,
    pub first_line: String,
}

impl Entry {
    pub fn kind(&self) -> &'static str {
        match self.part {
            Part::Result => "result",
            Part::Input(_) => "input",
            Part::Answer => "answer",
        }
    }

    /// The part in a few words: `shell "cargo test"`, `input of edit "src/a.rs"`, `your answer "The parser …"`.
    pub fn title(&self) -> String {
        match self.part {
            Part::Result => format!("{} {}", self.tool, json!(self.what)),
            Part::Input(_) => format!("input of {} {}", self.tool, json!(self.what)),
            Part::Answer => format!("your answer {}", json!(self.first_line)),
        }
    }
}

/// What of a context can be taken out.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Outline {
    pub entries: Vec<Entry>,
    /// The size of the whole conversation, without instructions and tools.
    pub tokens: u64,
}

impl Outline {
    pub fn removable(&self) -> u64 {
        self.entries.iter().map(|entry| entry.tokens).sum()
    }
}

/// A rough count: four letters of a Latin text to a token, one of any other.
pub fn tokens_of(text: &str) -> u64 {
    let ascii = text.bytes().filter(u8::is_ascii).count() as u64;
    let other = text.chars().filter(|letter| !letter.is_ascii()).count() as u64;
    ascii.div_ceil(4) + other
}

/// The size of what `rows` say, as [`tokens_of`] counts it.
pub fn conversation_tokens(rows: &[(ItemId, Value)]) -> u64 {
    rows.iter().map(|(_, row)| tokens_of(&row["content"].to_string()) + row.get("toolCalls").map_or(0, |calls| tokens_of(&calls.to_string()))).sum()
}

/// `text` on one line, cut to `most` letters.
pub fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

fn first_line(text: &str) -> String {
    cut(text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default(), QUOTED)
}

/// The argument that says what a call was about.
fn argument_of(call: &Value) -> String {
    const TELLING: [&str; 10] = ["command", "path", "file_path", "pattern", "query", "url", "symbol", "action", "description", "prompt"];
    let Some(arguments) = call.get("arguments") else { return String::new() };
    let telling = TELLING.iter().find_map(|key| arguments.get(*key)).unwrap_or(arguments);
    cut(&telling.as_str().map_or_else(|| telling.to_string(), str::to_owned), QUOTED)
}

/// Where the last exchange begins: the newest thing a person said. Nothing from there on is offered, and without one nothing is.
pub fn last_exchange(rows: &[(ItemId, Value)]) -> usize {
    let said = |row: &Value| role(row) == "user" && row.pointer("/meta/source").is_none() && !row.get("meta").is_some_and(Value::is_string);
    rows.iter().rposition(|(_, row)| said(row)).unwrap_or(0)
}

/// The list of `rows`, the conversation without the message that waits. A part is offered only where `original` holds it under
/// the name of its row exactly as the context has it: only that can be brought back.
pub fn outline(rows: &[(ItemId, Value)], original: &dyn Fn(&str) -> Option<Value>) -> Outline {
    let tokens = conversation_tokens(rows);
    let mut called: HashMap<&str, &Value> = HashMap::new();
    let mut answered: HashSet<&str> = HashSet::new();
    for (_, row) in rows {
        for call in row.get("toolCalls").and_then(Value::as_array).into_iter().flatten() {
            if let Some(id) = call.get("id").and_then(Value::as_str) {
                called.insert(id, call);
            }
        }
        if role(row) == "tool" {
            answered.extend(row.get("toolCallId").and_then(Value::as_str));
        }
    }
    let tool_of = |call: &Value| call.get("name").and_then(Value::as_str).unwrap_or("a tool").to_owned();
    let mut entries = Vec::new();
    for (at, (iid, row)) in rows[..last_exchange(rows)].iter().enumerate() {
        let said_at = row.pointer("/toolTiming/resultCompletedAt").or_else(|| row.pointer("/meta/transcript/at")).and_then(Value::as_i64);
        let parts: Vec<(Part, String, String)> = match role(row) {
            "tool" => {
                let Some(call) = row.get("toolCallId").and_then(Value::as_str).and_then(|id| called.get(id)) else { continue };
                vec![(Part::Result, tool_of(call), argument_of(call))]
            }
            // A row the runtime wrote in the head's name (a summary's acknowledgement) is not the head's to judge.
            "assistant" if row.pointer("/meta/source").is_none() => {
                let calls = row.get("toolCalls").and_then(Value::as_array).into_iter().flatten();
                let closed = calls.filter_map(|call| Some((call.get("id")?.as_str().filter(|id| answered.contains(id))?, call)));
                let inputs = closed.map(|(id, call)| (Part::Input(id.to_owned()), tool_of(call), argument_of(call)));
                inputs.chain([(Part::Answer, String::new(), String::new())]).collect()
            }
            _ => continue,
        };
        let gone = taken_out(row);
        let mut stored = None;
        for (part, tool, what) in parts {
            let name = name_of(iid.as_str(), &part);
            let Some(text) = text_of(row, &part).filter(|_| !gone.iter().any(|(taken, _)| *taken == name)) else { continue };
            let tokens = tokens_of(&text);
            if tokens < WORTH_A_LINE {
                continue;
            }
            let stored = stored.get_or_insert_with(|| original(iid.as_str()));
            if stored.as_ref().and_then(|stored| text_of(stored, &part)).as_ref() != Some(&text) {
                continue;
            }
            entries.push(Entry { id: String::new(), at, part, name, tool, what, tokens, bytes: text.len(), said_at, first_line: first_line(&text) });
        }
    }
    if entries.len() > LINES {
        let mut sizes: Vec<u64> = entries.iter().map(|entry| entry.tokens).collect();
        sizes.sort_unstable_by(|a, b| b.cmp(a));
        let least = sizes[LINES - 1];
        entries.retain(|entry| entry.tokens >= least);
        entries.truncate(LINES);
    }
    for (number, entry) in entries.iter_mut().enumerate() {
        entry.id = (number + 1).to_string();
    }
    Outline { entries, tokens }
}

/// How long ago `at` was, in words.
pub fn age(at: Option<i64>, now: i64) -> String {
    let Some(minutes) = at.map(|at| (now - at).max(0) / 60_000) else { return "unknown".to_owned() };
    match minutes {
        0..=59 => format!("{minutes} min"),
        60..=2879 => format!("{} h", minutes / 60),
        _ => format!("{} days", minutes / 1440),
    }
}

/// The list as the head reads it: one JSON line per part.
pub fn listed(entries: &[Entry], now: i64) -> String {
    let line = |entry: &Entry| {
        let mut line = json!({ "id": entry.id, "kind": entry.kind() });
        if entry.part != Part::Answer {
            line["tool"] = json!(entry.tool);
            line["what"] = json!(entry.what);
        }
        line["tokens"] = json!(entry.tokens);
        line["age"] = json!(age(entry.said_at, now));
        line["first_line"] = json!(entry.first_line);
        line.to_string()
    };
    entries.iter().map(line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(list: Vec<(&str, Value)>) -> Vec<(ItemId, Value)> {
        list.into_iter().map(|(id, row)| (ItemId::from(id.to_owned()), row)).collect()
    }

    fn call(id: &str, tool: &str, arguments: Value) -> Value {
        json!({ "id": id, "name": tool, "arguments": arguments })
    }

    fn long(word: &str) -> String {
        format!("{word}\n").repeat(400)
    }

    /// What the person said, a summary, the last exchange, an open call and a part whose original is another one are not offered.
    #[test]
    fn only_what_may_go_and_can_come_back_is_on_the_list() {
        let context = rows(vec![
            ("sum", json!({ "role": "user", "content": long("summary"), "meta": { "source": "compact-summary" } })),
            ("ack", json!({ "role": "assistant", "content": long("ack"), "meta": { "source": "context-ack" } })),
            ("u1", json!({ "role": "user", "content": long("please") })),
            (
                "a1",
                json!({ "role": "assistant", "content": long("I will"), "toolCalls": [
                call("c1", "shell", json!({ "command": "cargo test --workspace" })),
                call("c2", "write", json!({ "path": "src/a.rs", "content": long("code") })),
                call("c3", "shell", json!({ "command": long("open") })),
            ] }),
            ),
            ("t1", json!({ "role": "tool", "toolCallId": "c1", "content": long("running 3 tests"), "toolTiming": { "resultCompletedAt": 1_000 } })),
            ("t2", json!({ "role": "tool", "toolCallId": "c2", "content": "written" })),
            ("t9", json!({ "role": "tool", "toolCallId": "c9", "content": long("whose call is gone") })),
            ("a2", json!({ "role": "assistant", "content": long("changed since") })),
            ("n1", json!({ "role": "user", "content": long("a notice"), "meta": { "source": "task-notification" } })),
            ("u2", json!({ "role": "user", "content": "the last one" })),
            ("a3", json!({ "role": "assistant", "content": long("the last answer") })),
        ]);
        let held = context.clone();
        let original = move |id: &str| {
            let row = held.iter().find(|(iid, _)| iid.as_str() == id).map(|(_, row)| row.clone())?;
            Some(if id == "a2" { json!({ "role": "assistant", "content": "as it was" }) } else { row })
        };
        let outline = outline(&context, &original);
        let named: Vec<_> = outline.entries.iter().map(|entry| (entry.id.as_str(), entry.name.as_str(), entry.title())).collect();
        assert_eq!(
            named,
            [
                ("1", "a1/input/c2", "input of write \"src/a.rs\"".to_owned()),
                ("2", "a1/answer", "your answer \"I will\"".to_owned()),
                ("3", "t1", "shell \"cargo test --workspace\"".to_owned()),
            ]
        );
        assert!(outline.removable() < outline.tokens);
        let text = listed(&outline.entries[2..], 1_000 + 3 * 3_600_000);
        assert_eq!(
            text,
            r#"{"id":"3","kind":"result","tool":"shell","what":"cargo test --workspace","tokens":1600,"age":"3 h","first_line":"running 3 tests"}"#
        );
        assert_eq!(super::outline(&context[..2], &original).entries, [], "nobody said anything yet");
    }

    #[test]
    fn a_part_taken_out_before_is_not_offered_again() {
        let mut row = json!({ "role": "tool", "toolCallId": "c1", "content": long("x") });
        let originals = row.clone();
        mixdog_core_session::session::context_edit::parts::take_out(&mut row, "t1", &Part::Result, &long("a long note"), "edit-1");
        let context = rows(vec![
            ("a1", json!({ "role": "assistant", "content": "", "toolCalls": [call("c1", "shell", json!({ "command": "ls" }))] })),
            ("t1", row),
            ("u1", json!({ "role": "user", "content": "next" })),
        ]);
        assert_eq!(outline(&context, &|_| Some(originals.clone())).entries, []);
    }

    #[test]
    fn a_long_list_names_the_largest_parts_in_their_order() {
        let mut list = vec![("u0".to_owned(), json!({ "role": "user", "content": "go" }))];
        for n in 0..LINES + 50 {
            list.push((
                format!("a{n}"),
                json!({ "role": "assistant", "content": "", "toolCalls": [call(&format!("c{n}"), "read", json!({ "path": n.to_string() }))] }),
            ));
            list.push((format!("t{n}"), json!({ "role": "tool", "toolCallId": format!("c{n}"), "content": "y".repeat(1000 + n * 8) })));
        }
        list.push(("u1".to_owned(), json!({ "role": "user", "content": "and now" })));
        let context: Vec<_> = list.into_iter().map(|(id, row)| (ItemId::from(id), row)).collect();
        let held = context.clone();
        let outline = outline(&context, &|id| held.iter().find(|(iid, _)| iid.as_str() == id).map(|(_, row)| row.clone()));
        assert_eq!((outline.entries.len(), outline.entries[0].name.as_str(), outline.entries[0].id.as_str()), (LINES, "t50", "1"));
    }

    #[test]
    fn a_quote_is_cut_between_letters_and_stays_on_one_line() {
        assert_eq!(cut("한국어 문장\n둘째 줄", 6), "한국어 문장…");
        assert_eq!(tokens_of("한국어"), 3);
        assert_eq!((age(None, 5), age(Some(0), 59 * 60_000), age(Some(0), 72 * 3_600_000)), ("unknown".into(), "59 min".into(), "3 days".into()));
    }
}
