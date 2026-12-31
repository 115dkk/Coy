//! Exercise each use of a named enum, not just one instance of each Rust type. A new use must get a verdict.

#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

use super::*;
use std::collections::BTreeSet;
use std::sync::LazyLock;

static RECORD: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("../../../../contract/v1.json")).unwrap());
static SENDS: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("../../../../../../scripts/phone/sends.json")).unwrap());
static OPEN: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("../../../../../../scripts/phone/readers.json")).unwrap());

/// Every scripted conversation is also a witness to what goes out. The route is opaque: it comes from this very host.
pub(super) fn check_sent(frame: &Value) {
    fn check(method: &str, prefix: &str, value: &Value) {
        if let Some(items) = value.as_array() {
            for item in items {
                check(method, prefix, item);
            }
        }
        if let Some(fields) = value.as_object() {
            for (key, child) in fields {
                // Paste numbers are keys of a map, not field names, and so are the ids of what a model can be given.
                let number = prefix.ends_with(".pastedImages.") || prefix.ends_with(".pastedTexts.");
                let key = if number && key.parse::<usize>().is_ok() || prefix.ends_with(".modelParameters.") { "*" } else { key };
                let path = format!("{prefix}{key}");
                assert!(SENDS["fields"][method].as_array().unwrap().contains(&json!(path)), "unrecorded phone field {method} {path}");
                // Config values are arbitrary JSON, and the fallback list and the rules for commands go back as they were read from the host.
                let opaque =
                    matches!((method, path.as_str()), ("config/value/write", "value") | ("route/set", "route.fallbacks") | ("commandRules/check", "rules"));
                if path != "draft.route" && !opaque {
                    check(method, &format!("{path}."), child);
                }
            }
        }
    }
    match frame["method"].as_str() {
        Some("initialized") => assert!(frame.get("params").is_none()),
        Some(method) => {
            assert!(!SENDS["fields"][method].is_null(), "unrecorded phone call {method}");
            check(method, "", &frame["params"]);
        }
        None => check("answer", "", &frame["result"]),
    }
}

#[tokio::test]
async fn new_fields_at_every_depth_leave_the_frames_readable() {
    fn extend(value: &mut Value) {
        match value {
            Value::Array(items) => items.iter_mut().for_each(extend),
            Value::Object(fields) => {
                fields.values_mut().for_each(extend);
                fields.insert("future".into(), json!({"nested": [1, false]}));
            }
            _ => {}
        }
    }
    // Recorded by the proxy of scripts/rust-core/soft-phone.mjs. Short ids, no host paths or private state.
    let mut frames: Value = serde_json::from_str(include_str!("frames.json")).unwrap();
    extend(&mut frames);
    let (_net, phone, mut app, mut core) = online().await;
    let opening = tokio::spawn({
        let phone = phone.clone();
        async move { phone.open("a").await }
    });
    let call = core.asked("thread/resume").await;
    frames["resume"]["id"] = call["id"].clone();
    for key in ["resume", "snapshot", "completed"] {
        core.conn.server_send(&frames[key]);
    }
    soon("open", opening).await.unwrap().unwrap();
    app.until("all three rows", |a| a.rows.len() == 3).await;
    assert_eq!(app.texts(), [("question", ""), ("reply", "One, two, three, four, five and six."), ("done", "It is **built**.")]);
    assert!(matches!(phone.link(), LinkState::Online(_)));
}

// Build a minimal witness through each arm, including optional edges and array elements. Carry the required
// siblings along. Only the selected discriminator or enum is foreign. v1's graph is acyclic.
fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
fn definition(schema: &Value) -> Option<&str> {
    schema["$ref"].as_str()?.strip_prefix("#/definitions/")
}
fn example(schema: &Value) -> Value {
    if let Some(name) = definition(schema) {
        return example(&RECORD["definitions"][name]);
    }
    if let Some(first) = list(&schema["enum"]).first() {
        return first.clone();
    }
    if let Some(first) = list(&schema["anyOf"]).first() {
        return example(first);
    }
    let mut value = list(&schema["oneOf"]).first().map(example).unwrap_or_else(|| match schema["type"].as_str().or_else(|| schema["type"][0].as_str()) {
        Some("object") => json!({}),
        Some("array") => json!([]),
        Some("integer" | "number") => json!(1),
        Some("boolean") => json!(false),
        _ => json!("a"),
    });
    for key in list(&schema["required"]) {
        let key = key.as_str().unwrap();
        value[key] = example(&schema["properties"][key]);
    }
    value
}

