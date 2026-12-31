//! Contract gates: protocol.md §14.1 (schema/TS golden + table-driven method
//! rows), §14.2 (envelope), DS-ALL-1 and DS-DUP-1 (DS §14, §16).

#![allow(clippy::disallowed_methods, reason = "test setup: reads goldens and writes its own sample files on the test thread")]

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;
use std::path::PathBuf;

use mixdog_app_protocol::CLIENT_METHODS;
use mixdog_app_protocol::ClientRequest;
use mixdog_app_protocol::ErrorData;
use mixdog_app_protocol::JsonRpcMessage;
use mixdog_app_protocol::JsonRpcRequest;
use mixdog_app_protocol::Mutation;
use mixdog_app_protocol::OpScopeRule;
use mixdog_app_protocol::RequestId;
use mixdog_app_protocol::SERVER_REQUESTS;
use mixdog_app_protocol::error::METHOD_NOT_FOUND;
use mixdog_app_protocol::export::FileKind;
use mixdog_app_protocol::inventory::INVENTORY;
use mixdog_app_protocol::inventory::InventoryList;
use mixdog_app_protocol::inventory::Target;
use mixdog_app_protocol::limits::CloseCode;
use mixdog_app_protocol::rpc::InboundText;
use mixdog_app_protocol::rpc::decode_inbound_text;
use mixdog_js::LoneAt;
use serde_json::Value;
use serde_json::json;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn golden_path(kind: FileKind, name: &str) -> PathBuf {
    match kind {
        FileKind::Schema => crate_dir().join("schema").join(name),
        FileKind::TypeScript => crate_dir().join("../../../../packages/protocol/src").join(name),
    }
}

fn resolve<'a>(schema: &'a Value, definitions: &'a Value) -> &'a Value {
    match schema.get("$ref").and_then(Value::as_str) {
        Some(reference) => {
            let name = reference.rsplit('/').next().unwrap();
            resolve(&definitions[name], definitions)
        }
        None => schema,
    }
}

/// §14.1 table-driven: every row has params/result types, scope, class,
/// mutation and an op-scope derivation; mutation rows require `opId`,
/// non-mutation rows do not carry it.
#[test]
fn every_method_row_is_complete() {
    let file = mixdog_app_protocol::export::generate().into_iter().find(|f| f.name == "client_methods.json").unwrap();
    let schema: Value = serde_json::from_str(&file.content).unwrap();
    let definitions = &schema["definitions"];
    for spec in CLIENT_METHODS {
        let row = &schema["methods"][spec.method];
        assert!(row.get("params").is_some() && row.get("result").is_some(), "{} lacks types", spec.method);
        assert!(!spec.origins.is_empty(), "{} has no origins", spec.method);
        let params = resolve(&row["params"], definitions);
        let required: HashSet<&str> =
            params.get("required").and_then(Value::as_array).map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        match spec.mutation {
            Mutation::Op(_) => {
                assert!(required.contains("opId"), "mutation {} must require opId", spec.method);
                assert_ne!(spec.op_scope, OpScopeRule::None, "mutation {} needs an op scope", spec.method);
            }
            Mutation::None => {
                assert!(!required.contains("opId"), "non-mutation {} must not require opId", spec.method);
                assert_eq!(spec.op_scope, OpScopeRule::None, "{}", spec.method);
            }
        }
    }
    for method in ["blob/put", "blob/read"] {
        let spec = CLIENT_METHODS.iter().find(|s| s.method == method).unwrap();
        assert_eq!(spec.mutation, Mutation::None, "{method} is not a mutation");
    }
}

#[test]
fn marketplace_methods_accept_typed_targets_and_require_operations_only_for_writes() {
    use mixdog_app_protocol::boundary::validate;

    let decode = |method: &str, params| {
        ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: method.into(),
            params: Some(params),
            trace: None,
            lone_surrogates: Vec::new(),
        })
    };
    for method in ["plugins/listMarketplaces", "plugins/listClaudePlugins"] {
        assert!(decode(method, json!({})).unwrap().op().is_none());
        assert!(decode(method, json!({"opId":"o"})).is_err());
    }
    for (method, mut params) in [
        ("plugins/addMarketplace", json!({"source":"org/repo#main"})),
        ("plugins/refreshMarketplaces", json!({})),
        ("plugins/refreshMarketplaces", json!({"marketplace":"market"})),
        ("plugins/removeMarketplace", json!({"marketplace":"market", "removePlugins":true})),
        ("plugins/installMarketplacePlugin", json!({"marketplace":"market", "plugin":"entry"})),
        ("plugins/setAutoUpdate", json!({"marketplace":"market", "enabled":true})),
        ("plugins/setAutoUpdate", json!({"plugin":"standalone", "enabled":false})),
        ("plugins/acknowledgePluginUpdate", json!({"plugin":"installed"})),
        ("config/setExtensionAgents", json!({"plugin":"installed", "agents":["lead", "demo:review"]})),
        ("config/setExtensionAgents", json!({"plugin":"installed", "agents":[]})),
        ("config/setExtensionAgents", json!({"plugin":"installed"})),
        ("plugins/allotAgents", json!({"apply":false})),
        ("plugins/allotAgents", json!({"plugins":["installed"], "apply":true})),
    ] {
        assert!(decode(method, params.clone()).is_err(), "{method} without opId");
        params["opId"] = json!("op");
        params["threadId"] = json!("t1");
        validate::check(method, Some(&params)).unwrap();
        let request = decode(method, params.clone()).unwrap();
        assert!(request.op().is_some());
        assert_eq!(serde_json::to_value(request).unwrap()["params"], params);
    }
    for params in [json!({"enabled": true}), json!({"enabled": false, "marketplace":"market", "plugin":"p"})] {
        assert!(matches!(validate::check("plugins/setAutoUpdate", Some(&params)), Err(ErrorData::InvalidParams { .. })));
    }
    assert!(decode("plugins/removeMarketplace", json!({"opId":"op", "marketplace":"market", "removePlugins":"true"})).is_err());
    assert!(decode("plugins/installMarketplacePlugin", json!({"opId":"op", "plugin":"entry"})).is_err());
    // Null is everybody, said or not; a single id is no list.
    assert!(decode("config/setExtensionAgents", json!({"opId":"op", "plugin":"p", "agents":null})).is_ok());
    assert!(decode("config/setExtensionAgents", json!({"opId":"op", "plugin":"p", "agents":"lead"})).is_err());
    assert!(decode("plugins/allotAgents", json!({"opId":"op"})).is_err(), "whether it is taken over has to be said");
}

/// What the workbench asks for goes over the wire as it was written, and the methods that are new with it are the local client's.
#[test]
fn workbench_requests_keep_new_methods_local() {
    use mixdog_app_protocol::common::Origin;
    for (method, params) in [
        ("git/init", json!({"cwd":"/repo","opId":"i"})),
        ("git/checkIgnore", json!({"cwd":"/repo","paths":["x"]})),
        ("git/diff", json!({"cwd":"/repo","path":"x","staged":false,"context":0})),
        ("git/stashDiff", json!({"cwd":"/repo","ref":"stash@{0}"})),
        ("git/showFile", json!({"cwd":"/repo","path":"x","rev":"HEAD","encoding":"base64","offset":4,"length":2})),
        ("git/deleteBranch", json!({"cwd":"/repo","opId":"d","input":{"branch":"feature","force":true}})),
        ("projectFs/copy", json!({"root":"/repo","opId":"c","rel":"x","targetDirRel":"","name":"y"})),
        ("thread/search", json!({"query":"the","includeReason":true})),
    ] {
        let spec = CLIENT_METHODS.iter().find(|row| row.method == method).unwrap();
        if matches!(method, "git/init" | "git/checkIgnore" | "git/stashDiff") {
            assert_eq!(spec.origins, [Origin::Local]);
        }
        let req = ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: method.into(),
            params: Some(params.clone()),
            trace: None,
            lone_surrogates: vec![],
        })
        .unwrap();
        assert_eq!(serde_json::to_value(req).unwrap()["params"], params);
    }
}

/// Domain error details decode today's producer payloads without loss.
#[test]
fn domain_error_details_match_producers() {
    for payload in [
        serde_json::json!({"type": "worktreeDirty", "reason": "project-dirty", "files": ["a.txt"], "count": 1}),
        serde_json::json!({"type": "worktreeDirty", "reason": "too-large", "files": 900, "maxFiles": 500}),
        serde_json::json!({"type": "worktreeBranchOccupied", "branch": "main"}),
        serde_json::json!({"type": "worktreeBranchOccupied", "branch": "main", "path": "/w", "kind": "session", "sessionId": "s1"}),
    ] {
        let detail: mixdog_protocol::DomainErrorDetail = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(serde_json::to_value(&detail).unwrap(), payload);
    }
}

fn target_of(list: InventoryList, name: &str) -> Option<&'static Target> {
    INVENTORY.iter().find(|(l, n, _)| *l == list && *n == name).map(|(_, _, t)| t)
}

