//! Drive the host over its real wire. Nothing here needs a browser.
use super::*;

fn open(core: &mut FakeCore) -> Value {
    let page = core.attach(json!({"url":HERE,"agent":true}));
    assert_eq!(page["address"], "");
    assert_eq!(page["token"], "");
    page["pageId"].clone()
}

#[track_caller]
fn ask(core: &mut FakeCore, page: &Value, method: &str, mut params: Value) -> Value {
    params["pageId"] = page.clone();
    let answer = core.ask(&format!("host/browser/{method}"), params);
    assert!(answer["error"].is_null(), "{method}: {answer}");
    let result = &answer["result"];
    if method != "pages/close" {
        assert_eq!(result["facts"]["pageId"], *page);
    }
    result.clone()
}

#[test]
fn reads_refs_waits_navigation_and_pictures_without_a_desktop() {
    let (_host, mut core) = stand_in(Limits { alone: Duration::from_millis(1), ..LIMITS });
    let page = open(&mut core);
    let mut call = |method, params| ask(&mut core, &page, method, params);
    let facts = call("page/sync", json!({}))["facts"].clone();
    let expect = json!({"documentId":facts["documentId"]});
    assert_eq!(facts["visible"], true);
    let snapshot = call("snapshot", json!({"mode":"full"}));
    assert_eq!(snapshot["documentId"], facts["documentId"]);
    assert_eq!(snapshot["payload"]["elements"][0]["ref"], "s1-e1");
    assert_eq!(call("revision", json!({}))["revision"], 1);
    let minted = call("ref/mint", json!({"snapshotId":"s1","selector":"button","limit":1}));
    assert_eq!(minted["matches"][0]["ref"], "s1-e1");
    let acted = call("ref/call", json!({"snapshotId":"s1","ref":"s1-e1","asset":"fill-ref","assetArgs":["ok"],"expect":expect}));
    assert_eq!(acted["value"], json!({"do":"call","name":"fill-ref","args":["ok"],"frame":null,"ref":"e1","snapshotId":"s1"}));
    assert_eq!(call("page/eval", json!({"asset":"page-geometry","expression":"unused"}))["value"]["do"], "run");
    assert_eq!(call("page/eval", json!({"expression":"1"}))["value"]["text"], "1");
    assert_eq!(call("page/eval", json!({"expression":"later"}))["value"], "at last");
    assert_eq!(call("page/eval", json!({"expression":"later","checkUnchanged":true}))["value"], "at last");
    assert_eq!(call("page/read", json!({"kind":"text"}))["payload"]["text"], "a page");
    assert_eq!(call("page/domQuiet", json!({"quietMs":20,"timeoutMs":2000}))["quiet"], true);
    assert_eq!(call("page/renderCheckpoint", json!({"timeoutMs":2000}))["reached"], true);
    assert_eq!(call("page/domQuiet", json!({"quietMs":1000,"timeoutMs":45}))["quiet"], false);
    assert_eq!(call("page/eval", json!({"expression":"1","checkUnchanged":true}))["unchanged"], true);
    let image = call("screenshot", json!({"format":"jpeg","clip":{"x":10,"y":10,"width":50,"height":30}}));
    assert_eq!(image["mimeType"], "image/jpeg");
    assert_eq!((image["width"].as_u64(), image["height"].as_u64()), (Some(50), Some(30)));
    let refused = call("page/navigate", json!({"kind":"url","url":"https://example.com","expect":expect}));
    assert!(refused["refused"]["reason"].is_string());
    let moved = call("page/navigate", json!({"kind":"url","url":"http://localhost/b","wait":true,"expect":expect}));
    assert_ne!(moved["facts"]["documentId"], facts["documentId"]);
    assert_ne!(moved["facts"]["loadId"], facts["loadId"]);
    assert_eq!(moved["facts"]["loading"], false);
    call("page/stop", json!({}));
    let error = core.ask("host/browser/input/batch", json!({"pageId":page,"steps":[],"expect":expect}));
    assert_eq!(error["error"]["code"], -32010);
    assert_eq!(error["error"]["data"]["reason"], "document");
    assert_eq!(error["error"]["data"]["facts"]["url"], "http://localhost/b");
    let stale = core.ask("host/browser/ref/call", json!({"pageId":page,"snapshotId":"s1","ref":"s1-e1","asset":"connected"}));
    assert_eq!(stale["error"]["code"], -32013);
    assert_eq!(ask(&mut core, &page, "pages/close", json!({"reason":"agent"}))["closed"], true);
}

#[test]
fn an_unanswered_script_does_not_hold_another_page_and_close_finishes_it() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = open(&mut core);
    let other = open(&mut core);
    for expression in ["never", "error"] {
        let error = core.ask("host/browser/page/eval", json!({"pageId":page,"expression":expression,"timeoutMs":50}));
        assert_eq!(error["error"]["code"], -32000);
    }
    core.write(json!({"id":"wait","method":"host/browser/page/eval","params":{"pageId":page,"expression":"never"}}));
    ask(&mut core, &other, "revision", json!({}));
    core.write(json!({"id":"close","method":"host/browser/pages/close","params":{"pageId":page}}));
    loop {
        let message = core.read();
        if message["id"].is_null() {
            continue;
        }
        assert_eq!(message["id"], "wait");
        assert_eq!(message["error"]["code"], -32011);
        break;
    }
    assert_eq!(core.read()["result"]["closed"], true);
}

