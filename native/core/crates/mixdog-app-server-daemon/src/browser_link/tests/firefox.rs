//! A Firefox at the other end of real sockets: its add-on joins, claims and answers as `coy` lets it. The person is the approval gate of the call.
use super::*;
use std::collections::VecDeque;

use mixdog_app_protocol::v1::{CapabilityState, ServerCapabilities};
use mixdog_app_server::{AppServer, ServerConfig, VersionOrder};
use mixdog_app_server_client::{TransportEvent, TransportHalves};
use mixdog_core_api::domain::approval::{ApprovalAsk, ApprovalGate};
use mixdog_core_api::handle::RequestGuard;
use mixdog_core_api::ids::FeedId;
use mixdog_core_api::mock::{MockCore, MockLimits};
use mixdog_core_api::{CoreHandle, CoreState, FeedSource, HostError, HostMediaSink, OpIndex, ThreadDirectory};
use mixdog_protocol::{ApprovalRemember, ApprovalResolution, ConnectionKind, ToolApprovalDecision};
use mixdog_rt::time::timeout;
use mixdog_tools::orch::service::{CallApprovals, with_call_approvals};
use tokio::sync::{mpsc, watch};

const SITE: &str = "https://a.test";
const PAGE: &str = "https://a.test/";

struct Core {
    mock: MockCore,
    link: Arc<BrowserLink>,
}

impl CoreHandle for Core {
    fn threads(&self) -> &dyn ThreadDirectory {
        self.mock.threads()
    }
    fn app_feed(&self) -> Arc<dyn FeedSource> {
        self.mock.app_feed()
    }
    fn scoped_feed(&self, id: &FeedId) -> Option<Arc<dyn FeedSource>> {
        self.mock.scoped_feed(id)
    }
    fn ops(&self) -> &dyn OpIndex {
        self.mock.ops()
    }
    fn domain_for(&self, method: &str) -> Option<&dyn DomainService> {
        if self.link.methods().contains(&method) { Some(&*self.link) } else { self.mock.domain_for(method) }
    }
    fn host_media(&self) -> &dyn HostMediaSink {
        self.mock.host_media()
    }
    fn lifecycle(&self) -> watch::Receiver<CoreState> {
        self.mock.lifecycle()
    }
    fn connection_closed(&self, connection: ConnectionId) {
        self.link.connection_closed(connection);
        self.link.pages.disconnected(connection);
        self.mock.connection_closed(connection);
    }
    fn connection_opened(&self, connection: ConnectionId, origin: Origin, device: &str, kind: ConnectionKind) -> String {
        self.mock.connection_opened(connection, origin, device, kind)
    }
    fn request_started(&self, method: &str, params: &Value) -> RequestGuard {
        self.mock.request_started(method, params)
    }
}

struct Run {
    link: Arc<BrowserLink>,
    starts: Arc<Starts>,
    lock: Arc<HumanOnlyLock>,
    port: u16,
    _dir: tempfile::TempDir,
}

impl Run {
    async fn start() -> Self {
        let outgoing = Outgoing::new();
        let door = Arc::new(CoreDoor::new(outgoing.clone()));
        let lock = human_only();
        let (link, starts, dir) = linked(outgoing.clone(), door.clone(), lock.clone()).await;
        let firefox = BrowserLinkStatus { browser: Browser::Firefox, on: true, found: true, joined: 0, folder: None, sites: vec![] };
        {
            let mut state = link.lock();
            state.browsers = vec![firefox];
            state.programs.insert(Browser::Firefox, "/installed/firefox".into());
        }
        let core = Arc::new(Core { mock: MockCore::new(&[], MockLimits::default()), link: link.clone() });
        let hub = ConnectionHub::new(Limits::default()).unwrap();
        let origins = hub.clone();
        let there = || CapabilityState::Available;
        let config = ServerConfig {
            user_agent: "browser-link-test".into(),
            platform_family: std::env::consts::FAMILY.into(),
            platform_os: std::env::consts::OS.into(),
            server_version: mixdog_rt::app_version().into(),
            server_build: "test".into(),
            server_instance_id: "instance-1".into(),
            defaults_separation: Default::default(),
            capabilities: ServerCapabilities {
                office: there(),
                js_skills: there(),
                browser: there(),
                computer: there(),
                voice: there(),
                remote: Default::default(),
                window_scope: 1,
                browser_gecko: there(),
                browser_engine: there(),
            },
            native_push: Arc::new(|| false),
            limits: Limits::default(),
            version_gate: Arc::new(|_| VersionOrder::Equal),
        };
        let server = AppServer::new(core, outgoing.clone(), Arc::new(move |id| origins.origin_of(id)), config).unwrap();
        let tokens = EngineTokens::new(hub.clone());
        let listen = async |auth, origin| WebSocketListener::bind("127.0.0.1:0".parse().unwrap(), hub.clone(), auth, origin).await.unwrap();
        let local = listen(BearerAuth::new("local").with_engines(tokens.clone()), ListenerOrigin::Loopback).await;
        let ssh = listen(BearerAuth::new("local"), ListenerOrigin::SshTunnel).await;
        let port = local.local_addr().port();
        door.open(port, tokens, hub.clone());
        let running = crate::server::Running { server, hub, outgoing };
        tokio::spawn(async move { running.serve_transports(local, ssh).await });
        Self { link, starts, lock, port, _dir: dir }
    }