struct Case {
    site: String,
    value: Value,
}
fn mutations(name: &str, schema: &Value) -> Vec<Case> {
    if let Some(id) = definition(schema) {
        return mutations(id, &RECORD["definitions"][id]);
    }
    let mut cases = Vec::new();
    let arms = list(&schema["oneOf"]);
    if schema.get("enum").is_some() || (!arms.is_empty() && arms.iter().all(|arm| arm.get("enum").is_some())) {
        return vec![Case { site: name.to_owned(), value: json!("future") }];
    }
    let tag = arms.first().map(|arm| arm["properties"].as_object().unwrap().iter().find(|(_, v)| v.get("enum").is_some()).unwrap().0);
    if let Some(key) = tag {
        let mut value = example(schema);
        value[key] = json!("future");
        cases.push(Case { site: name.to_owned(), value });
    }
    for arm in arms.iter().chain(list(&schema["anyOf"])) {
        // The tag itself belongs to the union, not to its single-value property.
        let mut branch = arm.clone();
        if let Some(key) = tag {
            branch["properties"][key] = json!({"type":"string"});
        }
        for mut case in mutations(name, &branch) {
            if let Some(key) = tag {
                case.value[key] = arm["properties"][key]["enum"][0].clone();
            }
            cases.push(case);
        }
    }
    if let Some(items) = schema.get("items") {
        for mut case in mutations(name, items) {
            case.value = json!([case.value]);
            cases.push(case);
        }
    }
    if let Some(fields) = schema["properties"].as_object() {
        for (key, field) in fields {
            for mut case in mutations(name, field) {
                let mut value = example(schema);
                value[key] = case.value;
                case.value = value;
                cases.push(case);
            }
        }
    }
    cases
}

#[test]
fn every_exception_has_a_reader_test() {
    let source = include_str!("mod.rs");
    for witness in OPEN["v1"].as_object().unwrap().values() {
        let name = witness.as_str().unwrap();
        assert!(source.contains(&format!("#[tokio::test]\nasync fn {name}()")) && source.contains(&format!("cases(\"{name}\")")), "missing test {name}");
    }
}

fn cases(test: &str) -> Vec<(String, Case)> {
    let mut found = BTreeSet::new();
    let mut result = Vec::new();
    for (root, schema) in RECORD["receive"].as_object().unwrap() {
        for case in mutations("root", schema) {
            let key = format!("{root}:{}", case.site);
            if OPEN["v1"][&key].as_str().unwrap_or("closed_places") == test {
                found.insert(key);
                result.push((root.clone(), case));
            }
        }
    }
    for (key, witness) in OPEN["v1"].as_object().unwrap() {
        if witness == test {
            assert!(found.contains(key), "untested place {key}");
        }
    }
    assert!(!result.is_empty());
    result
}

#[tokio::test]
async fn a_new_value_does_not_hide_the_rest_of_the_feed() {
    for (root, case) in cases("a_new_value_does_not_hide_the_rest_of_the_feed") {
        let (_net, phone, mut app, core) = reading().await;
        let method = root.strip_prefix("notification ").unwrap();
        let mut params = case.value;
        if method == "app/snapshot" {
            params["sections"].as_array_mut().unwrap().push(json!({"section":"projects","revision":1,"value":[]}));
            core.tell("app", 1, method, params);
            core.tell("app", 2, "thread/started", json!({"thread":summary("next",2,json!({}))}));
            app.until("another session", |a| a.sessions.contains(&"next".to_owned())).await;
        } else {
            if method == "thread/snapshot" {
                params["items"].as_array_mut().unwrap().push(agent("snapshot", "beside"));
            } else if method == "thread/historyReset" {
                params["fromItemId"] = json!("one");
            }
            core.tell("a", 2, method, params);
            core.tell("a", 3, "item/completed", json!({"item":agent("last", "after")}));
            app.until("the next message", |a| a.texts().contains(&("last", "after"))).await;
            let other = if method == "thread/snapshot" { ("snapshot", "beside") } else { ("one", "first") };
            assert!(app.texts().contains(&other), "{root}: {}", case.site);
        }
        assert!(matches!(phone.link(), LinkState::Online(_)));
    }
}

#[tokio::test]
async fn an_unfamiliar_resolution_ends_the_card_and_the_wait() {
    for (_, case) in cases("an_unfamiliar_resolution_ends_the_card_and_the_wait") {
        let (_net, phone, mut app, mut core) = online().await;
        core.conn.server_send(&approval("a", 1));
        app.until("approval", |a| a.requests.len() == 1).await;
        let answer = tokio::spawn({
            let phone = phone.clone();
            async move { phone.answer("a", Answer::Allow).await }
        });
        assert_eq!(core.asked("").await["id"], "a");
        core.conn.server_send(&json!({"method":"serverRequest/resolved", "params":case.value}));
        assert_eq!(soon(&case.site, answer).await.unwrap(), Err(PhoneError::NotAsked));
        app.until("removal", |a| a.requests.is_empty()).await;
        assert!(matches!(phone.link(), LinkState::Online(_)));
    }
}