/// Transcript-row facts the client fold needs travel typed and round-trip unchanged.
#[test]
fn transcript_row_facts_round_trip() {
    use mixdog_protocol::ThreadItem;
    let hash = "a".repeat(64);
    let items = [
        json!({"type": "userMessage", "id": "u1", "content": [{"type": "text", "text": "hi"}],
            "displayText": "hi", "countsForPromptHistory": true,
            "details": {"source": "routine-trigger", "routineTrigger": {"kind": "webhook", "name": "w", "event": "e"},
                "sender": "lead", "fromAgent": "bot", "steered": true, "typed": true, "submissionIds": ["s1"],
                "attachments": [{"id": hash, "attachmentRef": hash, "kind": "image", "name": "a.png",
                    "mimeType": "image/png", "size": 3, "original": {"attachmentRef": hash, "mimeType": "image/jpeg"}}],
                "images": [{"id": null, "name": "a", "mimeType": "image/png", "bytes": 3}],
                "imageRefs": [{"line": "[Image: a]", "ref": hash}],
                "reactions": [{"agentId": "a1", "emoji": "x", "at": 5}]},
            "meta": {"messageId": "msg_1", "posted": true}}),
        json!({"type": "toolCall", "id": "t1", "name": "__aggregate__", "input": {},
            "run": {"callId": "c1", "isError": false, "startedAt": 1, "completedAt": 2, "uiDiff": "d",
                "toolMeta": {"code": "cu", "missing": ["screen"], "ownerSessionId": "s"},
                "aggregate": {"callIds": ["c1"], "categoryOrder": ["Read|r|r|file|files"],
                    "categories": {"Read|r|r|file|files": {"key": "Read|r|r|file|files", "category": "Read",
                        "active": "r", "done": "r", "noun": "file", "pluralNoun": "files", "effect": false, "count": 1}},
                    "doneCategories": {}, "completedCount": 1}},
            "meta": {}}),
        json!({"type": "contextCompaction", "id": "k1", "status": "compacted", "meta": {"label": "Conversation compacted"}}),
        json!({"type": "roomRow", "id": "r1", "text": "",
            "room": {"kind": "cap", "limit": "usage", "usage": {"kind": "k", "provider": "p", "model": "m", "resetAt": null},
                "to": ["a"], "toName": ["A"], "rounds": 2},
            "meta": {"messageId": "r1"}}),
    ];
    for value in items {
        let item: ThreadItem = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(serde_json::to_value(&item).unwrap(), value);
    }
}

/// §14.2: the parity envelope vectors round-trip with identical shape.
#[test]
fn envelope_round_trips_codex_vectors() {
    let vectors = [
        json!({"id": 1, "method": "thread/start", "params": {"opId": "o"}}),
        json!({"id": "a", "method": "initialize", "params": {}, "trace": {"traceparent": "00-x-y-01"}}),
        json!({"method": "initialized"}),
        json!({"method": "turn/started", "params": {}, "emittedAtMs": 5, "feed": {"id": "t", "epoch": "e", "seq": 3}}),
        json!({"id": 7, "result": {"ok": true}}),
        json!({"id": "b", "error": {"code": -32601, "message": "m", "data": {"reason": "methodNotFound", "method": "x"}}}),
    ];
    for vector in vectors {
        let message: JsonRpcMessage = serde_json::from_value(vector.clone()).unwrap();
        assert_eq!(serde_json::to_value(&message).unwrap(), vector);
    }
    assert!(serde_json::from_value::<JsonRpcMessage>(json!({"id": 1, "result": 1, "jsonrpc": "2.0"})).is_ok());
}

/// §14.2: unknown method → -32601; oversized frame → 1009; bad JSON → 1007.
#[test]
fn envelope_failure_codes() {
    let request = JsonRpcRequest { id: RequestId::Integer(1), method: "no/such".into(), params: None, trace: None, lone_surrogates: Vec::new() };
    let error = ClientRequest::from_jsonrpc(request).unwrap_err().into_error_data();
    assert_eq!(error.code(), METHOD_NOT_FOUND);
    assert!(matches!(error, ErrorData::MethodNotFound { .. }));

    let big = format!("{{\"method\":\"x\",\"params\":\"{}\"}}", "a".repeat(64));
    assert_eq!(decode_inbound_text(&big, 16).close_code(), Some(CloseCode::FrameTooBig));
    assert_eq!(CloseCode::FrameTooBig.code(), 1009);
    let bad = decode_inbound_text("{not json", 1 << 20);
    assert_eq!(bad, InboundText::Invalid);
    assert_eq!(bad.close_code().map(CloseCode::code), Some(1007));
}

