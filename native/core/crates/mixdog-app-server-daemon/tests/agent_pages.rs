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

struct FreeTakeover;

impl TakeoverPort for FreeTakeover {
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
    let lane = Arc::new(HostLane::new(pages.clone(), Arc::new(NoBlobs)));
    let engine = Arc::new(BrowserEngine::new(
        lane.clone(),
        EnginePorts {
            mirror: lane.mirror().clone(),
            hold: lane.hold().clone(),
            approvals: Arc::new(Allows),
            takeover: Arc::new(FreeTakeover),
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
        "host/browser/page/navigate","host/browser/ref/call","host/browser/page/eval","host/browser/input/batch","host/browser/page/renderCheckpoint","host/browser/pages/close"]});
    assert_eq!(client.call("host/claim", claim).await["result"], json!({}));
    let mut n = 0;
    while let Some(frame) = client.next().await {
        let params = &frame["params"];
        let id = params["pageId"].as_str().unwrap_or("none");
        let facts = page_facts(id, 1);
        let answer = match frame["method"].as_str().unwrap() {
            HOST_ATTACH => {
                if params["agent"] == true {
                    n += 1;
                } else {
                    assert_eq!(id, format!("{name}{n}"));
                }
                json!({"pageId":format!("{name}{n}"),"address":"127.0.0.1:4000","token":"private"})
            }
            "host/browser/page/sync" => json!({"facts":facts,"consoleFloor":0}),
            "host/browser/page/navigate" => json!({"facts":facts}),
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
