//! The connection of the browser engine (ADR 0029), from the side of a page that has taken the engine over: what it may ask, whom it may
//! answer and what it hears.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use bytes::Bytes;
use mixdog_app_protocol::CLIENT_METHODS;
use mixdog_app_protocol::CLIENT_NOTIFICATIONS;
use mixdog_app_protocol::notifications::SERVER_NOTIFICATIONS;
use mixdog_app_protocol::server_requests::SERVER_REQUESTS;
use mixdog_core_api::ConnectionNotifier;
use mixdog_core_api::CoreError;
use mixdog_core_api::CoreRequest;
use mixdog_core_api::CoreState;
use mixdog_core_api::Feed;
use mixdog_core_api::HostCapability;
use mixdog_core_api::HostChannel;
use mixdog_core_api::Reply;
use mixdog_core_api::ServerRequestSink;
use mixdog_core_api::ids::ConnectionId;
use mixdog_core_api::ids::HostId;
use mixdog_core_api::ids::Method;
use mixdog_core_api::ids::ServerRequestId;
use mixdog_core_api::ids::ThreadId;
use mixdog_core_api::mock::ControlCall;
use mixdog_core_api::mock::MockConnection;
use mixdog_core_api::mock::MockLimits;
use mixdog_core_api::mock::event;
use mixdog_core_api::server_request::PendingServerRequest;
use mixdog_protocol::ConnectionKind;
use mixdog_protocol::Origin;
use serde_json::Value;
use serde_json::json;

use super::Client;
use super::Rig;
use super::VERSION;
use super::reason;
use super::samples::Samples;
use super::settle;
use crate::Inbound;

const ATTACH: &str = "host/browser/surface/attach";
const PAGES: &str = "host/browser/pages";
/// The engine of these tests, by the name the core gave it.
const HOST: &str = "engine-1";

/// What `coy-engine` sends (`coy-engine-host/src/core.rs`).
fn greeting() -> Value {
    json!({
        "clientInfo": { "name": "coy-engine", "version": VERSION, "kind": "cli" },
        "capabilities": { "host": { "browserEngine": { "version": 1, "features": [] } } },
    })
}

fn claim(host: &str) -> Value {
    json!({ "hostId": host, "serves": [ATTACH] })
}

impl Rig {
    /// A connection that came in with the token made for the engine host `host`.
    pub(super) fn engine_connects(&self, id: u64, host: &str) -> Client {
        let wire = Arc::new(MockConnection::new(ConnectionId(id), MockLimits::default()));
        self.origins.lock().unwrap().insert(ConnectionId(id), Origin::Local);
        let handle = self.server.open_engine(ConnectionId(id), wire.clone(), HostId::from(host));
        Client { handle, wire }
    }

    /// An engine that is ready to show pages.
    pub(super) fn engine(&self, id: u64, host: &str) -> Client {
        let engine = self.engine_connects(id, host);
        engine.request(0, "initialize", greeting());
        engine.request(1, "host/claim", claim(host));
        assert_eq!(told(&engine), [json!({ "id": 0, "result": {} }), json!({ "id": 1, "result": {} })]);
        engine
    }
}

/// Everything the connection was told since the last look.
fn told(client: &Client) -> Vec<Value> {
    client.drain().into_iter().map(|wire| wire.body).collect()
}

/// The one answer to `asked`, which has come at once: nothing of an engine waits in a lane.
fn answer(engine: &Client, method: &str, params: Value) -> Value {
    assert!(matches!(engine.request(7, method, params), Inbound::Continue), "{method} does not end the connection");
    let mut told = told(engine);
    assert_eq!(told.len(), 1, "{method}: {told:?}");
    assert_eq!(told[0]["id"], json!(7));
    told.remove(0)
}

fn denied(answer: &Value, method: &str) -> bool {
    answer["error"]["data"] == json!({ "reason": "permissionDenied", "method": method, "origin": "local" })
}

/// Counts what gets as far as the core, by any way a request can.
fn watched(rig: &Rig) -> Arc<AtomicUsize> {
    let reached = Arc::new(AtomicUsize::new(0));
    let count = reached.clone();
    let handler: mixdog_core_api::mock::Handler = Arc::new(move |_: &CoreRequest| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(Reply::Value(json!({ "reached": true })))
    });
    rig.core.mock.mock_domain().set_handler(handler.clone());
    rig.core.mock.directory().set_handler(handler.clone());
    // The name the schema's samples give a thread.
    let thread = rig.core.mock.directory().insert(ThreadId::from("x"));
    thread.set_handler(handler);
    reached
}