/// A request holding unpaired surrogate escapes (a high one, a low one, a reversed pair, in a key, in a nested
/// value, in the method name) is a request, read with U+FFFD in each place; a pair stays the character it encodes.
/// A frame that is not JSON stays refused (1007). Node accepts such a frame (`JSON.parse`); the recording is
/// `native/core/fixtures/inbound-lone-surrogate`.
#[test]
fn unpaired_surrogate_escapes_are_read_as_replacement_characters() {
    let frame = r#"{"id":1,"method":"x\ud83d","params":{"a":"\ud800 \udc00 \ude00\ud83d \ud83d\ude00","\udbff":{"n":["\ude00"]}}}"#;
    let InboundText::Message(JsonRpcMessage::Request(request)) = decode_inbound_text(frame, 1 << 20) else { panic!("not a request") };
    assert_eq!(request.method, "x\u{fffd}");
    assert_eq!(request.params, Some(json!({"a": "\u{fffd} \u{fffd} \u{fffd}\u{fffd} \u{1f600}", "\u{fffd}": {"n": ["\u{fffd}"]}})));
    let places = |lone: &[LoneAt]| lone.iter().filter(|at| !matches!(at, LoneAt::Unit { .. })).cloned().collect::<Vec<_>>();
    let mut named = places(&request.lone_surrogates);
    named.sort();
    let mut expected =
        vec![LoneAt::Value("#/method".into()), LoneAt::Value("/a".into()), LoneAt::Key("/\u{fffd}".into()), LoneAt::Value("/\u{fffd}/n/0".into())];
    expected.sort();
    assert_eq!(named, expected);
    assert_eq!(LoneAt::units_at(&request.lone_surrogates, "/a"), [(0, 0xd800), (2, 0xdc00), (4, 0xde00), (5, 0xd83d)]);
    assert_eq!(LoneAt::units_at(&request.lone_surrogates, "#/method"), [(1, 0xd83d)]);
    let frame = r#"{"id":2,"method":"m","params":{"content":"a\ufffdb","relPath":"n\ude00.txt"}}"#;
    let InboundText::Message(JsonRpcMessage::Request(request)) = decode_inbound_text(frame, 1 << 20) else { panic!("not a request") };
    assert_eq!(request.lone_surrogates, [LoneAt::Value("/relPath".into()), LoneAt::Unit { pointer: "/relPath".into(), at: 1, unit: 0xde00 }]);
    // Upper-case hex is the same escape; an escaped backslash before `u` is no escape; an escaped valid pair is one character.
    let frame = r#"{"id":3,"method":"m","params":["\uD83D x","\\ud83d","\uD83D\uDE00","\ud83d\u0041","\ud83d\ud83d\ude00"]}"#;
    let InboundText::Message(JsonRpcMessage::Request(request)) = decode_inbound_text(frame, 1 << 20) else { panic!("not a request") };
    assert_eq!(request.params, Some(json!(["\u{fffd} x", "\\ud83d", "\u{1f600}", "\u{fffd}A", "\u{fffd}\u{1f600}"])));
    assert_eq!(places(&request.lone_surrogates), [LoneAt::Value("/0".into()), LoneAt::Value("/3".into()), LoneAt::Value("/4".into())]);
    let bad = decode_inbound_text(r#"{"id":1,"method":"\ud800"#, 1 << 20);
    assert_eq!(bad.close_code().map(CloseCode::code), Some(1007));
}

/// Every inbound kind keeps where its payload held a lone unit: a notification (no id) its `params`, a client's answer its
/// `result`, an error answer its `error`; a key as a key.
#[test]
fn every_inbound_kind_names_its_lone_surrogates() {
    let decode = |frame: &str| match decode_inbound_text(frame, 1 << 20) {
        InboundText::Message(message) => message,
        other => panic!("{frame}: {other:?}"),
    };
    let note = decode(r#"{"method":"x","params":{"a":"\ud800"}}"#);
    assert!(matches!(note, JsonRpcMessage::Notification(_)));
    let unit = |pointer: &str, at, unit| LoneAt::Unit { pointer: pointer.into(), at, unit };
    assert_eq!(note.lone_surrogates(), [LoneAt::Value("/a".into()), unit("/a", 0, 0xd800)]);
    let answer = decode(r#"{"id":"s1","result":{"answers":{"q\ud83d":"x"}}}"#);
    assert!(matches!(answer, JsonRpcMessage::Response(_)));
    assert_eq!(answer.lone_surrogates(), [LoneAt::Key("/answers/q\u{fffd}".into())]);
    let failed = decode(r#"{"id":"s1","error":{"code":1,"message":"m\udc00"}}"#);
    assert!(matches!(failed, JsonRpcMessage::Error(_)));
    assert_eq!(failed.lone_surrogates(), [LoneAt::Value("/message".into()), unit("/message", 1, 0xdc00)]);
    let id = decode(r#"{"id":"r\ud800","method":"m","params":{}}"#);
    assert_eq!(id.lone_surrogates(), [LoneAt::Value("#/id".into()), unit("#/id", 1, 0xd800)]);
    // The same key twice is one key to Node too (the last value).
    let JsonRpcMessage::Request(twice) = decode(r#"{"id":1,"method":"m","params":{"a":1,"a":2}}"#) else { panic!("not a request") };
    assert_eq!(twice.params, Some(json!({"a": 2})));
}

fn untyped(schema: &Value) -> bool {
    schema == &Value::Bool(true)
        || schema.as_object().is_some_and(|object| {
            !["type", "$ref", "anyOf", "oneOf", "allOf", "properties", "items", "enum", "const", "additionalProperties"]
                .iter()
                .any(|key| object.contains_key(*key))
        })
}
fn walk(schema: &Value, defs: &Value, path: &str, out: &mut BTreeSet<String>, seen: &[String]) {
    if schema.is_null() || schema == &Value::Bool(false) {
        return;
    }
    if untyped(schema) {
        out.insert(format!("{path}/**"));
        return;
    }
    if let Some(name) = schema["$ref"].as_str().and_then(|r| r.rsplit('/').next()) {
        if seen.iter().any(|s| s == name) {
            out.insert(format!("{path}/**"));
            return;
        }
        let seen = [seen, &[name.to_owned()]].concat();
        walk(&defs[name], defs, path, out, &seen);
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        for branch in schema[key].as_array().into_iter().flatten() {
            walk(branch, defs, path, out, seen);
        }
    }
    let types: Vec<&str> = match &schema["type"] {
        Value::String(t) => vec![t.as_str()],
        Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if types.contains(&"string") || schema["enum"].as_array().is_some_and(|values| values.iter().any(Value::is_string)) || schema["const"].is_string() {
        out.insert(path.to_owned());
    }
    for (key, property) in schema["properties"].as_object().into_iter().flatten() {
        walk(property, defs, &format!("{path}/{}", key.replace('~', "~0").replace('/', "~1")), out, seen);
    }
    if let Some(more) = schema.get("additionalProperties").filter(|more| *more != &Value::Bool(false)) {
        // A map: its keys are strings of their own class.
        out.insert(format!("{path}/{{}}"));
        walk(more, defs, &format!("{path}/*"), out, seen);
    }
    match &schema["items"] {
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                walk(item, defs, &format!("{path}/{index}"), out, seen);
            }
        }
        Value::Null => {}
        item => walk(item, defs, &format!("{path}/*"), out, seen),
    }
}

fn listed_free_text() -> BTreeSet<String> {
    use mixdog_app_protocol::free_text::FREE_TEXT;
    use mixdog_app_protocol::free_text::Kind;
    FREE_TEXT
        .iter()
        .flat_map(|(kind, method, patterns)| {
            let kind = match kind {
                Kind::Request => "request",
                Kind::Notification => "notification",
                Kind::Answer => "answer",
            };
            patterns.iter().map(move |pattern| format!("{kind} {method} {pattern}"))
        })
        .collect()
}

/// Every string field of every client request, client notification and answer to a server request (read from the
/// schema goldens, and inside the values the schema leaves untyped from the inventory's `payloads`), a map's keys
/// included, is in exactly one class of `free_text_fields.json` with its reason, and the `free` class is exactly
/// `free_text::FREE_TEXT`, either way: the inventory is the statement the table is checked against. A part classed whole
/// (`**`) is only one the inventory declares `open` (no fixed fields by nature), in the class it declares.
#[test]
fn every_string_field_is_classed_once_and_free_text_is_listed_free() {
    let schema = |name: &str| -> Value { serde_json::from_slice(&std::fs::read(crate_dir().join("schema").join(name)).unwrap()).unwrap() };
    let named: Value = serde_json::from_slice(&std::fs::read(crate_dir().join("tests/it/free_text_fields.json")).unwrap()).unwrap();
    let mut problems = Vec::new();
    // Each untyped value (`path/**`) is replaced by what `payloads` declares for it; one with no declaration is a failure.
    // The `**` parts left are the declared `open` ones, each with the class it must have.
    let mut used = BTreeSet::new();
    let mut open_class: BTreeMap<String, String> = BTreeMap::new();
    let mut expand = |kind: &str, method: &str, walked: BTreeSet<String>, problems: &mut Vec<String>| {
        let mut out = BTreeSet::new();
        for field in walked {
            let Some(at) = field.strip_suffix("/**") else {
                out.insert(field);
                continue;
            };
            let spec = &named["payloads"][kind][method][at];
            if spec.is_null() {
                problems.push(format!("{kind} {method} {field}: an untyped value whose fields are not enumerated in `payloads`"));
                continue;
            }
            used.insert(format!("{kind} {method} {at}"));
            assert!(spec["source"].as_str().is_some_and(|s| !s.is_empty()), "{kind} {method} {at}: a payload without its source");
            for sub in spec["fields"].as_array().into_iter().flatten() {
                out.insert(format!("{at}{}", sub.as_str().unwrap()));
            }
            if let Some(reference) = spec["schema"].as_str() {
                let (file, definition) = reference.split_once('#').unwrap();
                let file = schema(file);
                walk(&file["definitions"][definition], &file["definitions"], at, &mut out, &[definition.to_owned()]);
            }
            for (sub, open) in spec["open"].as_object().into_iter().flatten() {
                let class = open["class"].as_str().unwrap_or_default();
                if !["free", "refused"].contains(&class) || !open["reason"].as_str().is_some_and(|r| !r.is_empty()) {
                    problems.push(format!("{kind} {method} {at}{sub}: an open part without its class and reason"));
                }
                out.insert(format!("{at}{sub}/**"));
                open_class.insert(format!("{kind} {method} {at}{sub}/**"), class.to_owned());
            }
        }
        out
    };
    let mut fields: BTreeSet<String> = BTreeSet::new();
    for (file, kind) in [("client_request.json", "request"), ("client_notification.json", "notification")] {
        let file = schema(file);
        for variant in file["oneOf"].as_array().unwrap() {
            let method = &variant["properties"]["method"];
            let method = method["const"].as_str().or_else(|| method["enum"][0].as_str()).unwrap().to_owned();
            let mut out = BTreeSet::new();
            walk(&variant["properties"]["params"], &file["definitions"], "", &mut out, &[]);
            fields.extend(expand(kind, &method, out, &mut problems).into_iter().map(|f| format!("{kind} {method} {f}")));
        }
    }
    let answers = schema("server_request_methods.json");
    for (method, row) in answers["methods"].as_object().unwrap() {
        let mut out = BTreeSet::new();
        walk(&row["result"], &answers["definitions"], "", &mut out, &[]);
        fields.extend(expand("answer", method, out, &mut problems).into_iter().map(|f| format!("answer {method} {f}")));
    }
    for (kind, methods) in named["payloads"].as_object().unwrap() {
        for (method, paths) in methods.as_object().unwrap() {
            for at in paths.as_object().unwrap().keys().filter(|at| !used.contains(&format!("{kind} {method} {at}"))) {
                problems.push(format!("{kind} {method} {at}: a payload declaration for no untyped value of the schema"));
            }
        }
    }
    // The inventory's classes: every field once, with its reason.
    let mut class_of: BTreeMap<String, String> = BTreeMap::new();
    for group in named["classes"].as_array().unwrap() {
        let class = group["class"].as_str().unwrap();
        assert!(["free", "refused"].contains(&class), "a class that is neither free nor refused: {class}");
        assert!(group["reason"].as_str().is_some_and(|r| !r.is_empty()), "a class without its reason");
        for entry in group["fields"].as_array().unwrap() {
            let entry = entry.as_str().unwrap();
            if class_of.insert(entry.to_owned(), class.to_owned()).is_some() {
                problems.push(format!("{entry}: classed twice"));
            }
            if !fields.contains(entry) {
                problems.push(format!("{entry}: classed, not a string field of the schema"));
            }
        }
    }
    for field in &fields {
        match (class_of.get(field), open_class.get(field)) {
            (None, _) => problems.push(format!("{field}: a string field in no class")),
            (Some(class), Some(open)) if class != open => problems.push(format!("{field}: an open part classed {class}, declared {open}")),
            _ => {}
        }
    }
    // FREE_TEXT equals the inventory's free class, either way.
    let listed = listed_free_text();
    let free: BTreeSet<String> = class_of.iter().filter(|(_, class)| *class == "free").map(|(field, _)| field.clone()).collect();
    for field in listed.difference(&free) {
        problems.push(format!("{field}: in FREE_TEXT, not classed free in the inventory"));
    }
    for field in free.difference(&listed) {
        problems.push(format!("{field}: classed free in the inventory, not in FREE_TEXT"));
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// §14.3, wire half: the handshake refusals are `-32600` with their `reason`
/// data, a version refusal closes with 4002, and `initialize` is a method row.
#[test]
fn handshake_refusals_on_the_wire() {
    let outdated = |reason: &str| json!({"reason": reason, "serverVersion": "2.0.0", "clientVersion": "1.4.6"});
    for (data, wire) in [
        (ErrorData::NotInitialized, json!({"reason": "notInitialized"})),
        (ErrorData::AlreadyInitialized, json!({"reason": "alreadyInitialized"})),
        (ErrorData::ClientOutdated { server_version: "2.0.0".into(), client_version: "1.4.6".into() }, outdated("clientOutdated")),
        (ErrorData::ServerOutdated { server_version: "2.0.0".into(), client_version: "1.4.6".into() }, outdated("serverOutdated")),
    ] {
        assert_eq!(data.code(), -32600);
        assert_eq!(serde_json::to_value(&data).unwrap(), wire);
        assert_eq!(serde_json::from_value::<ErrorData>(wire.clone()).unwrap(), data);
        assert_eq!(data.into_body("m").data, Some(wire));
    }
    assert_eq!(CloseCode::VersionRefused.code(), 4002);
    assert!(CLIENT_METHODS.iter().any(|s| s.method == "initialize"));
}

/// WP-CLIENT-TS / WP-CONFIG / WP-PHONE contract changes, as they travel.
#[test]
fn product_state_shapes_on_the_wire() {
    use mixdog_app_protocol::ServerNotification;
    let decode = |value: Value| serde_json::from_value::<ServerNotification>(value);
    // The provider account clears with null.
    assert!(decode(json!({"method": "thread/providerAccount/changed", "params": {"threadId": "t", "value": null}})).is_ok());
    // hasOlder rides the history reset.
    assert!(decode(json!({"method": "thread/historyReset", "params": {"threadId": "t", "reason": "clear", "hasOlder": false}})).is_ok());
    assert!(decode(json!({"method": "thread/historyReset", "params": {"threadId": "t", "reason": "clear"}})).is_err());
    // Prompt history: both increment kinds.
    for value in [json!({"kind": "added", "prompt": "p"}), json!({"kind": "replaced", "prompts": ["b", "a"]})] {
        assert!(decode(json!({"method": "thread/promptHistory/updated", "params": {"threadId": "t", "value": value}})).is_ok());
    }
    // The notifications config value is today's file without its version.
    let prefs: mixdog_protocol::NotificationPreferences = serde_json::from_value(json!({
        "migratedAt": 5,
        "devices": {"pc": {"scope": "bots", "events": {"error": true}, "quietHours": {"days": "weekends"}}},
        "overrides": [
            {"target": {"kind": "agent", "id": "a1"}, "setting": {"mode": "muted", "until": null}},
            {"target": {"kind": "room", "id": "r"}, "setting": {"mode": "always"}}
        ]
    }))
    .unwrap();
    assert_eq!(prefs.devices["pc"].scope, mixdog_protocol::NotificationScope::Bots);
    assert!(prefs.devices["pc"].events.finished && prefs.devices["pc"].events.error);
    assert_eq!(
        serde_json::to_value(&prefs.overrides[0]).unwrap(),
        json!({"target": {"kind": "agent", "id": "a1"}, "setting": {"mode": "muted", "until": null}})
    );
}

/// `core/drain`, as it travels.
#[test]
fn drain_on_the_wire() {
    use mixdog_app_protocol::ServerNotification;
    let decode = |value: Value| serde_json::from_value::<ServerNotification>(value).unwrap();
    let drain = json!({"method": "core/drain", "params": {
        "drainId": "d1", "confirmToken": "tok",
        "running": [{"threadId": "t", "turnId": "u", "kind": "turn", "title": "Fix"},
                    {"threadId": null, "turnId": null, "kind": "backgroundShell", "title": "npm test"}]}});
    assert_eq!(serde_json::to_value(decode(drain.clone())).unwrap(), drain);
}

/// CCR settlements visible on the wire.
#[test]
fn ccr_shapes() {
    let unavailable = ErrorData::CapabilityUnavailable { capability: "host.browser".into(), detail: "absent".into() };
    let value = serde_json::to_value(&unavailable).unwrap();
    assert_eq!(value, json!({"reason": "capabilityUnavailable", "capability": "host.browser", "detail": "absent"}));
    assert_eq!(serde_json::from_value::<ErrorData>(value).unwrap(), unavailable);
    let initialized = mixdog_app_protocol::ClientNotification::from_jsonrpc(mixdog_app_protocol::JsonRpcNotification {
        method: "initialized".into(),
        params: None,
        emitted_at_ms: None,
        feed: None,
        lone_surrogates: Vec::new(),
    });
    assert_eq!(initialized.unwrap(), mixdog_app_protocol::ClientNotification::Initialized);
}

/// The upload window is part of every core's `initialize` limits: a reply without it is not a valid one (the gate admits
/// only an equal version and build, which always states it).
#[test]
fn an_initialize_reply_must_state_the_upload_window() {
    let mut limits = serde_json::to_value(mixdog_app_protocol::limits::Limits::default()).unwrap();
    assert_eq!(limits["maxUploadInFlightBytes"], 3 * 1024 * 1024);
    limits.as_object_mut().unwrap().remove("maxUploadInFlightBytes");
    assert!(serde_json::from_value::<mixdog_app_protocol::limits::Limits>(limits).is_err());
}

#[test]
fn thread_undo_wire_shapes_and_pending_undo_snapshot() {
    use mixdog_app_protocol::common::Origin;
    use mixdog_app_protocol::v2::thread::*;

    for method in ["thread/undo/preview", "thread/undo", "thread/undo/abandon"] {
        let spec = CLIENT_METHODS.iter().find(|s| s.method == method).expect("method registered");
        for origin in [Origin::Local, Origin::Ssh, Origin::Relay] {
            assert!(spec.allows(origin), "{method} must allow {origin:?}");
        }
    }

    // Client may never supply paths, checkpoints, or cut ordinals.
    for extra in ["paths", "checkpointId", "cutOrdinal"] {
        let mut preview = json!({ "threadId": "t1", "position": "p1" });
        preview.as_object_mut().unwrap().insert(extra.into(), json!("x"));
        assert!(serde_json::from_value::<ThreadUndoPreviewParams>(preview).is_err(), "preview must reject {extra}");

        let mut commit = json!({ "threadId": "t1", "position": "p1", "previewToken": "tok", "mode": "conversationOnly", "opId": "op1" });
        commit.as_object_mut().unwrap().insert(extra.into(), json!("x"));
        assert!(serde_json::from_value::<ThreadUndoParams>(commit).is_err(), "undo must reject {extra}");

        let mut abandon = json!({ "threadId": "t1", "opId": "op1" });
        abandon.as_object_mut().unwrap().insert(extra.into(), json!("x"));
        assert!(serde_json::from_value::<ThreadUndoAbandonParams>(abandon).is_err(), "abandon must reject {extra}");
    }

    // Tokenless retry by opId alone decodes cleanly.
    let retry_params: ThreadUndoParams = serde_json::from_value(json!({ "threadId": "t1", "opId": "op1" })).unwrap();
    assert_eq!(retry_params.position, None);
    assert_eq!(retry_params.preview_token, None);
    assert_eq!(retry_params.mode, None);
    assert!(!retry_params.force_all_modified);
    assert!(retry_params.force_paths.is_empty());

    let forced_params: ThreadUndoParams = serde_json::from_value(json!({
        "threadId": "t1",
        "position": "12",
        "previewToken": "tok-abc",
        "mode": "conversationAndFiles",
        "opId": "op-force",
        "forceAllModified": true,
        "forcePaths": ["a.rs"]
    }))
    .unwrap();
    assert!(forced_params.force_all_modified);
    assert_eq!(forced_params.force_paths, vec!["a.rs".to_owned()]);

    let abandon_params: ThreadUndoAbandonParams = serde_json::from_value(json!({ "threadId": "t1", "opId": "op1" })).unwrap();
    assert_eq!(abandon_params.op_id.as_str(), "op1");

    let preview_response = ThreadUndoPreviewResponse {
        position: "12".into(),
        preview_token: "tok-abc".into(),
        removed_turns: 2,
        removed_messages: 5,
        discarded_queued_messages: UndoDiscardedQueuedMessages { count: 1, texts: vec!["follow-up queued after cut".into()] },
        files: vec![
            UndoTurnFile { path: "a.rs".into(), old_path: None, state: UndoFileState::Revertable, reason: None, force_restorable: false },
            UndoTurnFile { path: "b.rs".into(), old_path: Some("old.rs".into()), state: UndoFileState::AlreadyReverted, reason: None, force_restorable: false },
            UndoTurnFile {
                path: "c.rs".into(),
                old_path: None,
                state: UndoFileState::NotRevertable,
                reason: Some(UndoFileReason::UnsafeReplacement),
                force_restorable: false,
            },
            UndoTurnFile {
                path: "d.rs".into(),
                old_path: None,
                state: UndoFileState::NotRevertable,
                reason: Some(UndoFileReason::ChangedByUser),
                force_restorable: true,
            },
        ],
        turns: vec![UndoTurnFiles {
            turn_id: "turn-1".into(),
            ordinal: Some(1),
            label: Some("First turn".into()),
            state: Some(UndoFileState::NotRevertable),
            reason: Some(UndoFileReason::MissingFingerprint),
            files: vec![
                UndoTurnFile { path: "a.rs".into(), old_path: None, state: UndoFileState::Revertable, reason: None, force_restorable: false },
                UndoTurnFile {
                    path: "b.rs".into(),
                    old_path: Some("old.rs".into()),
                    state: UndoFileState::AlreadyReverted,
                    reason: None,
                    force_restorable: false,
                },
                UndoTurnFile {
                    path: "c.rs".into(),
                    old_path: None,
                    state: UndoFileState::NotRevertable,
                    reason: Some(UndoFileReason::UnsafeReplacement),
                    force_restorable: false,
                },
                UndoTurnFile {
                    path: "d.rs".into(),
                    old_path: None,
                    state: UndoFileState::NotRevertable,
                    reason: Some(UndoFileReason::ChangedByUser),
                    force_restorable: true,
                },
            ],
        }],
        stopped_work: UndoStoppedWork {
            running_turn: Some(UndoStoppedWorkItem { id: "turn-2".into(), label: "Running".into() }),
            agent_tasks: vec![UndoStoppedWorkItem { id: "agent-1".into(), label: "Explorer".into() }],
            shell_jobs: vec![UndoStoppedWorkItem { id: "job-1".into(), label: "cargo check".into() }],
        },
        fixed_limitations: vec![UndoLimitation::ShellSideEffects, UndoLimitation::ExternalSideEffects],
        not_covered_scopes: vec![UndoNotCoveredScope { scope: UndoNotCoveredScopeKind::CommandChanges, reason: UndoNotCoveredReason::SharedFolder }],
        choices: vec![
            UndoChoiceAvailability { mode: UndoMode::ConversationAndFiles, available: false, reasons: vec![UndoChoiceReason::SomeFilesNotRevertable] },
            UndoChoiceAvailability { mode: UndoMode::ConversationOnly, available: true, reasons: Vec::new() },
        ],
    };
    let preview_json = serde_json::to_value(&preview_response).unwrap();
    assert_eq!(serde_json::from_value::<ThreadUndoPreviewResponse>(preview_json).unwrap(), preview_response);

    for code in [
        mixdog_app_protocol::error::UndoErrorCode::UndoPending,
        mixdog_app_protocol::error::UndoErrorCode::UndoNotPending,
        mixdog_app_protocol::error::UndoErrorCode::UndoAlreadyCut,
        mixdog_app_protocol::error::UndoErrorCode::UndoCancelled,
    ] {
        let val = serde_json::to_value(code).unwrap();
        assert_eq!(val.as_str(), Some(code.as_str()));
        assert_eq!(serde_json::from_value::<mixdog_app_protocol::error::UndoErrorCode>(val).unwrap(), code);
    }

    for outcome in [
        UndoOutcome::Committed,
        UndoOutcome::Abandoned { reason: UndoAbandonReason::InterruptedBeforeApply, detail: None, paths: Vec::new(), refusals: Vec::new() },
        UndoOutcome::Abandoned {
            reason: UndoAbandonReason::UserAbandoned,
            detail: Some("kept newer user edits".into()),
            paths: vec!["edited.rs".into()],
            refusals: vec![
                UndoRefusal { reason: UndoFileReason::ChangedByUser, paths: vec!["edited.rs".into()], detail: Some("changed on disk".into()) },
                UndoRefusal { reason: UndoFileReason::PatchMismatch, paths: vec!["bad.rs".into()], detail: Some("malformed patch".into()) },
                UndoRefusal { reason: UndoFileReason::RootUnavailable, paths: Vec::new(), detail: Some("root missing".into()) },
                UndoRefusal { reason: UndoFileReason::UnsupportedFilesystem, paths: Vec::new(), detail: Some("network share".into()) },
                UndoRefusal { reason: UndoFileReason::ReviewStateUnknown, paths: vec!["unk.rs".into()], detail: Some("unknown state".into()) },
            ],
        },
        UndoOutcome::Abandoned {
            reason: UndoAbandonReason::UnsupportedFilesystem,
            detail: Some("network share".into()),
            paths: Vec::new(),
            refusals: vec![UndoRefusal { reason: UndoFileReason::UnsupportedFilesystem, paths: Vec::new(), detail: Some("network share".into()) }],
        },
        UndoOutcome::NeedsAttention {
            reason: UndoAttentionReason::UnsupportedFilesystem,
            paths: Vec::new(),
            refusals: vec![UndoRefusal { reason: UndoFileReason::UnsupportedFilesystem, paths: Vec::new(), detail: Some("overlayfs".into()) }],
            job_ids: Vec::new(),
            jobs: Vec::new(),
            detail: Some("overlayfs".into()),
        },
        UndoOutcome::NeedsAttention {
            reason: UndoAttentionReason::BackgroundWorkNotStopped,
            paths: vec!["c.rs".into()],
            refusals: vec![UndoRefusal {
                reason: UndoFileReason::UnsafeReplacement,
                paths: vec!["c.rs".into()],
                detail: Some("atomic rename unsupported".into()),
            }],
            job_ids: vec!["job-1".into()],
            jobs: vec![UndoAttentionJob { id: "job-1".into(), label: "cargo check".into(), kind: Some(UndoWorkKind::ShellJob) }],
            detail: Some("locked".into()),
        },
        UndoOutcome::ScopeChanged,
    ] {
        let is_committed = matches!(outcome, UndoOutcome::Committed);
        let receipt = ThreadUndoResponse {
            outcome,
            removed_turns: u32::from(is_committed),
            removed_messages: if is_committed { 2 } else { 0 },
            reverted_files: if is_committed { 3 } else { 0 },
            cut_position: is_committed.then(|| UndoCutPosition { after_item_id: Some("item-1".into()), after_turn_id: Some("turn-1".into()) }),
            restored_prompt: is_committed.then(|| UndoPromptOffer {
                op_id: "op-1".into(),
                device: "desktop".into(),
                text: "retry this".into(),
                pasted_texts: Default::default(),
                pasted_images: Default::default(),
                attachments: Vec::new(),
                notice: None,
            }),
            unreverted_paths: if is_committed { vec!["left.rs".into()] } else { Vec::new() },
            unreverted_refusals: if is_committed {
                vec![UndoRefusal { reason: UndoFileReason::ChangedByUser, paths: vec!["left.rs".into()], detail: Some("changed on disk".into()) }]
            } else {
                Vec::new()
            },
            files_state_unknown: is_committed,
            not_covered_scopes: if is_committed {
                vec![UndoNotCoveredScope { scope: UndoNotCoveredScopeKind::CommandChanges, reason: UndoNotCoveredReason::SharedFolder }]
            } else {
                Vec::new()
            },
            forced_files: if is_committed {
                vec![mixdog_app_protocol::v2::thread::UndoForcedFile { path: "hand.rs".into(), checkpoints: vec!["cp-1".into(), "cp-2".into()] }]
            } else {
                Vec::new()
            },
        };
        let encoded = serde_json::to_value(&receipt).unwrap();
        assert_eq!(serde_json::from_value::<ThreadUndoResponse>(encoded).unwrap(), receipt);
    }

    // Legacy committed response without `unrevertedPaths`, `unrevertedRefusals`, or `filesStateUnknown` decodes cleanly.
    let legacy_committed = json!({
        "outcome": { "kind": "committed" },
        "removedTurns": 1,
        "removedMessages": 2,
        "revertedFiles": 1
    });
    let decoded_legacy: ThreadUndoResponse = serde_json::from_value(legacy_committed).unwrap();
    assert!(decoded_legacy.unreverted_paths.is_empty());
    assert!(decoded_legacy.unreverted_refusals.is_empty());
    assert!(!decoded_legacy.files_state_unknown);

    // Per-turn change card refusal/conflict domain error detail carries closed enum cause + optional path.
    let review_err = mixdog_app_protocol::ErrorData::DomainError {
        domain: "turnReview".into(),
        code: Some(mixdog_app_protocol::error::TurnReviewErrorCode::ChangedAfterTurn.as_str().into()),
        message: Some("undo failed; the worktree was not changed: patch does not apply".into()),
        detail: Some(Box::new(mixdog_app_protocol::error::DomainErrorDetail::TurnReviewRefused {
            cause: mixdog_app_protocol::error::TurnReviewErrorCode::ChangedAfterTurn,
            path: Some("src/app.rs".into()),
        })),
    };
    let encoded_err = serde_json::to_value(&review_err).unwrap();
    assert_eq!(serde_json::from_value::<mixdog_app_protocol::ErrorData>(encoded_err).unwrap(), review_err);

    // Closed undo ineligibility codes carry distinct enum reason on DomainErrorDetail::UndoIneligible.
    let ineligible_err = mixdog_app_protocol::ErrorData::DomainError {
        domain: "session".into(),
        code: Some(mixdog_app_protocol::error::UndoIneligibleCode::MidTurnSteer.as_str().into()),
        message: Some("Cannot undo to a mid-turn steer message.".into()),
        detail: Some(Box::new(mixdog_app_protocol::error::DomainErrorDetail::UndoIneligible {
            reason: mixdog_app_protocol::error::UndoIneligibleCode::MidTurnSteer,
        })),
    };
    let encoded_ineligible = serde_json::to_value(&ineligible_err).unwrap();
    assert_eq!(serde_json::from_value::<mixdog_app_protocol::ErrorData>(encoded_ineligible).unwrap(), ineligible_err);

    for phase in
        [PendingUndoPhase::Stopping, PendingUndoPhase::Prepared, PendingUndoPhase::Installing, PendingUndoPhase::Abandoning, PendingUndoPhase::NeedsAttention]
    {
        let pending = PendingUndoState {
            op_id: "op-1".into(),
            position: "12".into(),
            mode: UndoMode::ConversationAndFiles,
            phase,
            started_at: Some(1_700_000_000_000),
            receipt: None,
        };
        let note = json!({ "method": "thread/pendingUndo/updated", "params": { "threadId": "t1", "value": pending } });
        let decoded = serde_json::from_value::<mixdog_app_protocol::ServerNotification>(note.clone()).unwrap();
        assert_eq!(serde_json::to_value(decoded).unwrap(), note);
    }
}

#[test]
fn project_undo_snapshots_wire_contract() {
    use mixdog_app_protocol::client_method_spec;
    use mixdog_app_protocol::common::HasOpId;
    use mixdog_app_protocol::common::OpDomain;
    use mixdog_app_protocol::common::OpScope;
    use mixdog_app_protocol::common::Origin;
    use mixdog_app_protocol::common::RequestClass;
    use mixdog_app_protocol::common::RequestDecodeError;
    use mixdog_app_protocol::common::ScopeRule;
    use mixdog_app_protocol::common::SerializationScope;
    use mixdog_app_protocol::v2::params::ProjectClearProjectUndoSnapshotsParams;
    use mixdog_app_protocol::v2::params::ProjectGetProjectUndoSnapshotsParams;

    let read_spec = client_method_spec("project/getProjectUndoSnapshots").expect("read method registered");
    let connectors_read = client_method_spec("project/getProjectConnectors").expect("connectors read registered");
    assert_eq!(read_spec.params, "ProjectGetProjectUndoSnapshotsParams");
    assert_eq!(read_spec.result, "JsonValue");
    assert_eq!(read_spec.class, RequestClass::C1);
    assert_eq!(read_spec.scope, ScopeRule::None);
    assert_eq!(read_spec.mutation, Mutation::None);
    assert_eq!(read_spec.op_scope, OpScopeRule::None);
    assert_eq!(read_spec.origins, connectors_read.origins);
    for origin in [Origin::Local, Origin::Ssh, Origin::Relay] {
        assert!(read_spec.allows(origin), "project/getProjectUndoSnapshots must allow {origin:?}");
    }

    let clear_spec = client_method_spec("project/clearProjectUndoSnapshots").expect("clear method registered");
    let connectors_write = client_method_spec("project/setProjectConnectorEnabled").expect("connectors write registered");
    assert_eq!(clear_spec.params, "ProjectClearProjectUndoSnapshotsParams");
    assert_eq!(clear_spec.result, "JsonValue");
    assert_eq!(clear_spec.class, RequestClass::C2);
    assert_eq!(clear_spec.scope, ScopeRule::ThreadOrNone { field: "threadId" });
    assert_eq!(clear_spec.mutation, Mutation::Op(OpDomain::Project));
    assert_eq!(clear_spec.op_scope, OpScopeRule::ThreadOrDomain { field: "threadId", domain: OpDomain::Project });
    assert_eq!(clear_spec.origins, connectors_write.origins);
    for origin in [Origin::Local, Origin::Ssh, Origin::Relay] {
        assert!(clear_spec.allows(origin), "project/clearProjectUndoSnapshots must allow {origin:?}");
    }

    assert_eq!(target_of(InventoryList::Actions, "getProjectUndoSnapshots"), Some(&Target::Method("project/getProjectUndoSnapshots")));
    assert_eq!(target_of(InventoryList::Actions, "clearProjectUndoSnapshots"), Some(&Target::Method("project/clearProjectUndoSnapshots")));

    let decode = |method: &str, params: Value| {
        ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: method.into(),
            params: Some(params),
            trace: None,
            lone_surrogates: Vec::new(),
        })
    };

    let read_req = decode("project/getProjectUndoSnapshots", json!({ "projectPath": "/work/proj" })).unwrap();
    assert_eq!(read_req.serialization_scope(), None);
    assert_eq!(read_req.op(), None);
    let ClientRequest::ProjectGetProjectUndoSnapshots { params, .. } = read_req else {
        panic!("expected ProjectGetProjectUndoSnapshots");
    };
    assert_eq!(params, ProjectGetProjectUndoSnapshotsParams { thread_id: None, project_path: "/work/proj".into() });
    assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "projectPath": "/work/proj" }));

    let read_with_thread = decode("project/getProjectUndoSnapshots", json!({ "threadId": "t1", "projectPath": "/work/proj" })).unwrap();
    assert_eq!(read_with_thread.serialization_scope(), None);
    assert_eq!(read_with_thread.op(), None);
    assert!(matches!(decode("project/getProjectUndoSnapshots", json!({ "threadId": "t1" })), Err(RequestDecodeError::InvalidParams { .. })));

    let clear_unbound = decode(
        "project/clearProjectUndoSnapshots",
        json!({
            "opId": "op-1",
            "projectPath": "/work/proj",
            "expectedRepositoryRoot": "/work/proj",
            "expectedBytes": 26291
        }),
    )
    .unwrap();
    assert_eq!(clear_unbound.serialization_scope(), None);
    let (scope, op_id) = clear_unbound.op().expect("clear is a mutation");
    assert_eq!(scope, OpScope::Domain(OpDomain::Project));
    assert_eq!(op_id.as_str(), "op-1");
    let ClientRequest::ProjectClearProjectUndoSnapshots { params, .. } = clear_unbound else {
        panic!("expected ProjectClearProjectUndoSnapshots");
    };
    assert_eq!(params.op_id().as_str(), "op-1");
    assert_eq!(
        params,
        ProjectClearProjectUndoSnapshotsParams {
            op_id: "op-1".into(),
            thread_id: None,
            project_path: "/work/proj".into(),
            expected_repository_root: "/work/proj".into(),
            expected_bytes: 26291,
        }
    );
    assert_eq!(
        serde_json::to_value(&params).unwrap(),
        json!({
            "opId": "op-1",
            "projectPath": "/work/proj",
            "expectedRepositoryRoot": "/work/proj",
            "expectedBytes": 26291
        })
    );

    let clear_bound = decode(
        "project/clearProjectUndoSnapshots",
        json!({
            "opId": "op-2",
            "threadId": "t1",
            "projectPath": "/work/proj",
            "expectedRepositoryRoot": "/work/proj",
            "expectedBytes": 9_007_199_254_740_991_u64
        }),
    )
    .unwrap();
    assert_eq!(clear_bound.serialization_scope(), Some(SerializationScope::Thread { thread_id: "t1".into() }));
    let (scope, op_id) = clear_bound.op().expect("clear is a mutation");
    assert_eq!(scope, OpScope::Thread("t1".into()));
    assert_eq!(op_id.as_str(), "op-2");

    // Stale 1-arg / partial / untyped calls must not decode.
    for invalid in [
        json!({ "projectPath": "/work/proj", "expectedRepositoryRoot": "/work/proj", "expectedBytes": 26291 }),
        json!({ "opId": "op-3" }),
        json!({ "opId": "op-3", "projectPath": "/work/proj" }),
        json!({ "opId": "op-3", "projectPath": "/work/proj", "expectedRepositoryRoot": "/work/proj" }),
        json!({ "opId": "op-3", "projectPath": "/work/proj", "expectedBytes": 26291 }),
        json!({ "opId": "op-3", "projectPath": "/work/proj", "expectedRepositoryRoot": null, "expectedBytes": 26291 }),
        json!({ "opId": "op-3", "projectPath": "/work/proj", "expectedRepositoryRoot": "/work/proj", "expectedBytes": null }),
        json!({ "opId": "op-3", "projectPath": "/work/proj", "expectedRepositoryRoot": "/work/proj", "expectedBytes": -1 }),
        json!({ "opId": "op-3", "projectPath": "/work/proj", "expectedRepositoryRoot": "/work/proj", "expectedBytes": 1.5 }),
        json!({ "opId": "op-3", "projectPath": "/work/proj", "expectedRepositoryRoot": "/work/proj", "expectedBytes": "26291" }),
    ] {
        assert!(
            matches!(decode("project/clearProjectUndoSnapshots", invalid.clone()), Err(RequestDecodeError::InvalidParams { .. })),
            "expected invalidParams for {invalid}"
        );
    }

    let index_ts = mixdog_app_protocol::export::generate().into_iter().find(|f| f.name == "index.ts").unwrap().content;
    assert!(index_ts.contains(
        "export type ProjectClearProjectUndoSnapshotsParams = { opId: OpId, threadId?: ThreadId, projectPath: string, expectedRepositoryRoot: string, expectedBytes: number, };"
    ));
}

/// `autoMode/models` serves the Settings page, a phone's too (ADR 0042). It has no params, left out or empty.
#[test]
fn decision_models_are_listed_without_params() {
    use mixdog_app_protocol::common::Origin;
    let row = CLIENT_METHODS.iter().find(|row| row.method == "autoMode/models").unwrap();
    assert_eq!(row.origins, [Origin::Local, Origin::Ssh, Origin::Relay]);
    let decode = |params: Option<Value>| {
        let request = JsonRpcRequest { id: RequestId::Integer(1), method: "autoMode/models".into(), params, trace: None, lone_surrogates: Vec::new() };
        ClientRequest::from_jsonrpc(request)
    };
    assert!(decode(None).is_ok() && decode(Some(json!({}))).is_ok());
    assert!(decode(Some(json!({"provider": "openrouter"}))).is_err());
}

#[test]
fn starting_context_is_a_read_for_the_same_clients_as_context_status() {
    use mixdog_app_protocol::common::Origin;
    let row = |method: &str| CLIENT_METHODS.iter().find(|row| row.method == method).unwrap();
    let method = "thread/startingContext";
    assert_eq!(row(method).origins, row("thread/contextStatus").origins);
    assert!(row(method).origins.contains(&Origin::Relay));
    let decode = |params| {
        ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: method.into(),
            params: Some(params),
            trace: None,
            lone_surrogates: Vec::new(),
        })
    };
    assert!(decode(json!({})).unwrap().op().is_none());
    assert!(decode(json!({"cwd":"/work", "provider":"p", "model":"m"})).unwrap().op().is_none());
    assert!(decode(json!({"threadId":"other"})).is_err());
}

