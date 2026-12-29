//! Taking a sign-in over, from a Firefox that a test has written to the end of an engine that is only pretended (ADR 0057). The clock is the real
//! one, for files are read and written on threads of their own.

use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignIn;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInTarget as Target;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInsForgetParams;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInsTakeParams;
use mixdog_app_protocol::v2::browser_sign_ins::BrowserSignInsTakeResult;
use mixdog_app_server::Outgoing;
use mixdog_fsio as fs;
use mixdog_fsio::Unlaned;

use super::*;
use crate::sign_ins::SignIns;
use crate::sign_ins::firefox::tests::signed_in;

const PUT: &str = "host/browser/signIns/put";
const FORGET: &str = "host/browser/signIns/forget";

struct Signing {
    rig: Rig,
    service: Arc<SignIns>,
    data: tempfile::TempDir,
}

impl Signing {
    /// Without Gecko, unless a test has it downloaded.
    async fn new(manner: Manner) -> Self {
        let rig = Rig::new(manner);
        rig.world.downloaded.store(false, Ordering::SeqCst);
        let data = tempfile::tempdir().unwrap();
        let service = Self::open(&rig, data.path()).await;
        Self { rig, service, data }
    }

    async fn open(rig: &Rig, data: &Path) -> Arc<SignIns> {
        let places = signed_in(&data.join("home"));
        SignIns::open(data, Outgoing::new(), rig.engine.clone(), places, mixdog_rt::testing::tokens().maintenance_io).await
    }

    async fn takes(&self, site: &str, targets: &[Target]) -> Result<BrowserSignInsTakeResult, CoreError> {
        self.service.take(BrowserSignInsTakeParams { site: site.into(), targets: targets.to_vec() }).await
    }

    async fn forgets(&self, target: Target) {
        self.service.forget(BrowserSignInsForgetParams { site: "a.test".into(), target }).await.unwrap();
    }

    async fn taken(&self) -> Vec<BrowserSignIn> {
        self.service.read().await.unwrap().taken
    }

    /// Each engine that was asked, and what.
    fn errands(&self) -> Vec<(String, &'static str)> {
        locked(&self.rig.world.errands).iter().map(|(engine, method, _)| (engine.clone(), *method)).collect()
    }

    fn says(&self, says: Option<Result<Value, HostError>>) {
        *locked(&self.rig.world.says) = says;
    }

    fn ended_well(&self) -> Vec<bool> {
        locked(&self.rig.world.programs).iter().map(|program| program.ended.borrow().as_deref() == Some("")).collect()
    }

    /// An agent opens a page.
    async fn agent_opens(&self) {
        let wanted = BrowserSurfaceAttachParams { engine: BrowserSurfaceEngine::Agent, ..of_the_web() };
        self.rig.engine.open(&wanted, None).await.unwrap();
    }

    fn note(&self) -> String {
        fs::read_to_string(&Unlaned, self.data.path().join("sign-ins/taken.json")).unwrap_or_default()
    }
}

fn code(answer: Result<impl std::fmt::Debug, CoreError>) -> String {
    match answer {
        Err(CoreError::DomainError { domain, code: Some(code), .. }) if &*domain == "browser/signIns" => code.to_string(),
        other => panic!("{other:?}"),
    }
}

