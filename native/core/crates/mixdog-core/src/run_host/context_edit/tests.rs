use mixdog_agent::message_row::message_of;
use mixdog_ai::providers::anthropic::{AnthropicCodec, AnthropicConfig, Flavor};
use mixdog_ai::providers::google::codec::GoogleCodec;
use mixdog_ai::providers::google::traits::CatalogGoogleTraits;
use mixdog_ai::providers::openai::codec::OpenAiCodec;
use mixdog_ai::providers::openai::config::{NoFacts, OpenAiConfig, WireContext};
use mixdog_core_api::domain::keepalive::TransportKind;
use mixdog_core_api::domain::provider::{ModelRequest, ToolDefinition, WireCodec};
use mixdog_core_session::session::context_edit::undone;

use super::*;

struct FixedWire;

impl WireContext for FixedWire {
    fn request_id(&self) -> String {
        "0".repeat(32)
    }
    fn now_unix_ms(&self) -> u64 {
        0
    }
    fn turn_state(&self, _: &str, _: &str) -> Option<String> {
        None
    }
    fn var(&self, _: &str) -> Option<String> {
        None
    }
}

fn wires() -> Vec<(&'static str, &'static str, Arc<dyn WireCodec>)> {
    let responses = OpenAiConfig::api_key(false, Arc::new(NoFacts), Arc::new(FixedWire));
    vec![
        ("anthropic", "claude-opus-4-7", Arc::new(AnthropicCodec::new(Flavor::ApiKey, AnthropicConfig::new(Arc::new(|_: &str| None))))),
        ("responses", "gpt-5", Arc::new(OpenAiCodec::new(responses, TransportKind::Http1))),
        ("chat", "local-model", mixdog_ai::providers::local::codec("http://127.0.0.1:9/v1")),
        ("gemini", "gemini-2.5-flash", Arc::new(GoogleCodec::gemini("https://generativelanguage.googleapis.com", Arc::new(CatalogGoogleTraits(Vec::new()))))),
    ]
}

const SECRET: &str = "a line of the output";

fn row(iid: &str, body: Value) -> (ItemId, Value) {
    (ItemId::from(iid.to_owned()), body)
}

/// A conversation with two calls in one answer, one of them large in its input and both in their results, a long answer, a last
/// exchange, and what a provider replays of each answer.
fn conversation() -> Vec<(ItemId, Value)> {
    let output = format!("{SECRET}\n").repeat(3_000);
    let written = format!("{SECRET} written\n").repeat(400);
    let call = |id: &str, tool: &str, arguments: Value| json!({ "id": id, "name": tool, "arguments": arguments });
    let replay = |text: &str| json!({ "version": 1, "provider": "anthropic", "items": [{ "type": "text", "text": text }] });
    let story = format!("What I did:\n{}", format!("{SECRET} told ").repeat(300));
    vec![
        row("u1", json!({ "role": "user", "content": "please test it", "meta": { "transcript": { "typed": true } } })),
        row(
            "a1",
            json!({
                "role": "assistant", "content": "I run it.",
                "toolCalls": [call("c1", "shell", json!({ "command": "cargo test" })), call("c2", "write", json!({ "path": "a.rs", "content": written }))],
                "providerReplay": { "version": 1, "provider": "anthropic", "items": [
                    { "type": "text", "text": "I run it." },
                    { "type": "tool_use", "id": "c1", "name": "shell", "input": { "command": "cargo test" } },
                    { "type": "tool_use", "id": "c2", "name": "write", "input": { "path": "a.rs", "content": written } },
                ] },
            }),
        ),
        row("t1", json!({ "role": "tool", "toolCallId": "c1", "content": output, "toolKind": "normal", "toolTiming": { "resultCompletedAt": 1_000 } })),
        row("t2", json!({ "role": "tool", "toolCallId": "c2", "content": "written", "toolKind": "normal" })),
        row("a2", json!({ "role": "assistant", "content": story, "providerReplay": replay(&story) })),
        row("u2", json!({ "role": "user", "content": "and what is left?", "meta": { "transcript": { "typed": true } } })),
        row("a3", json!({ "role": "assistant", "content": "The docs.", "providerReplay": replay("The docs.") })),
    ]
}

fn held(rows: &[(ItemId, Value)]) -> std::collections::HashMap<String, Value> {
    rows.iter().map(|(iid, row)| (iid.as_str().to_owned(), row.clone())).collect()
}

fn listed_of(rows: &[(ItemId, Value)]) -> Outline {
    let originals = held(rows);
    outline(rows, &|iid| originals.get(iid).cloned())
}

/// The whole list taken out, the first part with a note.
fn all_out(rows: &[(ItemId, Value)]) -> Vec<(ItemId, Value)> {
    let list = listed_of(rows);
    let decided: Decided = list.entries.iter().map(|entry| (entry.id.clone(), (entry.id == "1").then(|| "it wrote a.rs".to_owned()))).collect();
    edited(rows, &list.entries, &decided, "edit-1")
}