#[test]
fn standing_grants_are_read_and_revoked_on_every_client() {
    use mixdog_app_protocol::common::{OpDomain, OpScope, Origin, RequestClass};
    let decode = |method: &str, params| {
        ClientRequest::from_jsonrpc(JsonRpcRequest { id: RequestId::Integer(1), method: method.into(), params, trace: None, lone_surrogates: Vec::new() })
    };
    let origins = [Origin::Local, Origin::Ssh, Origin::Relay];
    for params in [None, Some(json!({}))] {
        let read = decode("approvals/listGrants", params).unwrap();
        assert_eq!(read.spec().origins, origins);
        assert_eq!(read.spec().class, RequestClass::C1);
        assert!(read.op().is_none());
    }
    let revoke = |params| decode("approvals/revokeGrant", Some(params));
    assert!(revoke(json!({"id":"grant_a"})).is_err());
    assert!(revoke(json!({"opId":"remove"})).is_err());
    let write = revoke(json!({"opId":"remove", "id":"grant_a"})).unwrap();
    assert_eq!(write.spec().origins, origins);
    assert_eq!(write.spec().class, RequestClass::C2);
    assert_eq!(write.op().unwrap().0, OpScope::Domain(OpDomain::Agent));
}

/// `commandRules/check` answers the Settings page, a phone's too (ADR 0042), and it changes nothing.
#[test]
fn command_rules_are_checked_with_the_unsaved_section() {
    use mixdog_app_protocol::common::Origin;
    let row = CLIENT_METHODS.iter().find(|row| row.method == "commandRules/check").unwrap();
    assert_eq!(row.origins, [Origin::Local, Origin::Ssh, Origin::Relay]);
    let decode = |params: Value| {
        let method = "commandRules/check".into();
        ClientRequest::from_jsonrpc(JsonRpcRequest { id: RequestId::Integer(1), method, params: Some(params), trace: None, lone_surrogates: Vec::new() })
    };
    let request = decode(json!({ "command": "npm test", "rules": { "allow": ["npm"], "deny": [] } })).unwrap();
    assert!(request.op().is_none());
    assert!(decode(json!({ "rules": {} })).is_err());
}

