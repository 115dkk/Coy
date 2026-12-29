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
    /// Of the engine of the web, where it is another.
    webs: Mutex<Option<Manner>>,
    name_servers: Mutex<Option<NameServers>>,
    installed: AtomicBool,
    downloaded: AtomicBool,
    serves: AtomicBool,
    programs: Mutex<Vec<Arc<Program>>>,
    /// The connections of the programs that claimed, by their names.
    claims: watch::Sender<Vec<(String, ConnectionId)>>,
    next: AtomicU64,
    asked: Mutex<Vec<(String, Value)>>,
    /// The answer to a request for a page; without one the engine keeps silent.
    answer: Mutex<Option<Result<Value, HostError>>>,
    /// Of a desktop's connection, which closes while the answer is on its way.
    closing: Mutex<Option<CancellationToken>>,
    /// The engine hosts whose way in is open, and the number of ways there were.
    ways: Arc<Mutex<Vec<String>>>,
    given: AtomicU64,
    closed: Mutex<Vec<ConnectionId>>,
    /// What was asked that names no page, with the folder of the engine's profile, and whether that program has ended well since.
    errands: Mutex<Vec<(String, &'static str, Value)>>,
    /// The answer to it. None: the program crashes over it.
    says: Mutex<Option<Result<Value, HostError>>>,
    /// The folders that were thrown away, how many programs there were by then that had not ended, and how often it fails first.
    thrown: Mutex<Vec<(PathBuf, usize)>>,
    clings: AtomicU64,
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

impl World {
    fn manner_of(&self, program: &Program) -> Manner {
        let webs = locked(&self.webs).filter(|_| program.line.shows == BrowserSurfaceEngine::Web);
        webs.unwrap_or(*locked(&self.manner))
    }

    fn connection_of(&self, program: &Program) -> Option<ConnectionId> {
        self.claims.borrow().iter().find(|(name, _)| *name == program.line.host_id).map(|(_, connection)| *connection)
    }
}

struct Child(Arc<Program>);

#[async_trait]
impl Started for Child {
    async fn ended(&mut self) -> String {
        self.0.ended.subscribe().wait_for(Option::is_some).await.unwrap().clone().unwrap()
    }

    fn went_well(&self) -> bool {
        // `World::close` ends it so.
        self.0.ended.borrow().as_deref() == Some("")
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

    async fn find_gecko(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/engine/coy-gecko"))
    }

    async fn gecko_folder(&self) -> Result<PathBuf, NoPage> {
        self.downloaded.load(Ordering::SeqCst).then(|| PathBuf::from("/data/engine/gecko-program/pin")).ok_or(NoPage::GeckoNotInstalled)
    }

    async fn name_servers(&self) -> Option<NameServers> {
        *locked(&self.name_servers)
    }

    async fn start(&self, _: &Path, line: StartLine) -> Result<Box<dyn Started>, String> {
        let program = Arc::new(Program { line, ended: watch::Sender::new(None), killed: AtomicBool::new(false) });
        locked(&self.programs).push(program.clone());
        match self.manner_of(&program) {
            Manner::Claims | Manner::Stays => {
                let connection = ConnectionId(self.next.fetch_add(1, Ordering::SeqCst));
                self.claims.send_modify(|claims| claims.push((program.line.host_id.clone(), connection)));
            }
            Manner::EndsAtOnce => program.end("no display"),
            Manner::NeverClaims => {}
        }
        Ok(Box::new(Child(program)))
    }

    async fn throw_away(&self, profile: &Path) -> Result<(), String> {
        let of_it = |program: &&Arc<Program>| Path::new(&program.line.profile) == profile;
        let alive = locked(&self.programs).iter().filter(of_it).filter(|program| program.ended.borrow().is_none()).count();
        if self.clings.try_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1)).is_ok() {
            return Err("it is in use".to_owned());
        }
        locked(&self.thrown).push((profile.to_owned(), alive));
        Ok(())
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
            Some(answer) => {
                if let Some(connection) = &*locked(&self.closing) {
                    connection.cancel();
                }
                answer
            }
            None => std::future::pending().await,
        }
    }

    async fn ask(&self, connection: ConnectionId, method: Method, params: Value) -> Result<Value, HostError> {
        let program = locked(&self.programs).iter().find(|program| self.connection_of(program) == Some(connection)).unwrap().clone();
        locked(&self.errands).push((engine_of(&program), method.as_str(), params));
        let says = locked(&self.says).clone();
        says.unwrap_or_else(|| {
            program.end("crashed");
            Err(CoreError::CapabilityUnavailable { capability: "desktopHost".into(), detail: CLAIMANT_CLOSED.into() }.into())
        })
    }

    fn close(&self, connection: ConnectionId) {
        locked(&self.closed).push(connection);
        let programs = locked(&self.programs);
        let its = programs.iter().find(|program| self.connection_of(program) == Some(connection));
        if let Some(program) = its.filter(|program| self.manner_of(program) != Manner::Stays) {
            program.end("");
        }
    }
}