/// Every method there is, and so every one there will be: the table is generated. A desktop asks the same, and the core hears it.
#[tokio::test(start_paused = true)]
async fn no_method_of_the_table_is_open_to_an_engine() {
    let rig = Rig::new();
    let reached = watched(&rig);
    let samples = Samples::new();
    let new = rig.engine_connects(1, HOST);
    let greeted = rig.engine_connects(2, "engine-2");
    assert_eq!(answer(&greeted, "initialize", greeting())["result"], json!({}));
    let serving = rig.engine(3, "engine-3");
    for engine in [&new, &greeted, &serving] {
        for spec in CLIENT_METHODS {
            // `initialize` and `host/claim` too: these are not the words the engine has for them.
            let answer = answer(engine, spec.method, samples.params(spec.method));
            assert!(denied(&answer, spec.method), "{}: {answer}", spec.method);
        }
        for unknown in ["", "replay/storesSettled", "host/browser/surface/attach", PAGES, "Initialize", "initialize ", "thread/start\0"] {
            let answer = answer(engine, unknown, json!({}));
            assert_eq!(answer["error"]["data"], json!({ "reason": "methodNotFound", "method": unknown }));
        }
    }
    settle().await;
    assert_eq!((reached.load(Ordering::SeqCst), rig.core.opens(), rig.core.mock.requests_in_flight()), (0, 0, 0));

    let desktop = rig.ready(4, json!({}));
    for (index, spec) in CLIENT_METHODS.iter().enumerate() {
        let id = index as i64 + 1;
        desktop.request(id, spec.method, samples.params(spec.method));
        desktop.response(id).await;
    }
    assert!(reached.load(Ordering::SeqCst) > 400, "only {} of a desktop's requests reached the core", reached.load(Ordering::SeqCst));
}

#[tokio::test(start_paused = true)]
async fn an_engine_tells_how_many_pages_it_has_and_nothing_more() {
    let rig = Rig::new();
    let engine = rig.engine(1, HOST);
    let tell = |method: &str, params: Value| {
        assert!(matches!(engine.send(json!({ "method": method, "params": params })), Inbound::Continue), "{method}");
    };
    for spec in CLIENT_NOTIFICATIONS {
        for params in [json!({}), json!({ "requestId": "host-1", "count": -1 }), json!({ "requestId": 1, "count": 1, "tabId": "x" }), json!([1])] {
            tell(spec.method, params);
        }
    }
    tell("thread/start", json!({}));
    engine.send(json!({ "method": PAGES }));
    assert_eq!(rig.core.mock.mock_domain().notifications(), []);
    tell(PAGES, json!({ "count": 2 }));
    assert_eq!(rig.core.mock.mock_domain().notifications(), [(Method(PAGES), json!({ "count": 2 }), ConnectionId(1))]);
    assert_eq!(told(&engine), Vec::<Value>::new());
}

/// What a client declares there gives it more than any method does.
#[tokio::test(start_paused = true)]
async fn an_engine_declares_itself_and_nothing_else() {
    let rig = Rig::new();
    let with = |path: &str, value: Value| {
        let mut params = greeting();
        let (parent, key) = path.rsplit_once('/').unwrap();
        params.pointer_mut(parent).unwrap()[key] = value;
        params
    };
    let engine = rig.engine_connects(1, HOST);
    for params in [
        with("/capabilities/approvalsInbox", json!(true)),
        with("/capabilities/modelProxy", json!(true)),
        with("/capabilities/feedRanges", json!(true)),
        with("/capabilities/optOutNotificationMethods", json!([])),
        with("/capabilities/of-tomorrow", json!(true)),
        with("/capabilities/host/media", json!(true)),
        with("/capabilities/host/browser", json!(true)),
        with("/capabilities/host/files", json!(false)),
        with("/capabilities/host/browserEngine/features", json!(["x"])),
        with("/capabilities/host", json!({})),
        with("/clientInfo/kind", json!("desktop")),
        with("/clientInfo/name", json!("coy")),
        with("/clientInfo/title", json!("Pixel")),
        with("/opId", json!("x")),
        json!({ "clientInfo": greeting()["clientInfo"] }),
        json!([]),
        Value::Null,
    ] {
        let answer = answer(&engine, "initialize", params.clone());
        assert!(denied(&answer, "initialize"), "{params}: {answer}");
    }
    assert_eq!(reason(&answer(&engine, "initialize", with("/clientInfo/version", json!({ "$blobRef": "x" })))), "invalidParams");
    assert_eq!(reason(&answer(&engine, "host/claim", claim(HOST))), "notInitialized");
    // None of these counted. It is let in once, and a program of another version is not.
    assert_eq!(answer(&engine, "initialize", greeting())["result"], json!({}));
    assert_eq!(reason(&answer(&engine, "initialize", greeting())), "alreadyInitialized");
    let older = rig.engine_connects(2, "engine-2");
    assert!(matches!(older.request(0, "initialize", with("/clientInfo/version", json!("1.4.5"))), Inbound::Close(_)));

    // Nobody runs the person's models on it, and a picture it sends ends the connection, as any client's that may send none.
    assert!(!rig.outgoing.serves(HostCapability::ModelProxy));
    assert!(!engine.wire.binary_frame(Bytes::from_static(b"picture")), "the transport closes it");
    assert_eq!(rig.core.mock.media().frames(), []);
}