    /// The add-on of a Firefox that is there now.
    async fn firefox(&self) -> AddOn {
        let joins = BrowserLinkJoinParams { browser: Browser::Firefox, ..params() };
        let ticket = self.link.lock().join(&*self.link.door, joins).unwrap();
        let connector = WsConnector::new(Arc::new(FixedEndpoint(Endpoint { port: self.port, token: ticket.token })));
        let mut add_on = AddOn(connector.open(&Target { id: "local".into() }).await.unwrap());
        let client = json!({"name":"coy-browser","kind":"cli","version":mixdog_rt::app_version()});
        add_on.call("initialize", json!({"clientInfo":client,"capabilities":{"host":{"browserEngine":{"version":1,"features":[]}}}})).await;
        add_on.send(json!({"method":"initialized"})).await;
        add_on.call("host/claim", json!({"hostId":ticket.host_id,"serves":REQUESTS})).await;
        add_on
    }

    async fn ask(&self, person: &Arc<Person>, url: Option<&str>) -> Result<String, HostError> {
        let call = CallApprovals { auto_approved: true, gate: person.clone(), call_id: "call".into() };
        with_call_approvals(call, self.link.open("lead", "lead", url)).await
    }

    fn started(&self) -> usize {
        self.starts.0.lock().unwrap().len()
    }

    fn tabs(&self) -> Value {
        self.link.pages.list()["pages"].clone()
    }
}

struct AddOn(TransportHalves);

impl AddOn {
    async fn send(&mut self, frame: Value) {
        self.0.writer.send(frame.to_string()).await.unwrap();
    }

    async fn next(&mut self) -> Value {
        let TransportEvent::Frame(text) = timeout(Duration::from_secs(10), self.0.reader.recv()).await.expect("a frame in time") else {
            panic!("the core closed the connection")
        };
        serde_json::from_str(&text).unwrap()
    }

    async fn call(&mut self, method: &str, params: Value) {
        self.send(json!({"id":1,"method":method,"params":params})).await;
        let answer = self.next().await;
        assert!(answer["error"].is_null(), "{method}: {answer}");
    }

    /// The next request of this name. The list of sites comes whenever it changes, and is only to be answered.
    async fn asked(&mut self, name: &str) -> Value {
        loop {
            let frame = self.next().await;
            if frame["method"] == "host/browser/link/sites" && name != "link/sites" {
                self.answer(&frame, json!({})).await;
                continue;
            }
            assert_eq!(frame["method"], format!("host/browser/{name}"), "{frame}");
            return frame;
        }
    }

    async fn answer(&mut self, frame: &Value, result: Value) {
        self.send(json!({"id":frame["id"],"result":result})).await;
    }

    async fn shares(&mut self, page: &str) {
        let share = self.asked("page/share").await;
        assert_eq!(share["params"], json!({"pageId":page,"origin":SITE}));
        let facts = mixdog_browser_engine::fake::page_facts(page, 1);
        self.answer(&share, json!({"facts":facts})).await;
    }

    async fn opens(&mut self, page: &str) {
        let open = self.asked("link/open").await;
        assert_eq!(open["params"]["url"], PAGE);
        self.answer(&open, json!({"pageId":page,"origin":SITE,"title":"A"})).await;
        self.shares(page).await;
    }
}

/// Answers each question with the next of `answers`, and leaves it open where there is none.
struct Person {
    answers: Mutex<VecDeque<Value>>,
    asked: mpsc::UnboundedSender<ApprovalAsk>,
}

