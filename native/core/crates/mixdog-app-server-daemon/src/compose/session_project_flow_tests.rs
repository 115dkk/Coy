#![allow(clippy::disallowed_methods, reason = "test setup: makes the folders the switches go to")]

use std::path::Path;
use std::path::PathBuf;

use mixdog_core_api::CallContext;
use mixdog_core_api::CoreRequest;
use mixdog_core_api::domain::mock::MockApprovalGate;
use mixdog_core_api::domain::mock::MockProgress;
use mixdog_core_api::domain::tool::SurfaceKind;
use mixdog_core_api::domain::tool::ToolContext;
use mixdog_core_api::domain::tool::ToolIo;
use mixdog_core_api::domain::tool::ToolPart;
use mixdog_core_api::ids::Method;
use mixdog_core_api::ids::ThreadId;
use serde_json::Value;
use serde_json::json;

use super::*;

/// A composition brings up a Postgres cluster and a stop shuts it down: minutes on a loaded disk, never unbounded.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(180);

/// The `session` tool's answer (its text, or its error's message) to `input` from `thread` on `surface`.
async fn session(core: &ComposedCore, thread: &str, surface: SurfaceKind, cwd: &Path, input: Value) -> Result<String, String> {
    call_tool(core, "session", thread, surface, cwd, input).await
}

async fn call_tool(core: &ComposedCore, name: &'static str, thread: &str, surface: SurfaceKind, cwd: &Path, input: Value) -> Result<String, String> {
    let tool = core.real.tool_pool.iter().find(|candidate| candidate.spec().name == name).expect("the composed core has the tool");
    let tokens = mixdog_rt::testing::tokens();
    let ctx = ToolContext {
        call_id: mixdog_protocol::ToolCallId::from("call-1"),
        thread_id: ThreadId::from(thread),
        turn_id: mixdog_protocol::TurnId::from("t"),
        tool: name.into(),
        cwd: mixdog_core_api::domain::common::AbsPath::new(cwd.to_owned()).unwrap(),
        surface,
        cancel: mixdog_rt::CancellationToken::new(),
        deadline: None,
        progress: std::sync::Arc::new(MockProgress::default()),
        io: ToolIo { interactive: tokens.interactive_io, durability: tokens.durability_io, maintenance: tokens.maintenance_io },
        approvals: std::sync::Arc::new(MockApprovalGate::default()),
        files: core.file_service.clone(),
        processes: std::sync::Arc::new(core.local_processes().clone()),
        options: Default::default(),
        review: Some(core.real.turn_review.clone()),
    };
    match tool.call(&ctx, input).await {
        Ok(output) => Ok(output.parts.iter().filter_map(|part| if let ToolPart::Text(text) = part { Some(text.as_str()) } else { None }).collect()),
        Err(error) => Err(error.message_for_model),
    }
}

async fn header(core: &ComposedCore, thread: &str) -> serde_json::Map<String, Value> {
    core.real.directory.stored_header(&ThreadId::from(thread)).await.expect("a stored header")
}

/// A step of a test, its start and its end on stderr: of a child the runner ended for running over its time, the last step said to have
/// begun is the one that did not end (the Linux and macOS runners of the release gate ended three such children after 480 s with no
/// line past the composition).
async fn stage<T>(what: &str, step: impl Future<Output = T>) -> T {
    let began = std::time::Instant::now();
    eprintln!("[flow] {what}: begins");
    let done = step.await;
    eprintln!("[flow] {what}: ended in {:?}", began.elapsed());
    done
}

/// The core's own stop, each of its steps said on stderr as it begins and ends (`StopSteps::said`). The lines place a stop that does not
/// end: with no step said, it is before the steps (the final barriers or the extension host's close); with every step ended, it is
/// after them (the managed processes' drain or the log's flush). The session directory's step, where two of these tests stopped on
/// the macOS runner with every sampled thread idle, also says its parts (`[stop-part]`), the stages of the directory's shutdown and,
/// of each thread it stops, the end of its actor and of its journal writer (`[directory-stop]`).
async fn stop(core: &ComposedCore) {
    core.stop_steps.said.store(true, std::sync::atomic::Ordering::SeqCst);
    STOP_PARTS_SAID.store(true, std::sync::atomic::Ordering::SeqCst);
    mixdog_core_session::session::SessionDirectory::say_shutdown_stages();
    stage("the stop", core.stop("test")).await;
}

fn runtime() -> tokio::runtime::Builder {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    runtime.worker_threads(4);
    runtime
}

