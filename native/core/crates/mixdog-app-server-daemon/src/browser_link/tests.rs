use super::*;
mod firefox;
use mixdog_app_protocol::limits::Limits;
use mixdog_app_server_client::{
    Connector, Target,
    discovery::Endpoint,
    ws::{FixedEndpoint, WsConnector},
};
use mixdog_app_server_transport::{
    ConnectionHub, Transport,
    websocket::{BearerAuth, EngineTokens, ListenerOrigin, WebSocketListener},
};

fn configured() -> Registry {
    Registry {
        browsers: vec![BrowserLinkStatus { browser: Browser::Chrome, on: true, found: true, joined: 0, folder: None, sites: vec![] }],
        ..Default::default()
    }
}
fn params() -> BrowserLinkJoinParams {
    BrowserLinkJoinParams { browser: Browser::Chrome, version: "1.0.0".into(), protocol: PROTOCOL }
}
fn offered() -> HostBrowserLinkOfferParams {
    HostBrowserLinkOfferParams { always: false, page_id: "a".repeat(32), url: "https://A.test:443/path?private".into(), title: "Page".into() }
}
fn door() -> CoreDoor {
    let hub = ConnectionHub::new(Limits::default()).unwrap();
    let door = CoreDoor::new(Outgoing::new());
    door.open(1234, EngineTokens::new(hub.clone()), hub);
    door
}

