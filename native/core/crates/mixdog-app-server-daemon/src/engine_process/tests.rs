//! The supervisor's rules over a program and connections that are only pretended, on a clock the tests move.

use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;

use mixdog_core_api::call::CallContext;
use mixdog_core_api::call::WindowRole;
use mixdog_core_api::call::WindowScope;
use serde_json::json;
use tokio::task::JoinHandle;

use super::*;

/// What a started program does when nobody tells it to do anything.
#[derive(Clone, Copy, PartialEq)]
enum Manner {
    Claims,
    NeverClaims,
    EndsAtOnce,
    /// It claims, and does not end when it is asked to.
    Stays,
}

/// One started program.
struct Program {
    line: StartLine,
    ended: watch::Sender<Option<String>>,
    killed: AtomicBool,
}

impl Program {
    fn end(&self, words: &str) {
        self.ended.send_if_modified(|ended| ended.is_none() && ended.replace(words.to_owned()).is_none());
    }

    fn killed(&self) -> bool {
        self.killed.load(Ordering::SeqCst)
    }
}

struct World {
    manner: Mutex<Manner>,
    installed: AtomicBool,
    serves: AtomicBool,
    programs: Mutex<Vec<Arc<Program>>>,
    /// The connections of the programs that claimed, by their names.
    claims: watch::Sender<Vec<(String, ConnectionId)>>,
    next: AtomicU64,
    asked: Mutex<Vec<(String, Value)>>,
    /// The answer to a request for a page; without one the engine keeps silent.
    answer: Mutex<Option<Result<Value, HostError>>>,
    /// The engine hosts whose way in is open, and the number of ways there were.
    ways: Arc<Mutex<Vec<String>>>,
    given: AtomicU64,
    closed: Mutex<Vec<ConnectionId>>,
}

/// What a [`WayIn`] holds: with it goes the way of `host`.
struct Way {
    ways: Arc<Mutex<Vec<String>>>,
    host: String,
}

impl Drop for Way {
    fn drop(&mut self) {
        locked(&self.ways).retain(|host| *host != self.host);
    }
}

struct Child(Arc<Program>);

#[async_trait]
impl Started for Child {
    async fn ended(&mut self) -> String {
        self.0.ended.subscribe().wait_for(Option::is_some).await.unwrap().clone().unwrap()
    }

    fn kill(&self) {
        self.0.killed.store(true, Ordering::SeqCst);
        self.0.end("killed");
    }
}

#[async_trait]
impl Launcher for World {
    async fn find(&self) -> Option<PathBuf> {
        self.installed.load(Ordering::SeqCst).then(|| PathBuf::from("/engine/coy-engine"))
    }

    async fn start(&self, _: &Path, line: StartLine) -> Result<Box<dyn Started>, String> {
        let program = Arc::new(Program { line, ended: watch::Sender::new(None), killed: AtomicBool::new(false) });
        locked(&self.programs).push(program.clone());
        match *locked(&self.manner) {
            Manner::Claims | Manner::Stays => {
                let connection = ConnectionId(self.next.fetch_add(1, Ordering::SeqCst));
                self.claims.send_modify(|claims| claims.push((program.line.host_id.clone(), connection)));
            }
            Manner::EndsAtOnce => program.end("no display"),
            Manner::NeverClaims => {}
        }
        Ok(Box::new(Child(program)))
    }
}

#[async_trait]
impl Door for World {
    fn way_in(&self, host: &HostId) -> Option<WayIn> {
        self.serves.load(Ordering::SeqCst).then(|| {
            let host = host.as_str().to_owned();
            locked(&self.ways).push(host.clone());
            let token = format!("secret-{}", self.given.fetch_add(1, Ordering::SeqCst));
            WayIn { endpoint: "ws://127.0.0.1:1/rpc".to_owned(), token, held: Box::new(Way { ways: self.ways.clone(), host }) }
        })
    }