/// By the folder of its profile below the core's: `agent`, `agent-gecko`, `web`, `gecko`.
fn engine_of(program: &Program) -> String {
    Path::new(&program.line.profile).parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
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
            webs: Mutex::default(),
            name_servers: Mutex::default(),
            installed: AtomicBool::new(true),
            downloaded: AtomicBool::new(true),
            serves: AtomicBool::new(true),
            programs: Mutex::default(),
            claims: watch::Sender::new(Vec::new()),
            next: AtomicU64::new(1),
            asked: Mutex::default(),
            answer: Mutex::new(Some(Ok(page()))),
            closing: Mutex::default(),
            ways: Arc::default(),
            given: AtomicU64::new(1),
            closed: Mutex::default(),
            errands: Mutex::default(),
            says: Mutex::new(Some(Ok(json!({ "put": 2 })))),
            thrown: Mutex::default(),
            clings: AtomicU64::new(0),
        });
        let stop = CancellationToken::new();
        let engine = EngineSupervisor::new(world.clone(), world.clone(), Path::new("/data/engine"), &stop);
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
        self.engine.attach(&wanted(), DESKTOP).await
    }

    fn asking(&self) -> JoinHandle<Result<BrowserSurfaceAttachResult, NoPage>> {
        self.asks(wanted(), DESKTOP)
    }

    fn asks(&self, wanted: BrowserSurfaceAttachParams, from: ConnectionId) -> JoinHandle<Result<BrowserSurfaceAttachResult, NoPage>> {
        let engine = self.engine.clone();
        tokio::spawn(async move { engine.attach(&wanted, from).await })
    }

    /// The desktop on the connection `from` gets the page `id`.
    async fn gives(&self, id: &str, wanted: BrowserSurfaceAttachParams, from: ConnectionId) {
        self.answers(Some(Ok(page_called(id))));
        assert_eq!(self.engine.attach(&wanted, from).await.unwrap().page_id, id);
    }

    async fn closes(&self, id: &str, from: ConnectionId) {
        let ctx = CallContext::connection(from, Origin::Local, CancellationToken::new());
        let answer = self.engine.call(CoreRequest { method: Method(CLOSE), params: json!({ "pageId": id }), op: None, ctx }).await;
        let Ok(Reply::Value(answer)) = answer else { panic!("an answer") };
        assert_eq!(answer, json!({}));
    }

    /// Whether the newest program was asked to end.
    fn sent_away(&self) -> bool {
        locked(&self.world.closed).contains(&self.connection())
    }

    fn network_is(&self, number: u64) {
        *locked(&self.world.name_servers) = Some(NameServers { device: 1, number });
    }

    fn says_pages(&self, from: ConnectionId, count: u32) {
        let admitted = self.engine.notify(Method(PAGES), json!({ "count": count }), from);
        assert!(matches!(admitted, Admit::Accepted));
    }

    async fn call(&self, ctx: CallContext, params: Value) -> Result<Reply, CoreError> {
        self.engine.call(CoreRequest { method: Method(ATTACH), params, op: None, ctx }).await
    }
}

/// The connection of the desktop where only one asks. No program's has its number.
const DESKTOP: ConnectionId = ConnectionId(1000);
const ANOTHER: ConnectionId = ConnectionId(1001);

fn wanted() -> BrowserSurfaceAttachParams {
    BrowserSurfaceAttachParams { url: "http://localhost:3000/".into(), engine: BrowserSurfaceEngine::Here, page_id: None }
}