fn person(answers: impl IntoIterator<Item = Value>) -> (Arc<Person>, mpsc::UnboundedReceiver<ApprovalAsk>) {
    let (asked, questions) = mpsc::unbounded_channel();
    (Arc::new(Person { answers: Mutex::new(answers.into_iter().collect()), asked }), questions)
}

#[async_trait]
impl ApprovalGate for Person {
    async fn request(&self, ask: ApprovalAsk) -> ApprovalResolution {
        let _ = self.asked.send(ask);
        let answer = self.answers.lock().unwrap().pop_front();
        let Some(answer) = answer else { return std::future::pending().await };
        let decision: ToolApprovalDecision = serde_json::from_value(answer).unwrap();
        ApprovalResolution::Decided { decision, device: "phone".into(), connection_kind: ConnectionKind::Phone, at: 1 }
    }
}

fn page(letter: &str) -> String {
    letter.repeat(32)
}

#[tokio::test]
async fn a_closed_firefox_is_started_after_the_one_answer_and_a_kept_site_asks_no_more() {
    let run = Run::start().await;
    let (someone, mut questions) = person([json!({"approved":true,"remember":"always"})]);
    let first = async { run.ask(&someone, Some(PAGE)).await.unwrap() };
    let browser = async {
        let ask = questions.recv().await.unwrap();
        assert_eq!(ask.payload["target"], PAGE);
        assert_eq!(ask.remember, [ApprovalRemember::Always]);
        while run.started() == 0 {
            tokio::task::yield_now().await;
        }
        let mut add_on = run.firefox().await;
        add_on.opens(&page("a")).await;
        add_on
    };
    let (tab, mut add_on) = tokio::join!(first, browser);
    assert_eq!(tab, "p1");
    assert_eq!(*run.starts.0.lock().unwrap(), ["firefox"], "as the person starts it");
    assert_eq!(run.tabs()[0]["browser"], "firefox");
    assert_eq!(run.link.lock().list()["browsers"][0]["sites"], json!([SITE]));
    // The browser is there and the site is kept: neither a start nor a question.
    let again = page("b");
    let (tab, ()) = tokio::join!(run.ask(&someone, Some(PAGE)), add_on.opens(&again));
    assert_eq!((tab.unwrap().as_str(), run.started()), ("p2", 1));
    assert!(questions.try_recv().is_err());
}

#[tokio::test]
async fn a_site_that_is_refused_or_leads_elsewhere_gives_no_tab() {
    let run = Run::start().await;
    let (someone, _questions) = person([json!({"approved":false}), json!({"approved":true})]);
    assert!(run.ask(&someone, Some(PAGE)).await.unwrap_err().to_string().contains("did not allow this"));
    assert_eq!(run.started(), 0);
    let mut add_on = run.firefox().await;
    let elsewhere = async {
        let open = add_on.asked("link/open").await;
        add_on.answer(&open, json!({"origin":"https://sign-in.test"})).await;
    };
    let (answer, ()) = tokio::join!(run.ask(&someone, Some(PAGE)), elsewhere);
    assert!(answer.unwrap_err().to_string().contains("went to https://sign-in.test,"));
    assert_eq!(run.tabs(), json!([]));
    assert_eq!(run.link.lock().list()["browsers"][0]["sites"], json!([]), "once is once");
    assert!(run.link.lock().requests.is_empty());
}

#[tokio::test]
async fn an_older_add_on_is_told_from_a_page_that_fails() {
    let run = Run::start().await;
    let mut add_on = run.firefox().await;
    for (code, words) in [(-32601, "load it again"), (-32000, "The page did not load.")] {
        let (someone, _questions) = person([json!({"approved":true})]);
        let refuses = async {
            let open = add_on.asked("link/open").await;
            add_on.send(json!({"id":open["id"],"error":{"code":code,"message":"The page did not load."}})).await;
        };
        let (answer, ()) = tokio::join!(run.ask(&someone, Some(PAGE)), refuses);
        assert!(answer.unwrap_err().to_string().contains(words));
    }
}