#[test]
fn context_clear_is_a_thread_mutation_a_paired_phone_may_send() {
    use mixdog_app_protocol::common::{OpScope, Origin, SerializationScope};
    let decode = |params| {
        ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: "thread/contextClear".into(),
            params: Some(params),
            trace: None,
            lone_surrogates: Vec::new(),
        })
    };
    let request = decode(json!({"threadId":"t", "opId":"o"})).unwrap();
    assert!(request.spec().origins.contains(&Origin::Relay));
    assert_eq!(request.serialization_scope(), Some(SerializationScope::Thread { thread_id: "t".into() }));
    assert_eq!(request.op().unwrap().0, OpScope::Thread("t".into()));
    assert!(decode(json!({"threadId":"t"})).is_err());
    assert!(decode(json!({"threadId":"t", "opId":"o", "rebuildPrompt":true})).is_err());
}

#[test]
fn cache_renewal_is_one_threads_mutation_on_every_device() {
    use mixdog_app_protocol::common::{OpScope, Origin, SerializationScope};
    let decode = |params: Value| {
        ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: "thread/setCacheKeep".into(),
            params: Some(params),
            trace: None,
            lone_surrogates: Vec::new(),
        })
    };
    let params = json!({"threadId":"t", "opId":"o", "keep":false});
    let request = decode(params.clone()).unwrap();
    assert_eq!(request.spec().origins, [Origin::Local, Origin::Ssh, Origin::Relay]);
    assert_eq!(request.serialization_scope(), Some(SerializationScope::Thread { thread_id: "t".into() }));
    assert_eq!(request.op().unwrap().0, OpScope::Thread("t".into()));
    for key in ["threadId", "opId", "keep"] {
        let mut missing = params.clone();
        missing.as_object_mut().unwrap().shift_remove(key);
        assert!(decode(missing).is_err());
    }
}