fn of_the_web() -> BrowserSurfaceAttachParams {
    BrowserSurfaceAttachParams { url: "https://example.com/".into(), engine: BrowserSurfaceEngine::Web, page_id: None }
}

fn again(id: &str) -> BrowserSurfaceAttachParams {
    BrowserSurfaceAttachParams { page_id: Some(id.into()), ..wanted() }
}

fn page() -> Value {
    page_called("p1")
}

fn page_called(id: &str) -> Value {
    json!({ "pageId": id, "address": "127.0.0.1:4000", "token": "one-time" })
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
    assert_eq!((Path::new(&line.profile), line.version.as_str()), (Path::new("/data/engine/profile"), mixdog_rt::app_version()));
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
        async fn throw_away(&self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        async fn start(&self, _: &Path, line: StartLine) -> Result<Box<dyn Started>, String> {
            assert_eq!(*locked(&self.0.ways), [line.host_id]);
            Err("not a program".into())
        }
    }
    let rig = Rig::new(Manner::Claims);
    let engine = EngineSupervisor::new(Arc::new(Broken(rig.world.clone())), rig.world.clone(), Path::new(""), &rig.stop);
    assert_eq!(engine.attach(&wanted(), DESKTOP).await, Err(NoPage::FailedToStart("not a program".into())));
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
async fn only_gecko_has_a_minute_to_claim() {
    let rig = Rig::new(Manner::NeverClaims);
    let web = rig.asks(of_the_web(), DESKTOP);
    let gecko = rig.asks(gecko_page(), DESKTOP);
    pass(21 * SECOND).await;
    assert!(web.is_finished());
    assert_eq!(web.await.unwrap(), Err(NoPage::FailedToStart("It did not connect to the core within 20 seconds.\nkilled".into())));
    pass(38 * SECOND).await;
    assert!(!gecko.is_finished());
    pass(2 * SECOND).await;
    assert!(gecko.is_finished());
    assert_eq!(gecko.await.unwrap(), Err(NoPage::FailedToStart("It did not connect to the core within 60 seconds.\nkilled".into())));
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
    // The core tells that it is ending before its stop steps run. An engine with a page has the time to write what the page has stored.
    let rig = Rig::new(Manner::Claims);
    assert!(rig.attach().await.is_ok());
    rig.engine.stop().await;
    assert!(rig.sent_away() && rig.program().ended.borrow().is_some());
    assert!(!rig.program().killed());

    // One that does not end by itself is killed.
    let rig = Rig::new(Manner::Stays);
    assert!(rig.attach().await.is_ok());
    rig.stop.cancel();
    pass(SECOND).await;
    assert!(rig.sent_away() && !rig.program().killed());
    pass(SECOND).await;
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

/// A program that not even the system ends holds the core for three seconds, no longer.
#[tokio::test(start_paused = true)]
async fn the_cores_end_waits_three_seconds_at_most() {
    struct Unkillable;
    #[async_trait]
    impl Started for Unkillable {
        async fn ended(&mut self) -> String {
            std::future::pending().await
        }
        fn went_well(&self) -> bool {
            false
        }
        fn kill(&self) {}
    }
    struct Starts;
    #[async_trait]
    impl Launcher for Starts {
        async fn find(&self) -> Option<PathBuf> {
            Some(PathBuf::from("/engine"))
        }
        async fn throw_away(&self, _: &Path) -> Result<(), String> {
            Ok(())
        }
        async fn start(&self, _: &Path, _: StartLine) -> Result<Box<dyn Started>, String> {
            Ok(Box::new(Unkillable))
        }
    }
    let rig = Rig::new(Manner::Claims);
    let engine = EngineSupervisor::new(Arc::new(Starts), rig.world.clone(), Path::new(""), &rig.stop);
    let asking = tokio::spawn({
        let engine = engine.clone();
        let (here, web) = (wanted(), of_the_web());
        async move { tokio::join!(engine.attach(&here, DESKTOP), engine.attach(&web, DESKTOP)) }
    });
    settle().await;
    let before = Instant::now();
    engine.stop().await;
    assert_eq!(before.elapsed(), 3 * SECOND, "for both together");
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
    for ctx in [ctx(Origin::Ssh), ctx(Origin::Relay), ctx(Origin::Local).with_window(Some(WindowScope { id: "w1".into(), role: WindowRole::Main }))] {
        let close = CoreRequest { method: Method(CLOSE), params: json!({ "pageId": "p1" }), op: None, ctx };
        let Err(CoreError::PermissionDenied { method, .. }) = rig.engine.call(close).await else { panic!("refused") };
        assert_eq!(&*method, CLOSE);
    }
    for params in [json!({}), json!({ "url": " " }), json!({ "url": "http://localhost/", "engine": "there" })] {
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
    assert_eq!(told(NoPage::GeckoNotInstalled), "browserEngine geckoNotInstalled");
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

/// Each has a program, a name, a token and a folder of its own, and is told what it shows. The core says to neither what the other is asked.
#[tokio::test(start_paused = true)]
async fn the_web_has_an_engine_of_its_own() {
    let rig = Rig::new(Manner::Claims);
    rig.gives("p1", wanted(), DESKTOP).await;
    rig.gives("w1", of_the_web(), DESKTOP).await;
    rig.gives("w2", of_the_web(), DESKTOP).await;
    let lines: Vec<StartLine> = locked(&rig.world.programs).iter().map(|program| program.line.clone()).collect();
    let [here, web] = lines.as_slice() else { panic!("{lines:?}") };
    assert_eq!((here.shows, Path::new(&here.profile)), (BrowserSurfaceEngine::Here, Path::new("/data/engine/profile")));
    assert_eq!((web.shows, Path::new(&web.profile)), (BrowserSurfaceEngine::Web, Path::new("/data/engine/web/profile")));
    assert!(here.host_id != web.host_id && here.token != web.token);
    let asked = locked(&rig.world.asked).clone();
    let address = json!({ "url": "https://example.com/", "engine": "web" });
    let expected = [(&here.host_id, json!({ "url": "http://localhost:3000/" })), (&web.host_id, address.clone()), (&web.host_id, address)];
    assert_eq!(asked, expected.map(|(host, params)| (host.clone(), params)));

    // What the one says of its pages is not said of the other's, and the one that has none goes alone.
    let connections: Vec<ConnectionId> = rig.world.claims.borrow().iter().map(|(_, connection)| *connection).collect();
    rig.says_pages(connections[0], 1);
    rig.says_pages(connections[1], 0);
    pass(21 * SECOND).await;
    assert_eq!(*locked(&rig.world.closed), [connections[1]]);
    assert_eq!(rig.let_in(), std::slice::from_ref(&here.host_id));
    // Nor is the end of the one's connection the other's.
    rig.gives("w3", of_the_web(), DESKTOP).await;
    rig.engine.connection_closed(connections[0]);
    pass(6 * SECOND).await;
    assert!(locked(&rig.world.programs)[0].killed() && !rig.program().killed());

    rig.gives("p2", wanted(), DESKTOP).await;
    assert_eq!(rig.let_in().len(), 2);
    rig.engine.stop().await;
    assert_eq!(rig.let_in(), Vec::<String>::new());
    assert_eq!(rig.engine.attach(&of_the_web(), DESKTOP).await, Err(NoPage::NotServing));
}

/// A site that brings its engine down again and again takes no page of the person's own from them.
#[tokio::test(start_paused = true)]
async fn an_engine_that_keeps_failing_is_left_alone_and_the_other_serves() {
    let rig = Rig::new(Manner::Claims);
    *locked(&rig.world.webs) = Some(Manner::EndsAtOnce);
    let failed = Err(NoPage::FailedToStart("no display".into()));
    rig.gives("p1", wanted(), DESKTOP).await;
    for _ in 0..4 {
        assert_eq!(rig.engine.attach(&of_the_web(), DESKTOP).await, failed);
        rig.gives("p2", wanted(), DESKTOP).await;
    }
    assert_eq!(rig.starts(), 4, "one that serves, and three tries");
    // It has a start to come as well, while the other one is left alone.
    let here = locked(&rig.world.programs)[0].clone();
    here.end("crashed");
    settle().await;
    rig.gives("p3", wanted(), DESKTOP).await;
    assert_eq!(rig.engine.attach(&of_the_web(), DESKTOP).await, failed);
    assert_eq!(rig.starts(), 5);

    // One that never comes holds up nobody but those who ask for it.
    *locked(&rig.world.webs) = Some(Manner::NeverClaims);
    pass(31 * SECOND).await;
    let waits = rig.asks(of_the_web(), DESKTOP);
    settle().await;
    rig.gives("p4", wanted(), DESKTOP).await;
    assert!(!waits.is_finished());
}

/// An engine that a page has taken over says that it has a page for as long as it likes. The desktops know better.
#[tokio::test(start_paused = true)]
async fn an_engine_goes_when_no_desktop_has_a_page_of_it_whatever_it_says() {
    let rig = Rig::new(Manner::Claims);
    rig.gives("p1", wanted(), DESKTOP).await;
    rig.gives("p2", wanted(), ANOTHER).await;
    rig.says_pages(rig.connection(), 2);
    rig.closes("p1", DESKTOP).await;
    rig.closes("p9", DESKTOP).await;
    pass(600 * SECOND).await;
    assert!(!rig.sent_away(), "another desktop has a page");
    rig.closes("p2", ANOTHER).await;
    // It insists, and counts up and down. The time does not begin anew with that, nor with a page that is closed once more.
    for count in [2, 1, 0, 1, 7] {
        pass(3 * SECOND).await;
        rig.says_pages(rig.connection(), count);
        rig.closes("p2", ANOTHER).await;
    }
    pass(4 * SECOND).await;
    assert!(!rig.sent_away());
    pass(2 * SECOND).await;
    assert!(rig.sent_away() && !rig.program().killed());
    assert_eq!(rig.starts(), 1);
    rig.gives("p1", wanted(), DESKTOP).await;
    assert_eq!(rig.starts(), 2);
}

/// A page that nobody was given is nobody's: the engine says that it has one before a desktop ever got it.
#[tokio::test(start_paused = true)]
async fn a_page_that_reached_no_desktop_keeps_no_engine() {
    let rig = Rig::new(Manner::Claims);
    rig.answers(Some(Ok(json!({ "pageId": "p1" }))));
    assert!(rig.attach().await.is_err(), "an answer nobody can read");
    rig.says_pages(rig.connection(), 1);
    pass(21 * SECOND).await;
    assert!(rig.sent_away());

    // The desktop goes while it asks.
    let rig = Rig::new(Manner::Claims);
    rig.answers(None);
    let asking = rig.asking();
    settle().await;
    rig.says_pages(rig.connection(), 1);
    asking.abort();
    pass(21 * SECOND).await;
    assert!(rig.sent_away());

    // Or its connection closes at the moment the page comes, and its end was told before the page was noted.
    let rig = Rig::new(Manner::Claims);
    rig.engine.connection_closed(DESKTOP);
    let ctx = CallContext::connection(DESKTOP, Origin::Local, CancellationToken::new());
    *locked(&rig.world.closing) = Some(ctx.cancel.clone());
    assert_eq!(rig.call(ctx, json!({ "url": "http://localhost/" })).await.err(), Some(CoreError::ConnectionClosed));
    assert_eq!(locked(&rig.world.asked).len(), 1, "the page came");
    rig.says_pages(rig.connection(), 1);
    pass(21 * SECOND).await;
    assert!(rig.sent_away());
}

/// With a desktop's connection go its pages. Twenty seconds are enough for it to come back and ask for them again.
#[tokio::test(start_paused = true)]
async fn a_desktop_that_comes_back_finds_its_page_and_one_that_does_not_leaves_none() {
    let rig = Rig::new(Manner::Claims);
    rig.gives("p1", wanted(), DESKTOP).await;
    rig.says_pages(rig.connection(), 1);
    rig.engine.connection_closed(DESKTOP);
    pass(19 * SECOND).await;
    assert!(!rig.sent_away());
    rig.gives("p1", again("p1"), ANOTHER).await;
    pass(600 * SECOND).await;
    assert!(!rig.sent_away() && rig.starts() == 1, "it is the new connection's");

    // It comes back before anybody has seen that its old connection is gone, which then takes nothing along.
    let third = ConnectionId(1002);
    rig.gives("p1", again("p1"), third).await;
    rig.engine.connection_closed(ANOTHER);
    pass(600 * SECOND).await;
    assert!(!rig.sent_away());

    // The engine has given the page up meanwhile and gives another. The one before is gone with that.
    rig.gives("p2", again("p1"), third).await;
    rig.closes("p2", third).await;
    pass(21 * SECOND).await;
    assert!(rig.sent_away());

    rig.gives("p1", wanted(), DESKTOP).await;
    rig.gives("p2", wanted(), DESKTOP).await;
    rig.says_pages(rig.connection(), 2);
    rig.engine.connection_closed(DESKTOP);
    pass(21 * SECOND).await;
    assert!(rig.sent_away(), "nobody came back");
}

/// The desktops of today say nothing of a page that is closed. Then the engine's word ends it, as it always has.
#[tokio::test(start_paused = true)]
async fn a_desktop_that_never_closes_its_pages_leaves_it_to_the_engine() {
    let rig = Rig::new(Manner::Claims);
    for (id, count) in [("p1", 1), ("p2", 2), ("p3", 3)] {
        rig.gives(id, wanted(), DESKTOP).await;
        rig.says_pages(rig.connection(), count);
    }
    for count in [2, 1] {
        rig.says_pages(rig.connection(), count);
        pass(600 * SECOND).await;
        assert!(!rig.sent_away());
    }
    rig.says_pages(rig.connection(), 0);
    pass(19 * SECOND).await;
    assert!(!rig.sent_away());
    // A page opened in the last second counts, though three are noted that are long gone.
    rig.gives("p4", wanted(), DESKTOP).await;
    rig.says_pages(rig.connection(), 1);
    pass(600 * SECOND).await;
    assert!(!rig.sent_away());
    rig.says_pages(rig.connection(), 0);
    pass(21 * SECOND).await;
    assert!(rig.sent_away() && rig.starts() == 1);
}

/// The list of name servers was replaced, and the engine of the web can read only the one that was there when it started.
#[tokio::test(start_paused = true)]
async fn after_a_change_of_the_network_the_web_gets_a_new_engine_once_no_page_is_open() {
    let rig = Rig::new(Manner::Claims);
    rig.network_is(1);
    rig.gives("w1", of_the_web(), DESKTOP).await;
    rig.says_pages(rig.connection(), 1);
    rig.network_is(2);
    rig.gives("w2", of_the_web(), DESKTOP).await;
    assert_eq!(rig.starts(), 1, "a page is open, and stays");
    rig.closes("w1", DESKTOP).await;
    rig.closes("w2", DESKTOP).await;
    pass(SECOND).await;
    assert!(!rig.sent_away(), "nobody asks");
    let first = rig.program();
    rig.gives("w3", of_the_web(), DESKTOP).await;
    assert_eq!(rig.starts(), 2);
    assert!(first.ended.borrow().is_some() && !first.killed(), "it was asked to end, and nothing waited for a time to pass");

    // The same list, and one that nobody can find just now, are no reason. The new one knows the second list.
    rig.closes("w3", DESKTOP).await;
    rig.gives("w4", of_the_web(), DESKTOP).await;
    rig.closes("w4", DESKTOP).await;
    *locked(&rig.world.name_servers) = None;
    rig.gives("w5", of_the_web(), DESKTOP).await;
    assert_eq!(rig.starts(), 2);
    // By the engine's word no page is open either.
    rig.says_pages(rig.connection(), 0);
    rig.network_is(3);
    let many: Vec<_> = (0..4).map(|_| rig.asks(of_the_web(), DESKTOP)).collect();
    for one in many {
        assert!(one.await.unwrap().is_ok());
    }
    assert_eq!(rig.starts(), 3, "one for all");

    // That is no end by itself: however often, it is started again.
    for number in 4..9 {
        rig.says_pages(rig.connection(), 0);
        rig.network_is(number);
        rig.gives("w6", of_the_web(), DESKTOP).await;
    }
    assert_eq!(rig.starts(), 8);
    // What this computer serves is found without them.
    rig.gives("p1", wanted(), DESKTOP).await;
    rig.closes("p1", DESKTOP).await;
    rig.network_is(20);
    rig.gives("p2", wanted(), DESKTOP).await;
    assert_eq!(rig.starts(), 9);
}

/// The next one waits for the end of the one before here as well: they share the folder.
#[tokio::test(start_paused = true)]
async fn an_engine_that_does_not_know_the_names_and_stays_is_killed_before_the_next() {
    let rig = Rig::new(Manner::Stays);
    rig.network_is(1);
    rig.gives("w1", of_the_web(), DESKTOP).await;
    rig.closes("w1", DESKTOP).await;
    rig.network_is(2);
    let asking = rig.asks(of_the_web(), DESKTOP);
    pass(4 * SECOND).await;
    assert!(rig.sent_away() && !rig.program().killed() && rig.starts() == 1);
    pass(2 * SECOND).await;
    assert!(asking.await.unwrap().is_ok());
    assert!(locked(&rig.world.programs)[0].killed());
    assert_eq!(rig.starts(), 2);
}

#[tokio::test(start_paused = true)]
async fn what_pages_have_stored_is_thrown_away_once_the_programs_are_gone() {
    let rig = Rig::new(Manner::Claims);
    let folders = ["gecko/profile", "profile", "web/profile"].map(|name| PathBuf::from("/data/engine").join(name));
    let thrown = || {
        let mut thrown = std::mem::take(&mut *locked(&rig.world.thrown));
        thrown.sort();
        thrown
    };
    let gone = folders.clone().map(|folder| (folder, 0));
    // Without a program, and by the request as a desktop makes it.
    let clear = || async {
        let ctx = CallContext::connection(DESKTOP, Origin::Local, CancellationToken::new());
        rig.engine.call(CoreRequest { method: Method(CLEAR), params: json!({}), op: None, ctx }).await
    };
    assert!(matches!(clear().await, Ok(Reply::Value(answer)) if answer == json!({})));
    assert_eq!((thrown(), rig.starts()), (gone.to_vec(), 0));

    rig.gives("a", wanted(), DESKTOP).await;
    rig.gives("b", of_the_web(), ANOTHER).await;
    assert_eq!(rig.starts(), 2);
    // Somebody asks while it is done, and gets a page of a new program.
    let clearing = tokio::spawn({
        let engine = rig.engine.clone();
        async move { engine.clear().await }
    });
    settle().await;
    let asked = rig.asking();
    clearing.await.unwrap().unwrap();
    assert_eq!(thrown(), gone, "no program is there while its folder goes");
    asked.await.unwrap().unwrap();
    assert_eq!(rig.starts(), 3);
    assert!(locked(&rig.engine.here.state).ends.is_empty(), "that counts as no end by itself");
}

#[tokio::test(start_paused = true)]
async fn a_program_that_stays_is_killed_before_its_folder_goes_and_one_that_starts_is_waited_for() {
    let rig = Rig::new(Manner::Stays);
    rig.gives("a", wanted(), DESKTOP).await;
    rig.engine.clear().await.unwrap();
    assert!(rig.program().killed());
    assert!(locked(&rig.world.thrown).iter().all(|(_, alive)| *alive == 0));

    rig.behaves(Manner::NeverClaims);
    let asked = rig.asking();
    settle().await;
    rig.engine.clear().await.unwrap();
    assert!(matches!(asked.await.unwrap(), Err(NoPage::FailedToStart(_))));
    assert!(locked(&rig.world.thrown).iter().all(|(_, alive)| *alive == 0));
}

#[tokio::test(start_paused = true)]
async fn a_file_that_is_still_held_is_tried_again_and_a_page_comes_afterwards_all_the_same() {
    let rig = Rig::new(Manner::Claims);
    rig.world.clings.store(5, Ordering::SeqCst);
    rig.engine.clear().await.unwrap();
    rig.world.clings.store(1000, Ordering::SeqCst);
    assert_eq!(rig.engine.clear().await, Err(NoPage::Failed("it is in use".into())));
    rig.attach().await.unwrap();
}

fn gecko_page() -> BrowserSurfaceAttachParams {
    BrowserSurfaceAttachParams { engine: BrowserSurfaceEngine::Gecko, ..of_the_web() }
}

#[tokio::test(start_paused = true)]
async fn a_gecko_page_uses_the_web_rule_but_its_own_host_token_and_profile() {
    let rig = Rig::new(Manner::Claims);
    rig.world.downloaded.store(false, Ordering::SeqCst);
    rig.engine.look().await;
    assert_eq!(rig.engine.gecko_capability(), CapabilityState::Available);
    for _ in 0..4 {
        assert_eq!(rig.engine.attach(&gecko_page(), DESKTOP).await, Err(NoPage::GeckoNotInstalled));
    }
    assert_eq!(rig.starts(), 0);
    rig.world.downloaded.store(true, Ordering::SeqCst);
    rig.gives("servo", of_the_web(), DESKTOP).await;
    let web = rig.program();
    rig.gives("gecko", gecko_page(), ANOTHER).await;
    let gecko = rig.program();
    assert_ne!(gecko.line.host_id, web.line.host_id);
    assert_ne!(gecko.line.token, web.line.token);
    assert_eq!(gecko.line.shows, BrowserSurfaceEngine::Web);
    assert_eq!(Path::new(&gecko.line.profile), Path::new("/data/engine/gecko/profile"));
    assert_eq!(gecko.line.gecko.as_deref(), Some(Path::new("/data/engine/gecko-program/pin")));
    assert!(json!(&web.line).get("gecko").is_none());
    assert_eq!(locked(&rig.world.asked)[1].1["engine"], "web");
    rig.closes("gecko", ANOTHER).await;
    pass(21 * SECOND).await;
    assert_eq!(rig.let_in(), std::slice::from_ref(&web.line.host_id));
    rig.gives("again", gecko_page(), ANOTHER).await;
    rig.engine.connection_closed(ANOTHER);
    pass(21 * SECOND).await;
    assert_eq!(rig.let_in(), std::slice::from_ref(&web.line.host_id));
    rig.gives("third", gecko_page(), DESKTOP).await;
    rig.engine.clear().await.unwrap();
    assert!(rig.let_in().is_empty());
    assert!(locked(&rig.world.thrown).iter().any(|(folder, alive)| folder.ends_with("gecko/profile") && *alive == 0));
    rig.gives("last", gecko_page(), DESKTOP).await;
    rig.engine.stop().await;
    assert!(rig.let_in().is_empty());
    assert_eq!(rig.engine.attach(&gecko_page(), DESKTOP).await, Err(NoPage::NotServing));
}

#[tokio::test(start_paused = true)]
async fn a_pause_after_failed_gecko_starts_does_not_stop_servo() {
    let rig = Rig::new(Manner::EndsAtOnce);
    for _ in 0..4 {
        assert!(matches!(rig.engine.attach(&gecko_page(), DESKTOP).await, Err(NoPage::FailedToStart(_))));
    }
    assert_eq!(rig.starts(), 3);
    rig.behaves(Manner::Claims);
    rig.gives("servo", of_the_web(), DESKTOP).await;
    assert!(matches!(rig.engine.attach(&gecko_page(), DESKTOP).await, Err(NoPage::FailedToStart(_))));
    pass(31 * SECOND).await;
    rig.gives("gecko", gecko_page(), DESKTOP).await;
    assert_eq!(rig.starts(), 5);
}

#[tokio::test(start_paused = true)]
async fn only_the_local_desktop_can_manage_gecko() {
    let rig = Rig::new(Manner::Claims);
    let ctx = |origin| CallContext::connection(DESKTOP, origin, CancellationToken::new());
    for method in [gecko::READ, gecko::INSTALL, gecko::CANCEL, gecko::REMOVE] {
        let window = Some(WindowScope { id: "w1".into(), role: WindowRole::Main });
        for ctx in [ctx(Origin::Ssh), ctx(Origin::Relay), ctx(Origin::Local).with_window(window)] {
            let req = CoreRequest { method: Method(method), params: json!({}), op: None, ctx };
            assert!(matches!(rig.engine.call(req).await, Err(CoreError::PermissionDenied { .. })));
        }
    }
}

pub(super) fn rig_for_download() -> Arc<EngineSupervisor> {
    Rig::new(Manner::Claims).engine
}

#[path = "sign_in_tests.rs"]
mod sign_ins;
