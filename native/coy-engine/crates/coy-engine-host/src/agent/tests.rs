//! Drive the host over its real wire. Nothing here needs a browser.
use super::*;
use crate::keys;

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
    desk.input(Scroll { x: 2., y: 3., dx: 0., dy: 5. });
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

#[test]
fn missing_agent_names_never_reopen_as_personal_pages() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = open(&mut core);
    ask(&mut core, &page, "pages/close", json!({}));
    assert_eq!(core.ask(ATTACH, json!({"pageId":page,"url":HERE}))["error"]["code"], -32011);
    assert!(page.as_str().unwrap().starts_with("agent-"));
    assert!(!core.attach(json!({"url":HERE}))["pageId"].as_str().unwrap().starts_with("agent-"));
}

#[test]
fn agents_have_their_own_page_limit() {
    let (_host, mut core) = stand_in(Limits { pages: 1, frame: (32, 32), ..LIMITS });
    for _ in 0..24 {
        open(&mut core);
    }
    assert_eq!(core.ask(ATTACH, json!({"agent":true,"url":HERE}))["error"]["code"], -32603);
    core.attach(json!({"url":HERE}));
    assert_eq!(core.ask(ATTACH, json!({"url":HERE}))["error"]["code"], -32603);
}

fn reply(core: &mut FakeCore) -> Value {
    loop {
        let frame = core.read();
        if !frame["id"].is_null() {
            return frame;
        }
    }
}

#[test]
fn reads_run_while_quiet_counts_and_writes_wait_in_order_with_their_own_time() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = open(&mut core);
    for (id, method, mut params) in [
        (1, "page/domQuiet", json!({"quietMs":1000,"timeoutMs":300})),
        (2, "page/read", json!({"kind":"text"})),
        (3, "page/eval", json!({"expression":"first","timeoutMs":150})),
        (4, "page/eval", json!({"expression":"second"})),
    ] {
        params["pageId"] = page.clone();
        core.write(json!({"id":id,"method":format!("host/browser/{method}"),"params":params}));
    }
    let read = reply(&mut core);
    assert_eq!(read["id"], 2);
    assert_eq!(read["result"]["payload"]["text"], "a page", "{read}");
    assert_eq!(reply(&mut core)["result"]["quiet"], false);
    for text in ["first", "second"] {
        assert_eq!(reply(&mut core)["result"]["value"]["text"], text);
    }
}

#[test]
fn the_seventeenth_waiter_is_refused() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = open(&mut core);
    core.write(json!({"id":0,"method":"host/browser/page/eval","params":{"pageId":page,"expression":"never"}}));
    ask(&mut core, &page, "page/sync", json!({}));
    for id in 1..=17 {
        core.write(json!({"id":id,"method":"host/browser/revision","params":{"pageId":page}}));
    }
    let refused = reply(&mut core);
    assert_eq!(refused["id"], 17);
    assert_eq!(refused["error"]["code"], -32000);
}

