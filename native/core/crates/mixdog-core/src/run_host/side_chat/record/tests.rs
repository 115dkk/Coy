use std::collections::HashSet;

use mixdog_core_session::session::store::SensitiveMarksOf;

use super::*;

fn rows(bodies: &[Value]) -> Vec<(ItemId, Value)> {
    bodies.iter().enumerate().map(|(i, body)| (ItemId::from(format!("item{i}")), body.clone())).collect()
}

fn record(rows: &[(ItemId, Value)], working: bool) -> Vec<Row> {
    render(rows, &SensitiveMarksOf::new(Default::default()), &ThreadId::from("main"), working)
}

fn call(id: &str) -> Value {
    json!({ "role": "assistant", "toolCalls": [{ "id": id, "name": "read", "arguments": { "path": id } }] })
}

fn result(id: &str, text: &str) -> Value {
    json!({ "role": "tool", "toolCallId": id, "content": text })
}

#[test]
fn only_words_the_summary_and_visible_media_make_it_into_the_record() {
    let long = "글🍏".repeat(750);
    let input = rows(&[
        json!({ "role": "system", "content": "rules" }),
        json!({ "role": "developer", "content": "also rules" }),
        json!({ "role": "user", "meta": "compact-summary", "content": "earlier work" }),
        json!({ "role": "user", "content": "<system-reminder>not typed</system-reminder>" }),
        json!({ "role": "user", "meta": { "source": "hook" }, "content": "hook" }),
        json!({ "role": "user", "meta": { "source": "goal-continuation" }, "content": "continue" }),
        json!({ "role": "assistant", "content": ".", "meta": "context-ack" }),
        json!({ "role": "user", "content": "context:ask\nnotice", "meta": { "runtimeUserContext": { "prefix": "context:", "suffix": "\nnotice" } } }),
        json!({ "role": "user", "meta": { "runtimeUserContext": { "prefix": "before", "suffix": "after" } }, "content": [
            { "type": "text", "text": "before" }, { "type": "text", "text": "see" }, { "type": "image", "data": "encoded" },
            { "type": "file", "filename": "manual.pdf", "sourcePath": "private", "reference": "not a filename" },
            { "type": "text", "textKind": "file", "filename": "notes.md", "attachmentRef": "opaque" },
            { "type": "text", "text": "runtime paths", "attachmentReference": { "kind": "files" } }, { "type": "text", "text": "after" }
        ] }),
        json!({ "role": "assistant", "thinkingBlocks": ["hidden"], "content": [{ "type": "thinking", "text": "hidden too" }] }),
        json!({ "role": "user", "meta": { "transcript": { "typed": true } }, "content": "<system-reminder>typed</system-reminder>" }),
        json!({ "role": "user", "content": long }),
        json!({ "role": "assistant", "content": long, "reasoning": "hidden", "assistantBlocks": ["hidden"] }),
    ]);
    let got = record(&input, false);
    assert_eq!(got.len(), 6);
    assert!(got.iter().all(|row| !row.tool));
    assert_eq!(got[0].text, "[summary] earlier work");
    assert_eq!(got[1].text, "[person] ask");
    assert_eq!(got[2].text, "[person] see\n[picture]\nmanual.pdf\nnotes.md");
    assert_eq!(got[3].text, "[person] <system-reminder>typed</system-reminder>");
    assert_eq!(got[4].text, format!("[person] {long}"));
    assert_eq!(got[5].text, format!("[agent] {long}"));
}

#[test]
fn each_call_can_be_omitted_without_losing_the_preamble_or_reusing_a_boundary() {
    let mut input = rows(&[
        json!({ "role": "assistant", "content": "Checking.", "toolCalls": [
            { "id": "a", "name": "one", "arguments": "{\"n\":1}" },
            { "id": "b", "name": "two", "arguments": { "n": 2 } }
        ] }),
        result("a", "one"),
        json!({ "role": "tool", "toolCallId": "b", "content": { "content": [{ "type": "text", "text": "two" }, { "type": "image" }] } }),
    ]);
    input[1].0 = ItemId::from("side:block:1:item0");
    assert!(record(&input[..1], true).is_empty());
    assert!(record(&input[..2], true).is_empty());
    let got = record(&input, true);
    assert_eq!(
        got.iter().map(|row| row.text.as_str()).collect::<Vec<_>>(),
        ["[agent] Checking.", "[agent used one] {\"n\":1}", "[agent used two] {\"n\":2}", "[result] one", "[result] two\n[picture]"]
    );
    assert!(!got[0].tool);
    assert!(got[1..].iter().all(|row| row.tool));
    assert_eq!(got[2].id, input[0].0);
    assert_eq!(got[4].id, input[2].0);
    assert_eq!(got.iter().map(|row| &row.id).collect::<HashSet<_>>().len(), got.len());
}

#[test]
fn an_amendable_input_and_overlapping_calls_do_not_advance_the_prefix_early() {
    let input = rows(&[
        json!({ "role": "assistant", "content": "previous answer" }),
        json!({ "role": "user", "content": "new task", "meta": { "transcript": { "attemptId": "next", "typed": true } } }),
        call("a"),
        call("b"),
        result("b", "finished first"),
        result("a", "finished second"),
        json!({ "role": "assistant", "content": "committed answer" }),
    ]);
    assert_eq!(record(&input[..2], true), record(&input[..1], false));
    assert_eq!(record(&input[..5], true), record(&input[..2], false));
    assert_eq!(record(&input[..6], true).len(), 6);
    assert_eq!(record(&input, true), record(&input, false));
    assert_eq!(record(&input, true)[6].text, "[agent] committed answer");
}