    async fn claimed(&self, host: &HostId) -> ConnectionId {
        let mut claims = self.claims.subscribe();
        let claims = claims.wait_for(|claims| claims.iter().any(|(name, _)| name == host.as_str())).await.unwrap();
        claims.iter().find(|(name, _)| name == host.as_str()).unwrap().1
    }

    async fn attach(&self, host: &HostId, params: Value) -> Result<Value, HostError> {
        locked(&self.asked).push((host.as_str().to_owned(), params));
        let answer = locked(&self.answer).clone();
        match answer {
            Some(answer) => answer,
            None => std::future::pending().await,
        }
    }

    fn close(&self, connection: ConnectionId) {
        locked(&self.closed).push(connection);
        if *locked(&self.manner) != Manner::Stays
            && let Some(program) = locked(&self.programs).last()
        {
            program.end("");
        }
    }
}

struct Rig {
    world: Arc<World>,
    engine: Arc<EngineSupervisor>,
    stop: CancellationToken,
}

impl Rig {
    fn new(manner: Manner) -> Self {
        mixdog_rt::testing::tokens();
        let world = Arc::new(World {
            manner: Mutex::new(manner),
            installed: AtomicBool::new(true),
            serves: AtomicBool::new(true),
            programs: Mutex::default(),
            claims: watch::Sender::new(Vec::new()),
            next: AtomicU64::new(1),
            asked: Mutex::default(),
            answer: Mutex::new(Some(Ok(page()))),
            ways: Arc::default(),
            given: AtomicU64::new(1),
            closed: Mutex::default(),
        });
        let stop = CancellationToken::new();
        let engine = EngineSupervisor::new(world.clone(), world.clone(), PathBuf::from("/data/engine/profile"), &stop);
        Self { world, engine, stop }
    }

    fn starts(&self) -> usize {
        locked(&self.world.programs).len()
    }

    fn program(&self) -> Arc<Program> {
        locked(&self.world.programs).last().unwrap().clone()
    }

    fn answers(&self, answer: Option<Result<Value, HostError>>) {
        *locked(&self.world.answer) = answer;
    }

    fn behaves(&self, manner: Manner) {
        *locked(&self.world.manner) = manner;
    }

    /// The engine hosts that a token lets in now.
    fn let_in(&self) -> Vec<String> {
        locked(&self.world.ways).clone()
    }

    /// The connection of the newest program.
    fn connection(&self) -> ConnectionId {
        self.world.claims.borrow().last().unwrap().1
    }

    async fn attach(&self) -> Result<BrowserSurfaceAttachResult, NoPage> {
        self.engine.attach(&wanted()).await
    }

    fn asking(&self) -> JoinHandle<Result<BrowserSurfaceAttachResult, NoPage>> {
        let engine = self.engine.clone();
        tokio::spawn(async move { engine.attach(&wanted()).await })
    }

    fn says_pages(&self, from: ConnectionId, count: u32) {
        let admitted = self.engine.notify(Method(PAGES), json!({ "count": count }), from);
        assert!(matches!(admitted, Admit::Accepted));
    }

    async fn call(&self, ctx: CallContext, params: Value) -> Result<Reply, CoreError> {
        self.engine.call(CoreRequest { method: Method(ATTACH), params, op: None, ctx }).await
    }
}

fn wanted() -> BrowserSurfaceAttachParams {
    BrowserSurfaceAttachParams { url: "http://localhost:3000/".into(), page_id: None }
}

fn page() -> Value {
    json!({ "pageId": "p1", "address": "127.0.0.1:4000", "token": "one-time" })
}

fn lost(detail: &str) -> Option<Result<Value, HostError>> {
    Some(Err(CoreError::CapabilityUnavailable { capability: "desktopHost".into(), detail: detail.into() }.into()))
}