#[test]
fn resolved_drops_a_waiter_and_releases_a_running_batch() {
    use InputEvent::*;
    let (tx, rx) = mpsc::channel();
    let (_host, mut core) = host(LIMITS, move |_| {
        let mut engine = StandIn::default();
        engine.input = Some(tx);
        engine
    });
    let page = open(&mut core);
    let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
    let steps = json!([{"op":"pointer","kind":"down","x":5,"y":8,"button":"left"},{"op":"type","text":"ab","delayMs":500}]);
    let params = json!({"pageId":page,"expect":{"documentId":facts["documentId"]},"steps":steps});
    core.write(json!({"id":1,"method":"host/browser/input/batch","params":params}));
    core.write(json!({"id":2,"method":"host/browser/input/batch","params":params}));
    assert!(matches!(rx.recv_timeout(SOON), Ok(PointerDown { .. })));
    assert!(matches!(rx.recv_timeout(SOON), Ok(KeyDown { .. })));
    for id in [2, 1] {
        core.write(json!({"method":"serverRequest/resolved","params":{"threadId":"","requestId":id,"resolution":{"kind":"cancelled","at":1}}}));
    }
    assert!(matches!(rx.recv_timeout(SOON), Ok(KeyUp { .. })));
    assert!(matches!(rx.recv_timeout(Duration::from_secs(2)), Ok(PointerUp { button: 0, .. })));
    core.write(json!({"id":3,"method":"host/browser/revision","params":{"pageId":page}}));
    assert_eq!(reply(&mut core)["id"], 3);
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_desktop_can_watch_without_taking_the_dialog() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = open(&mut core);
    let mut desk = Desktop::at(&core.attach(json!({"pageId":page,"url":HERE})));
    desk.arrives(HERE);
    let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
    let params = json!({"pageId":page,"accept":true,"expect":{"documentId":facts["documentId"]}});
    let dialog = || json!({"pageId":page,"expression":"dialog"});
    assert_eq!(core.ask("host/browser/page/eval", dialog())["error"]["code"], -32014);
    let id = desk.hears(|m| if let ToDesktop::Dialog(d) = m { Some(d.id) } else { None });
    desk.input(InputEvent::PointerMove { x: 1., y: 1. });
    assert_eq!(ask(&mut core, &page, "page/dialog/answer", params.clone())["answered"], true);
    desk.hears(|m| matches!(m,ToDesktop::DialogGone{id:gone} if *gone == id).then_some(()));
    assert_eq!(core.ask("host/browser/page/eval", dialog())["error"]["code"], -32014);
    let id = desk.hears(|m| if let ToDesktop::Dialog(d) = m { Some(d.id) } else { None });
    desk.input(InputEvent::dialog_edit(id));
    let end = Instant::now() + SOON;
    while ask(&mut core, &page, "page/sync", json!({}))["facts"]["actor"] != "person" {
        assert!(Instant::now() < end);
    }
    assert_eq!(core.ask("host/browser/page/dialog/answer", params)["error"]["code"], -32015);
}

#[test]
fn a_popup_offered_to_the_person_is_also_reported_to_the_agent() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = open(&mut core);
    let desk = Desktop::at(&core.attach(json!({"pageId":page,"url":HERE})));
    desk.arrives(HERE);
    let result = ask(&mut core, &page, "page/eval", json!({"expression":"popup"}));
    let item = &result["facts"]["refusedRequests"][0];
    assert_eq!(item["url"], HERE);
    assert!(item["reason"].as_str().unwrap().contains("offer"));
}

#[test]
fn hidden_desktop_does_not_stop_paint_or_animation() {
    let (_host, mut core) = stand_in(LIMITS);
    let page = open(&mut core);
    let mut desk = Desktop::at(&core.attach(json!({"pageId":page,"url":HERE})));
    desk.arrives(HERE);
    let picture = json!({"format":"png","timeoutMs":1500});
    let first = ask(&mut core, &page, "screenshot", picture.clone());
    desk.say(ToEngine::Visible { on: false });
    desk.input(InputEvent::Resize { width: 550, height: 330, scale_milli: 1000 });
    let end = Instant::now() + SOON;
    while ask(&mut core, &page, "page/sync", json!({}))["facts"]["visible"] == true {
        assert!(Instant::now() < end);
    }
    let next = ask(&mut core, &page, "screenshot", picture);
    assert_eq!(next["width"], 550);
    assert_ne!(first["data"], next["data"]);
    assert_eq!(ask(&mut core, &page, "page/eval", json!({"expression":"1","checkUnchanged":true,"timeoutMs":1000}))["unchanged"], true);
    assert_eq!(ask(&mut core, &page, "page/renderCheckpoint", json!({"timeoutMs":1000}))["reached"], true);
}

