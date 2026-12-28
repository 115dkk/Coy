//! `send_to_phone` over phones, a session's policy and a person that the test plays.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;

use async_trait::async_trait;
use mixdog_core_api::domain::approval::ApprovalAsk;
use mixdog_core_api::domain::common::AbsPath;
use mixdog_core_api::domain::mock::MockApprovalGate;
use mixdog_core_api::domain::tool::Tool;
use mixdog_core_api::domain::tool::ToolContext;
use mixdog_core_api::domain::tool::ToolError;
use mixdog_core_api::domain::tool::ToolErrorCode;
use mixdog_core_api::domain::tool::ToolOutput;
use mixdog_core_api::domain::tool::ToolPart;
use mixdog_protocol::ApprovalResolution;
use mixdog_protocol::ConnectionKind;
use mixdog_protocol::ThreadId;
use mixdog_protocol::ToolApprovalDecision;
use mixdog_workspace::sensitive;
use serde_json::Value;
use serde_json::json;

use super::send_to_phone::*;

/// What was offered: the phone, the file, the note and the session.
type Offer = (String, PathBuf, Option<String>, String);

#[derive(Default)]
struct World {
    phones: Mutex<PairedPhones>,
    offers: Mutex<Vec<Offer>>,
    /// The paths that were put to the session's policy, and the part of a path that it refuses.
    reads: Mutex<Vec<PathBuf>>,
    refuses: &'static str,
    nobody_there: bool,
    /// Fires with the first offer.
    stops: Mutex<Option<tokio_util::sync::CancellationToken>>,
}

#[async_trait]
impl Phones for World {
    fn paired(&self) -> PairedPhones {
        self.phones.lock().unwrap().clone()
    }

    async fn offer(&self, phone: &str, path: &Path, note: Option<&str>, session: &ThreadId) -> Result<Offered, NotSent> {
        if path.ends_with("full") {
            return Err(NotSent::new("tooMany", "100 files are on their way"));
        }
        let mut offers = self.offers.lock().unwrap();
        offers.push((phone.to_owned(), path.to_owned(), note.map(str::to_owned), session.to_string()));
        if let Some(stop) = self.stops.lock().unwrap().take() {
            stop.cancel();
        }
        Ok(Offered { transfer: format!("{:032x}", offers.len()), name: path.file_name().unwrap().to_string_lossy().into_owned() })
    }
}

#[async_trait]
impl SendingSession for World {
    async fn may_read(&self, _: &ToolContext, path: &Path) -> Result<(), String> {
        self.reads.lock().unwrap().push(path.to_owned());
        let refused = !self.refuses.is_empty() && path.to_string_lossy().contains(self.refuses);
        if refused { Err("Error: tool \"read\" denied by hook: not this one".to_owned()) } else { Ok(()) }
    }

    async fn attended(&self, _: &ThreadId) -> bool {
        !self.nobody_there
    }

    async fn shown_in(&self, thread: &ThreadId) -> ThreadId {
        ThreadId::from(format!("top of {thread}"))
    }
}

fn phone(name: &str) -> PairedPhone {
    PairedPhone { id: format!("id of {name}"), name: name.to_owned(), connected: true }
}

fn paired(names: &[&str]) -> Mutex<PairedPhones> {
    Mutex::new(PairedPhones { phones: names.iter().map(|name| phone(name)).collect(), may_connect: true, unreadable: false })
}

/// A folder with files of every kind, and the tool of a session that works in it.
struct Rig {
    world: Arc<World>,
    tool: SendToPhoneTool,
    ctx: ToolContext,
    person: Arc<MockApprovalGate>,
    folder: PathBuf,
    _kept: tempfile::TempDir,
}