fn body(codec: &dyn WireCodec, model: &str, rows: &[(ItemId, Value)]) -> String {
    let tool = |name: &str| ToolDefinition {
        name: name.into(),
        description: name.into(),
        input_schema: json!({ "type": "object" }),
        defer_loading: false,
        freeform: None,
    };
    let mut messages: Vec<_> = rows.iter().map(|(_, row)| message_of(row).expect("a row").message).collect();
    messages.push(AgentMessage::user("go on").message);
    let request = ModelRequest { model: model.into(), messages, tools: vec![tool("shell"), tool("write")], options: RequestOptions::default() };
    String::from_utf8(codec.encode(&request).expect("the wire takes it").body.to_vec()).expect("json")
}

/// Every string under a key of `keys`, wherever it is.
fn named(value: &Value, keys: &[&str], out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if let Some(text) = value.as_str().filter(|_| keys.contains(&key.as_str())) {
                    out.push(text.to_owned());
                }
                named(value, keys, out);
            }
        }
        Value::Array(list) => list.iter().for_each(|value| named(value, keys, out)),
        _ => {}
    }
}

/// On every wire each call has its result, the lines that stand in are sent, nothing of what was taken out is, and the request
/// is the same as before once the edit is undone (but for what a provider replays word for word).
#[test]
fn an_edited_conversation_is_a_valid_request_on_every_wire() {
    let whole = conversation();
    let rows = all_out(&whole);
    assert_eq!(rows.len(), whole.len());
    for (wire, model, codec) in wires() {
        let sent = body(&*codec, model, &rows);
        let value: Value = serde_json::from_str(&sent).expect("json");
        assert!(!sent.contains(SECRET), "{wire}: nothing of what was taken out is sent: {sent}");
        assert_eq!(sent.matches("brings it back").count(), 3, "{wire}: {sent}");
        assert!(sent.contains("it wrote a.rs") && sent.contains("please test it") && sent.contains("The docs."), "{wire}: {sent}");
        let (calls, results): (Vec<&Value>, Vec<&Value>) = match wire {
            "anthropic" => {
                let blocks: Vec<&Value> = value["messages"].as_array().unwrap().iter().filter_map(|message| message["content"].as_array()).flatten().collect();
                let of = |kind: &str| blocks.iter().copied().filter(|block| block["type"] == kind).collect::<Vec<_>>();
                (of("tool_use").iter().map(|block| &block["id"]).collect(), of("tool_result").iter().map(|block| &block["tool_use_id"]).collect())
            }
            "responses" => {
                let of = |kind: &str| value["input"].as_array().unwrap().iter().filter(|item| item["type"] == kind).map(|item| &item["call_id"]).collect();
                (of("function_call"), of("function_call_output"))
            }
            "chat" => {
                let messages = value["messages"].as_array().unwrap();
                let calls = messages.iter().filter_map(|message| message["tool_calls"].as_array()).flatten().map(|call| &call["id"]).collect();
                (calls, messages.iter().filter(|message| message["role"] == "tool").map(|message| &message["tool_call_id"]).collect())
            }
            _ => {
                let parts: Vec<&Value> = value["contents"].as_array().unwrap().iter().filter_map(|content| content["parts"].as_array()).flatten().collect();
                let of = |kind: &str| parts.iter().filter(|part| part.get(kind).is_some()).map(|part| &part[kind]["name"]).collect::<Vec<_>>();
                (of("functionCall"), of("functionResponse"))
            }
        };
        assert_eq!((calls.len(), &calls), (2, &results), "{wire}: every call has its result, in order");
        let (back, parts) = undone(&rows, Some("edit-1"), &held(&whole));
        assert_eq!(parts, 3);
        let mut unreplayed = whole.clone();
        for (iid, row) in &mut unreplayed {
            if matches!(iid.as_str(), "a1" | "a2") {
                row.as_object_mut().unwrap().shift_remove("providerReplay");
            }
        }
        assert_eq!(body(&*codec, model, &back), body(&*codec, model, &unreplayed), "{wire}: undone, the request is the one before");
    }
}

/// The head reads the message that waits, the last exchange and the list, and not the conversation.
#[test]
fn the_head_decides_from_a_list() {
    let rows = conversation();
    let list = listed_of(&rows);
    let named: Vec<_> = list.entries.iter().map(|entry| (entry.kind(), entry.name.as_str())).collect();
    assert_eq!(named, [("input", "a1/input/c2"), ("result", "t1"), ("answer", "a2/answer")]);
    assert!(list.removable() * 4 > list.tokens);
    let text = opening(&rows, &json!({ "role": "user", "content": "Write the docs." }), &list, 3_601_000);
    for expected in ["Write the docs.", "and what is left?", "The docs.", "\"what\":\"cargo test\"", "\"age\":\"1 h\""] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    assert!(text.len() < 2_000 && !text.contains("please test it"), "{text}");
}