#[tokio::test]
async fn the_tab_in_front_is_the_agents_only_after_the_person_has_agreed() {
    let run = Run::start().await;
    let nobody = person([]).0;
    assert!(run.ask(&nobody, None).await.unwrap_err().to_string().contains("not running"));
    let mut add_on = run.firefox().await;
    for (agrees, id) in [(false, page("a")), (true, page("b"))] {
        let (someone, mut questions) = person([json!({"approved":agrees})]);
        let shows = async {
            let current = add_on.asked("link/current").await;
            add_on.answer(&current, json!({"pageId":id,"origin":SITE,"title":"Inbox"})).await;
            let ask = questions.recv().await.unwrap();
            assert_eq!((ask.payload["target"].as_str(), ask.remember.len()), (Some("https://a.test\nInbox"), 0));
            assert_eq!(run.tabs(), json!([]));
            if agrees {
                add_on.shares(&id).await;
            } else {
                let back = add_on.asked("page/unshare").await;
                assert_eq!(back["params"]["pageId"], id);
                add_on.answer(&back, json!({})).await;
            }
        };
        let (answer, ()) = tokio::join!(run.ask(&someone, None), shows);
        assert_eq!(answer.is_ok(), agrees, "{answer:?}");
    }
    let tabs = run.tabs();
    assert_eq!(tabs[0]["browser"], "firefox");
    assert_eq!(tabs[0]["shared"]["origin"], SITE);
}

#[tokio::test]
async fn a_tab_that_goes_while_the_person_is_asked_ends_the_question() {
    let run = Run::start().await;
    let mut add_on = run.firefox().await;
    let (someone, mut questions) = person([]);
    let leaves = async {
        let current = add_on.asked("link/current").await;
        add_on.answer(&current, json!({"pageId":page("a"),"origin":SITE,"title":""})).await;
        questions.recv().await.unwrap();
        add_on.send(json!({"method":"host/browser/link/withdraw","params":{"pageId":page("a")}})).await;
    };
    let (answer, ()) = tokio::join!(run.ask(&someone, None), leaves);
    assert!(answer.unwrap_err().to_string().contains("before the person had answered"));
    assert!(run.link.lock().requests.is_empty());
}

#[tokio::test]
async fn an_automation_and_a_browser_that_is_off_raise_no_question() {
    let run = Run::start().await;
    let (someone, mut questions) = person([]);
    let call = CallApprovals { auto_approved: true, gate: someone.clone(), call_id: "call".into() };
    for url in [Some(PAGE), None] {
        let answer = with_call_approvals(call.clone(), run.link.open("bot", "bot", url)).await;
        assert!(answer.unwrap_err().to_string().contains("automation"));
    }
    run.link.lock().browsers[0].on = false;
    assert!(!run.link.available() && run.link.description().is_none());
    for url in [Some(PAGE), None] {
        assert!(run.ask(&someone, url).await.is_err());
    }
    assert!(questions.try_recv().is_err() && run.started() == 0);
}

#[tokio::test(start_paused = true)]
async fn a_firefox_that_runs_without_its_add_on_is_not_started_once_more() {
    let (link, starts, _dir) = fixture().await;
    {
        let mut state = link.lock();
        let firefox = BrowserLinkStatus { browser: Browser::Firefox, sites: vec![SITE.into()], ..state.browsers[0].clone() };
        state.browsers = vec![firefox];
        state.programs.insert(Browser::Firefox, "/installed/firefox".into());
    }
    starts.1.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut open = std::pin::pin!(link.open("lead", "lead", Some(PAGE)));
    while futures::poll!(&mut open).is_pending() && link.lock().silent.is_empty() {
        tokio::time::advance(Duration::from_secs(1)).await;
    }
    assert!(starts.0.lock().unwrap().is_empty());
    assert!(link.open("lead", "lead", Some(PAGE)).await.unwrap_err().to_string().contains("did not answer the last time"));
}

#[tokio::test]
async fn a_question_about_a_site_goes_when_firefox_is_switched_off() {
    let run = Run::start().await;
    let (someone, mut questions) = person([]);
    let off = async {
        questions.recv().await.unwrap();
        run.link.disable(Browser::Firefox).await;
        run.link.lock().browsers[0].on = true;
    };
    let (answer, ()) = tokio::join!(run.ask(&someone, Some(PAGE)), off);
    assert!(answer.unwrap_err().to_string().contains("cancelled"));
    assert!(run.started() == 0 && run.link.lock().requests.is_empty());
}