impl Rig {
    fn new(world: World) -> Self {
        let kept = tempfile::tempdir().unwrap();
        let folder = mixdog_workspace::pathguard::canonical(kept.path()).unwrap();
        mixdog_testkit::create_dir_all(folder.join("sub"));
        for (name, content) in [("app.apk", "an app"), ("sub/notes.md", "notes"), (".env", "KEY=1"), ("server.pem", "a key"), ("full", "x")] {
            mixdog_testkit::write(folder.join(name), content);
        }
        let world = Arc::new(world);
        let person = Arc::new(MockApprovalGate::default());
        let mut ctx = super::tests::ctx();
        ctx.cwd = AbsPath::new(folder.clone()).unwrap();
        ctx.approvals = person.clone();
        let parts = Parts { phones: world.clone(), session: world.clone(), secrets: sensitive::scopes(&[]), io: mixdog_rt::testing::tokens().interactive_io };
        Self { tool: SendToPhoneTool::new(parts), world, ctx, person, folder, _kept: kept }
    }

    fn answers(&self, resolution: ApprovalResolution) {
        self.person.script.lock().unwrap().push_back(resolution);
    }

    async fn call(&self, args: Value) -> Result<ToolOutput, ToolError> {
        self.tool.call(&self.ctx, args).await
    }

    /// The answer in words, its structured part, and whether the call counts as one that failed.
    async fn sent(&self, args: Value) -> (String, Value, bool) {
        let output = self.call(args).await.unwrap_or_else(|error| panic!("{}", error.message_for_model));
        let [ToolPart::Text(text)] = &output.parts[..] else { panic!("one text: {:?}", output.parts) };
        (text.clone(), output.meta.unwrap(), !output.explicit_success)
    }

    fn offered(&self) -> Vec<String> {
        self.world.offers.lock().unwrap().iter().map(|(_, path, ..)| path.strip_prefix(&self.folder).unwrap().to_string_lossy().replace('\\', "/")).collect()
    }

    fn questions(&self) -> Vec<ApprovalAsk> {
        self.person.asks.lock().unwrap().clone()
    }
}

fn decided(approved: bool, reason: Option<&str>) -> ApprovalResolution {
    let reason = reason.map(str::to_owned);
    ApprovalResolution::Decided {
        decision: ToolApprovalDecision { approved, reason, answers: None, reply: None, response: None, edited_args: None, remember: None, scope: None },
        device: "desk".into(),
        connection_kind: ConnectionKind::Desktop,
        at: 0,
    }
}

#[tokio::test]
async fn files_go_to_the_only_phone_and_each_says_what_became_of_it() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    let whole = rig.folder.join("sub/notes.md");
    let (text, meta, failed) = rig.sent(json!({ "paths": ["app.apk", whole, "gone.txt", "sub", "full"], "note": "the build\nof today" })).await;
    assert_eq!(
        text,
        format!(
            "Offered 2 of 5 files to \"Pixel\". The phone fetches them by itself; on mobile data it asks the user first. \
Do not wait for that. Do not send them again.\n\
- app.apk (6 bytes): offered\n\
- {} (5 bytes): offered\n\
- gone.txt: not sent: there is no such file\n\
- sub: not sent: it is a folder, and only files can be sent: pack it into an archive and send that\n\
- full: not sent: 100 files are on their way",
            whole.display()
        )
    );
    assert!(!failed, "two of them go");
    assert_eq!(
        meta,
        json!({ "code": "send-to-phone", "missing": [], "phone": "id of Pixel", "phoneName": "Pixel", "files": [
            { "name": "app.apk", "transfer": format!("{:032x}", 1), "size": 6 },
            { "name": "notes.md", "transfer": format!("{:032x}", 2), "size": 5 },
            { "name": "gone.txt", "why": "noSuchFile" },
            { "name": "sub", "why": "folder" },
            { "name": "full", "why": "tooMany" },
        ] })
    );
    let offers = rig.world.offers.lock().unwrap().clone();
    let (phone, path, note, session) = &offers[0];
    assert_eq!((phone.as_str(), path, note.as_deref()), ("id of Pixel", &rig.folder.join("app.apk"), Some("the build of today")));
    assert_eq!(session, "top of sess_lead1", "the person finds a sub-agent's file where they see its work");
    assert!(rig.questions().is_empty());
}

