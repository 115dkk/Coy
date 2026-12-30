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
#[derive(Default)]
struct Leads {
    lookup: tokio::sync::Notify,
    proceed: tokio::sync::Notify,
}

#[async_trait]
impl MemoryCallers for Leads {
    async fn memory_caller(&self, thread: &ThreadId) -> Value {
        if thread.as_str() == "waiting" {
            self.lookup.notify_one();
            self.proceed.notified().await;
        }
        if thread.as_str() == "schedule" { json!({"kind":"headless","agentId":"scheduler"}) } else { json!({"kind":"human"}) }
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
    runner_with_takeover(harness, pages, stop, Arc::default(), Arc::default())
}
fn runner_with_takeover(harness: &Harness, pages: &Arc<AgentPages>, stop: CancellationToken, held: Arc<AtomicBool>, leads: Arc<Leads>) -> Arc<BrowserEngine> {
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
    pages.bind(harness.engine.clone(), &engine, leads, stop);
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
            "host/browser/input/batch" if name == "lost" => {
                clicks.store(true, Ordering::SeqCst);
                return;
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
    let pages = AgentPages::new(harness.outgoing.clone(), harness.outgoing.clone(), on.clone(), "test-run".into());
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
    let pages = AgentPages::new(harness.outgoing.clone(), harness.outgoing.clone(), on, "test-run".into());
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
    async fn computer_app(&self, _: &ThreadId, _: &str) -> String {
        String::new()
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
    leads: Arc<Leads>,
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
        let pages = AgentPages::new(harness.outgoing.clone(), harness.outgoing.clone(), switch.clone(), "test-run".into());
        let stop = CancellationToken::new();
        let held = Arc::new(AtomicBool::new(false));
        let leads = Arc::new(Leads::default());
        let engine = runner_with_takeover(&harness, &pages, stop.clone(), held.clone(), leads.clone());
        let (desktop, _) = Client::desktop(harness.local, &[], json!({})).await;
        Self { harness, switch, held, pages, engine, desktop, stop, leads }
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

const SHARE: &str = "browser/surface/share";
const LEND: &str = "host/browser/page/share";
const RETURN: &str = "host/browser/page/unshare";

fn sharing(page: &str, thread: &str, on: bool) -> Value {
    let mut params = json!({"pageId":page,"engine":"web","threadId":thread,"on":on});
    if on {
        params["origin"] = json!("https://A.test:443");
    }
    params
}

async fn lending(run: &mut Browsing) -> Client {
    // The person has gone on to another site since, and only the desktop and the engine know that.
    let attach = run.desktop.call(ATTACH, json!({"engine":"web","url":"https://start.test/"}));
    let start = async {
        let line = run.harness.line(1).await;
        let mut client = Client::engine(&line).await;
        let claim = json!({"hostId":line["hostId"],"serves":[HOST_ATTACH,LEND,RETURN,"host/browser/page/read","host/browser/snapshot",
            "host/browser/page/navigate","host/browser/page/eval","host/browser/pages/close","host/browser/page/renderCheckpoint"]});
        assert_eq!(client.call("host/claim", claim).await["result"], json!({}));
        answer_attach(&mut client, "person").await;
        client
    };
    let (answer, mut client) = tokio::join!(attach, start);
    assert_eq!(answer["result"]["pageId"], "person", "{answer}");
    lend(&mut run.desktop, &mut client, "person", "a").await;
    client
}

async fn answer_attach(client: &mut Client, page: &str) {
    let frame = client.next().await.unwrap();
    assert_eq!(frame["method"], HOST_ATTACH);
    client.send(json!({"id":frame["id"],"result":{"pageId":page,"address":"local","token":"private"}})).await;
}

async fn lend(desktop: &mut Client, client: &mut Client, page: &str, thread: &str) {
    let reply = async {
        let frame = mixdog_rt::time::timeout(WAIT, client.next()).await.unwrap().unwrap();
        assert_eq!(frame["method"], LEND);
        assert_eq!(frame["params"], json!({"pageId":page,"origin":"https://a.test"}));
        let mut facts = page_facts(page, 1);
        facts["url"] = json!("https://a.test/inbox");
        facts["title"] = json!("Inbox");
        client.send(json!({"id":frame["id"],"result":{"facts":facts}})).await;
    };
    let (answer, ()) = tokio::join!(desktop.call(SHARE, sharing(page, thread, true)), reply);
    assert_eq!(answer["result"], json!({"shared":true}), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_is_named_and_only_for_the_conversation_and_its_agents() {
    let mut run = Browsing::start().await;
    let mut client = lending(&mut run).await;
    let row = run.desktop.call(LIST, json!({})).await["result"]["pages"][0].clone();
    assert_eq!(row["tabId"], "p1");
    assert_eq!(row["threadId"], "a");
    assert_eq!(row["leadThreadId"], "a");
    assert_eq!(row["shared"], json!({"origin":"https://a.test"}));
    for thread in ["a", "agent-of-a"] {
        let list = act(&run.engine, thread, "list_tabs", json!({})).await.unwrap();
        assert!(list.contains("p1") && list.contains("shared"), "{list}");
        let (answer, ()) = tokio::join!(act(&run.engine, thread, "read", json!({"tab":"p1"})), async {
            let frame = client.next().await.unwrap();
            assert_eq!(frame["method"], "host/browser/page/read");
            assert_eq!(frame["params"]["pageId"], "person");
            let mut facts = page_facts("person", 1);
            facts["url"] = json!("https://a.test/inbox");
            client.send(json!({"id":frame["id"],"result":{"facts":facts,"truncated":false,"payload":{"text":"letter"}}})).await;
        });
        assert!(answer.unwrap().contains("letter"));
    }
    assert!(!act(&run.engine, "b", "list_tabs", json!({})).await.unwrap().contains("p1"));
    assert!(act(&run.engine, "b", "snapshot", json!({"tab":"p1"})).await.is_err());
    let (mut other, _) = Client::desktop(run.harness.local, &[], json!({})).await;
    assert!(other.call(SHARE, sharing("person", "b", true)).await.get("error").is_some());
    for origin in [json!(null), json!(""), json!("about:blank"), json!("file:///etc/hosts"), json!("data:text/html,hi")] {
        let mut unfit = sharing("person", "b", true);
        unfit["origin"] = origin.clone();
        let answer = mixdog_rt::time::timeout(Duration::from_secs(2), run.desktop.call(SHARE, unfit)).await.unwrap();
        assert!(answer.get("error").is_some(), "{origin}: {answer}");
    }
    run.end().await;
}

async fn returned(client: &mut Client) {
    let frame = mixdog_rt::time::timeout(WAIT, client.next()).await.unwrap().unwrap();
    assert_eq!(frame["method"], RETURN);
    assert_eq!(frame["params"], json!({"pageId":"person"}));
    client.send(json!({"id":frame["id"],"result":{}})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_rejects_scripts_close_and_other_sites_before_asking_the_engine() {
    let mut run = Browsing::start().await;
    let mut client = lending(&mut run).await;
    for (action, input) in
        [("evaluate", json!({"tab":"p1","script":"1"})), ("close_tab", json!({"tab":"p1"})), ("navigate", json!({"tab":"p1","url":"https://a.test:444/"}))]
    {
        let error = mixdog_rt::time::timeout(Duration::from_secs(2), act(&run.engine, "a", action, input)).await.unwrap().unwrap_err();
        assert!(error.contains("person"), "{action}: {error}");
    }
    let end = run.desktop.call(SHARE, sharing("person", "a", false)).await;
    assert_eq!(end["result"], json!({"shared":false}));
    returned(&mut client).await;
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_loses_every_late_answer_including_a_return_to_the_site() {
    for end in ["answer", "error", "facts", "tookBack", "closed", "left", "switch", "desktop", "forget"] {
        let mut run = Browsing::start().await;
        let mut client = lending(&mut run).await;
        let engine = run.engine.clone();
        let request = tokio::spawn(async move { act(&engine, "agent-of-a", "read", json!({"tab":"p1"})).await });
        let frame = mixdog_rt::time::timeout(WAIT, client.next()).await.unwrap().unwrap();
        assert_eq!(frame["method"], "host/browser/page/read");
        let mut facts = page_facts("person", 2);
        facts["url"] = json!("https://elsewhere.test/private");
        match end {
            "facts" => client.send(json!({"method":"host/browser/page/facts","params":{"pageId":"person","seq":2,"facts":facts}})).await,
            "tookBack" => {
                run.desktop.call(SHARE, sharing("person", "a", false)).await;
            }
            "closed" => {
                run.desktop.call(CLOSE, json!({"pageId":"person"})).await;
            }
            "left" => client.send(json!({"method":"host/browser/page/shareEnded","params":{"pageId":"person","reason":"left"}})).await,
            "switch" => {
                run.switch.0.send_replace(false);
            }
            "desktop" => {
                run.desktop = Client::desktop(run.harness.local, &[], json!({})).await.0;
            }
            "forget" => run.engine.forget_session(&ThreadId::from("a")).await,
            _ => {}
        }
        if !matches!(end, "answer" | "error") {
            returned(&mut client).await;
            facts["url"] = json!("https://a.test/");
        }
        if end == "error" {
            client.send(json!({"id":frame["id"],"error":{"code":-32010,"message":"private","data":{"facts":facts}}})).await;
        } else {
            client.send(json!({"id":frame["id"],"result":{"facts":facts,"truncated":false,"payload":{"text":"private"}}})).await;
        }
        let failure = request.await.unwrap().unwrap_err();
        assert_eq!(failure, "This tab is not open in this conversation.", "{end}");
        assert!(!failure.contains("private") && !failure.contains("elsewhere"), "{end}: {failure}");
        assert_eq!(run.desktop.call(LIST, json!({})).await["result"]["pages"], json!([]), "{end}");
        run.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_can_change_conversations_but_a_fifth_tab_cannot_join() {
    let mut run = Browsing::start().await;
    let mut client = lending(&mut run).await;
    for n in 2..=5 {
        let id = format!("person{n}");
        let (answer, ()) = tokio::join!(run.desktop.call(ATTACH, json!({"engine":"web","url":"https://a.test/"})), answer_attach(&mut client, &id));
        assert_eq!(answer["result"]["pageId"], id);
        if n < 5 {
            lend(&mut run.desktop, &mut client, &id, "a").await;
        } else {
            let answer = run.desktop.call(SHARE, sharing(&id, "a", true)).await;
            assert_eq!(answer["error"]["data"]["reason"], "full");
        }
    }
    let change = run.desktop.call(SHARE, sharing("person", "b", true));
    let (answer, ()) = tokio::join!(change, async {
        returned(&mut client).await;
        let frame = client.next().await.unwrap();
        assert_eq!(frame["method"], LEND);
        let mut facts = page_facts("person", 1);
        facts["url"] = json!("https://a.test/");
        client.send(json!({"id":frame["id"],"result":{"facts":facts}})).await;
    });
    assert_eq!(answer["result"]["shared"], true);
    assert!(!act(&run.engine, "a", "list_tabs", json!({})).await.unwrap().contains("p1"));
    assert!(act(&run.engine, "b", "list_tabs", json!({})).await.unwrap().contains("p5"));
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_judge_knows_the_person_is_signed_in_only_for_a_named_tab() {
    use mixdog_core_api::domain::tool::Tool;
    use mixdog_tools::desktop::browser::BrowserTool;
    use mixdog_tools::desktop::browser_engine::EngineHostCommands;
    use mixdog_tools::desktop::host::ChannelHostCommands;
    let mut run = Browsing::start().await;
    let _client = lending(&mut run).await;
    let host = EngineHostCommands::new(ChannelHostCommands::new(run.pages.clone()), run.engine.clone(), run.pages.clone());
    let tool = BrowserTool::browser(host);
    assert!(tool.spec().description.contains("shared"));
    let args = json!({"action":"press","input":{"tab":"p1","key":"Enter"}});
    let effect = tool.effect(&ThreadId::from("agent-of-a"), Path::new("."), &args).await.unwrap();
    assert_eq!(effect["shared"], true);
    assert!(effect.to_string().contains("signed in as the person"));
    assert!(tool.effect(&ThreadId::from("b"), Path::new("."), &args).await.is_none());
    assert!(tool.effect(&ThreadId::from("a"), Path::new("."), &json!({"input":{}})).await.is_none());
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_is_never_implicit_or_reloaded_for_a_handover() {
    use mixdog_core_api::{HostCapability, HostChannel, HostError};
    let mut run = Browsing::start().await;
    let mut client = lending(&mut run).await;
    for method in ["host/browser/page/context", "host/browser/handover/begin"] {
        for (session, tab) in [("b", "p1"), ("a", ""), ("agent-of-a", "")] {
            let answer = run.pages.request(HostCapability::BrowserEngine, Method(method), json!({"sessionId":session,"tab":tab})).await;
            assert!(matches!(answer, Err(HostError::Rpc { code: -32011, data: None, .. })), "{answer:?}");
        }
    }
    let (frame, _) = hand_over(run.engine.clone(), run.pages.clone(), "p1").await;
    assert_eq!(frame["params"]["takeover"]["tab"], "p1");
    let own = run.snapshot("a");
    let server = tokio::spawn(serve_as("own", run.harness.line(2).await, Arc::default()));
    assert!(own.await.unwrap().unwrap().contains("Go"));
    assert_eq!(run.desktop.call("browser/agentPages/close", json!({"pageId":"person"})).await["result"], json!({}));
    returned(&mut client).await;
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_refusals_reach_the_model_and_only_page_gone_ends_the_share() {
    let mut run = Browsing::start().await;
    let mut client = lending(&mut run).await;
    let words = "The person has typed something on this page. Ask them before you leave it.";
    for (input, code) in
        [(json!({"tab":"p1","reload":true}), -32000), (json!({"tab":"p1","url":"https://a.test/"}), -32000), (json!({"tab":"p1","reload":true}), -32011)]
    {
        let request = act(&run.engine, "a", "navigate", input);
        let (answer, ()) = tokio::join!(request, async {
            let frame = mixdog_rt::time::timeout(WAIT, client.next()).await.unwrap().unwrap();
            assert_eq!(frame["method"], "host/browser/page/navigate");
            if code == -32011 {
                client.send(json!({"method":"host/browser/page/shareEnded","params":{"pageId":"person","reason":"left"}})).await;
                returned(&mut client).await;
            }
            client.send(json!({"id":frame["id"],"error":{"code":code,"message":words}})).await;
        });
        let pages = run.desktop.call(LIST, json!({})).await["result"]["pages"].clone();
        if code == -32011 {
            assert_eq!(pages, json!([]));
            assert_eq!(answer.unwrap_err(), "This tab is not open in this conversation.");
        } else {
            assert_eq!(pages[0]["tabId"], "p1");
            assert_eq!(answer.unwrap_err(), words);
        }
    }
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_same_origin_navigation_stays_on_the_persons_engine() {
    let mut run = Browsing::start().await;
    let mut client = lending(&mut run).await;
    let engine = run.engine.clone();
    let navigating = tokio::spawn(async move { act(&engine, "a", "navigate", json!({"tab":"p1","url":"https://a.test:443/sent"})).await });
    let frame = mixdog_rt::time::timeout(WAIT, client.next()).await.unwrap().unwrap();
    assert_eq!(frame["method"], "host/browser/page/navigate");
    assert_eq!(frame["params"]["pageId"], "person");
    let mut facts = page_facts("person", 1);
    facts["url"] = json!("https://a.test/sent");
    client.send(json!({"id":frame["id"],"result":{"facts":facts}})).await;
    let next = mixdog_rt::time::timeout(WAIT, client.next()).await.unwrap().unwrap();
    assert_eq!(next["method"], "host/browser/page/renderCheckpoint");
    let row = run.desktop.call(LIST, json!({})).await["result"]["pages"][0].clone();
    assert_eq!(row["url"], "https://a.test/sent");
    assert_eq!(row["working"], true);
    assert_eq!(run.harness.starts(), 1);
    navigating.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_lost_on_reattach_or_engine_exit_cannot_be_read_again() {
    for reattach in [true, false] {
        let mut run = Browsing::start().await;
        let mut client = lending(&mut run).await;
        if reattach {
            let (mut other, _) = Client::desktop(run.harness.local, &[], json!({})).await;
            let (answer, ()) =
                tokio::join!(other.call(ATTACH, json!({"pageId":"person","engine":"web","url":"https://a.test/"})), answer_attach(&mut client, "person"));
            assert_eq!(answer["result"]["pageId"], "person");
            returned(&mut client).await;
            assert!(run.desktop.call(SHARE, sharing("person", "a", true)).await.get("error").is_some());
        } else {
            drop(client);
        }
        mixdog_rt::time::timeout(WAIT, async {
            while run.desktop.call(LIST, json!({})).await["result"]["pages"] != json!([]) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(act(&run.engine, "a", "read", json!({"tab":"p1"})).await.is_err());
        run.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_refusal_explains_whether_a_person_can_share_here() {
    let mut run = Browsing::start().await;
    let _client = lending(&mut run).await;
    for (page, thread, reason) in [
        ("missing", "a", "unavailable"),
        ("person", "sess_home_automation-work", "automation"),
        ("person", "sess_home_ann", "automation"),
        ("person", "schedule", "automation"),
    ] {
        let call = run.desktop.call(SHARE, sharing(page, thread, true));
        let answer = mixdog_rt::time::timeout(Duration::from_secs(2), call).await.unwrap();
        assert_eq!(answer["error"]["data"]["reason"], reason);
        assert_eq!(run.desktop.call(LIST, json!({})).await["result"]["pages"][0]["tabId"], "p1");
    }
    run.end().await;
}

#[tokio::test]
async fn shared_tab_work_keeps_an_own_click_uncertain_in_both_disconnect_orders() {
    use mixdog_tools::desktop::browser_engine::EngineHostCommands;
    use mixdog_tools::desktop::host::{ChannelHostCommands, HostCommandError, HostCommands};
    for defer in [true, false] {
        let run = Browsing::start().await;
        let opening = run.snapshot("a");
        let clicked = Arc::new(AtomicBool::new(false));
        let server = tokio::spawn(serve_as("lost", run.harness.line(1).await, clicked.clone()));
        opening.await.unwrap().unwrap();
        if defer {
            *run.harness.deferred_close.lock().unwrap() = Some(Vec::new());
        }
        let host = EngineHostCommands::new(ChannelHostCommands::new(run.pages.clone()), run.engine.clone(), run.pages.clone());
        let answer = host.browser(&ThreadId::from("a"), "click", json!({"ref":"p1-s1-e1"}), &CancellationToken::new()).await;
        server.await.unwrap();
        assert!(clicked.load(Ordering::SeqCst));
        if defer {
            let closed = run.harness.deferred_close.lock().unwrap().take().unwrap();
            assert_eq!(closed.len(), 1);
            run.harness.engine.connection_closed(closed[0]);
        }
        assert!(matches!(&answer, Err(HostCommandError::Rpc{message,..}) if message.contains("may have executed and was not replayed")), "{defer}: {answer:?}");
        run.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_survives_clearing_the_agents_sign_ins() {
    let mut run = Browsing::start().await;
    let _client = lending(&mut run).await;
    let opening = run.snapshot("a");
    let server = tokio::spawn(serve_as("own", run.harness.line(2).await, Arc::default()));
    opening.await.unwrap().unwrap();
    let answer = run.desktop.call("browser/surface/clear", json!({"which":"agent"})).await;
    assert_eq!(answer["result"], json!({}));
    let list = run.desktop.call(LIST, json!({})).await;
    let pages = list["result"]["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0]["tabId"], "p1");
    server.abort();
    run.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_waiting_on_its_lead_ignores_unrelated_releases_only() {
    for release in ["elsewhere", "waiting"] {
        let mut run = Browsing::start().await;
        let mut client = lending(&mut run).await;
        run.desktop.call(SHARE, sharing("person", "a", false)).await;
        returned(&mut client).await;
        let share = run.desktop.call(SHARE, sharing("person", "waiting", true));
        let interrupt = async {
            mixdog_rt::time::timeout(WAIT, run.leads.lookup.notified()).await.unwrap();
            run.engine.forget_session(&ThreadId::from(release)).await;
            run.leads.proceed.notify_one();
        };
        let respond = async {
            let frame = client.next().await.unwrap();
            assert_eq!(frame["method"], LEND);
            client.send(json!({"id":frame["id"],"result":{"facts":page_facts("person",1)}})).await;
            std::future::pending::<Value>().await
        };
        let (answer, ()) = tokio::join!(
            async {
                tokio::select! { v = share => v, v = respond => v }
            },
            interrupt
        );
        assert_eq!(answer["result"]["shared"] == true, release == "elsewhere", "{answer}");
        run.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_tab_ids_are_never_aliases_even_before_allocation_or_after_close() {
    let mut run = Browsing::start().await;
    let mut client = lending(&mut run).await;
    let navigate = |tab: &'static str| {
        let engine = run.engine.clone();
        tokio::spawn(async move { act(&engine, "a", "navigate", json!({"tab":tab,"url":"https://a.test/"})).await })
    };
    let opening = navigate("p3");
    let server = tokio::spawn(serve_as("own", run.harness.line(2).await, Arc::default()));
    let text = opening.await.unwrap().unwrap();
    assert!(text.contains("p2"), "{text}");
    let list = act(&run.engine, "a", "list_tabs", json!({})).await.unwrap();
    assert!(!list.contains("p3"), "{list}");
    run.desktop.call(SHARE, sharing("person", "a", false)).await;
    returned(&mut client).await;
    lend(&mut run.desktop, &mut client, "person", "a").await;
    assert!(act(&run.engine, "a", "evaluate", json!({"tab":"p3","script":"1"})).await.unwrap_err().contains("person"));
    run.desktop.call("browser/agentPages/close", json!({"pageId":"own1"})).await;
    let text = navigate("p2").await.unwrap().unwrap();
    assert!(text.contains("p4"), "{text}");
    server.abort();
    run.end().await;
}
