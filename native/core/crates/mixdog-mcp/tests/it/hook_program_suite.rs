//! Hooks that are programs (ADR 0039), started for real: what follows when one cannot do its work, which program is for which
//! system, and several of them at once.
#![allow(clippy::disallowed_methods, reason = "the tests lay out their hooks and programs with blocking calls on the test thread")]

use std::sync::Arc;
use std::time::Duration;

use mixdog_core_api::domain::process::ProcessManager;
use mixdog_mcp::hook_bus::HookBus;
use mixdog_mcp::hook_bus::HookCommon;
use mixdog_mcp::hook_bus::Outcome;
use mixdog_mcp::hook_bus::ToolCall;
use mixdog_mcp::hook_bus::platforms::OS;
use serde_json::Value;
use serde_json::json;

/// A handler that runs `unix` in bash, or `windows` in PowerShell.
fn line(unix: &str, windows: &str) -> Value {
    let (shell, command) = if cfg!(windows) { ("powershell", windows) } else { ("bash", unix) };
    json!({"type": "command", "command": command, "shell": shell, "timeout": 60})
}

/// A hook that refuses with `reason`.
fn refusing(reason: &str) -> Value {
    line(&format!("echo '{reason}' >&2; exit 2"), &format!("[Console]::Error.Write('{reason}'); exit 2"))
}

struct Rig {
    dir: tempfile::TempDir,
    bus: Arc<HookBus>,
    processes: Arc<mixdog_spawn::LocalProcessManager>,
}

impl Rig {
    fn new() -> Self {
        let tokens = mixdog_rt::testing::tokens();
        let dir = tempfile::tempdir().unwrap();
        let processes = Arc::new(mixdog_spawn::LocalProcessManager::new(tokens.spawn_io, mixdog_spawn::ProcessConfig::default()));
        let bus = HookBus::new(dir.path().to_path_buf(), tokens.maintenance_io, processes.clone(), None, None, None);
        Self { dir, bus, processes }
    }

    /// The person's own hooks.
    fn own(&self, event: &str, handlers: &[Value]) {
        std::fs::write(self.dir.path().join("hooks.json"), json!({"hooks": {event: [{"hooks": handlers}]}}).to_string()).unwrap();
    }

    /// A plugin with `manifest` that brings these hooks.
    fn plugin(&self, manifest: &str, handlers: &[Value]) {
        let root = self.dir.path().join("plugins/guard");
        for file in [manifest, "hooks/hooks.json"] {
            std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        }
        std::fs::write(root.join(manifest), json!({"name": "guard"}).to_string()).unwrap();
        std::fs::write(root.join("hooks/hooks.json"), json!({"hooks": {"PreToolUse": [{"hooks": handlers}]}}).to_string()).unwrap();
        let registry = json!({"plugins": [{"id": "guard", "root": root, "enabled": true}]});
        std::fs::write(self.dir.path().join("plugins/registry.json"), registry.to_string()).unwrap();
    }

    async fn call(&self, session: &str) -> Option<Outcome> {
        let (args, common) = (json!({"command": "ls"}), HookCommon::default());
        let call = ToolCall { session_id: session, call_id: "c", name: "shell", args: &args, cwd: self.dir.path(), common: &common };
        self.bus.before_tool(&call).await
    }

    /// The reason the call was refused for, or `None` when it goes on.
    async fn refusal(&self, session: &str) -> Option<String> {
        self.call(session).await.filter(|outcome| outcome.action == "deny").map(|outcome| outcome.reason.unwrap_or_default())
    }
}

/// Each of two hooks waits for a file that the other one makes: one after the other they would wait for ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hooks_of_an_event_run_at_the_same_time() {
    let rig = Rig::new();
    let meeting = |mine: &str, other: &str| {
        line(
            &format!("touch {mine}; for i in $(seq 400); do [ -e {other} ] && exit 0; sleep 0.05; done; exit 2"),
            &format!("New-Item {mine} | Out-Null; foreach ($i in 1..400) {{ if (Test-Path {other}) {{ exit 0 }}; Start-Sleep -Milliseconds 50 }}; exit 2"),
        )
    };
    rig.own("PreToolUse", &[meeting("a.met", "b.met"), meeting("b.met", "a.met")]);
    assert_eq!(rig.refusal("s").await, None);
}