#[tokio::test]
async fn a_call_of_which_nothing_goes_has_failed_and_still_names_its_files() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    let (text, meta, failed) = rig.sent(json!({ "paths": ["gone.txt"] })).await;
    assert_eq!(text, "Error: the file was not offered to \"Pixel\".\n- gone.txt: not sent: there is no such file");
    assert!(failed && meta["files"][0]["why"] == "noSuchFile", "{meta}");
    let (text, ..) = rig.sent(json!({ "paths": ["gone.txt", "sub"] })).await;
    assert!(text.starts_with("Error: none of the 2 files was offered to \"Pixel\"."), "{text}");
}

#[tokio::test]
async fn a_file_named_twice_goes_once() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    let (text, meta, _) = rig.sent(json!({ "paths": ["app.apk", "./sub/../app.apk", rig.folder.join("app.apk")] })).await;
    assert!(text.starts_with("Offered 1 file to \"Pixel\"."), "{text}");
    assert_eq!((rig.offered(), meta["files"].as_array().unwrap().len()), (vec!["app.apk".to_owned()], 1));
}

#[tokio::test]
async fn the_answer_says_when_the_phone_cannot_come_now() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    rig.world.phones.lock().unwrap().phones[0].connected = false;
    let (text, ..) = rig.sent(json!({ "paths": ["app.apk"] })).await;
    assert!(text.contains("It fetches it by itself once it is back, which can take a day."), "{text}");
    rig.world.phones.lock().unwrap().may_connect = false;
    let (text, ..) = rig.sent(json!({ "paths": ["app.apk"] })).await;
    assert!(text.contains("Access for phones is off, so nothing moves until the user turns it on"), "{text}");
}

#[tokio::test]
async fn without_one_phone_that_is_meant_nothing_is_looked_at_or_sent() {
    let refused = |rig: Rig, args: Value| async move {
        let error = rig.call(args).await.unwrap_err();
        assert!(rig.offered().is_empty() && rig.world.reads.lock().unwrap().is_empty() && rig.questions().is_empty());
        error
    };
    let none = refused(Rig::new(World::default()), json!({ "paths": [".env"] })).await;
    assert_eq!(none.message_for_model, "No phone is paired with this computer, so nothing was sent. The user pairs one in Coy, in Settings under Phone.");
    assert!(matches!(none.code, ToolErrorCode::Unavailable { .. }));
    let unknown = World { phones: Mutex::new(PairedPhones { unreadable: true, ..PairedPhones::default() }), ..World::default() };
    let unknown = refused(Rig::new(unknown), json!({ "paths": ["app.apk"] })).await;
    assert!(unknown.message_for_model.starts_with("Coy cannot read its list of paired phones"), "{}", unknown.message_for_model);
    let two = || Rig::new(World { phones: paired(&["Pixel", "내 휴대폰"]), ..World::default() });
    let which = refused(two(), json!({ "paths": ["app.apk"] })).await;
    assert_eq!(
        which.message_for_model,
        "Several phones are paired: \"Pixel\", \"내 휴대폰\". Nothing was sent. Say which in `phone`; ask the user when it is not clear."
    );
    let other = refused(two(), json!({ "paths": ["app.apk"], "phone": "Galaxy" })).await;
    assert_eq!(other.message_for_model, "No paired phone is called \"Galaxy\". Nothing was sent. Paired: \"Pixel\", \"내 휴대폰\".");
    let alike = refused(Rig::new(World { phones: paired(&["Pixel", "Pixel"]), ..World::default() }), json!({ "paths": ["app.apk"], "phone": "Pixel" })).await;
    assert!(alike.message_for_model.starts_with("More than one paired phone is called \"Pixel\"."), "{}", alike.message_for_model);

    for (named, id) in [("내 휴대폰", "id of 내 휴대폰"), ("pixel", "id of Pixel")] {
        let rig = two();
        rig.sent(json!({ "paths": ["app.apk"], "phone": named })).await;
        assert_eq!(rig.world.offers.lock().unwrap()[0].0, id);
    }
}

