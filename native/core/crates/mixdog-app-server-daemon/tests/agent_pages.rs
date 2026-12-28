use super::*;
use async_trait::async_trait;
use bytes::Bytes;
use mixdog_app_server_daemon::agent_pages::AgentPages;
use mixdog_app_server_daemon::browser_engine_service::BrowserEngineService;
use mixdog_browser_engine::actions::registry::is_action;
use mixdog_browser_engine::approval::classify::ActionPolicy;
use mixdog_browser_engine::fake::page_facts;
use mixdog_browser_engine::lane::host_lane::HostLane;
use mixdog_browser_engine::lane::sink::EngineSinkImpl;
use mixdog_browser_engine::runner::guard::SecretGuard;
use mixdog_browser_engine::runner::runner::{BrowserEngine, EnginePorts};
use mixdog_browser_engine::types::{ApprovalAnswer, BrowserApprovalPrompt, FileFacts, Remember, TakeoverGuard};
use mixdog_browser_engine::{ApprovalPort, BlobPort, FilePort, TakeoverPort};
use mixdog_browser_policy::url_policy::UrlPolicy;
use mixdog_core_api::domain::tool::ToolError;
use mixdog_protocol::ThreadId;
use mixdog_rt::CancellationToken;
use mixdog_services::memory::tool::MemoryCallers;
use mixdog_tools::desktop::browser_engine::BrowserSwitch;

struct Allows;

#[async_trait]
impl ApprovalPort for Allows {
    async fn ask(&self, _prompt: BrowserApprovalPrompt) -> Result<ApprovalAnswer, ToolError> {
        Ok(ApprovalAnswer::Allow { remember: Remember::Once })
    }
}

struct FreeTakeover(Arc<AtomicBool>);

impl TakeoverPort for FreeTakeover {
    fn held(&self, session: &str) -> bool {
        session == "a" && self.0.load(Ordering::SeqCst)
    }
    fn begin(&self, _session_id: &str) -> Result<TakeoverGuard, String> {
        Ok(TakeoverGuard::new(CancellationToken::new(), None))
    }
}

struct NoBlobs;

#[async_trait]
impl BlobPort for NoBlobs {
    async fn read(&self, _digest: &str) -> Result<Bytes, String> {
        Err("no blobs".to_owned())
    }
}

struct NoFiles;

#[async_trait]
impl FilePort for NoFiles {
    async fn stat(&self, _path: &Path) -> FileFacts {
        FileFacts::default()
    }

    async fn write_frame(&self, run_dir: &Path, _bytes: Bytes, _mime_type: &str) -> std::io::Result<PathBuf> {
        Ok(run_dir.to_path_buf())
    }
}

/// `a` has an agent that works for it.
struct Leads;

#[async_trait]
impl MemoryCallers for Leads {
    async fn memory_caller(&self, _: &ThreadId) -> Value {
        Value::Null
    }

    async fn runtime_owner(&self, thread: &ThreadId) -> String {
        if thread.as_str() == "agent-of-a" { "a".into() } else { thread.as_str().to_owned() }
    }
}

struct Switch(watch::Sender<bool>);

#[async_trait]
impl BrowserSwitch for Switch {
    fn enabled(&self) -> bool {
        *self.0.borrow()
    }
    async fn off(&self) {
        let _ = self.0.subscribe().wait_for(|on| !*on).await;
    }
}

impl SecretGuard for Allows {
    fn redact(&self, _: &str, text: &str) -> String {
        text.into()
    }
    fn remember(&self, _: &str, _: &str) {}
}

fn runner(harness: &Harness, pages: &Arc<AgentPages>, stop: CancellationToken) -> Arc<BrowserEngine> {
    runner_with_takeover(harness, pages, stop, Arc::default())
}
fn runner_with_takeover(harness: &Harness, pages: &Arc<AgentPages>, stop: CancellationToken, held: Arc<AtomicBool>) -> Arc<BrowserEngine> {
    let lane = Arc::new(HostLane::new(pages.clone(), Arc::new(NoBlobs)));
    let engine = Arc::new(BrowserEngine::new(
        lane.clone(),
        EnginePorts {
            mirror: lane.mirror().clone(),
            hold: lane.hold().clone(),
            approvals: Arc::new(Allows),
            takeover: Arc::new(FreeTakeover(held)),
            blobs: Arc::new(NoBlobs),
            files: Arc::new(NoFiles),
            secrets: Arc::new(Allows),
            approval_policy: ActionPolicy::from_env(None, None, None, is_action),
            urls: UrlPolicy::default(),
            frame_dir: PathBuf::from("frames"),
        },
    ));
    pages.bind(harness.engine.clone(), &engine, Arc::new(Leads), stop);
    let sink = engine.sink(Arc::new(EngineSinkImpl::new(lane.mirror().clone(), lane.hold().clone())));
    let service = BrowserEngineService::new(sink, Arc::new(OutgoingClaimants(harness.outgoing.clone()))).with_pages(pages.clone());
    assert!(harness.notifications.set(service).is_ok());
    engine
}