#[test]
fn what_goes_on_now_is_told_beside_the_record() {
    let now = |rows: &[(ItemId, Value)], working| pending(rows, &SensitiveMarksOf::new(Default::default()), &ThreadId::from("main"), working);
    let mut input = rows(&[
        json!({ "role": "assistant", "content": "previous answer" }),
        json!({ "role": "user", "content": "new task", "meta": { "transcript": { "attemptId": "next", "typed": true } } }),
    ]);
    assert_eq!(now(&input, true), "[person] new task");
    assert_eq!(now(&input, false), "", "nothing goes on while nobody works");
    input.extend(rows(&[call("a"), result("a", "done"), call("b")]));
    assert_eq!(now(&input, true), "[agent used read] {\"path\":\"b\"}", "what is final stands in the record");
    let many: Vec<_> = (0..30).map(|n| call(&format!("c{n}"))).collect();
    let told = now(&rows(&many), true);
    assert_eq!(told.lines().count(), PENDING);
    assert!(told.ends_with("{\"path\":\"c29\"}"));
    let long = rows(&[json!({ "role": "user", "content": "x".repeat(5000), "meta": { "transcript": { "attemptId": "next", "typed": true } } })]);
    assert!(now(&long, true).chars().count() < 1000);
}

#[test]
fn a_detached_result_can_still_change_while_idle() {
    let mut input = rows(&[call("ask"), result("ask", "provisional"), json!({ "role": "assistant", "content": "later" })]);
    input[1].1["meta"] = json!({ "backgroundPending": true });
    assert!(record(&input, true).is_empty());
    assert!(record(&input, false).is_empty());
    input[1].1 = result("ask", "Yes");
    assert_eq!(record(&input, false)[1].text, "[result] Yes");
    assert_eq!(record(&input, false)[2].text, "[agent] later");
}

#[test]
fn cuts_count_unicode_scalars_and_never_depend_on_age() {
    let exact = "🍏".repeat(980);
    assert_eq!(cut(exact.clone()), exact);
    let (head, tail) = ("🍏".repeat(600), "한".repeat(300));
    let body = format!("{head}{}{tail}", "바".repeat(81));
    let mut input = rows(&[call("a"), result("a", &body)]);
    let first = record(&input, true);
    assert_eq!(first[1].text, format!("[result] {head}[... 81 characters left out ...]{tail}"));
    for i in 0..12 {
        let id = format!("call{i}");
        input.push((ItemId::from(id.clone()), call(&id)));
        input.push((ItemId::from(format!("result{i}")), result(&id, &body)));
    }
    assert_eq!(record(&input, true)[..2], first);
}

#[test]
fn session_marks_are_masked_before_both_edges_of_a_cut_even_in_json_arguments() {
    let thread = ThreadId::from("main");
    let marks = SensitiveMarksOf::new(Default::default());
    let secret = "leftHALF-rightHALF";
    let fill = json!({ "name": "browser", "arguments": { "action": "fill", "input": { "sensitive": true, "text": secret } } });
    assert!(marks.remember(&thread, &[fill]));
    // The value straddles character 600 of the serialized arguments and the last 300 of the result.
    let arg = format!("{}{secret}{}", "a".repeat(584), "b".repeat(510));
    let output = format!("{}{secret}{}", "한".repeat(830), "🍏".repeat(291));
    let input = rows(&[
        json!({ "role": "user", "content": format!("said {secret}") }),
        json!({ "role": "assistant", "content": [{ "type": "text", "text": "leftHALF-" }, { "type": "text", "text": "rightHALF" }],
            "toolCalls": [{ "id": "a", "name": "use", "arguments": json!({ "x": arg }).to_string() }] }),
        json!({ "role": "tool", "toolCallId": "a", "content": { "content": output } }),
    ]);
    let got = render(&input, &marks, &thread, true);
    assert_eq!(got.len(), 4);
    assert_eq!(got[0].text, "[person] said [redacted]");
    assert_eq!(got[1].text, "[agent] [redacted]");
    for row in &got[2..] {
        assert!(row.text.contains("characters left out"));
        assert!(!row.text.contains("leftHALF"));
        assert!(!row.text.contains("rightHALF"));
    }
    assert!(got[2].text.contains("[redacted]"));
    assert!(got[3].text.ends_with(&"🍏".repeat(291)));
    assert!(render(&input, &marks, &ThreadId::from("other"), true)[0].text.contains(secret));
}

#[test]
fn short_fills_are_masked_in_place_and_raw_secrets_are_not_left_to_the_session_matcher() {
    let thread = ThreadId::from("main");
    let marks = SensitiveMarksOf::new(Default::default());
    let fill = json!({ "id": "a", "name": "browser", "arguments": { "action": "fill", "input": { "sensitive": true, "text": "42" } } });
    assert!(marks.remember(&thread, std::slice::from_ref(&fill)));
    let input = rows(&[
        json!({ "role": "user", "content": "API_KEY=notMarked" }),
        json!({ "role": "assistant", "toolCalls": [fill, { "id": "b", "name": "post", "arguments": { "password": "notMarked" } }] }),
        result("a", "ok"),
        result("b", "password=notMarked"),
    ]);
    let got = render(&input, &marks, &thread, false);
    assert_eq!(got.len(), 5);
    assert!(got[1].text.contains("\"text\":\"[redacted]\""));
    assert!(got[2].text.contains("\"password\":\"[redacted]\""));
    assert!(got.iter().all(|row| !row.text.contains("notMarked") && !row.text.contains("42")));
}