#[tokio::test]
async fn arguments_of_another_shape_are_refused() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    let many: Vec<String> = (0..21).map(|at| format!("{at}.txt")).collect();
    for (args, says) in [
        (json!({}), "requires field(s): paths"),
        (json!({ "paths": [] }), "at least 1"),
        (json!({ "paths": many }), "at most 20"),
        (json!({ "paths": ["app.apk"], "to": "x" }), "does not accept field(s): to"),
    ] {
        let error = rig.call(args).await.unwrap_err();
        assert!(error.message_for_model.contains(says), "{}", error.message_for_model);
    }
    assert!(rig.offered().is_empty());
}

/// Each path meets the session's policy as `read` would name it, before anything says whether the file is there.
#[tokio::test]
async fn what_the_session_may_not_read_is_not_sent() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), refuses: "notes", ..World::default() });
    let (text, meta, _) = rig.sent(json!({ "paths": ["sub/notes.md", "notes-that-are-gone", "app.apk"] })).await;
    let refused = "not sent: this session may not read it: tool \"read\" denied by hook: not this one";
    assert!(text.contains(&format!("- sub/notes.md: {refused}\n- notes-that-are-gone: {refused}\n- app.apk (6 bytes): offered")), "{text}");
    assert_eq!((&meta["files"][0]["why"], &meta["files"][1]["why"]), (&json!("refused"), &json!("refused")));
    assert_eq!(rig.offered(), ["app.apk"]);
    let asked: Vec<PathBuf> = ["sub/notes.md", "notes-that-are-gone", "app.apk"].iter().map(|name| rig.folder.join(name)).collect();
    assert_eq!(*rig.world.reads.lock().unwrap(), asked);
}

/// A share and a device are refused by the words of the path, as `read` refuses them.
#[tokio::test]
async fn a_path_that_read_never_opens_is_not_even_put_to_the_policy() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    let (text, ..) = rig.sent(json!({ "paths": ["//host/share/a.txt", "/dev/zero"] })).await;
    assert!(text.contains("cannot read UNC / SMB path") && (cfg!(windows) || text.contains("cannot read device file")), "{text}");
    assert!(rig.world.reads.lock().unwrap().is_empty() && rig.offered().is_empty());
}

/// One question for all files that can hold a secret, which names them and cannot be answered for later. The others do not wait.
#[tokio::test]
async fn files_that_can_hold_a_secret_go_only_when_the_person_agrees() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    let args = json!({ "paths": [".env", "app.apk", "server.pem"] });
    rig.answers(decided(true, None));
    let (text, ..) = rig.sent(args.clone()).await;
    assert!(text.starts_with("Offered 3 files"), "{text}");
    assert_eq!(rig.offered(), ["app.apk", ".env", "server.pem"]);
    let asks = rig.questions();
    let [ask] = &asks[..] else { panic!("one question: {asks:?}") };
    let files = [".env", "server.pem"].map(|name| rig.folder.join(name).to_string_lossy().into_owned());
    assert_eq!((ask.tool.as_deref(), ask.reason.as_deref(), &ask.remember[..]), (Some("send_to_phone"), Some(SECRET_QUESTION), &[][..]));
    assert_eq!((&ask.payload["target"], &ask.payload["args"]["paths"], &ask.payload["remember"]), (&json!(files.join("\n")), &json!(files), &json!(["once"])));

    // Asked again: a yes is for one call.
    rig.answers(decided(false, Some("not that one")));
    let (text, meta, _) = rig.sent(args).await;
    assert!(text.starts_with("Offered 1 of 3 files"), "{text}");
    assert!(
        text.contains("- .env: not sent: it can hold credentials, and the user did not agree (not that one). Do not send its content another way"),
        "{text}"
    );
    assert_eq!((&meta["files"][0]["why"], &meta["files"][2]["why"]), (&json!("declined"), &json!("declined")));
    assert_eq!(rig.offered().len(), 4);
    assert_eq!(rig.questions().len(), 2);
}

