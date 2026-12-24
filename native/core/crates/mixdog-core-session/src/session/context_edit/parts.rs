//! The parts of a stored message row that the head may take out of its context, what stands in their place, and the way back
//! (ADR 0026, decisions 7 and 8). A part is named by the row it is of, so its original is found in the session's history,
//! which nothing here changes.

use serde_json::{Map, Value, json};

/// Where a row says what was taken out of it: a list of `{ id, edit }` in its `meta`, never on any wire.
const MARK: &str = "takenOut";
const INPUT: &str = "/input/";
const ANSWER: &str = "/answer";

/// What of a row it is.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Part {
    /// The content of a tool's result.
    Result,
    /// The arguments of the call with this id.
    Input(String),
    /// What the head said in an earlier answer.
    Answer,
}

/// The name of `part` of the row `iid`, as `session` `read-context` takes it.
pub fn name_of(iid: &str, part: &Part) -> String {
    match part {
        Part::Result => iid.to_owned(),
        Part::Input(call) => format!("{iid}{INPUT}{call}"),
        Part::Answer => format!("{iid}{ANSWER}"),
    }
}

/// The row and the part that `name` names.
pub fn named(name: &str) -> (&str, Part) {
    if let Some((iid, call)) = name.split_once(INPUT) {
        return (iid, Part::Input(call.to_owned()));
    }
    match name.strip_suffix(ANSWER) {
        Some(iid) => (iid, Part::Answer),
        None => (name, Part::Result),
    }
}

pub fn role(row: &Value) -> &str {
    row.get("role").and_then(Value::as_str).unwrap_or_default()
}

fn plain(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(parts) if !parts.is_empty() => {
            let texts: Option<Vec<&str>> = parts
                .iter()
                .map(|part| part.get("text").and_then(Value::as_str).filter(|_| part.get("type").and_then(Value::as_str) == Some("text")))
                .collect();
            Some(texts?.join("\n"))
        }
        _ => None,
    }
}