#[tokio::test]
async fn token_opens_exactly_one_socket() {
    mixdog_rt::testing::tokens();
    let hub = ConnectionHub::new(Limits::default()).unwrap();
    let tokens = EngineTokens::new(hub.clone());
    let auth = BearerAuth::new("local").with_engines(tokens.clone());
    let mut listener = WebSocketListener::bind("127.0.0.1:0".parse().unwrap(), hub.clone(), auth, ListenerOrigin::Loopback).await.unwrap();
    let port = listener.local_addr().port();
    let door = CoreDoor::new(Outgoing::new());
    door.open(port, tokens, hub);
    let mut registry = configured();
    let ticket = registry.join(&door, params()).unwrap();
    let connector = WsConnector::new(Arc::new(FixedEndpoint(Endpoint { port, token: ticket.token })));
    let target = Target { id: "local".into() };
    let _client = connector.open(&target).await.unwrap();
    let _first = listener.accept().await.unwrap();
    assert!(connector.open(&target).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn eight_tickets_wait_but_claimed_hosts_do_not_expire() {
    let door = door();
    let mut registry = configured();
    let first = registry.join(&door, params()).unwrap();
    assert!(registry.claim(ConnectionId(1), &json!(first.host_id)));
    assert!(!registry.claim(ConnectionId(2), &json!(first.host_id)));
    let mut id = Value::Null;
    for _ in 0..8 {
        id = json!(registry.join(&door, params()).unwrap().host_id);
    }
    assert!(registry.join(&door, params()).is_err());
    tokio::time::advance(LIFETIME).await;
    assert!(!registry.claim(ConnectionId(2), &id));
    assert_eq!(registry.hosts.len(), 1);
    assert_eq!(registry.list()["browsers"][0]["joined"], 1);
    assert!(registry.join(&door, params()).is_ok());
}

#[test]
fn offers_are_scoped_to_the_connection_and_revoked_at_switch_off() {
    let door = door();
    let mut registry = configured();
    let a = ConnectionId(1);
    let b = ConnectionId(2);
    assert!(!registry.offer(a, offered()));
    for from in [a, b] {
        let ticket = registry.join(&door, params()).unwrap();
        assert!(registry.claim(from, &json!(ticket.host_id)));
        assert!(registry.offer(from, offered()));
    }
    let rows = registry.list();
    assert_ne!(rows["offers"][0]["offerId"], rows["offers"][1]["offerId"]);
    assert_eq!(rows["offers"][0]["origin"], "https://a.test");
    assert!(!rows.to_string().contains("private"));
    let pending = registry.offers[1].clone();
    registry.remove(a, Some(&pending.page));
    assert!(!pending.revoked.is_cancelled());
    registry.browsers[0].on = false;
    assert!(!registry.offer(a, offered()));
    assert!(registry.join(&door, params()).is_err());
    registry.remove(b, None);
    assert!(pending.revoked.is_cancelled());
    assert!(registry.offers.is_empty());
}

#[test]
fn firefox_ignores_always_and_retryable_offers_remain_visible() {
    let mut state = configured();
    state.browsers[0].browser = Browser::Firefox;
    let ticket = state.join(&door(), BrowserLinkJoinParams { browser: Browser::Firefox, ..params() }).unwrap();
    let from = ConnectionId(1);
    assert!(state.claim(from, &json!(ticket.host_id)));
    assert!(state.offer(from, HostBrowserLinkOfferParams { always: true, ..offered() }));
    let id = state.offers[0].row.offer_id.clone();
    state.offers[0].answering = true;
    assert_eq!(state.list()["offers"][0]["always"], false);
    state.finish(&id, true);
    assert!(!state.offers[0].answering);
    state.finish(&id, false);
    assert!(state.offers.is_empty());
}

#[test]
fn a_switch_or_credentials_never_become_a_browser_argument() {
    for url in ["--app=https://a.test", "https://user@a.test", "https://:p@a.test", "file:///a", "javascript:alert(0)"] {
        assert_eq!(address(url), None);
    }
    assert_eq!(address("https://A.test:443/a --switch").unwrap(), "https://a.test/a%20--switch");
}

struct People;
#[async_trait]
impl mixdog_services::memory::tool::MemoryCallers for People {
    async fn memory_caller(&self, thread: &mixdog_protocol::ThreadId) -> Value {
        if thread.as_str() == "bot" { json!({"kind":"agent"}) } else { json!({"kind":"human"}) }
    }
    async fn runtime_owner(&self, thread: &mixdog_protocol::ThreadId) -> String {
        thread.as_str().into()
    }
}

#[derive(Default)]
struct Starts(Mutex<Vec<String>>, std::sync::atomic::AtomicBool);
impl launch::Launch for Starts {
    fn start(&self, program: &Path, arg: Option<&str>) -> std::io::Result<()> {
        assert_eq!(program, Path::new(if arg.is_some() { "/installed/chrome" } else { "/installed/firefox" }));
        self.0.lock().unwrap().push(arg.unwrap_or("firefox").into());
        Ok(())
    }
    fn runs(&self, program: &Path) -> bool {
        assert_eq!(program, Path::new("/installed/firefox"));
        self.1.load(std::sync::atomic::Ordering::SeqCst)
    }
}

use mixdog_core_session::session::secret_input::{CardHolds, HumanOnlyLock, TakeoverHold, TakeoverHolds};

impl TakeoverHolds for People {
    fn hold(&self, _: &mixdog_core_api::ids::ThreadId) -> TakeoverHold {
        TakeoverHold::default()
    }

    fn screen(&self) -> Option<String> {
        None
    }
}

fn human_only() -> Arc<HumanOnlyLock> {
    Arc::new(HumanOnlyLock::new(Arc::new(People)))
}

async fn linked(outgoing: Arc<Outgoing>, door: Arc<CoreDoor>, lock: Arc<HumanOnlyLock>) -> (Arc<BrowserLink>, Arc<Starts>, tempfile::TempDir) {
    let t = mixdog_rt::testing::tokens();
    let dir = tempfile::tempdir().unwrap();
    let lanes = mixdog_core_config::config::ConfigLanes { read: t.interactive_io, write: t.durability_io };
    let publisher = Arc::new(mixdog_core_api::mock::MockStatePublisher::default());
    let (config, _) = Config::open(dir.path().join("config.json"), publisher, lanes).await.unwrap();
    let pages = crate::agent_pages::test_directory_of(outgoing.clone());
    pages.test_callers(Arc::new(People));
    let system = System::new(dir.path(), Path::new("/coyd"));
    let starts = Arc::new(Starts::default());
    let link = Arc::new_cyclic(|weak| BrowserLink {
        access: BrowserAccess { cards: Arc::new(CardHolds::new(lock)), urls: crate::compose_browser_engine::url_policy(&|_| Some("a.test".into())) },
        state: Arc::new(Mutex::new(configured())),
        config,
        door,
        outgoing,
        pages,
        system,
        io: t.maintenance_io,
        changing: Semaphore::new(1),
        publishing: Semaphore::new(1),
        launch: starts.clone(),
        openings: std::array::from_fn(|_| Semaphore::new(1)),
        joined: Default::default(),
        stop: CancellationToken::new(),
        weak: weak.clone(),
    });
    link.pages.bind_links(Arc::downgrade(&link));
    (link, starts, dir)
}

async fn fixture() -> (Arc<BrowserLink>, Arc<Starts>, tempfile::TempDir) {
    let (link, starts, dir) = linked(Outgoing::new(), Arc::new(door()), human_only()).await;
    link.lock().programs.insert(Browser::Chrome, "/installed/chrome".into());
    link.save_site(Browser::Chrome, "https://a.test", true).await.unwrap();
    for (id, browser) in [(1, Browser::Chrome), (2, Browser::Edge)] {
        let mut state = link.lock();
        if id == 2 {
            let edge = BrowserLinkStatus { browser, ..state.browsers[0].clone() };
            state.browsers.push(edge);
        }
        let ticket = state.join(&*link.door, BrowserLinkJoinParams { browser, ..params() }).unwrap();
        assert!(state.claim(ConnectionId(id), &json!(ticket.host_id)));
    }
    (link, starts, dir)
}

fn app(site: &str) -> HostBrowserLinkOpenedParams {
    HostBrowserLinkOpenedParams { page_id: "f".repeat(32), url: site.into(), title: "app".into() }
}

#[tokio::test]
async fn only_a_live_opening_of_this_browser_and_site_can_claim_one_window() {
    let (link, starts, _dir) = fixture().await;
    let site = "https://a.test";
    let from = ConnectionId(1);
    link.lock().opened(from, app(site));
    assert!(link.lock().requests.is_empty());
    assert!(link.open("bot", "bot", Some(site)).await.is_err());
    assert!(link.pages.own_sites("bot", "bot").await.is_none());
    assert!(link.open("lead", "lead", Some("https://b.test")).await.unwrap_err().to_string().contains("https://a.test (Chrome)"));
    assert!(starts.0.lock().unwrap().is_empty());
    let mut first = std::pin::pin!(link.open("lead", "lead", Some(site)));
    assert!(futures::poll!(&mut first).is_pending());
    assert_eq!(*starts.0.lock().unwrap(), ["--app=https://a.test/"]);
    link.lock().opened(ConnectionId(2), app(site));
    assert!(futures::poll!(&mut first).is_pending());
    link.lock().opened(from, app("https://b.test/secret"));
    assert!(first.await.unwrap_err().to_string().contains("The site went to https://b.test,"));
    {
        let mut next = std::pin::pin!(link.open("lead", "lead", Some(site)));
        assert!(futures::poll!(&mut next).is_pending());
        let mut state = link.lock();
        state.opened(from, app(site));
        let mut second = app(site);
        second.page_id = "b".repeat(32);
        state.opened(from, second);
        assert!(state.reserved(from, &"f".repeat(32)));
        assert!(!state.reserved(from, &"b".repeat(32)));
    }
    link.lock().opened(from, app(site));
    assert!(link.lock().requests.is_empty());
    assert!(link.pages.list()["pages"].as_array().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn one_window_that_leads_elsewhere_is_told_from_the_site_that_comes_later_and_from_two() {
    let (link, _starts, _dir) = fixture().await;
    let site = "https://a.test";
    let from = ConnectionId(1);
    let elsewhere = |id: &str| HostBrowserLinkOpenedParams { page_id: id.repeat(32), url: String::new(), title: String::new() };
    link.lock().opened(from, elsewhere("a"));
    for (strays, words) in [(vec!["a"], "went to another address"), (vec!["a", "b"], "did not answer")] {
        let mut open = std::pin::pin!(link.open("lead", "lead", Some(site)));
        assert!(futures::poll!(&mut open).is_pending());
        for id in strays {
            link.lock().opened(from, elsewhere(id));
        }
        tokio::time::advance(Duration::from_secs(24)).await;
        assert!(futures::poll!(&mut open).is_pending());
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(open.await.unwrap_err().to_string().contains(words));
    }
    // A sign-in that needs nobody comes back to the site.
    let mut open = std::pin::pin!(link.open("lead", "lead", Some(site)));
    assert!(futures::poll!(&mut open).is_pending());
    link.lock().opened(from, elsewhere("a"));
    link.lock().opened(from, app(site));
    assert!(link.lock().reserved(from, &"f".repeat(32)));
}

#[tokio::test(start_paused = true)]
async fn the_page_of_an_opening_that_was_given_up_is_closed_when_it_comes_after_all() {
    let (link, _starts, _dir) = fixture().await;
    let site = "https://a.test";
    let from = ConnectionId(1);
    for (after, closes) in [(59, true), (60, false)] {
        assert!(link.lock().opened(from, app(site)).is_none(), "nobody has asked for it");
        let mut open = std::pin::pin!(link.open("lead", "lead", Some(site)));
        assert!(futures::poll!(&mut open).is_pending());
        tokio::time::advance(Duration::from_secs(25)).await;
        assert!(open.await.unwrap_err().to_string().contains("did not answer"));
        tokio::time::advance(Duration::from_secs(after)).await;
        assert!(link.lock().opened(from, app("https://b.test")).is_none());
        assert_eq!(link.lock().opened(from, app(site)).is_some(), closes);
        assert!(link.lock().opened(from, app(site)).is_none(), "one window for one opening");
    }
}

#[tokio::test(start_paused = true)]
async fn a_browser_without_its_extension_is_not_started_again_and_again() {
    let (link, starts, _dir) = fixture().await;
    let site = "https://a.test";
    link.lock().remove(ConnectionId(1), None);
    link.lock().hosts.clear();
    let mut open = std::pin::pin!(link.open("lead", "lead", Some(site)));
    assert!(futures::poll!(&mut open).is_pending());
    tokio::time::advance(Duration::from_secs(25)).await;
    assert!(open.await.unwrap_err().to_string().contains("extension did not answer"));
    assert!(link.open("lead", "lead", Some(site)).await.unwrap_err().to_string().contains("did not answer the last time"));
    assert_eq!(starts.0.lock().unwrap().len(), 1);
    {
        let mut state = link.lock();
        let ticket = state.join(&*link.door, params()).unwrap();
        assert!(state.claim(ConnectionId(3), &json!(ticket.host_id)));
    }
    let mut open = std::pin::pin!(link.open("lead", "lead", Some(site)));
    assert!(futures::poll!(&mut open).is_pending());
    assert_eq!(starts.0.lock().unwrap().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn concurrent_starts_queue_and_core_shutdown_stops_the_wait() {
    let (link, starts, _dir) = fixture().await;
    let site = "https://a.test";
    let mut first = std::pin::pin!(link.open("lead", "lead", Some(site)));
    let mut second = std::pin::pin!(link.open("other", "other", Some(site)));
    assert!(futures::poll!(&mut first).is_pending());
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(futures::poll!(&mut second).is_pending());
    assert_eq!(starts.0.lock().unwrap().len(), 1);
    tokio::time::advance(Duration::from_secs(24)).await;
    assert!(first.await.unwrap_err().to_string().contains("extension did not answer"));
    assert!(futures::poll!(&mut second).is_pending());
    assert_eq!(starts.0.lock().unwrap().len(), 2);
    // The one that has waited still has its whole time.
    tokio::time::advance(Duration::from_secs(24)).await;
    assert!(futures::poll!(&mut second).is_pending());
    link.stop.cancel();
    assert!(second.await.is_err());
    assert!(link.lock().requests.is_empty());
}