#[tokio::test]
async fn a_secret_stays_where_nobody_can_be_asked() {
    let alone = Rig::new(World { phones: paired(&["Pixel"]), nobody_there: true, ..World::default() });
    let (text, meta, failed) = alone.sent(json!({ "paths": [".env"] })).await;
    assert!(failed && text.contains("the user has to agree, and nobody is there to be asked"), "{text}");
    assert_eq!(meta["files"][0]["why"], "nobodyToAsk");
    assert!(alone.questions().is_empty());
    for (resolution, why) in [
        (ApprovalResolution::Unavailable { at: 0 }, "nobodyToAsk"),
        (ApprovalResolution::TimedOut { at: 0 }, "nobodyToAsk"),
        (ApprovalResolution::Withdrawn { at: 0 }, "stopped"),
    ] {
        let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
        rig.answers(resolution);
        let (_, meta, failed) = rig.sent(json!({ "paths": [".env"] })).await;
        assert!(failed && meta["files"][0]["why"] == why && rig.offered().is_empty(), "{meta}");
    }
}

/// A link is judged by what it leads to.
#[cfg(unix)]
#[tokio::test]
async fn a_link_to_a_secret_is_asked_about() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    mixdog_testkit::symlink_file(rig.folder.join("server.pem"), rig.folder.join("harmless.txt"));
    rig.answers(decided(false, None));
    let (text, ..) = rig.sent(json!({ "paths": ["harmless.txt"] })).await;
    assert!(text.contains("the user did not agree") && rig.offered().is_empty(), "{text}");
}

/// What a stopped call has offered is on its way, and the call says so.
#[tokio::test]
async fn a_stopped_call_offers_no_more_and_says_what_it_did() {
    let stop = tokio_util::sync::CancellationToken::new();
    let mut rig = Rig::new(World { phones: paired(&["Pixel"]), stops: Mutex::new(Some(stop.clone())), ..World::default() });
    rig.ctx.cancel = stop;
    let (text, meta, _) = rig.sent(json!({ "paths": ["app.apk", "sub/notes.md", ".env"] })).await;
    assert!(text.starts_with("Offered 1 of 3 files"), "{text}");
    assert_eq!(meta["files"][1]["why"], "stopped");
    assert!(rig.questions().is_empty());
    let late = rig.call(json!({ "paths": ["sub/notes.md"] })).await.unwrap_err();
    assert_eq!((late.code, rig.offered().len()), (ToolErrorCode::Cancelled, 1));
}

/// Where each file goes from, how large it is and that it leaves the computer: the arguments show none of it.
#[tokio::test]
async fn a_judge_is_told_what_leaves_the_computer() {
    let rig = Rig::new(World { phones: paired(&["Pixel"]), ..World::default() });
    let effect = rig.tool.effect(&ThreadId::from("test"), &rig.folder, &json!({ "paths": ["app.apk", ".env", "gone.txt"] })).await.unwrap();
    assert_eq!(
        effect,
        json!({
            "leavesThisComputer": true,
            "what": "Offers these files of this computer to the user's own phone, which is paired with it and downloads them.",
            "files": [
                { "path": rig.folder.join("app.apk"), "bytes": 6, "canHoldCredentials": false },
                { "path": rig.folder.join(".env"), "bytes": 5, "canHoldCredentials": true },
                { "path": "gone.txt", "notSent": "there is no such file" },
            ],
        })
    );
    assert!(rig.offered().is_empty() && rig.questions().is_empty(), "it only looks");
    // A judge has to see every call, and a session that only reads does not get the tool.
    let hints = &rig.tool.spec().annotations;
    assert_eq!((hints.read_only_hint, hints.open_world_hint, hints.is_agent_hidden()), (Some(false), Some(true), false));
}

/// It costs a session one line until it is loaded, whoever the session belongs to.
#[test]
fn the_tool_is_offered_on_request_to_leads_and_to_their_agents() {
    use crate::policy::surface::SessionClass;
    use crate::policy::surface::ToolLoading;
    let rig = Rig::new(World::default());
    for class in SessionClass::ALL {
        assert_eq!(class.default_loading(SEND_TO_PHONE_TOOL), ToolLoading::Deferred, "{class:?}");
        assert!(!class.denies_tool(rig.tool.spec()), "{class:?}");
    }
    let line = rig.tool.spec().trigger.as_deref().unwrap();
    assert!(line.len() <= 100, "the list of deferred tools cuts a longer one");
}