/// A phone does with ultracode what the desktop does: the switch, and a run's list, script and stop.
#[test]
fn a_phone_may_turn_ultracode_and_read_and_stop_its_runs() {
    use mixdog_app_protocol::common::Origin;
    for method in ["thread/setUltracode", "ultracode/list", "ultracode/read", "ultracode/stop"] {
        let row = CLIENT_METHODS.iter().find(|row| row.method == method).unwrap();
        assert_eq!(row.origins, [Origin::Local, Origin::Ssh, Origin::Relay], "{method}");
    }
}

#[test]
fn side_chat_is_for_desktop_and_phone_and_only_its_model_choice_is_global() {
    use mixdog_app_protocol::common::OpDomain;
    use mixdog_app_protocol::common::OpScope;
    use mixdog_app_protocol::common::Origin;
    use mixdog_app_protocol::common::SerializationScope;

    let decode = |method: &str, params| {
        ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: method.into(),
            params: Some(params),
            trace: None,
            lone_surrogates: Vec::new(),
        })
    };
    for (method, mut params) in [
        ("sideChat/read", json!({"threadId":"t"})),
        ("sideChat/send", json!({"threadId":"t", "text":"  무엇을 했나요?\n"})),
        ("sideChat/stop", json!({"threadId":"t"})),
        ("sideChat/clear", json!({"threadId":"t"})),
        ("sideChat/setModel", json!({"model":{"provider":"p", "model":"m"}})),
        ("sideChat/setModel", json!({"model":null})),
    ] {
        if method != "sideChat/read" {
            assert!(decode(method, params.clone()).is_err(), "{method} needs opId");
            params["opId"] = json!("op");
        }
        let request = decode(method, params.clone()).unwrap();
        assert_eq!(request.spec().origins, [Origin::Local, Origin::Ssh, Origin::Relay], "{method}");
        assert_eq!(serde_json::to_value(&request).unwrap()["params"], params);
        if method == "sideChat/setModel" {
            assert_eq!(request.serialization_scope(), Some(SerializationScope::Global("config")));
            assert_eq!(request.op().unwrap().0, OpScope::Domain(OpDomain::Config));
        } else {
            assert_eq!(request.serialization_scope(), Some(SerializationScope::Thread { thread_id: "t".into() }));
            if method == "sideChat/read" {
                assert!(request.op().is_none());
            } else {
                assert_eq!(request.op().unwrap().0, OpScope::Thread("t".into()));
            }
        }
    }
    for text in ["", " \n\t"] {
        assert!(decode("sideChat/send", json!({"threadId":"t", "opId":"o", "text":text})).is_err());
    }
    for invalid in [json!({"opId":"o"}), json!({"opId":"o", "model":{"model":"m"}}), json!({"opId":"o", "threadId":"t", "model":null})] {
        assert!(decode("sideChat/setModel", invalid).is_err());
    }
}