#[tokio::test]
async fn a_firefox_question_blocks_computer_use_until_dropped() {
    use mixdog_core_api::domain::computer::{ComputerAction, ComputerBackend, ComputerError, ComputerRequest};
    use mixdog_core_api::domain::mock::MockComputerBackend;
    use mixdog_core_session::session::secret_input::GatedComputerBackend;

    let run = Run::start().await;
    let computer = GatedComputerBackend::new(Arc::new(MockComputerBackend::default()), run.lock.clone());
    let act = || computer.run(ComputerRequest { action: ComputerAction::Act, input: json!({}) }, CancellationToken::new());
    let (someone, mut questions) = person([]);
    {
        let mut open = std::pin::pin!(run.ask(&someone, Some(PAGE)));
        tokio::select! {
            _ = questions.recv() => {},
            answer = &mut open => panic!("unexpected answer: {answer:?}"),
        }
        assert!(matches!(act().await, Err(ComputerError::Failed { code, .. }) if code == "human_only_approval_pending"));
    }
    assert!(act().await.is_ok());
}

#[tokio::test]
async fn the_domain_policy_refuses_the_front_tab_before_the_question() {
    let run = Run::start().await;
    let mut add_on = run.firefox().await;
    let (someone, mut questions) = person([json!({"approved":false})]);
    let shows = async {
        let current = add_on.asked("link/current").await;
        add_on.answer(&current, json!({"pageId":page("a"),"origin":"https://b.test","title":"Inbox"})).await;
        let back = add_on.asked("page/unshare").await;
        add_on.answer(&back, json!({})).await;
    };
    let (answer, ()) = tokio::join!(run.ask(&someone, None), shows);
    assert!(answer.unwrap_err().to_string().contains("navigation to b.test is blocked by the Browser Use domain policy"));
    assert!(questions.try_recv().is_err());
    assert_eq!(run.tabs(), json!([]));
}

#[tokio::test]
async fn a_queued_opening_stops_when_the_site_is_forgotten_or_firefox_restarted() {
    for forget in [true, false] {
        let run = Run::start().await;
        let (someone, _questions) = person([json!({"approved":true,"remember":"always"})]);
        let turn = run.link.openings[Browser::Firefox as usize].acquire().await.unwrap();
        let mut open = std::pin::pin!(run.ask(&someone, Some(PAGE)));
        while run.link.lock().list()["browsers"][0]["sites"] != json!([SITE]) {
            assert!(futures::poll!(&mut open).is_pending());
            tokio::task::yield_now().await;
        }
        if forget {
            run.link.forget(BrowserLinkForgetParams { browser: Browser::Firefox, origin: SITE.into() }).await.unwrap();
        } else {
            run.link.disable(Browser::Firefox).await;
            run.link.lock().browsers[0].on = true;
        }
        drop(turn);
        let answer = timeout(Duration::from_secs(1), open).await.expect("cancelled while queued");
        assert!(answer.unwrap_err().to_string().contains("cancelled"));
        assert_eq!(run.started(), 0);
    }
}

#[tokio::test]
async fn switching_off_before_the_save_cancels_always_allow() {
    let run = Run::start().await;
    let (someone, mut questions) = person([json!({"approved":true,"remember":"always"})]);
    let changing = run.link.changing.acquire().await.unwrap();
    let mut open = std::pin::pin!(run.ask(&someone, Some(PAGE)));
    tokio::select! {
        _ = questions.recv() => {},
        answer = &mut open => panic!("unexpected answer: {answer:?}"),
    }
    run.link.disable(Browser::Firefox).await;
    drop(changing);
    assert!(open.await.unwrap_err().to_string().contains("cancelled"));
    assert_eq!(run.link.lock().list()["browsers"][0]["sites"], json!([]));
}

#[tokio::test(start_paused = true)]
async fn a_queued_opening_does_not_start_a_silent_firefox_again() {
    let run = Run::start().await;
    let (someone, _questions) = person([json!({"approved":true}), json!({"approved":true})]);
    let mut first = std::pin::pin!(run.ask(&someone, Some(PAGE)));
    let mut second = std::pin::pin!(run.ask(&someone, Some(PAGE)));
    assert!(futures::poll!(&mut first).is_pending());
    tokio::time::advance(Duration::from_secs(50)).await;
    assert!(futures::poll!(&mut second).is_pending());
    tokio::time::advance(Duration::from_secs(10)).await;
    assert!(first.await.unwrap_err().to_string().contains("Firefox has started"));
    assert!(second.await.unwrap_err().to_string().contains("did not answer the last time"));
    assert_eq!(run.started(), 1);
}