async fn eventually(mut holds: impl AsyncFnMut() -> bool) {
    timeout(Duration::from_secs(10), async {
        while !holds().await {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("it never came");
}

#[tokio::test]
async fn an_engine_is_started_given_the_cookies_ended_well_and_then_it_is_noted() {
    let signing = Signing::new(Manner::Claims).await;
    let before = signing.service.read().await.unwrap();
    assert!(before.firefox && before.taken.is_empty());
    let taken = signing.takes("https://www.a.test/login", &[Target::Agents]).await.unwrap();
    assert_eq!((taken.site.as_str(), taken.cookies, taken.targets), ("a.test", 2, vec![Target::Agents]));
    assert_eq!(signing.errands(), [("agent".to_owned(), PUT)]);
    assert_eq!(signing.ended_well(), [true]);
    let params = locked(&signing.rig.world.errands)[0].2.clone();
    assert_eq!(params["cookies"].as_array().unwrap().len(), 2, "those of the other site stay with Firefox");
    assert_eq!((&params["cookies"][0]["name"], &params["cookies"][0]["value"]), (&json!("user"), &json!("value-of-user")));
    let rows = signing.taken().await;
    assert_eq!((rows.len(), rows[0].site.as_str(), &rows[0].targets, rows[0].pending), (1, "a.test", &vec![Target::Agents], false));
    // The note says so to the next core too, and has nothing of the cookies in it.
    let note = signing.note();
    assert!(note.contains("a.test") && !note.contains("value") && !note.contains("user") && !note.contains("session"), "{note}");
    assert_eq!(Signing::open(&signing.rig, signing.data.path()).await.read().await.unwrap().taken, rows);
}

#[tokio::test]
async fn both_targets_get_it_in_each_engine_that_is_installed() {
    let signing = Signing::new(Manner::Claims).await;
    signing.rig.world.downloaded.store(true, Ordering::SeqCst);
    signing.takes("a.test", &[Target::Person, Target::Agents, Target::Person]).await.unwrap();
    let asked: Vec<_> = signing.errands().into_iter().map(|(engine, _)| engine).collect();
    assert_eq!(asked, ["agent", "agent-gecko", "web", "gecko"]);
    let rows = signing.taken().await;
    assert_eq!((rows.len(), &rows[0].targets), (1, &vec![Target::Agents, Target::Person]));
}

#[tokio::test]
async fn an_engine_that_dies_over_it_leaves_no_note() {
    let signing = Signing::new(Manner::Claims).await;
    signing.says(None);
    assert_eq!(code(signing.takes("a.test", &[Target::Agents]).await), "engine");
    assert!(signing.taken().await.is_empty() && signing.note().is_empty());
}

/// It answers, and then has to be killed: Servo has written nothing.
#[tokio::test]
async fn an_engine_that_does_not_end_well_has_not_kept_it() {
    let signing = Signing::new(Manner::Stays).await;
    let taking = tokio::spawn({
        let service = signing.service.clone();
        async move { service.take(BrowserSignInsTakeParams { site: "a.test".into(), targets: vec![Target::Agents] }).await }
    });
    eventually(async || !signing.errands().is_empty()).await;
    sleep(Duration::from_millis(300)).await;
    assert!(signing.taken().await.is_empty(), "it is not said before it is sure");
    assert_eq!(code(taking.await.unwrap()), "engine");
    assert!(signing.rig.program().killed() && signing.taken().await.is_empty());
}

/// Gecko writes by itself, so it may have kept what it took before it failed. The person is told that it failed, and has a row to take it away by.
#[tokio::test]
async fn what_an_engine_may_have_kept_can_be_seen_and_taken_away() {
    let signing = Signing::new(Manner::Claims).await;
    signing.rig.world.downloaded.store(true, Ordering::SeqCst);
    let refused = HostError::Rpc { code: -32000, message: "value-of-user".into(), data: None };
    signing.says(Some(Err(refused)));
    let error = signing.takes("a.test", &[Target::Agents]).await.unwrap_err();
    assert!(!format!("{error:?}").contains("value"), "{error:?}");
    assert_eq!(code(Err::<(), _>(error)), "engine");
    assert_eq!(signing.errands(), [("agent".to_owned(), PUT)], "the next engine is not asked");
    assert_eq!(signing.taken().await.len(), 1, "Servo ended well after it, and may have written a part");
    signing.says(Some(Ok(json!({}))));
    signing.forgets(Target::Agents).await;
    assert!(signing.taken().await.is_empty());
}

#[tokio::test]
async fn an_engine_that_has_none_of_them_afterwards_has_not_taken_it() {
    let signing = Signing::new(Manner::Claims).await;
    signing.says(Some(Ok(json!({ "put": 0 }))));
    assert_eq!(code(signing.takes("a.test", &[Target::Agents]).await), "engine");
    assert!(signing.taken().await.is_empty());
}

#[tokio::test]
async fn what_is_wrong_with_the_wish_is_said_by_its_own_name() {
    let signing = Signing::new(Manner::Claims).await;
    for typed in ["co.kr", "127.0.0.1", "localhost", "fileserver", ""] {
        assert_eq!(code(signing.takes(typed, &[Target::Agents]).await), "badSite", "{typed}");
    }
    assert_eq!(code(signing.takes("c.test", &[Target::Agents]).await), "nothing");
    assert!(matches!(signing.takes("a.test", &[]).await, Err(CoreError::InvalidParams { .. })));
    fs::remove_dir_all(&Unlaned, signing.data.path().join("home")).unwrap();
    assert_eq!(code(signing.takes("a.test", &[Target::Agents]).await), "noFirefox");
    assert!(!signing.service.read().await.unwrap().firefox);
    assert_eq!(signing.rig.starts(), 0, "no engine is started for any of this");
}

#[tokio::test]
async fn one_is_taken_over_at_a_time() {
    let signing = Signing::new(Manner::Claims).await;
    let alone = signing.service.alone().await;
    assert_eq!(code(signing.takes("a.test", &[Target::Agents]).await), "busy");
    drop(alone);
    assert!(signing.takes("a.test", &[Target::Agents]).await.is_ok());
}

/// Its pages stay, and Servo writes when it ends. Until then the row says so, also when it did not end well.
#[tokio::test]
async fn an_engine_with_pages_open_gets_it_there_and_is_left() {
    for ends_well in [true, false] {
        let signing = Signing::new(Manner::Claims).await;
        signing.agent_opens().await;
        assert_eq!(signing.takes("a.test", &[Target::Agents]).await.unwrap().cookies, 2);
        assert!(signing.rig.starts() == 1 && signing.ended_well() == [false], "the page is still there");
        assert!(signing.taken().await[0].pending);
        if ends_well {
            signing.rig.engine.connection_closed(signing.rig.connection());
            signing.rig.program().end("");
            eventually(async || !signing.taken().await[0].pending).await;
        } else {
            signing.rig.program().end("crashed");
            sleep(Duration::from_millis(300)).await;
            assert!(signing.taken().await[0].pending);
        }
        assert_eq!(signing.note().contains("\"written\": false"), !ends_well);
    }
}

/// The next core reads the note that this one has left.
#[tokio::test]
async fn what_an_engine_writes_at_the_cores_end_is_noted_before_the_core_is_gone() {
    for (manner, pending) in [(Manner::Claims, false), (Manner::Stays, true)] {
        let signing = Signing::new(manner).await;
        signing.agent_opens().await;
        signing.takes("a.test", &[Target::Agents]).await.unwrap();
        assert!(signing.taken().await[0].pending);
        signing.rig.engine.stop().await;
        let next = Rig::new(Manner::Claims);
        let rows = Signing::open(&next, signing.data.path()).await.read().await.unwrap().taken;
        assert_eq!((rows.len(), rows[0].pending), (1, pending));
    }
}

#[tokio::test]
async fn a_site_is_forgotten_by_the_engines_of_one_target() {
    let signing = Signing::new(Manner::Claims).await;
    signing.takes("a.test", &[Target::Agents, Target::Person]).await.unwrap();
    locked(&signing.rig.world.errands).clear();
    signing.says(Some(Ok(json!({}))));
    signing.forgets(Target::Agents).await;
    let asked = signing.errands();
    assert!(!asked.is_empty() && asked.iter().all(|asked| *asked == ("agent".to_owned(), FORGET)), "{asked:?}");
    assert_eq!(locked(&signing.rig.world.errands)[0].2, json!({ "site": "a.test" }));
    assert_eq!(signing.taken().await[0].targets, [Target::Person]);
    signing.forgets(Target::Person).await;
    assert!(signing.taken().await.is_empty() && !signing.note().contains("a.test"), "nothing is left of the name either");
}

/// Servo forgets in memory. If it is killed then, what it wrote before is what the next one reads, and that one is told again before its first page.
#[tokio::test]
async fn a_site_that_was_taken_away_does_not_come_back_with_the_next_engine() {
    let signing = Signing::new(Manner::Claims).await;
    signing.takes("a.test", &[Target::Agents]).await.unwrap();
    signing.agent_opens().await;
    signing.says(Some(Ok(json!({}))));
    signing.forgets(Target::Agents).await;
    assert!(signing.taken().await.is_empty(), "the person has taken it away");
    signing.rig.program().end("crashed");
    eventually(async || signing.rig.let_in().is_empty()).await;
    locked(&signing.rig.world.errands).clear();
    let pages_before = locked(&signing.rig.world.asked).len();
    // Another core reads the same note.
    let rig = Rig::new(Manner::Claims);
    let _again = Signing::open(&rig, signing.data.path()).await;
    let wanted = BrowserSurfaceAttachParams { engine: BrowserSurfaceEngine::Agent, ..of_the_web() };
    for _ in 0..2 {
        rig.engine.open(&wanted, None).await.unwrap();
    }
    assert_eq!(locked(&rig.world.errands).iter().map(|(_, method, _)| *method).collect::<Vec<_>>(), [FORGET], "once for each program");
    assert_eq!(pages_before, locked(&signing.rig.world.asked).len());
    // It ends well, and the note is at rest.
    rig.engine.connection_closed(rig.connection());
    rig.program().end("");
    eventually(async || !signing.note().contains("a.test")).await;
}

/// The one who takes it again wants it.
#[tokio::test]
async fn a_site_that_is_taken_again_is_not_forgotten_by_the_next_engine() {
    let signing = Signing::new(Manner::Claims).await;
    signing.agent_opens().await;
    signing.says(Some(Ok(json!({}))));
    signing.forgets(Target::Agents).await;
    signing.rig.program().end("crashed");
    eventually(async || signing.rig.let_in().is_empty()).await;
    signing.says(Some(Ok(json!({ "put": 2 }))));
    signing.takes("a.test", &[Target::Agents]).await.unwrap();
    locked(&signing.rig.world.errands).clear();
    signing.agent_opens().await;
    assert_eq!(signing.errands(), []);
}

#[tokio::test]
async fn what_is_thrown_away_with_a_profile_is_not_noted_any_more() {
    let signing = Signing::new(Manner::Claims).await;
    signing.takes("a.test", &[Target::Agents, Target::Person]).await.unwrap();
    signing.rig.engine.clear_of(Target::Agents).await.unwrap();
    assert_eq!(signing.taken().await[0].targets, [Target::Person]);
    signing.rig.engine.clear().await.unwrap();
    assert!(signing.taken().await.is_empty());
}

/// Whoever is not the desktop of this computer is refused before anything is looked at. `tests/sign_ins.rs` has the one who may.
#[tokio::test]
async fn an_agent_a_phone_and_another_program_are_refused() {
    let signing = Signing::new(Manner::Claims).await;
    let window = WindowScope { id: "w1".into(), role: WindowRole::Main };
    let connection = |origin| CallContext::connection(DESKTOP, origin, CancellationToken::new());
    for method in signing.service.methods() {
        for ctx in [
            // An agent's tool, and what else the core calls by itself.
            CallContext::internal("setup"),
            connection(Origin::Relay),
            connection(Origin::Ssh),
            // `coy`, or any other program with the person's token: it is on this computer and no desktop.
            connection(Origin::Local),
            connection(Origin::Local).with_window(Some(window.clone())),
        ] {
            let params = json!({ "site": "a.test", "targets": ["agents"], "target": "agents" });
            let answer = signing.service.call(CoreRequest { method: Method(method), params, op: None, ctx }).await;
            assert!(matches!(answer, Err(CoreError::PermissionDenied { .. })), "{method}");
        }
    }
    assert_eq!(signing.rig.starts(), 0);
}

#[test]
fn a_copy_that_a_killed_core_left_is_swept_away() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let rig = Rig::new(Manner::Claims);
        let data = tempfile::tempdir().unwrap();
        let left = data.path().join("sign-ins/read-abc");
        fs::create_dir_all(&Unlaned, &left).unwrap();
        fs::write(&Unlaned, left.join("cookies.sqlite"), "value-of-user").unwrap();
        Signing::open(&rig, data.path()).await;
        assert!(!fs::is_dir(&Unlaned, &left));
    });
}