#[test]
fn side_chat_model_is_required_but_nullable_in_the_schema_too() {
    use mixdog_app_protocol::v2::side_chat::SideChatSetModelParams;

    let schema = serde_json::to_value(schemars::schema_for!(SideChatSetModelParams)).unwrap();
    assert!(schema["required"].as_array().unwrap().contains(&json!("model")));
    let choices = schema["properties"]["model"]["anyOf"].as_array().unwrap();
    assert!(choices.contains(&json!({"type":"null"})));
    assert!(choices.contains(&json!({"$ref":"#/definitions/SideModel"})));
}

#[test]
fn side_chat_read_and_thread_updates_carry_whole_exchanges_or_an_explicit_clear() {
    use mixdog_app_protocol::Delivery;
    use mixdog_app_protocol::SERVER_NOTIFICATIONS;
    use mixdog_app_protocol::ServerNotification;
    use mixdog_app_protocol::v2::side_chat::SideChat;
    use mixdog_app_protocol::v2::side_chat::SideChatSendResponse;

    let sent = SideChatSendResponse { exchange_id: "e".into() };
    assert_eq!(serde_json::to_value(sent).unwrap(), json!({"exchangeId":"e"}));
    let method = "sideChat/updated";
    let row = SERVER_NOTIFICATIONS.iter().find(|row| row.method == method).unwrap();
    assert_eq!(row.delivery, Some(Delivery::Thread));
    let update = |params| serde_json::from_value::<ServerNotification>(json!({"method":method, "params":params}));
    for state in ["running", "done", "stopped", "failed"] {
        let mut exchange = json!({
            "id":"e", "asked":"어디까지 했나요?", "askedAt":1_800_000_000_000_i64, "answer":"First line\nsecond line.",
            "state":state, "error":null, "provider":"p", "model":"m", "usage":null
        });
        if state == "failed" {
            exchange["error"] = json!("Could not finish.\nTry again.");
        } else if state == "done" {
            exchange["usage"] = json!({"input":100, "cached":80, "output":4});
        }
        let read = json!({
            "threadId":"t", "exchanges":[exchange], "model":null, "answers":{"provider":"p", "model":"m"}, "next":{"tokens":120,"again":100}
        });
        let chat: SideChat = serde_json::from_value(read.clone()).unwrap();
        assert_eq!(serde_json::to_value(&chat).unwrap(), read);
        let news = update(json!({"threadId":"t", "exchange":exchange})).unwrap();
        let ServerNotification::SideChatUpdated(params) = news else { panic!("expected a side chat update") };
        assert_eq!(params.thread_id, chat.thread_id);
        assert_eq!(params.exchange.as_ref(), chat.exchanges.first());
    }
    let clear = json!({"threadId":"t", "exchange":null});
    assert_eq!(serde_json::to_value(update(clear.clone()).unwrap()).unwrap()["params"], clear);
    assert!(update(json!({"threadId":"t"})).is_err());
}

/// §14.1: the generated JSON Schema and TS equal the checked-in goldens.
/// Run `npm run protocol:codegen` from the repo root to rewrite them.
#[test]
fn schema_and_typescript_goldens_match() {
    let update = std::env::var_os("MIXDOG_UPDATE_PROTOCOL_GOLDEN").is_some();
    let mut stale = Vec::new();
    for file in mixdog_app_protocol::export::generate() {
        let path = golden_path(file.kind, file.name);
        if update {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &file.content).unwrap();
            continue;
        }
        let current = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
        if current != file.content {
            stale.push(path.display().to_string());
        }
    }
    assert!(stale.is_empty(), "stale golden files (run `npm run protocol:codegen` from the repo root): {stale:?}");
}