fn calls(row: &Value) -> &[Value] {
    row.get("toolCalls").and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// The text of `part` as the model reads it. `None` where the row has no such part, or one that is more than text (a picture, a
/// provider's own search): that is never taken out.
pub fn text_of(row: &Value, part: &Part) -> Option<String> {
    if row.get("nativeToolSearch").is_some_and(|native| !native.is_null()) {
        return None;
    }
    match part {
        Part::Result if role(row) == "tool" => plain(row.get("content")?),
        Part::Input(id) if role(row) == "assistant" => {
            let call = calls(row).iter().find(|call| call.get("id").and_then(Value::as_str) == Some(id))?;
            call.get("arguments").filter(|arguments| arguments.is_object()).map(Value::to_string)
        }
        Part::Answer if role(row) == "assistant" => row.get("content")?.as_str().map(str::to_owned),
        _ => None,
    }
    .filter(|text| !text.trim().is_empty())
}

/// What a provider replays of an answer word for word: it holds the text and the arguments a second time.
const REPLAYED: [&str; 4] = ["providerReplay", "reasoningItems", "assistantBlocks", "thinkingBlocks"];

fn set(row: &mut Map<String, Value>, part: &Part, value: Value) {
    match part {
        Part::Result | Part::Answer => {
            row.insert("content".into(), value);
        }
        Part::Input(id) => {
            let calls = row.get_mut("toolCalls").and_then(Value::as_array_mut);
            let call = calls.into_iter().flatten().find(|call| call.get("id").and_then(Value::as_str) == Some(id));
            if let Some(call) = call.and_then(Value::as_object_mut) {
                call.insert("arguments".into(), value);
            }
        }
    }
    if *part != Part::Result {
        REPLAYED.iter().for_each(|key| drop(row.shift_remove(*key)));
        // Gemini's thoughts and text parts, beside the account that served the answer.
        if let Some(Value::Object(metadata)) = row.get_mut("providerMetadata") {
            metadata.shift_remove("gemini");
        }
    }
}

fn marks(row: &Value) -> Vec<Value> {
    row.pointer("/meta/takenOut").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn set_marks(row: &mut Map<String, Value>, marks: Vec<Value>) {
    let Some(meta) = row.entry("meta").or_insert_with(|| json!({})).as_object_mut() else { return };
    if marks.is_empty() {
        meta.shift_remove(MARK);
    } else {
        meta.insert(MARK.into(), Value::Array(marks));
    }
    if row.get("meta").and_then(Value::as_object).is_some_and(Map::is_empty) {
        row.shift_remove("meta");
    }
}

/// The names of the parts `row` lacks, each with the edit that took it out.
pub fn taken_out(row: &Value) -> Vec<(String, String)> {
    let text = |mark: &Value, key: &str| mark.get(key).and_then(Value::as_str).map(str::to_owned);
    marks(row).iter().filter_map(|mark| Some((text(mark, "id")?, text(mark, "edit")?))).collect()
}

/// Puts `stands_in` in the place of `part` of the row `iid`, taken out by the edit `edit`. The row stays what it is to a
/// provider: a result still answers its call, and a call still has arguments.
pub fn take_out(row: &mut Value, iid: &str, part: &Part, stands_in: &str, edit: &str) {
    let mut held = marks(row);
    let Some(row) = row.as_object_mut() else { return };
    let value = match part {
        Part::Input(_) => json!({ "archived": stands_in }),
        Part::Result | Part::Answer => json!(stands_in),
    };
    set(row, part, value);
    held.push(json!({ "id": name_of(iid, part), "edit": edit }));
    set_marks(row, held);
}

/// Puts the part `name` names back into `row`, from `original`, the row as the history holds it. Whether it did.
pub fn put_back(row: &mut Value, original: &Value, name: &str) -> bool {
    let (_, part) = named(name);
    let value = match &part {
        Part::Result | Part::Answer => original.get("content"),
        Part::Input(id) => calls(original).iter().find(|call| call.get("id").and_then(Value::as_str) == Some(id)).and_then(|call| call.get("arguments")),
    };
    let Some(value) = value.cloned() else { return false };
    let held: Vec<Value> = marks(row).into_iter().filter(|mark| mark.get("id").and_then(Value::as_str) != Some(name)).collect();
    let Some(row) = row.as_object_mut() else { return false };
    set(row, &part, value);
    // The answer is whole again, so what the provider replays of it says the same and comes back with it.
    if part != Part::Result && held.is_empty() {
        replay_again(row, original);
    }
    set_marks(row, held);
    true
}

fn replay_again(row: &mut Map<String, Value>, original: &Value) {
    for key in REPLAYED {
        if let Some(replayed) = original.get(key) {
            row.insert(key.into(), replayed.clone());
        }
    }
    if let Some(gemini) = original.pointer("/providerMetadata/gemini")
        && let Some(metadata) = row.entry("providerMetadata").or_insert_with(|| json!({})).as_object_mut()
    {
        metadata.insert("gemini".into(), gemini.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Value {
        json!({
            "role": "assistant", "content": "I look at it.",
            "toolCalls": [{ "id": "c1", "name": "shell", "arguments": { "command": "cargo test" } }, { "id": "c2", "name": "read", "arguments": { "path": "a" } }],
            "providerReplay": { "items": [{ "type": "tool_use", "id": "c1", "input": { "command": "cargo test" } }] },
            "meta": { "transcript": { "messageId": "m1" } },
        })
    }

    #[test]
    fn every_part_comes_back_as_it_was() {
        let result = json!({ "role": "tool", "toolCallId": "c1", "content": "48 KB of output", "toolKind": "normal" });
        for (row, part) in [(result, Part::Result), (answer(), Part::Input("c1".into())), (answer(), Part::Answer)] {
            let name = name_of("row-1", &part);
            assert_eq!(named(&name), ("row-1", part.clone()));
            let mut edited = row.clone();
            take_out(&mut edited, "row-1", &part, "[taken out]", "edit-1");
            assert_eq!(taken_out(&edited), [(name.clone(), "edit-1".to_owned())]);
            assert!(text_of(&edited, &part).is_some_and(|text| text.contains("[taken out]")));
            assert!(put_back(&mut edited, &row, &name));
            assert_eq!(text_of(&edited, &part), text_of(&row, &part));
            assert!(taken_out(&edited).is_empty());
            assert_eq!(edited, row, "what a provider replays of the answer among it");
        }
    }

    /// What a provider replays of an answer holds each of its parts, so it comes back with the last of them.
    #[test]
    fn the_replay_comes_back_with_the_last_part() {
        let mut row = answer();
        row["providerMetadata"] = json!({ "accountRouting": { "accountId": "a" }, "gemini": { "textParts": [{ "text": "I look at it." }] } });
        let parts = [Part::Answer, Part::Input("c1".into())];
        let mut edited = row.clone();
        parts.iter().for_each(|part| take_out(&mut edited, "row-1", part, "[taken out]", "edit-1"));
        assert_eq!(edited["providerMetadata"], json!({ "accountRouting": { "accountId": "a" } }));
        assert!(put_back(&mut edited, &row, &name_of("row-1", &parts[0])));
        assert!(edited.get("providerReplay").is_none(), "it still holds the arguments that are out");
        assert!(put_back(&mut edited, &row, &name_of("row-1", &parts[1])));
        assert_eq!(edited, row);
    }

    #[test]
    fn a_call_keeps_its_result_and_its_neighbour() {
        let mut edited = answer();
        take_out(&mut edited, "row-1", &Part::Input("c1".into()), "[taken out]", "edit-1");
        assert_eq!(edited["toolCalls"][0], json!({ "id": "c1", "name": "shell", "arguments": { "archived": "[taken out]" } }));
        assert_eq!((&edited["toolCalls"][1], &edited["content"]), (&answer()["toolCalls"][1], &answer()["content"]));
        assert!(edited.get("providerReplay").is_none(), "no second copy of the arguments is sent");
    }

    #[test]
    fn what_is_more_than_text_is_no_part() {
        let picture = json!({ "role": "tool", "toolCallId": "c", "content": [{ "type": "text", "text": "seen" }, { "type": "image", "data": "…" }] });
        assert_eq!(text_of(&picture, &Part::Result), None);
        let search = json!({ "role": "tool", "toolCallId": "c", "content": "found", "nativeToolSearch": { "tools": [] } });
        assert_eq!(text_of(&search, &Part::Result), None);
        assert_eq!(text_of(&json!({ "role": "user", "content": "mine" }), &Part::Result), None, "what the person said is no part");
        assert_eq!(text_of(&json!({ "role": "user", "content": "mine" }), &Part::Answer), None);
    }
}