#[tokio::test(start_paused = true)]
async fn an_engine_claims_its_own_name_for_its_one_method() {
    let rig = Rig::new();
    let desktop = rig.ready(1, json!({ "host": { "browser": true, "systemProxy": true } }));
    desktop.request(1, "host/claim", json!({ "hostId": "coy-desktop:1" }));
    assert_eq!(desktop.response(1).await["result"], json!({}));
    let _other = rig.engine(2, "engine-0");
    let engine = rig.engine_connects(3, HOST);
    answer(&engine, "initialize", greeting());
    for params in [
        // The desktop's own name would put the desktop out of its place, and another engine's that one.
        claim("coy-desktop:1"),
        claim("engine-0"),
        claim(""),
        json!({ "hostId": HOST }),
        json!({ "hostId": HOST, "serves": null }),
        json!({ "hostId": HOST, "serves": [] }),
        json!({ "hostId": HOST, "serves": [ATTACH, ATTACH] }),
        json!({ "hostId": HOST, "serves": [ATTACH, "host/browser/command"] }),
        json!({ "hostId": HOST, "serves": ["host/systemProxy/resolve"] }),
        // Programs that the core would start.
        json!({ "hostId": HOST, "serves": [ATTACH], "resources": { "askpassHelper": "/tmp/x" } }),
        json!({ "hostId": HOST, "serves": [ATTACH], "threadId": "x" }),
        json!({ "hostId": { "$blobRef": "x" }, "serves": [ATTACH] }),
    ] {
        let answer = answer(&engine, "host/claim", params.clone());
        assert!(denied(&answer, "host/claim"), "{params}: {answer}");
        let page = rig.outgoing.attach_to_engine(&HostId::from(HOST), json!({})).await;
        assert!(page.is_err(), "{params}");
    }
    assert!(rig.outgoing.serves_capability(ConnectionId(1), HostCapability::SystemProxy) && rig.outgoing.is_host_claimant(ConnectionId(1)));
    assert_eq!(answer(&engine, "host/claim", claim(HOST))["result"], json!({}));
    assert_eq!(rig.outgoing.engine_claimed(&HostId::from(HOST)).await, ConnectionId(3));
    assert_eq!(rig.outgoing.engine_claimed(&HostId::from("engine-0")).await, ConnectionId(2));
    assert!(rig.outgoing.is_host_claimant(ConnectionId(1)) && !rig.outgoing.is_host_claimant(ConnectionId(3)));
}

/// The token of every client makes no engine: whoever has it and wants to show the desktop its pages is refused.
#[tokio::test(start_paused = true)]
async fn nobody_else_claims_to_show_pages() {
    let rig = Rig::new();
    let client = rig.ready(1, json!({ "host": { "browserEngine": { "version": 1 } } }));
    for (id, serves) in [(1, json!([ATTACH])), (2, json!([ATTACH, ATTACH]))] {
        client.request(id, "host/claim", json!({ "hostId": HOST, "serves": serves }));
        let answer = client.response(id).await;
        assert!(denied(&answer, "host/claim"), "{answer}");
    }
    // A desktop that serves the whole lane may be called what it likes: no page is asked of it.
    client.request(3, "host/claim", json!({ "hostId": HOST }));
    assert_eq!(client.response(3).await["result"], json!({}));
    assert!(rig.outgoing.attach_to_engine(&HostId::from(HOST), json!({})).await.is_err());
    assert_eq!(told(&client), Vec::<Value>::new());
}