#[test]
fn picture_covers_both_positions_and_refuses_missing_masks() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let (_host, mut core) = stand_in(LIMITS);
    let page = core.attach(json!({"agent":true,"url":"http://localhost/moving"}))["pageId"].clone();
    let picture = ask(&mut core, &page, "screenshot", json!({"format":"png","clip":{"x":9,"y":9,"width":22,"height":10}}));
    assert_eq!(picture["covered"], json!({"fields":1,"frames":1}));
    let outside = ask(&mut core, &page, "screenshot", json!({"format":"png","clip":{"x":100,"y":90,"width":22,"height":10}}));
    assert!(outside.get("covered").is_none());
    let bytes = STANDARD.decode(picture["data"].as_str().unwrap()).unwrap();
    let image = image::load_from_memory(&bytes).unwrap().to_rgb8();
    for x in [1, 4, 11, 14, 18] {
        assert_eq!(image.get_pixel(x, 2).0, [0; 3]);
    }
    assert_ne!(image.get_pixel(7, 2).0, [0; 3]);
    let page = core.attach(json!({"agent":true,"url":"http://localhost/no-masks"}))["pageId"].clone();
    let result = core.ask("host/browser/screenshot", json!({"pageId":page,"format":"png"}));
    assert_eq!(result["error"]["code"], -32000);
}

#[test]
fn another_batch_waits_for_the_keyboard_but_not_past_its_limit() {
    use InputEvent::*;
    let (_host, mut core, rx) = recording();
    let a = open(&mut core);
    let b = open(&mut core);
    let facts = ask(&mut core, &a, "page/sync", json!({}))["facts"].clone();
    let doc = ask(&mut core, &b, "page/sync", json!({}))["facts"]["documentId"].clone();
    hold_button(&mut core, &facts, &rx);
    let params = json!({"steps":[{"op":"type","text":"x"}],"expect":{"documentId":doc},"timeoutMs":100});
    let answer = ask(&mut core, &b, "input/batch", params);
    assert_eq!(answer["outcome"], "cancelled");
    assert_eq!(answer["timing"]["keyEvents"], 0);
    assert!(matches!(rx.try_recv(), Ok(KeyUp { key,.. }) if key == "a"));
    assert!(rx.try_recv().is_err());
}

#[test]
fn a_batch_behind_another_one_ends_at_its_own_limit() {
    let (_host, mut core, rx) = recording();
    let a = open(&mut core);
    let b = open(&mut core);
    let facts = ask(&mut core, &a, "page/sync", json!({}))["facts"].clone();
    let doc = ask(&mut core, &b, "page/sync", json!({}))["facts"]["documentId"].clone();
    hold_button(&mut core, &facts, &rx);
    let begun = Instant::now();
    for (id, limit) in [("long", 9000), ("short", 100)] {
        let params = json!({"pageId":b,"steps":[{"op":"type","text":"x"}],"expect":{"documentId":doc},"timeoutMs":limit});
        core.write(json!({"id":id,"method":"host/browser/input/batch","params":params}));
    }
    let answer = reply(&mut core);
    assert_eq!((&answer["id"], &answer["result"]["outcome"]), (&json!("short"), &json!("cancelled")));
    assert!(begun.elapsed() < Duration::from_secs(1), "{:?}", begun.elapsed());
}

#[test]
fn a_batch_ends_in_its_time_and_leaves_nothing_pressed() {
    let (_host, mut core, rx) = recording();
    let page = core.attach(json!({"agent":true,"url":"http://127.0.0.1:1/stuck"}))["pageId"].clone();
    let doc = ask(&mut core, &page, "page/sync", json!({}))["facts"]["documentId"].clone();
    let begun = Instant::now();
    let params = json!({"steps":[{"op":"pointer","kind":"down","x":10,"y":12}],"expect":{"documentId":doc},"timeoutMs":200});
    assert_eq!(ask(&mut core, &page, "input/batch", params)["outcome"], "completed");
    assert!(begun.elapsed() < Duration::from_millis(900), "{:?}", begun.elapsed());
    let events: Vec<_> = rx.try_iter().collect();
    assert!(matches!(events[..], [InputEvent::PointerDown { .. }, InputEvent::PointerUp { .. }]), "{events:?}");
}