/// The core composed in `dir`, with the threads `lead` and `worker` stored in the folder `first`; `second` exists too.
async fn composed_with_two_threads(dir: PathBuf) -> (ComposedCore, PathBuf, PathBuf) {
    composed_with_two_threads_in(dir, false).await
}

async fn composed_with_two_threads_in(dir: PathBuf, seed_model: bool) -> (ComposedCore, PathBuf, PathBuf) {
    let (first, second) = (dir.join("first"), dir.join("second"));
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let data = dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    crate::compose_test_support::install(&data);
    if seed_model {
        crate::compose_test_support::seed_default_model(&data);
    }
    let tokens = mixdog_rt::testing::tokens();
    let log = crate::daemon_log::DaemonLog::new(dir.join("daemon.log"), tokens.maintenance_io, mixdog_rt::CancellationToken::new());
    let config = tests::config_in(&data, &dir, log, mixdog_rt::CancellationToken::new());
    let composing = mixdog_core_session::session::testing::awaiting_for(LIMIT, || "the core to compose".to_owned(), compose(&tokens, config));
    let core = stage("the composition", composing).await.expect("the core composes");
    let first_text = first.to_string_lossy().into_owned();
    for id in ["lead", "worker"] {
        let header = json!({ "cwd": first_text }).as_object().cloned().unwrap();
        stage(&format!("the thread {id}"), core.real.directory.create_with_id(ThreadId::from(id), header, json!({}))).await.expect("the thread");
    }
    (core, first, second)
}

#[test]
#[ignore = "integration: composes the real core, which needs a bundled Postgres runtime (MIXDOG_PG_RUNTIME); no network"]
fn the_lead_switches_its_own_project_through_the_session_tool() {
    crate::compose_test_support::in_child(module_path!(), "the_lead_switches_its_own_project_through_the_session_tool", runtime(), |dir| async move {
        let (core, first, second) = composed_with_two_threads(dir).await;
        let switch = session(&core, "lead", SurfaceKind::Lead, &first, json!({ "action": "set-project", "path": second.to_string_lossy() }));
        let answer = stage("the switch", switch).await.expect("the switch");
        let answered: Value = serde_json::from_str(&answer).expect("the answer is JSON");
        assert_eq!(answered["sessionId"], "lead");
        let stored = stage("the stored header", header(&core, "lead")).await;
        assert_eq!(answered["cwd"], stored["cwd"], "the answer is the stored folder");
        assert_eq!(stored["cwd"], json!(second.to_string_lossy()), "{stored:?}");
        stop(&core).await;
    });
}

#[test]
#[ignore = "integration: composes the real core, which needs a bundled Postgres runtime (MIXDOG_PG_RUNTIME); no network"]
fn an_agent_session_may_not_switch_its_project_through_the_session_tool() {
    crate::compose_test_support::in_child(
        module_path!(),
        "an_agent_session_may_not_switch_its_project_through_the_session_tool",
        runtime(),
        |dir| async move {
            let (core, first, second) = composed_with_two_threads(dir).await;
            let switch = session(&core, "worker", SurfaceKind::Agent, &first, json!({ "action": "set-project", "path": second.to_string_lossy() }));
            let refused = stage("the refused switch", switch).await.expect_err("an agent may not switch");
            assert_eq!(refused, "session: set-project belongs to the Lead session");
            let stored = stage("the stored header", header(&core, "worker")).await;
            assert_eq!(stored["cwd"], json!(first.to_string_lossy()), "the refused call stored nothing");
            stop(&core).await;
        },
    );
}

#[test]
#[ignore = "integration: composes the real core, which needs a bundled Postgres runtime (MIXDOG_PG_RUNTIME); no network"]
fn the_session_tool_requests_a_worktree_through_the_workspace_service() {
    crate::compose_test_support::in_child(module_path!(), "the_session_tool_requests_a_worktree_through_the_workspace_service", runtime(), |dir| async move {
        let (core, first, second) = composed_with_two_threads_in(dir, true).await;
        let register = core.domain_for("project/create").expect("the workspace service handles project/create").call(CoreRequest {
            method: Method("project/create"),
            params: json!({ "path": second.to_string_lossy() }),
            op: None,
            ctx: CallContext::internal("test"),
        });
        stage("register the project", register).await.expect("project/create");
        let create = session(
            &core,
            "lead",
            SurfaceKind::Lead,
            &first,
            json!({
                "action": "create",
                "project": second.to_string_lossy(),
                "brief": "Inspect the project.",
                "worktree": { "mode": "worktree" },
            }),
        );
        let refused = stage("the refused worktree create", create).await.expect_err("a non-repository Project cannot host a worktree");
        assert!(
            refused.starts_with("session: WORKTREE_UNSUPPORTED_REPO:"),
            "create must reach the workspace service and report WORKTREE_UNSUPPORTED_REPO: {refused}"
        );
        assert!(!refused.contains("could not be deleted"), "the empty task session was dropped cleanly: {refused}");
        let left: Vec<String> =
            core.real.directory.loaded_ids().into_iter().map(|id| id.as_str().to_owned()).filter(|id| id != "lead" && id != "worker").collect();
        assert!(left.is_empty(), "the dropped task session is no longer hosted: {left:?}");
        stop(&core).await;
    });
}