fn pending(id: &str, method: &'static str, thread: &str) -> PendingServerRequest {
    PendingServerRequest {
        id: ServerRequestId(id.to_owned()),
        method: Method(method),
        thread: ThreadId::from(thread),
        surface: ThreadId::from(thread),
        order: 1,
        frame: Bytes::from(json!({ "id": id, "method": method, "params": { "threadId": thread } }).to_string()),
    }
}

/// Everything a request can be answered with that somebody guesses the id of.
fn answers_to(id: Value) -> [Value; 3] {
    [
        json!({ "id": id, "result": { "decision": "allow", "scope": "always" } }),
        json!({ "id": id, "result": {}, "method": null }),
        json!({ "id": id, "error": { "code": -32603, "message": "no" } }),
    ]
}

/// Approvals and questions, every kind there is. The ids are the ones that are open, so nothing is left to luck.
#[tokio::test(start_paused = true)]
async fn an_engine_decides_nothing_that_a_person_is_asked() {
    let rig = Rig::new();
    let thread = rig.core.mock.directory().insert(ThreadId::from("t1"));
    let asked: Vec<&'static str> = SERVER_REQUESTS.iter().filter(|spec| spec.requires.is_none()).map(|spec| spec.method).collect();
    assert!(asked.contains(&"item/tool/requestApproval") && asked.contains(&"item/tool/requestUserInput"), "{asked:?}");
    let person = rig.ready(1, json!({ "approvalsInbox": true }));
    // Some are open before it comes and some are asked after.
    for (n, method) in asked.iter().enumerate() {
        rig.outgoing.publish(pending(&format!("early-{n}"), method, "t1"));
    }
    let engine = rig.engine(2, HOST);
    for (n, method) in asked.iter().enumerate() {
        rig.outgoing.publish(pending(&format!("late-{n}"), method, "t1"));
    }
    let ids: Vec<String> = (0..asked.len()).flat_map(|n| [format!("early-{n}"), format!("late-{n}")]).collect();
    for id in &ids {
        for answer in answers_to(json!(id)) {
            assert!(matches!(engine.send(answer), Inbound::Continue));
        }
        for (method, params) in [
            ("thread/approval/answer", json!({ "threadId": "t1", "requestId": id, "result": { "decision": "allow" } })),
            ("thread/approval/answerNotification", json!({ "threadId": "t1", "requestId": id, "decision": "allow" })),
        ] {
            assert!(denied(&answer(&engine, method, params), method));
        }
    }
    settle().await;
    assert_eq!(thread.control_calls(), []);
    assert_eq!(told(&engine), Vec::<Value>::new());

    // All of them are still open, and the person's answers count.
    assert_eq!(told(&person).len(), ids.len());
    for id in &ids {
        person.send(json!({ "id": id, "result": { "decision": "deny" } }));
    }
    let decided = thread.control_calls();
    assert_eq!(decided.len(), ids.len());
    assert!(decided.iter().all(|call| matches!(call, ControlCall::Decide(decision) if decision.connection == ConnectionId(1))));
}