async fn act(engine: &BrowserEngine, thread: &str, action: &str, input: Value) -> Result<String, String> {
    engine
        .run(&ThreadId::from(thread), action, input.as_object().unwrap(), &CancellationToken::new())
        .await
        .map(|reply| reply.text)
        .map_err(|failure| failure.error.message_for_model)
}

const LIST: &str = "browser/agentPages/list";

async fn serve(line: Value, clicks: Arc<AtomicBool>) {
    serve_as("p", line, clicks).await;
}

/// `name`: what the pages of this engine are called, each with its number.
async fn serve_as(name: &str, line: Value, clicks: Arc<AtomicBool>) {
    let mut client = Client::engine(&line).await;
    let claim = json!({"hostId":line["hostId"],"serves":[HOST_ATTACH,"host/browser/page/sync","host/browser/snapshot",
        "host/browser/page/navigate","host/browser/page/read","host/browser/ref/call","host/browser/page/eval","host/browser/input/batch","host/browser/page/renderCheckpoint","host/browser/pages/close"]});
    assert_eq!(client.call("host/claim", claim).await["result"], json!({}));
    let mut n = 0;
    let mut scripted = false;
    while let Some(frame) = client.next().await {
        let params = &frame["params"];
        let id = params["pageId"].as_str().unwrap_or("none");
        let mut facts = page_facts(id, 1);
        if name == "judge" {
            facts["url"] = json!("https://a.test/inbox?token=private#item");
            facts["title"] = json!("Your inbox");
        }
        if scripted && name == "late" {
            facts["loadId"] = json!("already-loaded");
            facts["seq"] = json!(2);
        }
        let answer = match frame["method"].as_str().unwrap() {
            HOST_ATTACH => {
                if params["agent"] == true {
                    n += 1;
                } else {
                    assert_eq!(id, format!("{name}{n}"));
                }
                json!({"pageId":format!("{name}{n}"),"address":"127.0.0.1:4000","token":"private"})
            }
            "host/browser/page/sync" if name == "busy" && clicks.load(Ordering::SeqCst) => {
                facts["seq"] = json!(4);
                facts["loadId"] = json!("new-load");
                facts["loading"] = json!(true);
                facts["mainFrameLoading"] = json!(true);
                json!({"facts":facts,"consoleFloor":0})
            }
            "host/browser/page/read" if name == "busy" => {
                assert_eq!(params["kind"], "documents");
                facts["seq"] = json!(5);
                facts["loadId"] = json!("new-load");
                facts["loading"] = json!(true);
                facts["mainFrameLoading"] = json!(true);
                json!({"facts":facts,"payload":{"documents":[{"readyState":"interactive"}]}})
            }
            "host/browser/page/sync" => json!({"facts":facts,"consoleFloor":0}),
            "host/browser/page/navigate" if params["kind"] == "reload" => {
                assert!(scripted);
                clicks.store(true, Ordering::SeqCst);
                if name == "busy" && params["wait"] == true {
                    client.send(json!({"id":frame["id"],"error":{"code":-32000,"message":"never quiet"}})).await;
                    continue;
                }
                let mut next = page_facts(id, 3);
                if name != "busy" {
                    next["documentId"] = json!("fresh");
                }
                if name == "late" {
                    next["loadId"] = json!("fresh");
                }
                json!({"facts":next})
            }
            "host/browser/page/navigate" => json!({"facts":facts}),
            "host/browser/page/eval" if params["asset"].is_null() => {
                scripted = true;
                if name == "late" {
                    facts["loadId"] = json!("already-loaded");
                    facts["seq"] = json!(2);
                }
                json!({"value":1,"facts":facts})
            }
            "host/browser/pages/close" if name == "silent" => {
                clicks.store(true, Ordering::SeqCst);
                continue;
            }
            "host/browser/page/renderCheckpoint" if name == "touch" => {
                for held in [true, false] {
                    client.send(json!({"method":"host/browser/userInput","params":{"pageId":"touch1","held":held,"seq":1,"reason":"key"}})).await;
                }
                json!({"reached":true,"facts":facts})
            }
            "serverRequest/resolved" => continue,
            "host/browser/snapshot" => {
                client.send(json!({"method":"host/browser/page/facts","params":{"pageId":"person","seq":2,"facts":page_facts("person",2)}})).await;
                json!({"snapshotId":"p1-s1","documentId":facts["documentId"],"revision":1,"warnings":[],"facts":facts,
                    "payload":{"snapshotId":"p1-s1","url":"https://a.test/","title":"Example","scrollY":0,"scrollHeight":900,
                        "viewportWidth":1280,"viewportHeight":900,"totalElements":1,"scanned":1,"scanCapped":false,"crossOriginFrames":0,
                        "headings":[],"text":"Example","query":"","elements":[{"ref":"p1-s1-e1","role":"button","name":"Go","tag":"button"}]}})
            }
            "host/browser/ref/call" | "host/browser/page/eval" => {
                assert!(params["asset"].is_string() && params.get("functionDeclaration").is_none() && params.get("expression").is_none(), "{params}");
                let value = match params["asset"].as_str().unwrap() {
                    "connected" => json!(true),
                    "payment-evidence" => json!({"pageCardEvidence":false,"resolved":[{"index":0,"commitLabel":false,"payLabel":false}]}),
                    _ => json!({"connected":true,"key":"k1","resolved":true,"elementKey":"k1","role":"button","isNavigatingLink":true,
                        "isButtonLike":false,"isSubmitControl":false,"x":10,"y":10,"ok":true}),
                };
                json!({"value":value,"facts":facts})
            }
            "host/browser/input/batch" => {
                clicks.store(true, Ordering::SeqCst);
                json!({"outcome":"completed","completedSteps":1,"timing":{"inputMs":1,"keyEvents":0,"mouseEvents":1},"facts":facts})
            }
            "host/browser/page/renderCheckpoint" => json!({"reached":true,"facts":facts}),
            "host/browser/pages/close" => json!({"closed":true}),
            other => panic!("not claimed: {other}"),
        };
        client.send(json!({"id":frame["id"],"result":answer})).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_pages_belong_to_one_thread_and_end_with_the_engine_or_the_switch() {
    let harness = Harness::start().await;
    harness.engines.handed_over.store(true, Ordering::SeqCst);
    let stop = CancellationToken::new();
    let on = Arc::new(Switch(watch::channel(true).0));
    let pages = AgentPages::new(harness.outgoing.clone(), harness.outgoing.clone(), on.clone());
    let engine = runner(&harness, &pages, stop.clone());
    let (mut ssh, _) = Client::desktop(harness.ssh, &[], json!({})).await;
    assert!(denied(&ssh.call(LIST, json!({})).await, LIST));
    assert!(!pages.available());
    let (mut desktop, _) = Client::desktop(harness.local, &[], json!({})).await;
    assert!(pages.available());
    let clicks = Arc::new(AtomicBool::new(false));
    let opening = |engine: Arc<BrowserEngine>| tokio::spawn(async move { act(&engine, "a", "snapshot", json!({})).await });
    let first = opening(engine.clone());
    let line = harness.line(1).await;
    assert_eq!(line["shows"], "agent");
    let server = tokio::spawn(serve(line, clicks.clone()));
    assert!(first.await.unwrap().unwrap().contains("Go"));
    let tabs = desktop.call(LIST, json!({})).await;
    assert_eq!(tabs["result"]["pages"][0]["threadId"], "a");
    assert_eq!(tabs["result"]["pages"].as_array().unwrap().len(), 1);
    assert!(act(&engine, "b", "snapshot", json!({"tab":"p1"})).await.is_err());
    assert_eq!(harness.starts(), 1);
    act(&engine, "a", "click", json!({"ref":"p1-s1-e1"})).await.unwrap();
    assert!(clicks.load(Ordering::SeqCst));
    let attach = desktop.call(ATTACH, json!({"engine":"agent","url":"https://a.test/","pageId":"p1"})).await;
    assert_eq!(attach["result"]["pageId"], "p1");
    server.abort();
    let _ = server.await;
    mixdog_rt::time::timeout(WAIT, async {
        while desktop.call(LIST, json!({})).await["result"]["pages"] != json!([]) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("lost engine removed");
    assert!(act(&engine, "a", "snapshot", json!({})).await.unwrap_err().contains("stopped"));
    let again = opening(engine.clone());
    let server = tokio::spawn(serve(harness.line(2).await, clicks));
    again.await.unwrap().unwrap();
    assert_eq!(desktop.call("browser/agentPages/close", json!({"pageId":"p1"})).await["result"], json!({}));
    assert_eq!(desktop.call(LIST, json!({})).await["result"]["pages"], json!([]));
    act(&engine, "a", "snapshot", json!({})).await.unwrap();
    on.0.send_replace(false);
    mixdog_rt::time::timeout(WAIT, async {
        while desktop.call(LIST, json!({})).await["result"]["pages"] != json!([]) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("switch closed the tab");
    assert!(!pages.available());
    stop.cancel();
    server.abort();
    harness.engine.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_keeps_its_tab_when_another_engine_takes_it() {
    let harness = Harness::start().await;
    harness.engines.handed_over.store(true, Ordering::SeqCst);
    let stop = CancellationToken::new();
    let on = Arc::new(Switch(watch::channel(true).0));
    let pages = AgentPages::new(harness.outgoing.clone(), harness.outgoing.clone(), on);
    let engine = runner(&harness, &pages, stop.clone());
    let (mut desktop, _) = Client::desktop(harness.local, &[], json!({})).await;
    let goes_to = |url: &'static str| {
        let engine = engine.clone();
        tokio::spawn(async move { act(&engine, "agent-of-a", "navigate", json!({ "url": url })).await })
    };
    let mut servers = Vec::new();
    let mut tabs = Vec::new();
    for (run, url, shows, name) in [(1, "https://a.test/", "agent", "web"), (2, "http://localhost:3000/", "here", "home")] {
        let going = goes_to(url);
        let line = harness.line(run).await;
        assert_eq!(line["shows"], shows);
        servers.push(tokio::spawn(serve_as(name, line, Arc::default())));
        going.await.unwrap().unwrap();
        let listed = desktop.call(LIST, json!({})).await["result"]["pages"].clone();
        assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
        assert_eq!((&listed[0]["engine"], &listed[0]["pageId"]), (&json!(shows), &json!(format!("{name}1"))));
        assert_eq!((&listed[0]["threadId"], &listed[0]["leadThreadId"]), (&json!("agent-of-a"), &json!("a")), "the person sees it beside their conversation");
        tabs.push(listed[0]["tabId"].clone());
    }
    assert!(tabs[0].is_string() && tabs[0] == tabs[1], "{tabs:?}");
    // The conversation that the agent works for does not work in its pages.
    assert!(act(&engine, "a", "snapshot", json!({ "tab": tabs[0] })).await.is_err());
    stop.cancel();
    servers.iter().for_each(tokio::task::JoinHandle::abort);
    harness.engine.stop().await;
}

#[async_trait]
impl mixdog_tools::orch::ports::CallerFacts for Allows {
    async fn is_heartbeat(&self, _: &ThreadId) -> bool {
        false
    }
    async fn is_unattended(&self, _: &ThreadId) -> bool {
        false
    }
    async fn user_available(&self, _: &ThreadId) -> bool {
        true
    }
}

#[async_trait]
impl mixdog_tools::state::handoff::HandoffEnv for Allows {
    async fn human_needed(&self, _: &ThreadId, _: &str, _: &str) -> bool {
        false
    }
    async fn record_decision(&self, _: &ThreadId, _: &mixdog_tools::state::handoff::GateRecord, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    async fn computer_bind(&self, _: &ThreadId, _: &str, _: &str, _: &str) -> String {
        unreachable!()
    }
    async fn computer_input(&self, _: &ThreadId, _: &str, _: &str, _: &str) -> String {
        unreachable!()
    }
    fn discard_secret(&self, _: &str) {}
}

async fn hand_over(engine: Arc<BrowserEngine>, pages: Arc<AgentPages>, tab: &str) -> (Value, String) {
    handoff(engine, pages, json!({"kind":"takeover","surface":"browser","instructions":"Sign in","tab":tab})).await
}

async fn handoff(engine: Arc<BrowserEngine>, pages: Arc<AgentPages>, handoff: Value) -> (Value, String) {
    use mixdog_core_api::domain::approval::ApprovalId;
    use mixdog_core_api::domain::common::AbsPath;
    use mixdog_core_api::domain::mock::{MockApprovalGate, MockFileService, MockProcessManager, MockProgress};
    use mixdog_core_api::domain::tool::{SurfaceKind, Tool, ToolContext, ToolIo, ToolPart};
    use mixdog_core_base::approvals::{ApprovalBook, Lineage, request_frame, request_params};
    use mixdog_tools::desktop::browser_engine::EngineHostCommands;
    use mixdog_tools::desktop::host::ChannelHostCommands;
    use mixdog_tools::state::handoff::HandoffUserTool;
    let host = EngineHostCommands::new(ChannelHostCommands::new(pages.clone()), engine, pages);
    let tool = HandoffUserTool::new(Arc::new(Allows), host, Arc::new(Allows), Arc::new(String::new));
    let tokens = mixdog_rt::testing::tokens();
    let gate = Arc::new(MockApprovalGate::default());
    gate.script.lock().unwrap().push_back(mixdog_protocol::ApprovalResolution::TimedOut { at: 1 });
    let ctx = ToolContext {
        call_id: "call".into(),
        thread_id: "a".into(),
        turn_id: "turn".into(),
        tool: "handoff_user".into(),
        cwd: AbsPath::new(std::env::current_dir().unwrap()).unwrap(),
        surface: SurfaceKind::Lead,
        cancel: CancellationToken::new(),
        deadline: None,
        progress: Arc::new(MockProgress::default()),
        io: ToolIo { interactive: tokens.interactive_io, durability: tokens.durability_io, maintenance: tokens.maintenance_io },
        approvals: gate.clone(),
        files: Arc::new(MockFileService::default()),
        processes: Arc::new(MockProcessManager::default()),
        options: Default::default(),
        review: None,
    };
    let args = json!({"handoff":handoff});
    let output = tool.call(&ctx, args).await.unwrap();
    let ToolPart::Text(text) = &output.parts[0] else { panic!() };
    let ask = gate.asks.lock().unwrap().pop().unwrap_or_else(|| panic!("no card: {text}"));
    let request = ApprovalBook::request(ApprovalId(1), &ctx.thread_id, &Lineage::top_level(&ctx.thread_id), ask, 0);
    let frame = request_frame(&request, request_params(&request, &ctx.turn_id));
    (serde_json::from_slice(&frame).unwrap(), text.clone())
}

struct Browsing {
    harness: Harness,
    switch: Arc<Switch>,
    held: Arc<AtomicBool>,
    pages: Arc<AgentPages>,
    engine: Arc<BrowserEngine>,
    desktop: Client,
    stop: CancellationToken,
}

impl Browsing {
    async fn start() -> Self {
        let harness = Harness::start().await;
        harness.engines.handed_over.store(true, Ordering::SeqCst);
        let switch = Arc::new(Switch(watch::channel(true).0));
        let pages = AgentPages::new(harness.outgoing.clone(), harness.outgoing.clone(), switch.clone());
        let stop = CancellationToken::new();
        let held = Arc::new(AtomicBool::new(false));
        let engine = runner_with_takeover(&harness, &pages, stop.clone(), held.clone());
        let (desktop, _) = Client::desktop(harness.local, &[], json!({})).await;
        Self { harness, switch, held, pages, engine, desktop, stop }
    }
    fn snapshot(&self, thread: &'static str) -> JoinHandle<Result<String, String>> {
        let engine = self.engine.clone();
        tokio::spawn(async move { act(&engine, thread, "snapshot", json!({})).await })
    }
    async fn connect(&self) -> Client {
        let line = self.harness.line(1).await;
        let mut client = Client::engine(&line).await;
        let claim = json!({"hostId":line["hostId"],"serves":[HOST_ATTACH,"host/browser/page/sync","host/browser/pages/close","host/browser/snapshot"]});
        assert_eq!(client.call("host/claim", claim).await["result"], json!({}));
        client
    }
    async fn end(self) {
        self.stop.cancel();
        self.harness.engine.stop().await;
    }
}

async fn opening_cancelled(during_sync: bool) {
    let run = Browsing::start().await;
    let opening = run.snapshot("a");
    let mut client = run.connect().await;
    let attach = client.next().await.unwrap();
    assert_eq!(attach["method"], HOST_ATTACH);
    if !during_sync {
        opening.abort();
    }
    client.send(json!({"id":attach["id"],"result":{"pageId":"agent-test","address":"local","token":"private"}})).await;
    let sync = mixdog_rt::time::timeout(Duration::from_secs(2), client.next()).await.expect("opening continues").unwrap();
    assert_eq!(sync["method"], "host/browser/page/sync");
    opening.abort();
    let _ = opening.await;
    client.send(json!({"id":sync["id"],"result":{"facts":page_facts("agent-test",1),"consoleFloor":0}})).await;
    let close = mixdog_rt::time::timeout(Duration::from_secs(2), client.next()).await.expect("the abandoned page closes").unwrap();
    assert_eq!(close["method"], "host/browser/pages/close");
    assert_eq!(close["params"]["pageId"], "agent-test");
    client.send(json!({"id":close["id"],"result":{"closed":true}})).await;
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelled_during_attach() {
    opening_cancelled(false).await;
}
#[tokio::test(flavor = "multi_thread")]
async fn cancelled_during_sync() {
    opening_cancelled(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listed_tab_reaches_the_desktop_takeover_request() {
    let run = Browsing::start().await;
    let opening = run.snapshot("a");
    let server = tokio::spawn(serve_as("agent-web", run.harness.line(1).await, Arc::default()));
    opening.await.unwrap().unwrap();
    let list = act(&run.engine, "a", "list_tabs", json!({})).await.unwrap();
    let tab = list.split_whitespace().nth(2).unwrap();
    let (frame, _) = hand_over(run.engine.clone(), run.pages.clone(), tab).await;
    assert_eq!(frame["method"], "item/tool/requestApproval");
    assert_eq!(frame["params"]["takeover"]["tab"], "p1");
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_absent_agent_page_is_not_a_new_local_page() {
    let mut run = Browsing::start().await;
    for engine in ["here", "web", "agent", "gecko", "agentGecko"] {
        let answer =
            mixdog_rt::time::timeout(Duration::from_secs(2), run.desktop.call(ATTACH, json!({"engine":engine,"pageId":"agent-old","url":"http://localhost/"})))
                .await
                .unwrap();
        assert!(answer.get("error").is_some(), "{answer}");
    }
    assert_eq!(run.harness.starts(), 0);
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scripted_page_is_loaded_anew_before_the_card() {
    let run = Browsing::start().await;
    let opening = run.snapshot("a");
    let reloaded = Arc::new(AtomicBool::new(false));
    let server = tokio::spawn(serve_as("agent-web", run.harness.line(1).await, reloaded.clone()));
    opening.await.unwrap().unwrap();
    act(&run.engine, "a", "evaluate", json!({"script":"1"})).await.unwrap();
    let (_, text) = hand_over(run.engine.clone(), run.pages.clone(), "").await;
    assert!(reloaded.load(Ordering::SeqCst), "{text}");
    assert!(text.contains("reloaded"), "{text}");
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_engine_does_not_hold_the_switch_or_clear() {
    for clear in [false, true] {
        let mut run = Browsing::start().await;
        let opening = run.snapshot("a");
        let server = tokio::spawn(serve_as("silent", run.harness.line(1).await, Arc::default()));
        opening.await.unwrap().unwrap();
        if clear {
            let result = run.desktop.call("browser/surface/clear", json!({"which":"agent"})).await;
            assert_eq!(result["result"], json!({}), "{result}");
        } else {
            run.switch.0.send_replace(false);
        }
        mixdog_rt::time::timeout(Duration::from_secs(4), server).await.expect("engine ended").unwrap();
        assert_eq!(run.desktop.call(LIST, json!({})).await["result"]["pages"], json!([]));
        run.switch.0.send_replace(true);
        let next = run.snapshot("b");
        let server = tokio::spawn(serve(run.harness.line(2).await, Arc::default()));
        next.await.unwrap().unwrap();
        server.abort();
        run.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_outlives_changes_to_the_old_title() {
    let mut run = Browsing::start().await;
    let opening = run.snapshot("a");
    let mut client = run.connect().await;
    for _ in 0..3 {
        let request = client.next().await.unwrap();
        let result = match request["method"].as_str().unwrap() {
            HOST_ATTACH => json!({"pageId":"agent-old","address":"local","token":"test"}),
            "host/browser/page/sync" => json!({"facts":page_facts("agent-old",1),"consoleFloor":0}),
            "host/browser/snapshot" => json!({"snapshotId":"p1-s1","documentId":"agent-old:1","revision":1,"warnings":[],"facts":page_facts("agent-old",1),
                "payload":{"snapshotId":"p1-s1","url":"https://a.test/","title":"Example","scrollY":0,"scrollHeight":900,"viewportWidth":1280,"viewportHeight":900,
                "totalElements":0,"scanned":0,"scanCapped":false,"crossOriginFrames":0,"headings":[],"text":"Example","query":"","elements":[]}}),
            _ => panic!("{request}"),
        };
        client.send(json!({"id":request["id"],"result":result})).await;
    }
    opening.await.unwrap().unwrap();
    let engine = run.engine.clone();
    let moving = tokio::spawn(async move { act(&engine, "a", "navigate", json!({"url":"http://localhost:3000/"})).await });
    let line = run.harness.line(2).await;
    for seq in 2..=5 {
        let mut facts = page_facts("agent-old", seq);
        facts["title"] = json!(seq.to_string());
        client.send(json!({"method":"host/browser/page/facts","params":{"pageId":"agent-old","seq":seq,"facts":facts}})).await;
    }
    mixdog_rt::time::timeout(WAIT, async {
        while run.desktop.call(LIST, json!({})).await["result"]["pages"][0]["title"] != "5" {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let server = tokio::spawn(serve_as("agent-home", line, Arc::default()));
    let old = tokio::spawn(async move {
        if let Some(close) = client.next().await {
            assert_eq!(close["method"], "host/browser/pages/close");
            client.send(json!({"id":close["id"],"result":{"closed":true}})).await;
        }
    });
    moving.await.unwrap().unwrap();
    assert_eq!(run.desktop.call(LIST, json!({})).await["result"]["pages"][0]["pageId"], "agent-home1");
    old.abort();
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_in_takeover_keeps_its_pages_and_input_renews_the_oldest() {
    let mut run = Browsing::start().await;
    let opening = run.snapshot("a");
    let server = tokio::spawn(serve_as("touch", run.harness.line(1).await, Arc::default()));
    opening.await.unwrap().unwrap();
    for n in 2..=8 {
        act(&run.engine, "a", "open", json!({"tab":format!("named{n}")})).await.unwrap();
    }
    run.held.store(true, Ordering::SeqCst);
    let ninth = || act(&run.engine, "a", "open", json!({"tab":"ninth"}));
    assert!(ninth().await.unwrap_err().contains("busy"));
    run.held.store(false, Ordering::SeqCst);
    act(&run.engine, "a", "navigate", json!({"url":"https://a.test/"})).await.unwrap();
    ninth().await.unwrap();
    let list = run.desktop.call(LIST, json!({})).await;
    let ids: Vec<_> = list["result"]["pages"].as_array().unwrap().iter().map(|p| p["tabId"].as_str().unwrap()).collect();
    assert!(ids.contains(&"p1") && !ids.contains(&"p2"), "{ids:?}");
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stalled_web_attach_does_not_stop_a_local_tab() {
    let mut run = Browsing::start().await;
    let opening = run.snapshot("a");
    let mut web = run.connect().await;
    assert_eq!(web.next().await.unwrap()["method"], HOST_ATTACH);
    let engine = run.engine.clone();
    let local = tokio::spawn(async move { act(&engine, "b", "navigate", json!({"url":"http://localhost:3000/"})).await });
    let line = mixdog_rt::time::timeout(Duration::from_secs(3), run.harness.line(2)).await.expect("local engine starts independently");
    let server = tokio::spawn(serve_as("home", line, Arc::default()));
    local.await.unwrap().unwrap();
    assert_eq!(run.desktop.call(LIST, json!({})).await["result"]["pages"][0]["engine"], "here");
    opening.abort();
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_that_never_answers_does_not_stop_another_thread() {
    let mut run = Browsing::start().await;
    let opening = run.snapshot("a");
    let closing = Arc::new(AtomicBool::new(false));
    let server = tokio::spawn(serve_as("silent", run.harness.line(1).await, closing.clone()));
    opening.await.unwrap().unwrap();
    let answer = run.desktop.call("browser/agentPages/close", json!({"pageId":"silent1"})).await;
    assert_eq!(answer["result"], json!({}));
    eventually("close sent", || closing.load(Ordering::SeqCst)).await;
    let second = mixdog_rt::time::timeout(Duration::from_secs(3), run.snapshot("b")).await.unwrap().unwrap().unwrap();
    assert!(second.contains("Go"));
    mixdog_rt::time::timeout(Duration::from_secs(7), server).await.expect("close deadline ended the engine").unwrap();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sync_that_never_answers_ends_the_engine() {
    let run = Browsing::start().await;
    let opening = run.snapshot("a");
    let mut client = run.connect().await;
    let attach = client.next().await.unwrap();
    client.send(json!({"id":attach["id"],"result":{"pageId":"agent-test","address":"local","token":"private"}})).await;
    assert_eq!(client.next().await.unwrap()["method"], "host/browser/page/sync");
    assert!(mixdog_rt::time::timeout(Duration::from_secs(7), opening).await.unwrap().unwrap().is_err());
    mixdog_rt::time::timeout(Duration::from_secs(2), async { while client.next().await.is_some() {} }).await.expect("sync deadline ended the engine");
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unnamed_handover_opens_the_active_tab() {
    let run = Browsing::start().await;
    let opening = run.snapshot("a");
    let server = tokio::spawn(serve_as("web", run.harness.line(1).await, Arc::default()));
    opening.await.unwrap().unwrap();
    act(&run.engine, "a", "open", json!({"tab":"another"})).await.unwrap();
    let (frame, _) = hand_over(run.engine.clone(), run.pages.clone(), "").await;
    assert_eq!(frame["params"]["takeover"]["tab"], "p2");
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_secret_hands_over_the_tab() {
    let run = Browsing::start().await;
    let opening = run.snapshot("a");
    let server = tokio::spawn(serve_as("web", run.harness.line(1).await, Arc::default()));
    opening.await.unwrap().unwrap();
    for instructions in [None, Some("Enter the code")] {
        let args = json!({"kind":"secret","surface":"browser","instructions":instructions,"tab":"p1"});
        let (frame, text) = handoff(run.engine.clone(), run.pages.clone(), args).await;
        let card = &frame["params"]["takeover"];
        assert_eq!(card["tab"], "p1");
        assert_eq!(card["instructions"].as_str().unwrap_or_default(), instructions.unwrap_or_default());
        assert_eq!(text, "expired");
    }
    server.abort();
    run.end().await;
}

async fn reload_before_card(name: &'static str) {
    let run = Browsing::start().await;
    let opening = run.snapshot("a");
    let reload = Arc::new(AtomicBool::new(false));
    let server = tokio::spawn(serve_as(name, run.harness.line(1).await, reload.clone()));
    opening.await.unwrap().unwrap();
    act(&run.engine, "a", "evaluate", json!({"script":"1"})).await.unwrap();
    let (_, text) = hand_over(run.engine.clone(), run.pages.clone(), "").await;
    assert!(reload.load(Ordering::SeqCst) && text.contains("reloaded"), "{text}");
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_load_in_a_script_answer_still_needs_reload() {
    reload_before_card("late").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_busy_page_need_not_be_quiet_for_handover() {
    reload_before_card("busy").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_browser_judge_gets_the_cached_page_without_its_query() {
    use mixdog_core_api::domain::tool::Tool;
    use mixdog_tools::desktop::browser::BrowserTool;
    use mixdog_tools::desktop::browser_engine::EngineHostCommands;
    use mixdog_tools::desktop::host::ChannelHostCommands;
    let run = Browsing::start().await;
    let opening = run.snapshot("a");
    let server = tokio::spawn(serve_as("judge", run.harness.line(1).await, Arc::default()));
    opening.await.unwrap().unwrap();
    let host = EngineHostCommands::new(ChannelHostCommands::new(run.pages.clone()), run.engine.clone(), run.pages.clone());
    let tool = BrowserTool::browser(host);
    for args in [json!({"action":"press","input":{"key":"Enter"}}), json!({"action":"click","input":{"tab":"p1","ref":"p1-s1-e1"}})] {
        let effect = tool.effect(&ThreadId::from("a"), Path::new("."), &args).await.expect("page known to the core");
        assert_eq!(effect, json!({"title":"Your inbox","url":"https://a.test/inbox"}));
    }
    server.abort();
    run.end().await;
}