/// What stands in names the part, its size, and the way back; the note follows it.
#[test]
fn the_line_that_stays_says_what_was_there() {
    let rows = held(&all_out(&conversation()));
    assert_eq!(rows["t1"]["content"], "[taken out by you: shell \"cargo test\", 62 KB. session read-context item_id=t1 brings it back]");
    let input = rows["a1"]["toolCalls"][1]["arguments"]["archived"].as_str().expect("a line");
    assert!(input.starts_with("[taken out by you: input of write \"a.rs\", ") && input.ends_with("\nYour note: it wrote a.rs"), "{input}");
    assert_eq!(rows["a1"]["toolCalls"][0], conversation()[1].1["toolCalls"][0]);
}

/// Only a message somebody typed waits for the head: not a notice, a routine, or a turn the runtime began.
#[test]
fn only_a_typed_message_waits() {
    let input = |meta: Value| json!({ "role": "user", "content": "x", "meta": meta });
    assert!(typed(&input(json!({ "transcript": { "typed": true } }))));
    for meta in [
        json!({}),
        json!({ "source": "task-notification", "transcript": { "typed": true } }),
        json!({ "transcript": { "typed": true, "routineTrigger": { "name": "daily" } } }),
        json!({ "transcript": { "typed": false } }),
    ] {
        assert!(!typed(&input(meta.clone())), "{meta}");
    }
}

/// The stored row reads back as the item that was shown.
#[test]
fn a_row_holds_the_item() {
    let entry = ContextEditEntry { id: "t1".into(), kind: ContextEditKind::Result, title: "shell".into(), tokens: 5, note: None };
    let row = row_of(&shown("edit-1", ContextEditState::Failed, 10, 10, vec![entry], Some("overloaded")));
    assert_eq!(
        row,
        json!({ "id": "edit-1", "tokensBefore": 10, "tokensAfter": 10, "entries": [{ "id": "t1", "kind": "result", "title": "shell", "tokens": 5 }], "state": "failed", "kind": "contextEdit", "detail": "overloaded" })
    );
}

/// What OpenAI Responses and Gemini keep beside an answer to replay it (its reasoning items, signed text parts and thoughts, a
/// call's signature) goes with a part that is taken out: nothing of it is sent, and the calls keep their results.
#[test]
fn what_a_provider_keeps_of_an_answer_goes_with_it() {
    let shapes: [(&str, fn(&mut Value)); 2] = [
        ("responses", |row| {
            let calls: Vec<Value> = row["toolCalls"].as_array().cloned().unwrap_or_default();
            let mut items = vec![json!({ "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "sealed" })];
            if let Some(text) = row["content"].as_str().filter(|text| !text.is_empty()) {
                items.push(json!({ "type": "message", "role": "assistant", "content": [{ "type": "output_text", "text": text }] }));
            }
            let call =
                |call: &Value| json!({ "type": "function_call", "call_id": call["id"], "name": call["name"], "arguments": call["arguments"].to_string() });
            items.extend(calls.iter().map(call));
            row["providerReplay"] = json!({ "version": 1, "provider": "openai", "items": items });
            row["reasoningItems"] = json!([{ "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "sealed" }]);
        }),
        ("gemini", |row| {
            row.as_object_mut().unwrap().shift_remove("providerReplay");
            let text = row["content"].clone();
            row["providerMetadata"] = json!({
                "accountRouting": { "provider": "gemini", "accountId": "a" },
                "gemini": { "textParts": [{ "text": text, "thoughtSignature": "c2lnbmVk" }], "thoughtParts": [{ "text": SECRET, "thought": true, "thoughtSignature": "c2lnbmVk" }] },
            });
            for call in row["toolCalls"].as_array_mut().into_iter().flatten() {
                call["thoughtSignature"] = json!("c2lnbmVk");
            }
        }),
    ];
    for (shape, stored) in shapes {
        let mut whole = conversation();
        whole.iter_mut().filter(|(iid, _)| matches!(iid.as_str(), "a1" | "a2")).for_each(|(_, row)| stored(row));
        let rows = all_out(&whole);
        for (wire, model, codec) in wires() {
            let sent = body(&*codec, model, &rows);
            assert!(!sent.contains(SECRET), "{shape} on {wire}: {sent}");
            assert_eq!(sent.matches("brings it back").count(), 3, "{shape} on {wire}: {sent}");
            let calls = sent.matches("cargo test\\\"").count() + sent.matches("\"command\":\"cargo test\"").count();
            assert!(calls >= 1 && !sent.contains("sealed"), "{shape} on {wire}: the other call is there, and no reasoning without its answer: {sent}");
        }
        let kept = &rows.iter().find(|(iid, _)| iid.as_str() == "a1").unwrap().1;
        assert_eq!(kept.pointer("/providerMetadata/accountRouting/accountId").is_some(), shape == "gemini", "the account stays");
    }
}