/// What the core asks of a desktop and of a computer that runs models. The numbers of these requests run on, so the next one is no secret.
#[tokio::test(start_paused = true)]
async fn an_engine_answers_for_no_other_host() {
    let rig = Rig::new();
    let desktop = rig.ready(1, json!({ "host": { "browser": true, "systemProxy": true, "files": true }, "modelProxy": true }));
    desktop.request(1, "host/claim", json!({ "hostId": "pc" }));
    assert_eq!(desktop.response(1).await["result"], json!({}));
    let engine = rig.engine(2, HOST);
    let guess = |engine: &Client| {
        for n in 0..40 {
            for id in [json!(format!("host-{n}")), json!(n)] {
                answers_to(id.clone()).into_iter().for_each(|answer| drop(engine.send(answer)));
                for method in ["model/proxy/event", "model/proxy/heartbeat", "model/proxy/events"] {
                    engine.send(json!({ "method": method, "params": { "requestId": id, "event": { "text": "mine" } } }));
                }
            }
        }
    };
    guess(&engine);
    for (capability, method) in [
        (HostCapability::Browser, Method("host/browser/command")),
        (HostCapability::SystemProxy, Method("host/systemProxy/resolve")),
        (HostCapability::Files, Method("host/file/snapshot")),
        // Another client may serve this one as well, and then it is asked for its own page, not for the engine's.
        (HostCapability::BrowserEngine, Method(ATTACH)),
    ] {
        let outgoing = rig.outgoing.clone();
        let call = tokio::spawn(async move { outgoing.request(capability, method, json!({})).await });
        settle().await;
        if capability == HostCapability::BrowserEngine {
            // The desktop declared no engine, so this one is the engine's to answer, and once.
            let request = told(&engine).remove(0);
            engine.send(json!({ "id": request["id"], "result": "page" }));
            guess(&engine);
            assert_eq!(call.await.unwrap(), Ok(json!("page")));
            continue;
        }
        let request = told(&desktop).remove(0);
        guess(&engine);
        assert!(!call.is_finished(), "{method}");
        desktop.send(json!({ "id": request["id"], "result": "the desktop's" }));
        assert_eq!(call.await.unwrap(), Ok(json!("the desktop's")), "{method}");
    }
    let outgoing = rig.outgoing.clone();
    let run = tokio::spawn(async move {
        let mut events = Vec::new();
        let answer = outgoing.request_streamed(HostCapability::ModelProxy, Method("model/proxy/execute"), json!({}), &mut |event| events.push(event)).await;
        (answer, events)
    });
    settle().await;
    let request = told(&desktop).remove(0);
    guess(&engine);
    settle().await;
    assert!(!run.is_finished());
    desktop.send(json!({ "id": request["id"], "result": "the desktop's" }));
    assert_eq!(run.await.unwrap(), (Ok(json!("the desktop's")), Vec::new()));
}

#[tokio::test(start_paused = true)]
async fn an_answer_counts_for_the_one_engine_that_was_asked_and_once() {
    let rig = Rig::new();
    let (first, second) = (rig.engine(1, HOST), rig.engine(2, "engine-2"));
    let outgoing = rig.outgoing.clone();
    let page = tokio::spawn(async move { outgoing.attach_to_engine(&HostId::from(HOST), json!({ "url": "http://localhost/" })).await });
    settle().await;
    let request = told(&first).remove(0);
    assert_eq!((&request["method"], &request["params"]), (&json!(ATTACH), &json!({ "url": "http://localhost/" })));
    assert_eq!(told(&second), Vec::<Value>::new());
    answers_to(request["id"].clone()).into_iter().for_each(|answer| drop(second.send(answer)));
    settle().await;
    assert!(!page.is_finished());
    first.send(json!({ "id": request["id"], "result": { "pageId": "p" } }));
    first.send(json!({ "id": request["id"], "result": { "pageId": "q" } }));
    assert_eq!(page.await.unwrap(), Ok(json!({ "pageId": "p" })));

    // Text cut inside a character is no answer, as from any host.
    let outgoing = rig.outgoing.clone();
    let page = tokio::spawn(async move { outgoing.attach_to_engine(&HostId::from(HOST), json!({})).await });
    settle().await;
    let id = told(&first).remove(0)["id"].clone();
    first.send_text(&format!("{{\"id\":{id},\"result\":{{\"pageId\":\"\\ud800\"}}}}"));
    assert!(page.await.unwrap().is_err());
}