#[test]
fn dialogs_wait_and_popups_without_a_desktop_are_refused() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = open(&mut core);
    ask(&mut core, &page, "page/eval", json!({"expression":"popup"}));
    let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
    assert_eq!(facts["openedPopups"], json!([]));
    assert_eq!(facts["refusedRequests"][0]["url"], HERE);
    let reply = core.ask("host/browser/page/eval", json!({"pageId":page,"expression":"dialog"}));
    assert_eq!(reply["error"]["code"], -32014);
    let dialog = &reply["error"]["data"]["dialog"];
    assert_eq!(dialog["message"], "sure?");
    let params = json!({"accept":false,"expect":{"documentId":facts["documentId"]}});
    let answer = ask(&mut core, &page, "page/dialog/answer", params.clone());
    assert_eq!(answer["answered"], true);
    assert!(answer["facts"]["pendingDialog"].is_null());
    assert_eq!(ask(&mut core, &page, "page/dialog/answer", params)["answered"], false);
}

#[test]
fn input_in_order_and_a_real_desktop_interrupts_an_ongoing_batch() {
    use InputEvent::*;
    let (tx, rx) = mpsc::channel();
    let (_host, mut core) = host(Limits { alone: Duration::from_millis(10), ..LIMITS }, move |_| {
        let mut engine = StandIn::default();
        engine.input = Some(tx);
        engine
    });
    let page = open(&mut core);
    let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
    let expect = json!({"documentId":facts["documentId"]});
    let steps = json!([{"op":"press","key":"left"},{"op":"type","text":"Z"},{"op":"insertText","text":"한"},{"op":"pointer","kind":"click","x":9,"y":8}]);
    let result = ask(&mut core, &page, "input/batch", json!({"steps":steps,"expect":expect}));
    assert_eq!(result["outcome"], "completed");
    assert_eq!(result["completedSteps"], 4);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        vec![
            KeyDown { key: "ArrowLeft".into(), text: None, modifiers: 0 },
            KeyUp { key: "ArrowLeft".into(), modifiers: 0 },
            KeyDown { key: "Z".into(), text: Some("Z".into()), modifiers: 0 },
            KeyUp { key: "Z".into(), modifiers: 0 },
            ImeCommit { text: "한".into() },
            PointerMove { x: 9., y: 8. },
            PointerDown { x: 9., y: 8., button: 0, clicks: 1 },
            PointerUp { x: 9., y: 8., button: 0 }
        ]
    );
    let mut desk = Desktop::at(&core.attach(json!({"pageId":page,"url":"http://localhost/not-used"})));
    desk.arrives(HERE);
    let steps = json!([{"op":"type","text":"abcdef","delayMs":500}]);
    core.write(json!({"id":"type","method":"host/browser/input/batch","params":{"pageId":page,"steps":steps,"expect":expect}}));
    assert!(matches!(rx.recv_timeout(SOON), Ok(KeyDown { .. })));
    desk.input(PointerMove { x: 2., y: 3. });
    let mut held = false;
    loop {
        let frame = core.read();
        if frame["method"] == "host/browser/userInput" {
            held = frame["params"]["held"] == true;
        }
        if frame["id"] == "type" {
            assert!(held);
            assert_eq!(frame["result"]["outcome"], "userInput");
            break;
        }
    }
    desk.say(ToEngine::Close);
    drop(desk);
    thread::sleep(Duration::from_millis(50));
    let image = ask(&mut core, &page, "screenshot", json!({"format":"png"}));
    assert_eq!(image["width"], 640);
    assert_eq!(image["height"], 400);
    let again = ask(&mut core, &page, "screenshot", json!({"format":"png"}));
    assert_eq!(again["width"], 640);
}

#[test]
fn the_agents_web_profiles_are_not_personal_profiles_or_local_pages() {
    for kind in ["agent", "agentGecko"] {
        let (_host, mut core) = host_kind(Shows::Web, Some(kind), LIMITS, |_| StandIn::new(Shows::Web));
        let web = "https://example.com/";
        for url in [HERE, "http://192.168.1.1/", "file:///private"] {
            let error = core.ask(ATTACH, json!({"engine":kind,"url":url,"agent":true}));
            assert_eq!(error["error"]["code"], -32602);
        }
        let page = core.attach(json!({"engine":kind,"url":web,"agent":true}))["pageId"].clone();
        let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
        let refused = ask(&mut core, &page, "page/navigate", json!({"kind":"url","url":HERE,"expect":{"documentId":facts["documentId"]}}));
        assert!(refused["refused"].is_object());
        assert_eq!(refused["facts"]["url"], web);
        assert_eq!(core.ask(ATTACH, json!({"engine":kind,"url":web}))["error"]["code"], -32011);
        assert_eq!(core.ask(ATTACH, json!({"engine":kind,"url":web,"agent":true,"pageId":page}))["error"]["code"], -32011);
    }
    let (_host, mut core) = host_that(Shows::Web, LIMITS, |_| StandIn::new(Shows::Web));
    assert_eq!(core.ask(ATTACH, json!({"engine":"web","url":"https://example.com/","agent":true}))["error"]["code"], -32011);
}