/// A page's token is for the desktop of this computer alone: no phone and no ssh client may ask for one, and no desktop window
/// (ADR 0009). None of them says that one is gone either. The request is answered by a claimant of the engine lane.
#[test]
fn a_page_of_the_engine_is_for_this_computers_desktop() {
    use mixdog_app_protocol::common::Origin;
    for method in [
        "browser/link/answer",
        "browser/link/forget",
        "browser/link/join",
        "browser/link/list",
        "browser/link/set",
        "browser/link/stop",
        "browser/signIns/forget",
        "browser/signIns/read",
        "browser/signIns/take",
        "browser/surface/attach",
        "browser/surface/close",
        "browser/surface/share",
        "browser/surface/clear",
        "browser/gecko/read",
        "browser/gecko/install",
        "browser/gecko/cancel",
        "browser/gecko/remove",
    ] {
        let row = CLIENT_METHODS.iter().find(|row| row.method == method).unwrap();
        assert_eq!(row.origins, [Origin::Local]);
        assert!(mixdog_app_protocol::boundary::window_scope::allows(row.method).is_err());
    }
    for method in
        ["host/browser/surface/attach", "host/browser/page/share", "host/browser/page/unshare", "host/browser/signIns/put", "host/browser/signIns/forget"]
    {
        let asked = SERVER_REQUESTS.iter().find(|row| row.method == method).unwrap();
        assert_eq!(asked.requires, Some("host.browserEngine"));
    }
}

/// Who may do what with a file: a phone never names a path of the computer, and nobody answers for a phone.
#[test]
fn a_file_is_offered_by_the_side_that_has_it() {
    use mixdog_app_protocol::common::Origin::{Local, Relay};
    let rows: Vec<_> = CLIENT_METHODS.iter().filter(|row| row.method.starts_with("files/")).map(|row| (row.method, row.origins)).collect();
    let both: &[_] = &[Local, Relay];
    let wanted: [(&str, &[_]); 7] = [
        ("files/list", both),
        ("files/send", &[Local]),
        ("files/offer", &[Relay]),
        ("files/answer", &[Relay]),
        ("files/pause", both),
        ("files/resume", both),
        ("files/cancel", both),
    ];
    assert_eq!(rows, wanted);
}

#[test]
fn reach_is_local_and_only_the_screen_can_confirm() {
    use mixdog_app_protocol::common::Origin;
    let names = ["reach/ways", "reach/read", "reach/write", "reach/pairing/start", "reach/pairing/cancel", "reach/phone/rename", "reach/phone/remove"];
    let rows: Vec<_> = CLIENT_METHODS.iter().filter(|row| row.method.starts_with("reach/")).collect();
    assert_eq!(rows.len(), names.len());
    for row in rows {
        assert!(names.contains(&row.method));
        assert_eq!(row.origins, [if row.method == "reach/ways" { Origin::Relay } else { Origin::Local }], "{}", row.method);
    }
    assert!(CLIENT_METHODS.iter().find(|r| r.method == "agent/getLeadHomeRoute").unwrap().origins.contains(&Origin::Relay));
    fn walk(root: &Value, node: &Value) {
        if let Some(reference) = node["$ref"].as_str() {
            walk(root, root.pointer(&reference[1..]).unwrap());
        }
        if let Some(fields) = node["properties"].as_object() {
            for field in fields.keys() {
                assert!(
                    matches!(
                        field.as_str(),
                        "enabled"
                            | "outside"
                            | "lastCameAt"
                            | "way"
                            | "ways"
                            | "kind"
                            | "on"
                            | "address"
                            | "port"
                            | "listener"
                            | "state"
                            | "reason"
                            | "detail"
                            | "addresses"
                            | "phones"
                            | "firewall"
                            | "problem"
                            | "id"
                            | "name"
                            | "model"
                            | "pairedAt"
                            | "lastSeenAt"
                            | "connected"
                            | "opId"
                            | "pairingId"
                            | "look"
                            | "theme"
                            | "locale"
                            | "reducedMotion"
                            | "phone"
                    ),
                    "unexpected reach field {field}"
                );
            }
        }
        if let Some(obj) = node.as_object() {
            for child in obj.values() {
                walk(root, child);
            }
        }
        if let Some(arr) = node.as_array() {
            for child in arr {
                walk(root, child);
            }
        }
    }
    let read = |file: &str| -> Value { serde_json::from_slice(&std::fs::read(crate_dir().join("schema").join(file)).unwrap()).unwrap() };
    let calls = read("client_methods.json");
    for name in names {
        let row = &calls["methods"][name];
        assert!(row.is_object());
        walk(&calls, row);
    }
    let feed = read("server_notification.json");
    let mut count = 0;
    for row in feed["oneOf"].as_array().unwrap() {
        let name = row["properties"]["method"]["enum"][0].as_str().unwrap_or_default();
        if name.starts_with("reach/") {
            assert!(matches!(name, "reach/updated" | "reach/ways/updated" | "reach/pairing/updated"));
            count += 1;
            walk(&feed, &row["properties"]["params"]);
        }
    }
    assert_eq!(count, 3);
}

#[test]
fn a_paired_phone_can_choose_a_folder_on_the_computer() {
    use mixdog_app_protocol::common::Origin;
    for (method, params) in [("projectFs/places", json!({})), ("projectFs/look", json!({})), ("projectFs/look", json!({"path":"/work"}))] {
        let row = CLIENT_METHODS.iter().find(|row| row.method == method).unwrap();
        assert_eq!(row.origins, [Origin::Local, Origin::Ssh, Origin::Relay]);
        let request = ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: method.into(),
            params: Some(params),
            trace: None,
            lone_surrogates: Vec::new(),
        })
        .unwrap();
        assert!(request.op().is_none());
    }
}

#[test]
fn a_person_controls_hooks_from_any_client_and_forgetting_requires_explicit_null() {
    use mixdog_app_protocol::common::Origin;
    let request = |method: &str, params: Value| {
        ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: method.into(),
            params: Some(params),
            trace: None,
            lone_surrogates: Vec::new(),
        })
    };
    for (method, params) in [
        ("hooks/list", json!({})),
        ("hooks/folder", json!({"threadId":"sess_a"})),
        ("hooks/setSwitch", json!({"opId":"op", "name":"missing", "on":true})),
        ("hooks/setAll", json!({"opId":"op", "on":false})),
        ("hooks/answerFolder", json!({"opId":"op", "path":"/work", "run":null})),
        ("hooks/markSeen", json!({"opId":"op", "path":"/work"})),
    ] {
        let row = CLIENT_METHODS.iter().find(|row| row.method == method).unwrap();
        assert_eq!(row.origins, [Origin::Local, Origin::Ssh, Origin::Relay]);
        assert_eq!(request(method, params.clone()).unwrap().op().is_some(), params.get("opId").is_some());
    }
    assert!(request("hooks/answerFolder", json!({"opId":"op", "path":"/work"})).is_err());
}

#[test]
fn output_style_text_is_available_to_every_instruction_client() {
    use mixdog_app_protocol::common::Origin;
    let save = json!({"opId":"op", "input":{"body":"Write briefly.", "expectedRevision":"r1"}});
    for (method, params) in [("instructions/getOutputStyle", json!({})), ("instructions/saveOutputStyle", save)] {
        let row = CLIENT_METHODS.iter().find(|row| row.method == method).unwrap();
        assert_eq!(row.origins, [Origin::Local, Origin::Ssh, Origin::Relay]);
        let request = ClientRequest::from_jsonrpc(JsonRpcRequest {
            id: RequestId::Integer(1),
            method: method.into(),
            params: Some(params.clone()),
            trace: None,
            lone_surrogates: Vec::new(),
        })
        .unwrap();
        assert_eq!(request.op().is_some(), params.get("opId").is_some());
    }
}

#[test]
fn a_paired_phone_can_allow_rules_and_make_a_folder_with_an_op_id() {
    use mixdog_app_protocol::common::{OpDomain, OpScope, Origin};
    for (method, mut params, scope) in [
        ("commandRules/allow", json!({"rules":["git status"]}), OpScope::Domain(OpDomain::Config)),
        ("projectFs/makeFolder", json!({"parent":"/work", "name":"new"}), OpScope::Domain(OpDomain::ProjectFs)),
    ] {
        let decode = |params| {
            ClientRequest::from_jsonrpc(JsonRpcRequest {
                id: RequestId::Integer(1),
                method: method.into(),
                params: Some(params),
                trace: None,
                lone_surrogates: Vec::new(),
            })
        };
        assert!(decode(params.clone()).is_err());
        params["opId"] = json!("make");
        let request = decode(params).unwrap();
        assert_eq!(request.spec().origins, [Origin::Local, Origin::Ssh, Origin::Relay]);
        assert_eq!(request.op().unwrap().0, scope);
    }
}

#[test]
fn standing_memory_uses_explicit_pools_and_only_writes_take_an_operation() {
    use mixdog_app_protocol::common::Origin;
    let request = |method: &str, params: Option<Value>| {
        let row = CLIENT_METHODS.iter().find(|row| row.method == method).unwrap();
        assert_eq!(row.origins, [Origin::Local, Origin::Ssh, Origin::Relay]);
        ClientRequest::from_jsonrpc(JsonRpcRequest { id: RequestId::Integer(1), method: method.into(), params, trace: None, lone_surrogates: Vec::new() })
    };
    assert!(request("memory/readEntries", None).unwrap().op().is_none());
    assert!(request("memory/readEntries", Some(json!({}))).is_ok());
    assert!(request("memory/readEntries", Some(json!({"agentId":"a"}))).is_err());
    let change = |body| request("memory/changeEntry", Some(json!({"opId":"op","change":body})));
    assert!(change(json!({"type":"add","project":null,"text":"one"})).unwrap().op().is_some());
    assert!(change(json!({"type":"add","text":"one"})).is_err());
    assert!(change(json!({"type":"delete","project":null,"revision":"a","id":1,"agentId":"a"})).is_err());
    assert!(change(json!({"type":"edit","project":"a","revision":"b","id":1,"to":{"project":null}})).is_ok());
    assert!(change(json!({"type":"edit","project":"a","revision":"b","id":1,"to":{}})).is_err());
}