#[test]
fn a_batch_waits_through_composition_elsewhere_and_a_second_afterwards() {
    use InputEvent::*;
    let (_host, mut core, rx) = recording();
    let page = open(&mut core);
    let mut desk = Desktop::at(&core.attach(json!({"url":HERE})));
    desk.arrives(HERE);
    let doc = ask(&mut core, &page, "page/sync", json!({}))["facts"]["documentId"].clone();
    desk.input(ImeUpdate { text: "하".into(), selection: None });
    assert!(matches!(rx.recv_timeout(SOON), Ok(ImeUpdate { .. })));
    let params = json!({"pageId":page,"steps":[{"op":"type","text":"x"}],"expect":{"documentId":doc}});
    core.write(json!({"id":1,"method":"host/browser/input/batch","params":params}));
    assert!(rx.recv_timeout(Duration::from_millis(1100)).is_err());
    let start = Instant::now();
    desk.input(ImeCommit { text: "한".into() });
    assert!(matches!(rx.recv_timeout(SOON), Ok(ImeCommit { .. })));
    assert!(matches!(rx.recv_timeout(SOON), Ok(KeyDown { key,.. }) if key == "x"));
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert_eq!(reply(&mut core)["result"]["outcome"], "completed");
}

/// What the steps of one batch send to the page.
fn sent(steps: Value) -> Result<Vec<InputEvent>, String> {
    let (_host, mut core, rx) = recording();
    let page = open(&mut core);
    let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
    let answer = core.ask("host/browser/input/batch", json!({"pageId":page,"steps":steps,"expect":{"documentId":facts["documentId"]}}));
    if let Some(why) = answer["error"]["message"].as_str() {
        assert!(rx.try_recv().is_err(), "a refused key has reached the page");
        return Err(why.into());
    }
    assert_eq!(answer["result"]["outcome"], "completed");
    Ok(rx.try_iter().collect())
}

#[test]
fn a_model_presses_keys_together() {
    use InputEvent::*;
    let key = |key: &str, text: Option<&str>, modifiers| {
        vec![KeyDown { key: key.into(), text: text.map(Into::into), modifiers }, KeyUp { key: key.into(), modifiers: 0 }]
    };
    let (control, shift) = (keys::CONTROL, keys::SHIFT);
    for (raw, expected) in [
        ("Control+a", key("a", None, control)),
        ("Control+A", key("a", None, control)),
        ("A", key("A", Some("A"), 0)),
        ("Ctrl + Shift + p", key("P", None, control | shift)),
        ("Shift+Tab", key("Tab", None, shift)),
        ("Control+Enter", key("Enter", None, control)),
        ("return", key("Enter", None, 0)),
        ("Shift+a", key("A", Some("A"), shift)),
        ("F5", key("F5", None, 0)),
        ("space", key(" ", Some(" "), 0)),
        (" ", key(" ", Some(" "), 0)),
        ("+", key("+", Some("+"), 0)),
        ("Control++", key("+", None, control)),
        ("Escape", key("Escape", None, 0)),
        ("한", key("한", Some("한"), 0)),
    ] {
        assert_eq!(sent(json!([{"op":"press","key":raw}])).as_ref(), Ok(&expected), "{raw}");
    }
    // The core asks the person before Enter. No other name may lead to it.
    for raw in [
        "",
        "+Enter+",
        "Enter+",
        "Enter\u{85}",
        "Control+Enter\u{85}",
        "\u{85}Space",
        "\n",
        "\r",
        "\u{3}",
        "Hyper+a",
        "Control",
        "Entr",
        "Control+Entr",
        "BrowserBack",
    ] {
        let why = sent(json!([{"op":"press","key":raw}])).expect_err(raw);
        assert!(why.contains("unsupported key") && why.contains("ArrowUp"), "{raw}: {why}");
    }
    for raw in ["Control+v", "Meta+C", "Shift+Insert", "Shift+Delete"] {
        assert_eq!(sent(json!([{"op":"press","key":raw}])), Err("clipboard commands are not available".into()), "{raw}");
    }
}

#[test]
fn the_runner_selects_all_with_the_shortcut_key_of_the_computer() {
    let steps = json!([{"op":"press","key":"a","modifiers":["ControlOrMeta"]},{"op":"press","key":"Backspace","modifiers":[]}]);
    let held = if cfg!(target_os = "macos") { keys::META } else { keys::CONTROL };
    assert_eq!(sent(steps).unwrap()[0], InputEvent::KeyDown { key: "a".into(), text: None, modifiers: held });
}