/// Moves the clock on. What was due on the way has run.
async fn pass(time: Duration) {
    sleep(time).await;
    settle().await;
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

const SECOND: Duration = Duration::from_secs(1);

#[tokio::test(start_paused = true)]
async fn many_who_ask_at_once_share_one_start() {
    let rig = Rig::new(Manner::NeverClaims);
    let asking: Vec<_> = (0..8).map(|_| rig.asking()).collect();
    settle().await;
    assert_eq!(rig.starts(), 1);
    let line = rig.program().line.clone();
    assert_eq!((line.endpoint.as_str(), line.token.as_str()), ("ws://127.0.0.1:1/rpc", "secret-1"));
    assert_eq!((line.profile.as_str(), line.version.as_str()), ("/data/engine/profile", mixdog_rt::app_version()));
    // The claim of another program is not this one's.
    rig.world.claims.send_modify(|claims| claims.push(("engine-0".to_owned(), ConnectionId(70))));
    pass(5 * SECOND).await;
    assert!(asking.iter().all(|one| !one.is_finished()));
    rig.world.claims.send_modify(|claims| claims.push((line.host_id.clone(), ConnectionId(71))));
    for one in asking {
        assert_eq!(serde_json::to_value(one.await.unwrap().unwrap()).unwrap(), page());
    }
    assert_eq!(rig.attach().await.unwrap().page_id, "p1");
    assert_eq!(rig.starts(), 1, "it runs already");
    let asked = locked(&rig.world.asked).clone();
    assert_eq!(asked.len(), 9);
    assert!(asked.iter().all(|(host, params)| *host == line.host_id && *params == json!({ "url": "http://localhost:3000/" })));
}

/// Each start has a token of its own, for its own name, and nobody comes in with it once that start is over, however it ended.
#[tokio::test(start_paused = true)]
async fn the_way_in_lasts_as_long_as_the_start_it_was_made_for() {
    let nobody = Vec::<String>::new();
    let rig = Rig::new(Manner::Claims);
    let mut seen = Vec::new();
    let mut open = |rig: &Rig| {
        let line = rig.program().line.clone();
        assert_eq!(rig.let_in(), std::slice::from_ref(&line.host_id));
        assert!(!seen.contains(&line.token), "each start has a token of its own");
        seen.push(line.token);
    };
    assert!(rig.attach().await.is_ok());
    open(&rig);
    rig.program().end("crashed");
    settle().await;
    assert_eq!(rig.let_in(), nobody, "it went by itself");

    assert!(rig.attach().await.is_ok());
    open(&rig);
    rig.engine.connection_closed(rig.connection());
    pass(6 * SECOND).await;
    assert_eq!(rig.let_in(), nobody, "it lost its connection");

    assert!(rig.attach().await.is_ok());
    open(&rig);
    rig.says_pages(rig.connection(), 0);
    pass(21 * SECOND).await;
    assert_eq!(rig.let_in(), nobody, "nobody wanted it any more");

    rig.behaves(Manner::NeverClaims);
    let asking = rig.asking();
    pass(19 * SECOND).await;
    open(&rig);
    pass(2 * SECOND).await;
    assert!(asking.await.unwrap().is_err());
    assert_eq!(rig.let_in(), nobody, "it ran out of time");

    let rig = Rig::new(Manner::EndsAtOnce);
    assert!(rig.attach().await.is_err());
    assert_eq!(rig.let_in(), nobody, "it failed to start");

    for manner in [Manner::Stays, Manner::NeverClaims] {
        let rig = Rig::new(manner);
        let _asking = rig.asking();
        settle().await;
        assert_eq!(rig.let_in().len(), 1);
        rig.engine.stop().await;
        assert_eq!(rig.let_in(), nobody, "the core stopped");
    }
}

/// A program that cannot even be started leaves no token behind.
#[tokio::test(start_paused = true)]
async fn a_start_that_comes_to_nothing_lets_nobody_in() {
    struct Broken(Arc<World>);
    #[async_trait]
    impl Launcher for Broken {
        async fn find(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/engine"))
        }
        async fn start(&self, _: &Path, line: StartLine) -> Result<Box<dyn Started>, String> {
            assert_eq!(*locked(&self.0.ways), [line.host_id]);
            Err("not a program".into())
        }
    }
    let rig = Rig::new(Manner::Claims);
    let engine = EngineSupervisor::new(Arc::new(Broken(rig.world.clone())), rig.world.clone(), PathBuf::new(), &rig.stop);
    assert_eq!(engine.attach(&wanted()).await, Err(NoPage::FailedToStart("not a program".into())));
    assert_eq!(rig.let_in(), Vec::<String>::new());
}

/// Who asked first closes the window. The others still get their page.
#[tokio::test(start_paused = true)]
async fn a_start_outlives_the_one_who_asked_for_it() {
    let rig = Rig::new(Manner::NeverClaims);
    let (first, second) = (rig.asking(), rig.asking());
    settle().await;
    first.abort();
    pass(SECOND).await;
    rig.world.claims.send_modify(|claims| claims.push((rig.program().line.host_id.clone(), ConnectionId(1))));
    assert!(second.await.unwrap().is_ok());
    assert_eq!(rig.starts(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_program_that_does_not_claim_in_twenty_seconds_is_killed() {
    let rig = Rig::new(Manner::NeverClaims);
    let asking = rig.asking();
    pass(19 * SECOND).await;
    assert!(!asking.is_finished() && !rig.program().killed());
    pass(2 * SECOND).await;
    assert!(rig.program().killed());
    assert_eq!(asking.await.unwrap(), Err(NoPage::FailedToStart("It did not connect to the core within 20 seconds.\nkilled".into())));
    let _next = rig.asking();
    settle().await;
    assert_eq!(rig.starts(), 2, "the next one starts it again");
    let names: Vec<String> = locked(&rig.world.programs).iter().map(|program| program.line.host_id.clone()).collect();
    assert_ne!(names[0], names[1], "each start has a name of its own");
}

#[tokio::test(start_paused = true)]
async fn a_program_that_ends_before_the_claim_fails_the_start_with_its_words() {
    let rig = Rig::new(Manner::EndsAtOnce);
    let (first, second) = (rig.asking(), rig.asking());
    for one in [first, second] {
        assert_eq!(one.await.unwrap(), Err(NoPage::FailedToStart("no display".into())));
    }
    assert_eq!(rig.starts(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_program_that_went_by_itself_is_started_by_the_next_who_asks() {
    let rig = Rig::new(Manner::Claims);
    assert!(rig.attach().await.is_ok());
    rig.program().end("crashed");
    pass(300 * SECOND).await;
    assert_eq!(rig.starts(), 1, "nobody asks, nobody starts it");
    assert!(rig.attach().await.is_ok());
    assert_eq!(rig.starts(), 2);
}

/// The program goes while it opens a page: that one is told so, and does not make the next program open the same page.
#[tokio::test(start_paused = true)]
async fn a_program_that_goes_while_it_is_asked_tells_its_words() {
    let rig = Rig::new(Manner::Claims);
    rig.answers(None);
    let asking = rig.asking();
    settle().await;
    rig.answers(lost(CLAIMANT_CLOSED));
    let second = rig.asking();
    settle().await;
    // The connection is gone a moment before the program is.
    rig.engine.connection_closed(rig.connection());
    pass(SECOND).await;
    assert!(!second.is_finished() && !rig.program().killed());
    rig.program().end("crashed");
    assert_eq!(second.await.unwrap(), Err(NoPage::Ended("crashed".into())));
    assert_eq!(rig.starts(), 1);
    asking.abort();
}

/// Its connection is gone and it stays: it is killed after five seconds, and who asks meanwhile gets the next one's page.
#[tokio::test(start_paused = true)]
async fn a_program_without_its_connection_is_replaced() {
    let rig = Rig::new(Manner::Claims);
    assert!(rig.attach().await.is_ok());
    rig.engine.connection_closed(ConnectionId(99));
    pass(6 * SECOND).await;
    assert!(!rig.program().killed(), "that was another's connection");
    let first = rig.program();
    rig.engine.connection_closed(rig.connection());
    rig.answers(lost(NO_CLAIMANT));
    let asking = rig.asking();
    pass(4 * SECOND).await;
    assert!(!first.killed() && rig.starts() == 1);
    rig.answers(Some(Ok(page())));
    pass(2 * SECOND).await;
    assert!(first.killed());
    assert!(asking.await.unwrap().is_ok());
    assert_eq!(rig.starts(), 2);
}

/// Its connection lives and nothing answers: a page holds up its main thread, or the system has stopped it.
#[tokio::test(start_paused = true)]
async fn a_program_that_does_not_answer_is_replaced() {
    let rig = Rig::new(Manner::Stays);
    rig.answers(None);
    let asking = [rig.asking(), rig.asking()];
    pass(21 * SECOND).await;
    for asked in asking {
        assert_eq!(asked.await.unwrap(), Err(NoPage::TimedOut));
    }
    let silent = rig.program();
    rig.answers(Some(Ok(page())));
    let next = rig.asking();
    pass(3 * SECOND).await;
    assert!(!silent.killed() && rig.starts() == 1, "two would share one profile");
    pass(3 * SECOND).await;
    assert!(silent.killed());
    assert!(next.await.unwrap().is_ok());
    assert_eq!(rig.starts(), 2);
}

#[tokio::test(start_paused = true)]
async fn three_ends_in_a_minute_leave_it_alone_for_thirty_seconds() {
    let rig = Rig::new(Manner::EndsAtOnce);
    let failed = Err(NoPage::FailedToStart("no display".into()));
    // Two, and a third when the first is more than a minute ago: no pause.
    for wait in [40, 30, 0] {
        assert_eq!(rig.attach().await, failed);
        pass(wait * SECOND).await;
    }
    assert_eq!(rig.starts(), 3);
    // The second, the third and this one are within a minute.
    assert_eq!(rig.attach().await, failed);
    assert_eq!(rig.starts(), 4);
    rig.behaves(Manner::Claims);
    for _ in 0..2 {
        assert_eq!(rig.attach().await, failed, "told at once, with the last words");
        pass(14 * SECOND).await;
    }
    assert_eq!(rig.starts(), 4, "without another try");
    pass(3 * SECOND).await;
    assert!(rig.attach().await.is_ok());
}

/// Ends after the claim count as well: a page that brings the engine down brings it down again.
#[tokio::test(start_paused = true)]
async fn ends_after_the_claim_count_too() {
    let rig = Rig::new(Manner::Claims);
    for _ in 0..3 {
        assert!(rig.attach().await.is_ok());
        rig.program().end("crashed");
        settle().await;
    }
    assert_eq!(rig.attach().await, Err(NoPage::FailedToStart("crashed".into())));
    assert_eq!(rig.starts(), 3);
}

#[tokio::test(start_paused = true)]
async fn twenty_seconds_without_a_page_end_it() {
    let rig = Rig::new(Manner::Claims);
    assert!(rig.attach().await.is_ok());
    let connection = rig.connection();
    rig.says_pages(connection, 1);
    pass(600 * SECOND).await;
    assert!(locked(&rig.world.closed).is_empty(), "it has a page");
    rig.says_pages(connection, 0);
    pass(10 * SECOND).await;
    // Another client's word does not count, and the same word again does not begin the time anew.
    rig.says_pages(ConnectionId(99), 1);
    rig.says_pages(connection, 0);
    pass(9 * SECOND).await;
    assert!(locked(&rig.world.closed).is_empty());
    pass(2 * SECOND).await;
    assert_eq!(*locked(&rig.world.closed), [connection], "asked to end by the end of its connection");
    assert!(!rig.program().killed(), "it went");
    // That is no end by itself: however often, it is started again.
    for _ in 0..4 {
        assert!(rig.attach().await.is_ok());
        rig.says_pages(rig.connection(), 0);
        pass(21 * SECOND).await;
    }
    assert_eq!((rig.starts(), locked(&rig.world.closed).len()), (5, 5));
}

#[tokio::test(start_paused = true)]
async fn one_who_asks_keeps_it() {
    let rig = Rig::new(Manner::Claims);
    assert!(rig.attach().await.is_ok());
    rig.says_pages(rig.connection(), 0);
    pass(10 * SECOND).await;
    rig.answers(None);
    let asking = rig.asking();
    pass(15 * SECOND).await;
    assert!(locked(&rig.world.closed).is_empty(), "it is being asked for a page");
    asking.abort();
    pass(18 * SECOND).await;
    assert!(locked(&rig.world.closed).is_empty(), "the time begins with the last who asked");
    pass(3 * SECOND).await;
    assert_eq!(locked(&rig.world.closed).len(), 1);
}

/// An engine that does not tell its pages is not ended over one it gave.
#[tokio::test(start_paused = true)]
async fn an_engine_that_never_tells_its_pages_keeps_them() {
    let rig = Rig::new(Manner::Claims);
    assert!(rig.attach().await.is_ok());
    pass(3600 * SECOND).await;
    assert!(locked(&rig.world.closed).is_empty());
    // One that gave none has none.
    let rig = Rig::new(Manner::Claims);
    rig.answers(Some(Err(HostError::Rpc { code: -32602, message: "not of this computer".into(), data: None })));
    assert_eq!(rig.attach().await, Err(NoPage::Refused("not of this computer".into())));
    rig.answers(Some(Err(HostError::Rpc { code: -32603, message: "32 pages are open".into(), data: None })));
    assert_eq!(rig.attach().await, Err(NoPage::Failed("32 pages are open".into())));
    pass(21 * SECOND).await;
    assert_eq!(locked(&rig.world.closed).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_unused_program_that_stays_is_killed_and_the_next_waits_for_its_end() {
    let rig = Rig::new(Manner::Stays);
    assert!(rig.attach().await.is_ok());
    rig.says_pages(rig.connection(), 0);
    pass(21 * SECOND).await;
    let first = rig.program();
    assert_eq!(locked(&rig.world.closed).len(), 1);
    let asking = rig.asking();
    pass(3 * SECOND).await;
    assert!(!first.killed() && rig.starts() == 1, "two would share one profile");
    pass(2 * SECOND).await;
    assert!(first.killed());
    assert!(asking.await.unwrap().is_ok());
    assert_eq!(rig.starts(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_cores_end_takes_it_along() {
    // The core tells that it is ending before its stop steps run.
    let rig = Rig::new(Manner::Stays);
    assert!(rig.attach().await.is_ok());
    rig.stop.cancel();
    settle().await;
    assert!(rig.program().killed());
    assert_eq!(rig.attach().await, Err(NoPage::NotServing));
    rig.engine.stop().await;
    assert_eq!(rig.starts(), 1);

    // During a start.
    let rig = Rig::new(Manner::NeverClaims);
    let asking = rig.asking();
    settle().await;
    rig.engine.stop().await;
    assert!(rig.program().killed());
    assert_eq!(asking.await.unwrap(), Err(NoPage::NotServing));

    // With none running.
    let rig = Rig::new(Manner::Claims);
    rig.engine.stop().await;
    assert_eq!((rig.attach().await, rig.starts()), (Err(NoPage::NotServing), 0));
}

/// A program that not even the system ends holds the core for a second, no longer.
#[tokio::test(start_paused = true)]
async fn the_cores_end_waits_a_second_at_most() {
    struct Unkillable;
    #[async_trait]
    impl Started for Unkillable {
        async fn ended(&mut self) -> String {
            std::future::pending().await
        }
        fn kill(&self) {}
    }
    struct Starts;
    #[async_trait]
    impl Launcher for Starts {
        async fn find(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/engine"))
        }
        async fn start(&self, _: &Path, _: StartLine) -> Result<Box<dyn Started>, String> {
            Ok(Box::new(Unkillable))
        }
    }
    let rig = Rig::new(Manner::Claims);
    let engine = EngineSupervisor::new(Arc::new(Starts), rig.world.clone(), PathBuf::new(), &rig.stop);
    let asking = tokio::spawn({
        let engine = engine.clone();
        async move { engine.attach(&wanted()).await }
    });
    settle().await;
    let before = Instant::now();
    engine.stop().await;
    assert_eq!(before.elapsed(), SECOND);
    asking.abort();
}

#[tokio::test(start_paused = true)]
async fn a_core_without_the_program_or_without_a_way_in_says_so() {
    let rig = Rig::new(Manner::Claims);
    rig.world.serves.store(false, Ordering::SeqCst);
    assert_eq!(rig.attach().await, Err(NoPage::NotServing));
    rig.world.installed.store(false, Ordering::SeqCst);
    assert_eq!(rig.attach().await, Err(NoPage::NotInstalled));
    rig.engine.look().await;
    assert_eq!(rig.engine.capability(), CapabilityState::Unavailable { detail: "notInstalled".into() });
    rig.world.installed.store(true, Ordering::SeqCst);
    rig.engine.look().await;
    assert_eq!(rig.engine.capability(), CapabilityState::Available);
    assert_eq!(rig.starts(), 0);
}

/// The answer opens a page to whoever has it, so only a desktop of this computer gets one.
#[tokio::test(start_paused = true)]
async fn only_a_client_of_this_computer_gets_a_page() {
    let rig = Rig::new(Manner::Claims);
    let ctx = |origin| CallContext::connection(ConnectionId(9), origin, CancellationToken::new());
    let window = Some(WindowScope { id: "w1".into(), role: WindowRole::Main });
    for ctx in [ctx(Origin::Ssh), ctx(Origin::Relay), ctx(Origin::Local).with_window(window)] {
        assert!(matches!(rig.call(ctx, json!({ "url": "http://localhost/" })).await, Err(CoreError::PermissionDenied { .. })));
    }
    for params in [json!({}), json!({ "url": " " })] {
        assert!(matches!(rig.call(ctx(Origin::Local), params).await, Err(CoreError::InvalidParams { .. })));
    }
    assert_eq!(rig.starts(), 0);
    let Ok(Reply::Value(answer)) = rig.call(ctx(Origin::Local), json!({ "url": "http://localhost/", "pageId": "p0" })).await else { panic!("a page") };
    assert_eq!(answer, page());
    assert_eq!(locked(&rig.world.asked)[0].1, json!({ "url": "http://localhost/", "pageId": "p0" }));

    // One who goes while it waits is told nothing and holds nothing.
    rig.answers(None);
    let gone = CancellationToken::new();
    gone.cancel();
    let ctx = CallContext::connection(ConnectionId(9), Origin::Local, gone);
    assert_eq!(rig.call(ctx, json!({ "url": "http://localhost/" })).await.err(), Some(CoreError::ConnectionClosed));
}

/// What a client is told, and that no token is among it.
#[tokio::test(start_paused = true)]
async fn failures_are_told_by_code_and_without_the_token() {
    let told = |why: NoPage| match CoreError::from(why) {
        CoreError::CapabilityUnavailable { capability, detail } => format!("{capability} {detail}"),
        CoreError::DomainError { domain, code, message, .. } => format!("{domain} {} {}", code.unwrap(), message.unwrap()),
        other => panic!("{other:?}"),
    };
    assert_eq!(told(NoPage::NotInstalled), "browserEngine notInstalled");
    assert_eq!(told(NoPage::NotServing), "browserEngine notServing");
    assert_eq!(told(NoPage::FailedToStart("no display".into())), "browserEngine failedToStart no display");
    assert_eq!(told(NoPage::Ended("crashed".into())), "browserEngine ended crashed");
    assert_eq!(told(NoPage::TimedOut), "browserEngine timedOut The browser engine did not answer in time.");
    assert_eq!(told(NoPage::Refused("no".into())), "browserEngine refused no");
    assert_eq!(told(NoPage::Failed("no".into())), "browserEngine failed no");

    let rig = Rig::new(Manner::Claims);
    rig.answers(Some(Ok(json!({ "pageId": 1, "address": "127.0.0.1:4000", "token": "one-time" }))));
    let refused = rig.attach().await.unwrap_err();
    assert!(!format!("{refused:?} {}", told(refused.clone())).contains("one-time"));
    rig.answers(Some(Ok(json!(["one-time"]))));
    assert!(!format!("{:?}", rig.attach().await.unwrap_err()).contains("one-time"));
}