/// The refusal that stands first answers, also when a later one came sooner, and a hook that still runs then is ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_refusal_in_order_answers_and_ends_what_still_runs() {
    let rig = Rig::new();
    let slow = line("sleep 0.7; echo first >&2; exit 2", "Start-Sleep -Milliseconds 700; [Console]::Error.Write('first'); exit 2");
    let endless = line("sleep 300; touch ended.too.late", "Start-Sleep 300; New-Item ended.too.late");
    rig.own("PreToolUse", &[slow, refusing("second"), endless]);
    let started = std::time::Instant::now();
    assert_eq!(rig.refusal("s").await.as_deref(), Some("first"));
    assert!(started.elapsed() < Duration::from_secs(60), "nobody waits for the last one");
    let ended = || rig.processes.list().iter().all(|process| process.exit.is_some());
    for _ in 0..400 {
        if ended() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(ended() && rig.processes.list().len() == 3, "the hook that still ran was ended");
}

/// A plugin with programs for three systems runs the one for this system. With none for it the hook is left out, which is no
/// failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plugin_runs_the_program_for_this_system() {
    let rig = Rig::new();
    let program = |name: &str| refusing(&format!("the one for {name}"));
    let mut handler = json!({"type": "command", "command": "no-such-guard"});
    handler["platforms"] = json!({"windows": program("windows"), "macos": program("macos"), "linux": program("linux")});
    rig.plugin(".claude-plugin/plugin.json", std::slice::from_ref(&handler));
    assert_eq!(rig.refusal("s").await.as_deref(), Some(format!("the one for {OS}").as_str()));
    handler["platforms"][OS] = Value::Null;
    rig.plugin(".claude-plugin/plugin.json", &[handler]);
    assert_eq!(rig.call("s").await, None);
}

/// What a tool of an MCP server is asked with: the payload, or the handler's `input` with the places in it filled from the payload.
#[tokio::test(flavor = "multi_thread")]
async fn a_tool_is_asked_with_the_input_that_its_handler_names() {
    use mixdog_mcp::hook_runner::run_mcp_tool_handler;
    let dir = tempfile::tempdir().unwrap();
    let (_bus, hub) = super::lifecycle_suite::wired(dir.path(), "Stop", None, &[json!("fine"), json!({"error": "no rules"})]).await;
    let ask = |raw: Value| {
        let handler = mixdog_mcp::hooks::HookHandler { raw, source: Default::default(), plugin_root: None, plugin_data: None, untrusted: false };
        let hub = hub.clone();
        async move {
            let payload = json!({"cwd": "/w", "tool_input": {"file_path": "a.rs", "edits": [{"n": 1}]}});
            run_mcp_tool_handler(&hub, None, &handler, payload, "PreToolUse", &tokio_util::sync::CancellationToken::new()).await
        }
    };
    let input = json!({"file": "${tool_input.file_path}", "in": ["${cwd}/x", "${tool_input.edits.0}"], "none": "<${no.such}>", "n": 3});
    let ran = ask(json!({"type": "mcp_tool", "server": "mock", "tool": "fixture_0", "input": input})).await;
    assert_eq!((ran.exit_code, ran.stdout.as_str(), ran.tool_error), (0, "fine", false));
    assert!(ask(json!({"type": "mcp_tool", "server": "mock", "tool": "fixture_1"})).await.tool_error);
    let seen = super::lifecycle_suite::received(&hub).await;
    assert_eq!(seen[0], json!({"file": "a.rs", "in": ["/w/x", "{\"n\":1}"], "none": "<>", "n": 3}));
    assert_eq!(seen[1]["cwd"], "/w");
    hub.close_all().await;
}