#[test]
fn a_batch_ends_once_the_page_has_handled_it() {
    let (_host, mut core) = stand_in(LIMITS);
    for (path, least, most) in [("slow", 150, 900), ("stuck", 1000, 3000), ("quick", 0, 900)] {
        let page = core.attach(json!({"agent":true,"url":format!("http://localhost/{path}")}))["pageId"].clone();
        let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
        let begun = Instant::now();
        let steps = json!([{"op":"pointer","kind":"click","x":9,"y":8}]);
        let result = ask(&mut core, &page, "input/batch", json!({"steps":steps,"expect":{"documentId":facts["documentId"]}}));
        let took = begun.elapsed().as_millis();
        assert_eq!(result["outcome"], "completed", "{path}");
        assert!((least..most).contains(&took), "{path}: {took} ms");
    }
}

#[test]
fn an_element_has_a_place_once_it_stands_still() {
    let (_host, mut core) = stand_in(LIMITS);
    for (path, expected) in [("moving", json!({"error":"moving"})), ("still", json!({"x":5,"y":8}))] {
        let page = core.attach(json!({"agent":true,"url":format!("http://localhost/{path}")}))["pageId"].clone();
        ask(&mut core, &page, "snapshot", json!({"mode":"full"}));
        let probe = ask(&mut core, &page, "ref/call", json!({"snapshotId":"s1","ref":"s1-e1","asset":"ref-point-probe","assetArgs":[]}));
        assert_eq!(probe["value"], expected, "{path}");
    }
}

#[test]
fn who_only_looks_waits_for_the_document_that_is_arriving() {
    let (_host, mut core) = stand_in(LIMITS);
    let arriving = "http://localhost/arriving";
    let page = open(&mut core);
    let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
    ask(&mut core, &page, "page/navigate", json!({"kind":"url","url":arriving,"wait":true,"expect":{"documentId":facts["documentId"]}}));
    let mut fresh = |method: &str, params: Value| {
        let page = core.attach(json!({"agent":true,"url":arriving}))["pageId"].clone();
        ask(&mut core, &page, method, params)
    };
    assert_eq!(fresh("page/renderCheckpoint", json!({"timeoutMs":3000}))["reached"], true);
    assert_eq!(fresh("page/read", json!({"kind":"text"}))["payload"]["text"], "a page");
    assert_eq!(fresh("snapshot", json!({"mode":"full"}))["snapshotId"], "s1");
    assert_eq!(fresh("revision", json!({}))["revision"], 1);
}

#[test]
fn a_long_text_is_typed_well_within_the_time_of_a_request() {
    let text = "The quick brown fox. ".repeat(120);
    let begun = Instant::now();
    let events = sent(json!([{"op":"type","text":text}])).unwrap();
    let typed: String = events.iter().filter_map(|event| if let InputEvent::KeyDown { text, .. } = event { text.as_deref() } else { None }).collect();
    assert_eq!(typed, text);
    assert_eq!(events.len(), 2 * text.len());
    assert!(begun.elapsed() < Duration::from_secs(5), "{:?}", begun.elapsed());
}

#[test]
fn what_a_page_has_yet_to_handle_stays_one_burst() {
    let (tx, rx) = mpsc::channel();
    let (_host, mut core) = host(LIMITS, move |_| {
        let mut engine = StandIn::default();
        engine.input = Some(tx.clone());
        engine
    });
    let mut typed = |path: &str, length: usize| {
        let page = core.attach(json!({"agent":true,"url":format!("http://127.0.0.1:1{path}")}))["pageId"].clone();
        let facts = ask(&mut core, &page, "page/sync", json!({}))["facts"].clone();
        let steps = json!([{"op":"type","text":"a".repeat(length)}]);
        let expect = json!({"documentId":facts["documentId"]});
        let result = ask(&mut core, &page, "input/batch", json!({"steps":steps,"expect":expect,"timeoutMs":2500}));
        (result["outcome"].clone(), rx.try_iter().filter(|event| matches!(event, InputEvent::KeyDown { .. })).count())
    };
    assert_eq!(typed("/slow", 100), (json!("completed"), 100));
    assert_eq!(typed("/stuck", 100), (json!("cancelled"), 32));
}