#[tokio::test]
async fn a_new_error_still_answers_the_caller() {
    for (_, case) in cases("a_new_error_still_answers_the_caller") {
        let (_net, phone, _app, mut core) = online().await;
        let listing = tokio::spawn({
            let phone = phone.clone();
            async move { phone.projects().await }
        });
        let call = core.asked("project/list").await;
        core.refuse(&call, case.value);
        assert_eq!(soon(&case.site, listing).await.unwrap(), Err(PhoneError::Refused { code: None, message: "refused".into() }));
        assert!(matches!(phone.link(), LinkState::Online(_)));
    }
}

#[tokio::test]
async fn a_new_turn_kind_does_not_lose_the_message() {
    for (root, mut case) in cases("a_new_turn_kind_does_not_lose_the_message") {
        let (_net, phone, _app, mut core) = online().await;
        if root == "result thread/start" {
            let starting = tokio::spawn({
                let phone = phone.clone();
                async move { phone.start_task(NewTask { model: None, files: vec![], name: NAME.into(), ultracode: None, folder: None, text: "go".into() }).await }
            });
            let route = core.asked("agent/getLeadHomeRoute").await;
            core.refuse(&route, json!({"reason":"unknown"}));
            let call = core.asked("thread/start").await;
            case.value["thread"] = summary("new", 2, json!({}));
            core.answer(&call, case.value);
            assert_eq!(soon(&case.site, starting).await.unwrap().unwrap().id, "new");
        } else {
            assert_eq!(root, "result turn/start");
            let sending = tokio::spawn({
                let phone = phone.clone();
                async move { phone.send("a", message("go")).await }
            });
            let call = core.asked("turn/start").await;
            core.answer(&call, case.value);
            assert_eq!(soon(&case.site, sending).await.unwrap().unwrap(), call["params"]["input"]["options"]["clientSubmissionId"]);
        }
        assert!(matches!(phone.link(), LinkState::Online(_)));
    }
}

#[tokio::test]
async fn unknown_methods_leave_the_next_row_and_card_intact() {
    let (_net, phone, mut app, core) = reading().await;
    core.conn.server_send(&json!({"method":"future/request", "id":"unknown", "params":{}}));
    core.tell("a", 2, "future/event", json!({}));
    core.tell("a", 3, "item/completed", json!({"item":agent("two","next")}));
    core.conn.server_send(&approval("known", 1));
    app.until("known events", |a| a.requests.len() == 1 && a.rows.len() == 2).await;
    assert_eq!(app.requests[0].id, "known");
    assert_eq!(app.texts(), [("one", "first"), ("two", "next")]);
    assert!(matches!(phone.link(), LinkState::Online(_)));
}