/// Everything the server says without being asked: to all clients, to those of this computer, to windows, to who follows a feed or
/// waits for approvals, and to a connection by its number. A desktop beside the engine hears it.
#[tokio::test(start_paused = true)]
async fn an_engine_hears_nothing_that_clients_are_told() {
    struct Hook(AtomicUsize);
    impl crate::ClientHook for Hook {
        fn registered(&self, _: ConnectionKind) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn desktop_ready(&self) {}
    }
    let rig = Rig::new();
    let registered = Arc::new(Hook(AtomicUsize::new(0)));
    assert!(rig.outgoing.set_client_hook(registered.clone()).is_ok());
    rig.outgoing.publish(pending("early", "item/tool/requestApproval", "t1"));
    // The answers to the engine's own two requests are empty, which `engine` asserts.
    let engine = rig.engine(1, HOST);
    assert_eq!(registered.0.load(Ordering::SeqCst), 0, "it starts none of the work that waits for a client");
    let desktop = rig.connect(2, Origin::Local);
    desktop.initialize(VERSION, json!({ "approvalsInbox": true }));
    desktop.request(1, "app/subscribe", json!({}));
    desktop.response(1).await;
    assert_eq!(registered.0.load(Ordering::SeqCst), 1);
    let opened: Vec<ConnectionId> = rig.core.mock.opened_connections().into_iter().map(|opened| opened.connection).collect();
    assert_eq!(opened, [ConnectionId(2)], "the core is told of no client but the desktop");

    let hears = |what: &str| {
        assert!(!told(&desktop).is_empty(), "the desktop hears {what}");
        assert_eq!(told(&engine), Vec::<Value>::new(), "{what}");
    };
    rig.outgoing.publish(pending("late", "item/tool/requestUserInput", "t1"));
    hears("a question");
    rig.outgoing.resolved(&ServerRequestId("late".into()), Bytes::from_static(br#"{"method":"serverRequest/resolved","params":{}}"#));
    hears("its end");
    rig.core.mock.app().publish(&[event(1)], None).unwrap();
    hears("the app feed");
    for method in ["reach/updated", "reach/pairing/updated", "reach/file/updated"] {
        rig.outgoing.notify_local(Method(method), &json!({ "code": "123456" }));
        hears(method);
    }
    for spec in SERVER_NOTIFICATIONS {
        assert!(ConnectionNotifier::notify(&*rig.outgoing, ConnectionId(2), Method(spec.method), json!({})).is_ok());
        assert_eq!(ConnectionNotifier::notify(&*rig.outgoing, ConnectionId(1), Method(spec.method), json!({})), Err(CoreError::ConnectionClosed));
        hears(spec.method);
    }
    rig.outgoing.response_rejected(ConnectionId(1), CoreError::ConnectionClosed);
    assert_eq!(told(&engine), Vec::<Value>::new());
    let audience: Vec<ConnectionId> = rig.outgoing.app_feed_audience().into_iter().map(|(id, _, _)| id).collect();
    assert_eq!(audience, [ConnectionId(2)]);

    // It cannot be asked either, but for a page.
    let engine_is_asked = |capability, method: &'static str| rig.outgoing.serves_method(capability, Method(method));
    for spec in SERVER_REQUESTS.iter().filter(|spec| spec.method != ATTACH) {
        for capability in [HostCapability::BrowserEngine, HostCapability::Browser, HostCapability::ModelProxy, HostCapability::Files] {
            assert!(!engine_is_asked(capability, spec.method), "{}", spec.method);
        }
    }
    drop(engine);
    assert_eq!(rig.core.mock.closed_connections(), [ConnectionId(1)], "who waits for its end hears of it");
}

/// The log says once that an engine asked for more than it may, and repeats no word of it: the word could be its token.
#[tokio::test(start_paused = true)]
async fn the_log_has_the_first_thing_that_was_refused() {
    let rig = Rig::new();
    let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = lines.clone();
    assert!(rig.server.set_connection_log(Arc::new(move |line: &str| log.lock().unwrap().push(line.to_owned()))).is_ok());
    let engine = rig.engine(1, HOST);
    engine.send(json!({ "method": "initialized" }));
    engine.send(json!({ "method": PAGES, "params": { "count": 0 } }));
    assert_eq!(*lines.lock().unwrap(), Vec::<String>::new(), "an engine at its work is not in it");
    answer(&engine, "thread/start", json!({}));
    answer(&engine, "thread/list", json!({}));
    let other = rig.engine(2, "engine-2");
    other.send(json!({ "method": "secret-token", "params": {} }));
    assert_eq!(
        *lines.lock().unwrap(),
        ["connection id=1 kind=engine was refused thread/start", "connection id=2 kind=engine was refused a method that is not in the table"]
    );
}

/// As any client: not before the core serves, and not after.
#[tokio::test(start_paused = true)]
async fn an_engine_comes_to_a_core_that_serves() {
    let rig = Rig::new();
    let engine = rig.engine_connects(1, HOST);
    rig.core.mock.set_state(CoreState::Booting);
    assert_eq!(reason(&answer(&engine, "initialize", greeting())), "capabilityUnavailable");
    rig.core.mock.set_state(CoreState::Serving);
    assert_eq!(answer(&engine, "initialize", greeting())["result"], json!({}));
    rig.core.mock.set_state(CoreState::Stopped);
    assert_eq!(reason(&answer(&engine, "host/claim", claim(HOST))), "capabilityUnavailable");
}