/// The worktree of a session that the session tool creates is made of what the `SessionStart` hooks leave in the Project: here they make
/// the repository it needs. The tool runs on a worker with room: in a debug build the making of a worktree overflows the 2 MiB of a test's
/// own thread.
#[test]
#[ignore = "integration: composes the real core, which needs a bundled Postgres runtime (MIXDOG_PG_RUNTIME); no network"]
fn a_session_of_the_session_tool_enters_its_worktree_after_the_start_hooks() {
    let mut roomy = runtime();
    roomy.thread_stack_size(8 << 20);
    crate::compose_test_support::in_child(module_path!(), "a_session_of_the_session_tool_enters_its_worktree_after_the_start_hooks", roomy, |dir| async move {
        let begin = "git init -q; git -c user.name=t -c user.email=t@t.invalid -c commit.gpgsign=false commit -q --allow-empty -m begun";
        let hooks = json!({ "SessionStart": [{ "matcher": "startup", "hooks": [{ "type": "command", "command": begin }] }] });
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("data/hooks.json"), json!({ "hooks": hooks }).to_string()).unwrap();
        let (core, first, second) = composed_with_two_threads_in(dir, true).await;
        let register = core.domain_for("project/create").expect("the workspace service handles project/create").call(CoreRequest {
            method: Method("project/create"),
            params: json!({ "path": second.to_string_lossy() }),
            op: None,
            ctx: CallContext::internal("test"),
        });
        stage("register the project", register).await.expect("project/create");
        let input = json!({
            "action": "create",
            "project": second.to_string_lossy(),
            "brief": "Inspect the project.",
            "worktree": { "mode": "worktree", "name": "begun" },
        });
        let core = Arc::new(core);
        let on_worker = core.clone();
        let create = tokio::spawn(async move { session(&on_worker, "lead", SurfaceKind::Lead, &first, input).await });
        let answer = stage("the create", create).await.expect("the call ends").expect("the session and its worktree");
        let answered: Value = serde_json::from_str(&answer).expect("the answer is JSON");
        let made = header(&core, answered["session_id"].as_str().expect("the session's id")).await;
        let folder = PathBuf::from(made["cwd"].as_str().expect("the session's folder"));
        assert!(folder != second && folder.join(".git").is_file(), "a worktree: {folder:?}");
        stop(&core).await;
    });
}