// A closed site is a counterexample, not a licence to add a variant. Keep the test that shows what we lose.
#[tokio::test]
async fn closed_places() {
    for (root, case) in cases("closed_places") {
        let mut value = case.value;
        if root == "result initialize" {
            let (net, _phone, mut app) = phone();
            let (core, hello) = Core::accept(&net).await;
            core.answer(&hello, value);
            app.until("another attempt", |a| matches!(a.link, Some(LinkState::Connecting { attempt: 1.., .. }))).await;
            continue;
        }
        if root == "result app/subscribe" {
            let (net, phone, mut app) = phone();
            let mut core = Core::greet(&net).await;
            let call = core.asked("app/subscribe").await;
            core.answer(&call, value);
            core.serve(app.until("the list", |a| !a.sessions.is_empty())).await;
            core.tell("app", 1, "thread/started", json!({"thread":summary("missing",2,json!({}))}));
            core.conn.server_send(&approval("barrier", 1));
            app.until("request", |a| !a.requests.is_empty()).await;
            assert_eq!(phone.sessions().items.len(), 1);
            continue;
        }
        if let Some(method) = root.strip_prefix("notification ") {
            let (_net, phone, mut app, core) = reading().await;
            assert!(matches!(case.site.as_str(), "ThreadStatus" | "ThreadActiveFlag"));
            value["thread"]["title"] = json!("lost title");
            if method == "thread/snapshot" {
                value["items"] = json!([agent("new", "after")]);
                core.tell("a", 2, method, value);
                app.until("snapshot", |a| a.texts() == [("new", "after")]).await;
            } else {
                core.tell("app", 1, method, value);
                core.tell("app", 2, "thread/started", json!({"thread":summary("next",2,json!({}))}));
                app.until("another session", |a| a.sessions.contains(&"next".to_owned())).await;
            }
            assert!(!phone.sessions().items.iter().any(|s| s.title == "lost title"));
            continue;
        }
        let (net, phone, mut app, mut core) = online().await;
        match root.as_str() {
            "request item/tool/requestApproval" => {
                core.conn.server_send(&json!({"id":"unknown","method":"item/tool/requestApproval","params":value}));
                core.conn.server_send(&approval("known", 2));
                app.until("the known request", |a| a.requests.iter().any(|r| r.id == "known")).await;
                assert_eq!(app.requests.len(), 1);
            }
            "error" => {
                assert_eq!(case.site, "RequestClass");
                let listing = tokio::spawn({
                    let phone = phone.clone();
                    async move { phone.projects().await }
                });
                let call = core.asked("project/list").await;
                core.conn.server_send(&json!({"id":call["id"],"error":{"code":-32001,"message":"busy","data":value}}));
                assert!(matches!(soon("no retry", listing).await.unwrap(), Err(PhoneError::Refused { .. })));
            }
            "result ultracode/list" => {
                let opening = tokio::spawn({
                    let phone = phone.clone();
                    async move { phone.open("a").await }
                });
                let call = core.asked("thread/resume").await;
                core.answer(&call, json!({"thread":summary("a",1,json!({})),"subscription":subscription("snapshot",1)}));
                let list = core.asked("ultracode/list").await;
                value["runs"].as_array_mut().unwrap().push(run("running"));
                core.answer(&list, value);
                soon("opening", opening).await.unwrap().unwrap();
                core.tell("a", 1, "thread/snapshot", json!({"thread":summary("a",1,json!({})),"items":[agent("one","after")]}));
                app.until("the conversation", |app| !app.rows.is_empty()).await;
                assert!(!phone.sessions().items[0].working);
            }
            "result thread/resume" => {
                let opening = tokio::spawn({
                    let phone = phone.clone();
                    async move { phone.open("a").await }
                });
                let call = core.asked("thread/resume").await;
                core.answer(&call, value);
                assert!(matches!(soon("resume", opening).await.unwrap(), Err(PhoneError::Protocol(_))));
            }
            "result thread/list" => {
                let listing = tokio::spawn({
                    let phone = phone.clone();
                    async move { phone.refresh_sessions().await }
                });
                let call = core.page().await;
                core.answer(&call, value);
                assert!(matches!(soon("list", listing).await.unwrap(), Err(PhoneError::Protocol(_))));
            }
            "result thread/start" => {
                let starting = tokio::spawn({
                    let phone = phone.clone();
                    async move {
                        phone.start_task(NewTask { model: None, files: vec![], name: NAME.into(), ultracode: None, folder: None, text: "go".into() }).await
                    }
                });
                let route = core.asked("agent/getLeadHomeRoute").await;
                core.answer(&route, Value::Null);
                let call = core.asked("thread/start").await;
                core.answer(&call, value);
                assert!(matches!(soon("task", starting).await.unwrap(), Err(PhoneError::Protocol(_))));
            }
            "result op/status" => {
                let sending = tokio::spawn({
                    let phone = phone.clone();
                    async move { phone.send("a", message("go")).await }
                });
                core.asked("turn/start").await;
                core.conn.server_close(1006, "gone");
                let mut next = Core::greet(&net).await;
                let call = next.asked("op/status").await;
                value["ops"][0]["opId"] = call["params"]["opIds"][0].clone();
                next.answer(&call, value);
                let retry = next.asked("turn/start").await;
                assert_eq!(retry["params"]["input"]["options"]["clientSubmissionId"], NAME);
                next.answer(&retry, json!({"kind":"started","turnId":"t"}));
                assert_eq!(soon("outcome", sending).await.unwrap(), Ok(NAME.into()));
            }
            _ => panic!("classify {root}: {}", case.site),
        }
    }
}

#[tokio::test]
async fn a_stop_needs_no_description_of_the_run() {
    for (_, case) in cases("a_stop_needs_no_description_of_the_run") {
        let (_net, phone, mut app, mut core) = reading().await;
        let call = core.asked("ultracode/list").await;
        core.answer(&call, json!({"runs":[run("running")]}));
        app.until("the run", |_| phone.sessions().items[0].working).await;
        let stopping = tokio::spawn(async move { phone.stop_run("a", "r").await });
        let call = core.asked("ultracode/stop").await;
        core.answer(&call, case.value);
        assert_eq!(soon("the stop", stopping).await.unwrap(), Ok(()));
    }
}