/// Ultracode in the composed core: a task whose draft turns it on is given the tool and its section, another is not; the tool runs
/// a script, a client reads how it ended, and the deletion of the session takes the run with it.
#[test]
#[ignore = "integration: composes the real core, which needs a bundled Postgres runtime (MIXDOG_PG_RUNTIME); no network"]
fn a_task_with_ultracode_on_runs_a_script() {
    crate::compose_test_support::in_child(module_path!(), "a_task_with_ultracode_on_runs_a_script", runtime(), |dir| async move {
        let (core, first, _second) = composed_with_two_threads_in(dir.clone(), true).await;
        let mut started = Vec::new();
        for (op, on) in [("op-off", false), ("op-on", true)] {
            let params = json!({ "opId": op, "kind": "task", "projectPath": first.to_string_lossy(), "draft": { "ultracode": on } });
            let request = CoreRequest { method: Method("thread/start"), params, op: Some(op.into()), ctx: CallContext::internal("test") };
            let reply = stage(op, mixdog_core_api::ThreadDirectory::request(&*core.real.directory, request)).await.expect("thread/start");
            let mixdog_core_api::Reply::Subscribe(started_thread) = reply else { panic!("thread/start subscribes") };
            let id = started_thread.result["thread"]["id"].as_str().expect("an id").to_owned();
            let stored = header(&core, &id).await;
            let tools: Vec<&str> = stored["tools"].as_array().into_iter().flatten().filter_map(|tool| tool["name"].as_str()).collect();
            assert_eq!(tools.contains(&"ultracode"), on, "{tools:?}");
            assert_eq!(Value::Object(stored.clone()).to_string().contains("# Ultracode\\n"), on, "the section");
            started.push(id);
        }
        let head = &started[1];
        let script = "export const meta = { name: 'sum', description: 'Adds one' }\nreturn args.n + 1";
        let input = json!({ "action": "run", "script": script, "args": { "n": 41 } });
        let answer = stage("the run", call_tool(&core, "ultracode", head, SurfaceKind::Lead, &first, input)).await.expect("started");
        assert!(answer.starts_with("Started run ultra_"), "{answer}");
        // The plain worker is a session on the head's route, though the user's agents are all turned off; no provider answers it here.
        let script = "export const meta = { name: 'ask', description: 'Asks one' }\nreturn agent('hello')";
        let input = json!({ "action": "run", "script": script });
        stage("the run with an agent", call_tool(&core, "ultracode", head, SurfaceKind::Lead, &first, input)).await.expect("started");
        let list = async || {
            let service = core.domain_for("ultracode/list").expect("a service handles ultracode/list");
            let request = CoreRequest { method: Method("ultracode/list"), params: json!({ "threadId": head }), op: None, ctx: CallContext::internal("test") };
            let Ok(mixdog_core_api::Reply::Value(listed)) = service.call(request).await else { panic!("a list") };
            listed["runs"].clone()
        };
        let ended = async {
            loop {
                let runs = list().await;
                if runs.as_array().is_some_and(|runs| runs.iter().all(|run| run["state"] != "running")) {
                    return runs;
                }
                mixdog_rt::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        let runs = stage("the end", mixdog_rt::time::timeout(LIMIT, ended)).await.expect("the run ends");
        assert_eq!((&runs[0]["state"], &runs[0]["result"]), (&json!("done"), &json!("42")));
        assert_eq!((&runs[1]["state"], &runs[1]["result"]), (&json!("done"), &json!("null")), "{runs}");
        let agent = &runs[1]["phases"][0]["agents"][0];
        let worker = header(&core, agent["sessionId"].as_str().expect("its session")).await;
        let route = |header: &serde_json::Map<String, Value>| (header["provider"].clone(), header["model"].clone());
        assert_eq!((&worker["agent"], route(&worker)), (&json!("worker"), route(&header(&core, head).await)), "{agent}");

        let delete = CoreRequest {
            method: Method("thread/delete"),
            params: json!({ "threadId": head, "opId": "op-delete" }),
            op: Some("op-delete".into()),
            ctx: CallContext::internal("test"),
        };
        stage("the deletion", mixdog_core_api::ThreadDirectory::request(&*core.real.directory, delete)).await.expect("thread/delete");
        let gone = async {
            while list().await != json!([]) {
                mixdog_rt::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        stage("the run's folder goes", mixdog_rt::time::timeout(LIMIT, gone)).await.expect("nothing of the run is left");
        stop(&core).await;
    });
}

/// The setup tool's `open` reaches the app that shows the conversation: a composition that leaves its UI port out answers that none is
/// attached.
#[test]
#[ignore = "integration: composes the real core, which needs a bundled Postgres runtime (MIXDOG_PG_RUNTIME); no network"]
fn the_setup_tool_opens_a_page_in_the_app_that_shows_the_conversation() {
    crate::compose_test_support::in_child(module_path!(), "the_setup_tool_opens_a_page_in_the_app_that_shows_the_conversation", runtime(), |dir| async move {
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        crate::compose_test_support::install(&data);
        let tokens = mixdog_rt::testing::tokens();
        let outgoing = mixdog_app_server::Outgoing::new();
        let log = crate::daemon_log::DaemonLog::new(dir.join("daemon.log"), tokens.maintenance_io, mixdog_rt::CancellationToken::new());
        let config = ComposeConfig { outgoing: outgoing.clone(), ..tests::config_in(&data, &dir, log, mixdog_rt::CancellationToken::new()) };
        let core = Arc::new(stage("the composition", compose(&tokens, config)).await.expect("the core composes"));
        let header = json!({ "cwd": dir.to_string_lossy() }).as_object().cloned().unwrap();
        core.real.directory.create_with_id(ThreadId::from("lead"), header, json!({})).await.expect("the thread");
        let open = async || {
            let answer = call_tool(&core, "setup", "lead", SurfaceKind::Lead, &dir, json!({ "action": "open", "target": "providers" })).await;
            serde_json::from_str::<Value>(&answer.expect("the setup tool answers")).expect("the answer is JSON")
        };
        assert_eq!(stage("open with no app", open()).await["opened"], false);

        let (server, shutdown) = crate::server::serve_in_process(core.clone(), outgoing).expect("the in-process server");
        let target = mixdog_app_server_client::api::Target { id: "in-process".into() };
        let mut terminal = server.open(&target).await.expect("a connection");
        let hello = json!({ "clientInfo": { "name": "tui", "version": mixdog_rt::app_version(), "kind": "tui" }, "capabilities": { "openPages": true } });
        let shown = json!({ "threadId": "lead", "window": { "lastItems": 10 } });
        for (id, method, params) in [(1, "initialize", hello), (2, "thread/resume", shown)] {
            terminal.writer.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()).await.expect("send");
            let answer = stage(method, frame(&mut terminal, |frame| frame["id"] == id)).await;
            assert!(answer.get("result").is_some(), "{method}: {answer}");
        }
        let opens = async {
            let told = stage("the page to open", frame(&mut terminal, |frame| frame["method"] == "setup/hostRequest")).await;
            assert_eq!(told["params"]["open"], json!({ "threadId": "lead", "target": "providers" }));
            let id = &told["params"]["id"];
            let claim = json!({ "opId": uuid::Uuid::now_v7().to_string(), "id": id, "owner": "tui" });
            let receipt = json!({ "opId": uuid::Uuid::now_v7().to_string(), "id": id, "owner": "tui", "receipt": { "result": { "opened": true } } });
            for (id, method, params) in [(3, "config/claimSetupRequest", claim), (4, "config/completeSetupRequest", receipt)] {
                terminal.writer.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string()).await.expect("send");
                let answer = stage(method, frame(&mut terminal, |frame| frame["id"] == id)).await;
                assert!(answer.get("result").is_some_and(|result| !result.is_null()), "{method}: {answer}");
            }
        };
        let (answer, ()) = tokio::join!(stage("open with a terminal app", open()), opens);
        assert_eq!(answer["opened"], true);
        shutdown.run().await;
    });
}

/// The first frame the server sends that is `wanted`.
async fn frame(halves: &mut mixdog_app_server_client::api::TransportHalves, wanted: impl Fn(&Value) -> bool) -> Value {
    loop {
        let mixdog_app_server_client::api::TransportEvent::Frame(text) = halves.reader.recv().await else { panic!("the server closed") };
        let frame: Value = serde_json::from_str(&text).expect("a frame");
        if wanted(&frame) {
            return frame;
        }
    }
}

#[test]
#[ignore = "integration: the composed core needs MIXDOG_PG_RUNTIME"]
fn shared_tabs_end_on_archive_and_delete_in_the_composed_core() {
    crate::compose_test_support::in_child(module_path!(), "shared_tabs_end_on_archive_and_delete_in_the_composed_core", runtime(), |dir| async move {
        let (core, _, _) = composed_with_two_threads(dir).await;
        let pages = core.real.page_engine.supervisor.directory.get().unwrap().upgrade().unwrap();
        crate::agent_pages::lend(&pages, "p1", "lead");
        crate::agent_pages::lend(&pages, "p2", "worker");
        assert!(core.real.archive_trees.set_manual(&ThreadId::from("lead"), true).await.unwrap());
        assert!(pages.shared_tabs("lead").is_empty());
        assert_eq!(pages.shared_tabs("worker")[0].id, "p2");
        // Check the deletion hook on its own as well. The runner also forgets the session asynchronously on close.
        crate::agent_pages::lend(&pages, "p3", "deleted");
        core.real.directory.deps().deletion.session_deleted("deleted");
        assert!(pages.shared_tabs("deleted").is_empty());
        let delete = CoreRequest {
            method: Method("thread/delete"),
            params: json!({"threadId":"worker","opId":"op-delete"}),
            op: Some("op-delete".into()),
            ctx: CallContext::internal("test"),
        };
        stage("the deletion", mixdog_core_api::ThreadDirectory::request(&*core.real.directory, delete)).await.expect("thread/delete");
        assert!(pages.shared_tabs("worker").is_empty());
        stop(&core).await;
    });
}
