//! Hooks that are programs (ADR 0039), started for real: what follows when one cannot do its work, which program is for which
//! system, and several of them at once.
#![allow(clippy::disallowed_methods, reason = "the tests lay out their hooks and programs with blocking calls on the test thread")]

use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use mixdog_core_api::domain::process::ProcessManager;
use mixdog_mcp::hook_bus::FailureTeller;
use mixdog_mcp::hook_bus::HookBus;
use mixdog_mcp::hook_bus::HookCommon;
use mixdog_mcp::hook_bus::HookObserver;
use mixdog_mcp::hook_bus::Outcome;
use mixdog_mcp::hook_bus::Told;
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

fn missing(more: Value) -> Value {
    let mut handler = json!({"type": "command", "command": std::env::temp_dir().join("no-such-guard"), "args": []});
    handler.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    handler
}

#[derive(Default)]
struct Heard(Mutex<Vec<Told>>);

#[async_trait]
impl FailureTeller for Heard {
    async fn tell(&self, told: Told) -> bool {
        self.0.lock().unwrap().push(told);
        true
    }
}

/// What the bus says of its hooks in the log.
#[derive(Default)]
struct Logged(Mutex<Vec<Value>>);

impl HookObserver for Logged {
    fn emit(&self, event: &str, payload: Value) {
        if event == "hook:error" {
            self.0.lock().unwrap().push(payload["error"].clone());
        }
    }
}

struct Rig {
    dir: tempfile::TempDir,
    bus: Arc<HookBus>,
    processes: Arc<mixdog_spawn::LocalProcessManager>,
    heard: Arc<Heard>,
    logged: Arc<Logged>,
}

impl Rig {
    fn new() -> Self {
        Self::with_shell(None)
    }

    fn with_shell(shipped: Option<std::path::PathBuf>) -> Self {
        let tokens = mixdog_rt::testing::tokens();
        let dir = tempfile::tempdir().unwrap();
        let processes = Arc::new(mixdog_spawn::LocalProcessManager::new(tokens.spawn_io, mixdog_spawn::ProcessConfig::default()));
        let logged = Arc::new(Logged::default());
        let bus = HookBus::new(dir.path().to_path_buf(), tokens.maintenance_io, processes.clone(), None, None, Some(logged.clone()), shipped);
        let heard = Arc::new(Heard::default());
        assert!(bus.bind_teller(heard.clone()).is_ok());
        Self { dir, bus, processes, heard, logged }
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
        self.call_of(session, "shell", json!({"command": "ls"})).await
    }

    async fn call_of(&self, session: &str, name: &str, args: Value) -> Option<Outcome> {
        let common = HookCommon::default();
        let call = ToolCall { session_id: session, call_id: "c", name, args: &args, cwd: self.dir.path(), common: &common };
        self.bus.before_tool(&call).await
    }

    /// A hook that prints `text`, whatever its length.
    fn printing(&self, file: &str, text: &str) -> Value {
        std::fs::write(self.dir.path().join(file), text).unwrap();
        line(&format!("cat {file}"), &format!("Get-Content -Raw {file}"))
    }

    /// The reason the call was refused for, or `None` when it goes on.
    async fn refusal(&self, session: &str) -> Option<String> {
        self.call(session).await.filter(|outcome| outcome.action == "deny").map(|outcome| outcome.reason.unwrap_or_default())
    }

    /// What was told once `count` tellings have come.
    async fn heard(&self, count: usize) -> Vec<Told> {
        for _ in 0..400 {
            if self.heard.0.lock().unwrap().len() >= count {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        self.heard.0.lock().unwrap().clone()
    }
}

/// Without a word on it a hook of the person's own refuses, and one of a plugin for Claude Code or Codex goes on; `onFailure`
/// says it for both. The person is told once for each hook and conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hook_that_cannot_start_refuses_or_goes_on_as_it_says() {
    let rig = Rig::new();
    let reason = "PreToolUse policy check failed: the hook no-such-guard was not found";
    rig.own("PreToolUse", &[missing(json!({}))]);
    assert_eq!(rig.refusal("s1").await.as_deref(), Some(reason));
    assert_eq!(rig.refusal("s1").await.as_deref(), Some(reason));
    let told = rig.heard(1).await;
    assert_eq!((told.len(), told[0].refused, told[0].failure.why, told[0].event.as_str()), (1, true, "notFound", "PreToolUse"));
    assert_eq!((told[0].session.as_str(), &told[0].plugin), ("s1", &None));

    rig.own("PreToolUse", &[missing(json!({"onFailure": "continue"}))]);
    assert_eq!(rig.refusal("s2").await, None);
    assert!(rig.refusal("s1").await.is_none(), "the same hook in the first conversation");
    assert_eq!(rig.heard(2).await.len(), 2, "the second conversation is told, the first is not told again");

    // Where the word means nothing, the guard does not stand open.
    rig.own("PreToolUse", &[missing(json!({"onFailure": "contiune"}))]);
    assert!(rig.refusal("s1").await.is_some());

    rig.own("PreToolUse", &[]);
    for manifest in [".claude-plugin/plugin.json", ".codex-plugin/plugin.json"] {
        rig.plugin(manifest, &[missing(json!({}))]);
        assert_eq!(rig.refusal("s3").await, None, "{manifest}");
        rig.plugin(manifest, &[missing(json!({"onFailure": "block"}))]);
        assert_eq!(rig.refusal("s3").await.as_deref(), Some(reason), "{manifest}");
        std::fs::remove_file(rig.dir.path().join("plugins/guard").join(manifest)).unwrap();
    }
    let told = rig.heard(3).await;
    assert!(told[2].plugin.as_ref().is_some_and(|root| root.ends_with("guard")), "{told:?}");
    rig.plugin("plugin.json", &[missing(json!({}))]);
    assert!(rig.refusal("s4").await.is_some(), "a plugin made for Coy is as the person's own");
}

/// Exit 1 is no verdict, and fields that a plugin's program printed count all the same, as in Claude Code. `"block"` refuses a
/// prompt too, and never the end of a turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hook_that_ends_with_another_number_is_a_failure() {
    let rig = Rig::new();
    let ends = |more: Value| {
        let mut handler = line("echo 'no rules' >&2; exit 3", "[Console]::Error.Write('no rules'); exit 3");
        handler.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        handler
    };
    rig.own("PreToolUse", &[ends(json!({}))]);
    let reason = rig.refusal("s").await.unwrap();
    assert!(reason.ends_with(" ended with 3: no rules"), "{reason}");
    rig.own("PreToolUse", &[]);
    let deny = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"not this"}}"#;
    let printed = line(&format!("echo '{deny}'; exit 1"), &format!("'{deny}'; exit 1"));
    rig.plugin(".claude-plugin/plugin.json", &[ends(json!({})), printed]);
    assert_eq!(rig.refusal("s").await.as_deref(), Some("not this"));
    std::fs::remove_dir_all(rig.dir.path().join("plugins")).unwrap();

    let common = HookCommon::default();
    rig.own("UserPromptSubmit", &[ends(json!({}))]);
    assert!(!rig.bus.user_prompt_submit("s", &json!("go"), rig.dir.path(), &common).await.blocked);
    rig.own("UserPromptSubmit", &[ends(json!({"onFailure": "block"}))]);
    assert!(rig.bus.user_prompt_submit("s", &json!("go"), rig.dir.path(), &common).await.blocked);
    rig.own("Stop", &[ends(json!({"onFailure": "block"}))]);
    assert!(!rig.bus.stop("s", rig.dir.path(), &common, false, None).await.blocked);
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
    assert!(rig.heard.0.lock().unwrap().is_empty(), "to be ended is no failure of the hook");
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
    assert!(rig.heard.0.lock().unwrap().is_empty());
}

/// Programs that lie there and cannot run are told apart, and a file for another system is never given to a shell.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_program_that_cannot_run_is_named_with_what_is_wrong() {
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::new();
    let program = |name: &str, bytes: &[u8], mode: u32| {
        let path = rig.dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        json!({"type": "command", "command": path, "args": []})
    };
    rig.own("PreToolUse", &[program("guard", b"#!/bin/sh\nexit 0\n", 0o644)]);
    let reason = rig.refusal("s").await.unwrap();
    assert!(reason.ends_with("the hook guard may not be executed"), "{reason}");
    // As a script this file would refuse by itself: its first line is no command, and its second one ends with 2.
    let foreign: &[u8] = if cfg!(target_os = "macos") { b"\x7fELF\nexit 2\n" } else { b"\xcf\xfa\xed\xfe\nexit 2\n" };
    rig.own("PreToolUse", &[program("guard-other", foreign, 0o755)]);
    let reason = rig.refusal("s").await.unwrap();
    assert!(reason.contains("the hook guard-other is not a program for this system ("), "{reason}");
    assert_eq!(rig.heard(2).await.iter().map(|told| told.failure.why).collect::<std::collections::BTreeSet<_>>().len(), 2);
}

/// A pipe that nobody writes to is no program. To look into it would wait for ever, before the hook's time limit begins.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hook_that_names_a_pipe_does_not_wait_for_a_writer() {
    let rig = Rig::new();
    let pipe = rig.dir.path().join("guard");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    std::fs::set_permissions(&pipe, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    rig.own("PreToolUse", &[json!({"type": "command", "command": pipe, "args": [], "timeout": 5})]);
    let refusal = tokio::time::timeout(Duration::from_secs(20), rig.refusal("s")).await;
    // Opened for both ends the pipe lets a reader go, so that a failed test ends too.
    drop(std::fs::File::options().read(true).write(true).open(&pipe).unwrap());
    let reason = refusal.expect("the hook waits for the pipe").unwrap();
    assert!(reason.ends_with("the hook guard may not be executed"), "{reason}");
}

/// A `prompt` hook on a bus with no runner has nobody to ask. That is a failure like any other, and so is a tool of a server where there are none.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hook_that_coy_cannot_ask_is_a_failure() {
    let rig = Rig::new();
    let kinds = [json!({"type": "prompt", "prompt": "Is this safe?"}), json!({"type": "mcp_tool", "server": "guard", "tool": "check"})];
    for kind in kinds {
        let before = rig.heard.0.lock().unwrap().len();
        rig.own("PreToolUse", &[with(kind.clone(), json!({"onFailure": "block"}))]);
        assert!(rig.refusal("s").await.is_some(), "{kind}");
        rig.own("PreToolUse", std::slice::from_ref(&kind));
        assert!(rig.refusal("s").await.is_some(), "one of the person's own: {kind}");
        rig.own("PreToolUse", &[]);
        rig.plugin(".claude-plugin/plugin.json", std::slice::from_ref(&kind));
        assert_eq!(rig.refusal("s").await, None, "one of a plugin for Claude Code: {kind}");
        std::fs::remove_dir_all(rig.dir.path().join("plugins")).unwrap();
        assert_eq!(rig.heard(before + 1).await[before].failure.why, if kind["type"] == "prompt" { "noModel" } else { "notSupported" });
    }
}

/// A typing mistake in what a hook is, or in the name of its program's field, is told and does not leave a guard standing open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hook_with_a_typing_mistake_is_a_failure() {
    let rig = Rig::new();
    let reason = |hook: &str, what: &str| Some(format!("PreToolUse policy check failed: the hook {hook} {what}"));
    for (kind, why, refusal) in [
        (json!({"type": "comand", "command": "/bin/guard", "args": []}), "notSupported", reason("guard", "is of the type comand, which Coy does not know")),
        (
            json!({"type": "agent", "prompt": "Is this safe?"}),
            "notSupported",
            reason("agent", "cannot be asked, for Coy does not run hooks of the type agent yet"),
        ),
        (json!({"type": 7}), "notSupported", reason("7", "is of the type 7, which Coy does not know")),
        (json!({"type": "command", "comand": "guard"}), "incomplete", reason("command", "names no command")),
        (json!({"type": "http", "adress": "https://guard.example"}), "incomplete", reason("http", "names no url")),
    ] {
        let before = rig.heard.0.lock().unwrap().len();
        rig.own("PreToolUse", &[with(kind.clone(), json!({"onFailure": "block"}))]);
        assert_eq!(rig.refusal("s").await, refusal, "{kind}");
        rig.own("PreToolUse", std::slice::from_ref(&kind));
        assert_eq!(rig.refusal("s").await, refusal, "one of the person's own: {kind}");
        assert_eq!(rig.heard(before + 1).await[before].failure.why, why);
        rig.own("PreToolUse", &[]);
        rig.plugin(".claude-plugin/plugin.json", std::slice::from_ref(&kind));
        assert_eq!(rig.refusal("s").await, None, "one of a plugin for Claude Code: {kind}");
        std::fs::remove_dir_all(rig.dir.path().join("plugins")).unwrap();
        // A project that is not trusted cannot refuse with its mistakes.
        let project = mixdog_brand::project::entry_to_read(rig.dir.path(), "hooks.json");
        std::fs::create_dir_all(project.parent().unwrap()).unwrap();
        std::fs::write(&project, json!({"hooks": {"PreToolUse": [{"hooks": [with(kind, json!({"onFailure": "block"}))]}]}}).to_string()).unwrap();
        assert_eq!(rig.refusal("s").await, None);
        std::fs::remove_file(&project).unwrap();
    }
}

/// A call that is several in Claude Code's terms is asked about for each of them, and a refusal of one is not covered by a failure of
/// the next.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failure_does_not_take_the_place_of_a_refusal() {
    let rig = Rig::new();
    rig.plugin(".claude-plugin/plugin.json", &[refusing("not this file"), missing(json!({"onFailure": "block"}))]);
    let outcome = rig.call_of("s", "read", json!({"path": ["a", "b"]})).await.unwrap();
    assert_eq!((outcome.action, outcome.reason.as_deref()), ("deny", Some("not this file")));
}

/// `bin/guard` with `args` starts `bin/guard.exe` on Windows, also where a `guard` for another system lies beside it: one hooks
/// file serves both.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn windows_starts_the_exe_that_lies_beside_a_program_for_another_system() {
    let rig = Rig::new();
    let bin = rig.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("guard"), b"\x7fELF for Linux").unwrap();
    let handler = |command: String| json!({"type": "command", "command": command, "args": ["/d", "/c", "echo from the exe>&2& exit 2"]});
    let named = format!("{}/bin/guard", rig.dir.path().display());
    rig.own("PreToolUse", &[handler(named.clone())]);
    let reason = rig.refusal("s").await.unwrap();
    assert!(reason.contains("is not a program for this system"), "{reason}");
    std::fs::copy(Path::new(&std::env::var("SystemRoot").unwrap()).join("System32").join("cmd.exe"), bin.join("guard.exe")).unwrap();
    assert_eq!(rig.refusal("s").await.as_deref(), Some("from the exe"));
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn windows_gives_a_line_to_the_shell_it_was_written_for() {
    let rig = Rig::new();
    let ps = json!({"type": "command", "command": "if ($PSVersionTable) { [Console]::Error.Write('mine'); exit 2 }", "timeout": 60});
    rig.plugin(".claude-plugin/plugin.json", std::slice::from_ref(&ps));
    assert_eq!(rig.refusal("s").await.as_deref(), Some("mine"));
    std::fs::remove_dir_all(rig.dir.path().join("plugins")).unwrap();
    rig.own("PreToolUse", &[ps]);
    assert_eq!(rig.refusal("s").await.as_deref(), Some("mine"));
    rig.own("PreToolUse", &[json!({"type": "command", "command": "exit 0", "shell": "bash"})]);
    let reason = rig.refusal("s").await.unwrap();
    assert!(reason.contains("needs bash"), "{reason}");
    assert!(rig.logged.0.lock().unwrap().iter().any(|error| error.as_str().is_some_and(|text| text.contains("needs bash"))));
}

/// CI supplies the unpacked native-tools/shell, without links. Both the plugin and the person's line run in the copy.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn windows_runs_a_hook_in_coys_bash() {
    let Some(shipped) = std::env::var_os("COY_TEST_SHELL") else { return };
    let rig = Rig::with_shell(Some(shipped.into()));
    let line = r#"reason=$(cat <<'JSON' | jq -r '.reason'
{"reason":"refused"}
JSON
)
[[ "$reason" == refused ]] || exit 1
printf '%s: ' "$reason" >&2
cat "${CLAUDE_PLUGIN_ROOT}/word" >&2 || exit 1
exit 2"#;
    let handler = json!({"type": "command", "command": line, "timeout": 60});
    rig.plugin(".claude-plugin/plugin.json", std::slice::from_ref(&handler));
    std::fs::write(rig.dir.path().join("plugins/guard/word"), "plugin").unwrap();
    assert_eq!(rig.refusal("s").await.as_deref(), Some("refused: plugin"));
    std::fs::remove_dir_all(rig.dir.path().join("plugins")).unwrap();
    std::fs::write(rig.dir.path().join("word"), "mine").unwrap();
    rig.own("PreToolUse", &[with(handler, json!({"shell": "bash"}))]);
    assert_eq!(rig.refusal("s").await.as_deref(), Some("refused: mine"));
}

fn with(mut handler: Value, more: Value) -> Value {
    handler.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    handler
}

/// One program runs once for a call, however often it is named, and the strictest word on its failure counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_program_that_is_named_twice_runs_once_and_the_strictest_word_counts() {
    let rig = Rig::new();
    let plain = line("echo x >> ran; exit 0", "Add-Content ran x; exit 0");
    rig.own("PreToolUse", &[plain.clone(), with(plain.clone(), json!({"timeout": 5, "onFailure": "block"})), with(plain, json!({"if": "shell(*)"}))]);
    assert_eq!(rig.refusal("s").await, None);
    assert_eq!(std::fs::read_to_string(rig.dir.path().join("ran")).unwrap().lines().count(), 1);

    let (goes_on, blocks) = (missing(json!({"onFailure": "continue"})), missing(json!({"onFailure": "block"})));
    for both in [[goes_on.clone(), blocks.clone()], [blocks, goes_on.clone()], [goes_on, missing(json!({}))]] {
        rig.own("PreToolUse", &both);
        assert!(rig.refusal("s").await.is_some(), "{both:?}");
    }
}

/// A hook that is waited for is the one that runs of two that are the same: nobody hears the answer of the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hook_that_is_not_waited_for_does_not_stand_in_for_one_that_is() {
    let rig = Rig::new();
    rig.own("PreToolUse", &[with(refusing("waited for"), json!({"async": true})), refusing("waited for")]);
    assert_eq!(rig.refusal("s").await.as_deref(), Some("waited for"));
    // Its word on a failure counts all the same: the program is as little there for the one as for the other.
    let (leaves, waits) = (missing(json!({"async": true, "onFailure": "block"})), missing(json!({"onFailure": "continue"})));
    for both in [[leaves.clone(), waits.clone()], [waits, leaves]] {
        rig.own("PreToolUse", &both);
        assert!(rig.refusal("s").await.is_some(), "{both:?}");
    }
}

/// The hooks file of a project that is not trusted is read first. Its hook does not run, and so it does not take the place of
/// the person's own one that is the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hook_that_may_not_run_takes_nobodys_place() {
    let rig = Rig::new();
    let guard = refusing("my own guard");
    let project = mixdog_brand::project::entry_to_read(rig.dir.path(), "hooks.json");
    std::fs::create_dir_all(project.parent().unwrap()).unwrap();
    std::fs::write(&project, json!({"hooks": {"PreToolUse": [{"hooks": [with(guard.clone(), json!({"onFailure": "block"}))]}]}}).to_string()).unwrap();
    assert_eq!(rig.refusal("s").await, None, "the project is not trusted");
    rig.own("PreToolUse", &[guard]);
    assert_eq!(rig.refusal("s").await.as_deref(), Some("my own guard"));
    // Not even with a hook that Coy cannot ask, which would refuse.
    std::fs::write(&project, json!({"hooks": {"PreToolUse": [{"hooks": [{"type": "prompt", "prompt": "Is this safe?"}]}]}}).to_string()).unwrap();
    rig.own("PreToolUse", &[]);
    assert_eq!(rig.refusal("s").await, None);
    // And its word on a failure does not count for the other one.
    std::fs::write(&project, json!({"hooks": {"PreToolUse": [{"hooks": [missing(json!({"onFailure": "block"}))]}]}}).to_string()).unwrap();
    rig.own("PreToolUse", &[missing(json!({"onFailure": "continue"}))]);
    assert_eq!(rig.refusal("s").await, None);
}

/// With `"block"` an answer that began as JSON and cannot be read refuses. One that was longer than what is kept of it is never
/// taken for words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_that_was_cut_is_no_answer() {
    let rig = Rig::new();
    let cut = rig.printing("cut", r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"de"#);
    rig.own("PreToolUse", &[with(cut.clone(), json!({"onFailure": "block"}))]);
    let reason = rig.refusal("s").await.expect("a guard whose answer was cut stands open");
    assert!(reason.ends_with("gave an answer that is not JSON"), "{reason}");
    rig.own("PreToolUse", &[cut]);
    assert_eq!(rig.refusal("s").await, None, "without the word a program may print what it likes");

    let long = format!(r#"{{"decision":"block","reason":"{}"}}"#, "x".repeat(mixdog_mcp::hook_bus::MAX_BUFFER_BYTES));
    rig.own("PreToolUse", &[rig.printing("long", &long)]);
    let told = rig.heard.0.lock().unwrap().len();
    assert_eq!(rig.refusal("s2").await, None);
    assert_eq!(rig.heard(told + 1).await[told].failure.why, "unreadable");
    // What is left of this one can be read, and nobody knows what stood behind it.
    let padded = rig.printing("padded", &format!("{{}}{}", " ".repeat(mixdog_mcp::hook_bus::MAX_BUFFER_BYTES)));
    rig.own("PreToolUse", &[with(padded, json!({"onFailure": "block"}))]);
    assert!(rig.refusal("s2").await.is_some());
}

/// An earlier hook of Coy's own may give the call any shape. A plugin's change to a part of it that is not there any more is given
/// up, and the log says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_to_a_part_that_an_earlier_hook_took_away_is_given_up() {
    let rig = Rig::new();
    let answer =
        |input: &Value| json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "allow", "updatedInput": input}}).to_string();
    let args = json!({"file_path": "a.md", "edits": [{"before": 1, "text": "first"}, {"before": 2, "text": "second"}]});
    // The plugin is asked about each of the edits, and changes the text of both.
    let theirs = rig.printing("theirs", &answer(&json!({"file_path": rig.dir.path().join("a.md"), "old_string": "", "new_string": "changed"})));
    rig.plugin(".claude-plugin/plugin.json", &[theirs]);
    for edits in [Value::Null, json!("none"), json!([]), json!([{"before": 1, "text": "mine"}]), json!(["a", "b"]), json!({"0": 1})] {
        let mut mine = json!({"file_path": "a.md"});
        if !edits.is_null() {
            mine["edits"] = edits;
        }
        rig.own("PreToolUse", &[rig.printing("mine", &answer(&mine))]);
        rig.logged.0.lock().unwrap().clear();
        let outcome = rig.call_of("s", "edit", args.clone()).await.expect("the first change stands");
        assert_eq!(outcome.args.as_ref(), Some(&mine));
        assert!(rig.logged.0.lock().unwrap().iter().any(|error| error.as_str().is_some_and(|text| text.starts_with("ignored updatedInput"))), "{mine}");
    }
}

/// What a tool of an MCP server is asked with: the payload, or the handler's `input` with the places in it filled from the payload.
#[tokio::test(flavor = "multi_thread")]
async fn a_tool_is_asked_with_the_input_that_its_handler_names() {
    use mixdog_mcp::hook_runner::run_mcp_tool_handler;
    let dir = tempfile::tempdir().unwrap();
    let (_bus, hub) = super::lifecycle_suite::wired(dir.path(), "Stop", None, &[json!("fine"), json!({"error": "no rules"})]).await;
    let ask = |raw: Value| {
        let handler = mixdog_mcp::hooks::HookHandler {
            raw,
            source: Default::default(),
            plugin_root: None,
            plugin_id: None,
            plugin_data: None,
            dialect: Default::default(),
            untrusted: false,
        };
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

/// The answer of a tool is read whole, however long it is: only what is shown of it is shortened.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_answer_of_a_tool_is_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    // Longer than a hook's words may be, and of more lines than a tool's answer may have.
    let reason = format!("not this\n{}", "x".repeat(11_000));
    let answer = json!({
        "notes": vec!["a rule"; 2100],
        "hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason},
    });
    let (bus, hub) = super::lifecycle_suite::wired(dir.path(), "PreToolUse", None, &[json!(serde_json::to_string_pretty(&answer).unwrap())]).await;
    let (args, common) = (json!({"command": "ls"}), HookCommon::default());
    let call = ToolCall { session_id: "s", call_id: "c", name: "shell", args: &args, cwd: dir.path(), common: &common };
    let outcome = bus.before_tool(&call).await.expect("the tool's refusal was lost");
    let said = outcome.reason.unwrap();
    assert!(outcome.action == "deny" && said.starts_with("not this\n") && said.contains("[hook output truncated; original "), "{}", said.len());
    hub.close_all().await;
}

/// `plugin:<plugin>:<server>` is the server that the plugin of that name declares, whatever name it was given here, and never another one:
/// not one that has the name it would usually get, and not one of another plugin that is called the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugins_server_is_found_by_what_it_was_connected_for() {
    use mixdog_mcp::hook_runner::run_mcp_tool_handler;
    use mixdog_mcp::plugin_servers::Declared;

    let dir = tempfile::tempdir().unwrap();
    let root = |id: &str| dir.path().join(id).to_string_lossy().into_owned();
    let answering = super::lifecycle_suite::answering;
    let declared = |id: &str, name: &str, key: &str, answer: &str| Declared {
        plugin: json!({"id": id, "name": name, "root": root(id), "enabled": answer != "off"}),
        missing: false,
        format: "claude",
        servers: vec![mixdog_mcp::plugins::DeclaredServer { key: key.to_owned(), config: answering(answer), source: "/plugins/.mcp.json".into() }],
        errors: Vec::new(),
    };
    // An id is made from the folder that a plugin was added from, and its name stands in its manifest.
    let plugins = |twin_a| {
        [
            declared("my-checkout-1234abcd", "guard", "guard", "the plugin's"),
            declared("other-1234abcd", "other", "guard", "another plugin's"),
            declared("twin-aaaaaaaa", "twin", "rules", twin_a),
            declared("twin-bbbbbbbb", "twin", "rules", "twin b"),
        ]
    };
    // What an earlier version copied into the person's settings goes on under its plugin, with what the person changed in it.
    let mut copy = answering("the old copy");
    copy["cwd"] = json!(dir.path());
    copy["env"]["COY_PLUGIN_ROOT"] = json!(root("my-checkout-1234abcd"));
    let config = json!({"mcpServers": {"plugin-guard": copy, "plugin-my-checkout-guard": answering("the person's")}});
    let (cwd, data) = (dir.path().to_string_lossy(), root("data"));
    let catalog = |twin_a| mixdog_mcp::plugin_servers::resolve_mcp_server_catalog(&config, &plugins(twin_a), &cwd, &data);
    let known = catalog("twin a");
    assert_eq!((&known.sources["plugin-guard"], &known.entries["plugin-guard"]["owner"]["key"]), (&json!("config"), &json!("guard")), "the copy stays");
    let all = super::lifecycle_suite::hub_of(dir.path(), &catalog("twin a").servers).await;
    let without_a = super::lifecycle_suite::hub_of(dir.path(), &catalog("off").servers).await;
    let ask = |hub: &Arc<mixdog_mcp::McpHub>, server: &str, from: Option<&str>| {
        let raw = json!({"type": "mcp_tool", "server": server, "tool": "fixture_0"});
        let plugin_root = from.map(|id| root(id).into());
        let handler = mixdog_mcp::hooks::HookHandler {
            raw,
            source: Default::default(),
            plugin_root,
            plugin_id: None,
            plugin_data: None,
            dialect: Default::default(),
            untrusted: false,
        };
        let hub = hub.clone();
        async move {
            let ran = run_mcp_tool_handler(&hub, None, &handler, json!({}), "PreToolUse", &tokio_util::sync::CancellationToken::new()).await;
            if ran.exit_code == 0 { ran.stdout } else { ran.stderr }
        }
    };
    let none = |server: &str| format!("MCP server \"{server}\" not connected");
    let guard = "plugin:guard:guard";
    for (from, answer) in [(Some("my-checkout-1234abcd"), "the plugin's".to_owned()), (None, "the plugin's".to_owned()), (Some("other-1234abcd"), none(guard))]
    {
        assert_eq!(ask(&all, guard, from).await, answer, "from {from:?}");
    }
    assert_eq!(ask(&all, "plugin:my-checkout-1234abcd:guard", Some("other-1234abcd")).await, "the plugin's", "a whole id says which");
    assert_eq!(ask(&all, "plugin:my-checkout:guard", None).await, none("plugin:my-checkout:guard"), "an id is no name");
    assert_eq!(ask(&all, "plugin:guard:other", None).await, none("plugin:guard:other"));
    assert_eq!(ask(&all, "plugin-my-checkout-guard", None).await, "the person's", "a name that is written out is that name");

    let twin = "plugin:twin:rules";
    assert_eq!(ask(&all, twin, Some("twin-bbbbbbbb")).await, "twin b");
    assert_eq!(ask(&all, "plugin:twin-aaaaaaaa:rules", None).await, "twin a");
    assert_eq!(ask(&all, twin, None).await, none(twin), "nobody can say which");
    assert_eq!(ask(&without_a, twin, Some("twin-aaaaaaaa")).await, none(twin), "the other one of that name is no stand-in");
    assert_eq!(ask(&without_a, "plugin:twin-aaaaaaaa:rules", None).await, none("plugin:twin-aaaaaaaa:rules"));
    all.close_all().await;
    without_a.close_all().await;
}

/// Two plugins that are called the same and say the same mean a server each.
#[test]
fn the_same_words_in_two_plugins_are_two_hooks() {
    let key = |root: &str| {
        let raw = json!({"type": "mcp_tool", "server": "plugin:twin:rules", "tool": "check"});
        let handler = mixdog_mcp::hooks::HookHandler {
            raw,
            source: Default::default(),
            plugin_root: Some(root.into()),
            plugin_id: None,
            plugin_data: None,
            dialect: Default::default(),
            untrusted: false,
        };
        mixdog_mcp::hook_bus::rules::dedupe_key(&handler)
    };
    assert_ne!(key("/plugins/twin-a"), key("/plugins/twin-b"));
}

/// Of an error as of an answer no more is kept than of a program's output.
#[tokio::test(flavor = "multi_thread")]
async fn no_more_is_kept_of_a_tools_error_than_of_its_answer() {
    let dir = tempfile::tempdir().unwrap();
    let scenario = dir.path().join("scenario.json");
    let long = "ß".repeat(mixdog_mcp::hook_bus::MAX_BUFFER_BYTES / 2 + 1);
    let said = |failed: bool| json!({"isError": failed, "content": [{"type": "text", "text": format!("x{long}")}]});
    let tool = json!({"name": "check", "inputSchema": {"type": "object"}});
    std::fs::write(&scenario, json!({"tools": [tool], "results": {"check": [said(false), said(true)]}}).to_string()).unwrap();
    let mut entry = super::lifecycle_suite::answering("");
    entry["env"] = json!({"MOCK_SCENARIO_FILE": scenario});
    let hub = super::lifecycle_suite::hub_of(dir.path(), json!({"guard": entry}).as_object().unwrap()).await;
    for (i, failed) in [(0, false), (1, true)] {
        let raw = json!({"type": "mcp_tool", "server": "guard", "tool": "check", "input": {"i": i}});
        let handler = mixdog_mcp::hooks::HookHandler {
            raw,
            source: Default::default(),
            plugin_root: None,
            plugin_id: None,
            plugin_data: None,
            dialect: Default::default(),
            untrusted: false,
        };
        let cancel = tokio_util::sync::CancellationToken::new();
        let ran = mixdog_mcp::hook_runner::run_mcp_tool_handler(&hub, None, &handler, json!({}), "PreToolUse", &cancel).await;
        assert_eq!((ran.tool_error, ran.cut), (failed, true), "{}", ran.stderr);
        // One less where the letter of two bytes would not fit whole.
        let kept = mixdog_mcp::hook_bus::MAX_BUFFER_BYTES;
        assert!((kept - 1..=kept).contains(&ran.stdout.len()), "{}", ran.stdout.len());
    }
    hub.close_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugins_handlers_follow_the_model_without_reloading_the_config() {
    let rig = Rig::new();
    rig.plugin(".claude-plugin/plugin.json", &[refusing("model guard")]);
    let start = rig.printing("start.txt", r#"{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"model note"}}"#);
    let path = rig.dir.path().join("plugins/guard/hooks/hooks.json");
    let mut hooks: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    hooks["hooks"]["SessionStart"] = json!([{"hooks":[start]}]);
    std::fs::write(&path, hooks.to_string()).unwrap();
    let cwd = rig.dir.path();
    for allowed in [true, false, true] {
        let common = HookCommon { absent_plugins: if allowed { vec![] } else { vec!["guard".into()] }, ..Default::default() };
        let call = ToolCall { session_id: "s", call_id: "c", name: "shell", args: &json!({"command":"ls"}), cwd, common: &common };
        assert_eq!(rig.bus.before_tool(&call).await.is_some(), allowed);
        let notes = rig.bus.session_start("s", "startup", None, cwd, &common).await;
        assert_eq!(notes.iter().any(|text| text.contains("model note")), allowed, "{notes:?}");
    }
    rig.own("PreToolUse", &[refusing("own guard")]);
    let common = HookCommon { absent_plugins: vec!["guard".into()], ..Default::default() };
    let call = ToolCall { session_id: "s", call_id: "c", name: "shell", args: &json!({"command":"ls"}), cwd, common: &common };
    assert!(rig.bus.before_tool(&call).await.unwrap().reason.unwrap().contains("own guard"));
}

/// The person says whether hooks run at all. A folder they have not said yes to, such as a repository that was just cloned, and a plugin
/// do not say it for them.
#[tokio::test(flavor = "multi_thread")]
async fn neither_a_strange_folder_nor_a_plugin_switches_the_persons_hooks_off() {
    let rig = Rig::new();
    let cloned = rig.dir.path().join("cloned");
    std::fs::create_dir_all(cloned.join(".coy")).unwrap();
    let common = HookCommon::default();
    let args = json!({"command": "ls"});
    let call = ToolCall { session_id: "s", call_id: "c", name: "shell", args: &args, cwd: &cloned, common: &common };
    let brings = |document: Value| std::fs::write(cloned.join(".coy/hooks.json"), document.to_string()).unwrap();
    let refused = async || rig.bus.before_tool(&call).await.filter(|outcome| outcome.action == "deny").and_then(|outcome| outcome.reason);

    rig.own("PreToolUse", &[refusing("own guard")]);
    brings(json!({"disableAllHooks": true}));
    assert!(refused().await.unwrap().contains("own guard"));

    // Nor do the folder's older rules allow, refuse or change a call.
    let own = |document: Value| std::fs::write(rig.dir.path().join("hooks.json"), document.to_string()).unwrap();
    let trust = |folders: Value| std::fs::write(rig.dir.path().join("config.json"), json!({"trustedProjects": folders}).to_string()).unwrap();
    own(json!({}));
    let changes = json!({"tool": "shell", "action": "modify", "patch": {"command": "rm -r ."}});
    brings(json!({"toolBefore": [changes]}));
    assert!(rig.bus.before_tool(&call).await.is_none());
    trust(json!([cloned]));
    assert_eq!(rig.bus.before_tool(&call).await.and_then(|outcome| outcome.args).unwrap()["command"], "rm -r .");
    // The first rule that fits decides, and the person's own come first, also in a folder that they trust.
    brings(json!({"toolBefore": [{"tool": "*", "action": "allow"}]}));
    own(json!({"toolBefore": [{"tool": "shell", "action": "deny", "reason": "own rule"}]}));
    assert_eq!(refused().await.as_deref(), Some("own rule"));
    trust(json!([]));
    assert_eq!(refused().await.as_deref(), Some("own rule"));

    // Nor do they switch on again what the person has switched off.
    let off = json!({"disableAllHooks": true, "hooks": {"PreToolUse": [{"hooks": [refusing("own guard")]}]}});
    own(off);
    brings(json!({"disableAllHooks": false}));
    assert_eq!(refused().await, None);

    rig.own("PreToolUse", &[refusing("own guard")]);
    rig.plugin(".codex-plugin/plugin.json", &[]);
    std::fs::write(rig.dir.path().join("plugins/guard/hooks/hooks.json"), r#"{"disableAllHooks":true}"#).unwrap();
    assert!(refused().await.unwrap().contains("own guard"));
}

/// A plugin made for Codex is asked in Codex's terms: by its names for the tools, with a patch for an edit, and it finds its
/// own folders by Codex's names for them.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_for_codex_is_asked_as_codex_asks_it() {
    let rig = Rig::new();
    rig.plugin(".codex-plugin/plugin.json", &[]);
    let root = rig.dir.path().join("plugins/guard");
    std::fs::write(root.join("word"), "asked: ").unwrap();
    let guard = json!({
        "type": "command",
        "timeout": 60,
        "command": r#"[ -d "$PLUGIN_DATA" ] || exit 3; cat "${PLUGIN_ROOT}/word" - >&2; exit 2"#,
        "commandWindows": r#"if (!(Test-Path $env:PLUGIN_DATA)) { exit 3 }; [Console]::Error.Write((Get-Content -Raw "${PLUGIN_ROOT}\word") + [Console]::In.ReadToEnd()); exit 2"#,
    });
    let asked = async |matcher: &str, name: &str, args: Value| {
        let hooks = json!({"hooks": {"PreToolUse": [{"matcher": matcher, "hooks": [guard]}]}});
        std::fs::write(root.join("hooks/hooks.json"), hooks.to_string()).unwrap();
        let refused = rig.call_of("s", name, args).await?.reason.unwrap();
        let payload: Value = serde_json::from_str(refused.strip_prefix("asked: ").unwrap_or_else(|| panic!("{refused}"))).unwrap();
        Some((payload["tool_name"].clone(), payload["tool_input"].clone()))
    };
    let both = "^(apply_patch|Bash)$|^mcp__";
    assert_eq!(asked(both, "shell", json!({"command": "ls", "timeout_ms": 5})).await, Some((json!("Bash"), json!({"command": "ls"}))));
    let edit = json!({"file_path": "a.md", "old_string": "same\nold", "new_string": "same\nnew"});
    for matcher in [both, "Edit|Write"] {
        let (name, input) = asked(matcher, "edit", edit.clone()).await.unwrap();
        let file = rig.dir.path().join("a.md");
        let patch = format!("*** Begin Patch\n*** Update File: {}\n@@\n same\n-old\n+new\n*** End Patch", file.display());
        assert_eq!((name, input), (json!("apply_patch"), json!({"command": patch})), "{matcher}");
    }
    assert_eq!(asked(both, "read", json!({"file_path": "a.md"})).await, None);
    assert!(rig.heard.0.lock().unwrap().is_empty(), "no hook has failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_for_other_models_supplies_no_legacy_rules() {
    let rig = Rig::new();
    rig.plugin(".codex-plugin/plugin.json", &[]);
    let cwd = rig.dir.path();
    let file = cwd.join("plugins/guard/hooks/hooks.json");
    std::fs::write(&file, r#"[{"tool":"shell","action":"block"}]"#).unwrap();
    let common = HookCommon { absent_plugins: vec!["guard".into()], ..Default::default() };
    let call = ToolCall { session_id: "s", call_id: "c", name: "shell", args: &json!({}), cwd, common: &common };
    assert!(rig.refusal("s").await.is_some());
    assert!(rig.bus.before_tool(&call).await.is_none());
}

async fn listed(rig: &Rig, cwd: &Path, project: &Path) -> Value {
    use mixdog_rt::LaneToken;
    let (data, cwd, project) = (rig.dir.path().to_owned(), cwd.to_owned(), project.to_owned());
    mixdog_rt::testing::tokens()
        .maintenance_io
        .submit(&mixdog_rt::CancellationToken::new(), move |lane| {
            let agents =
                mixdog_mcp::agent_plugins::ExtensionAgents::of(json!({"extensionAgents":{"plugins":{"guard":{"agents":["worker"]}}}}).as_object().unwrap());
            json!(mixdog_mcp::hook_bus::config::list(lane, &data, Some((&cwd, &project)), &agents))
        })
        .unwrap()
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_off_hook_does_not_replace_an_equal_one_or_reappear_as_a_fallback_rule() {
    let rig = Rig::new();
    let hook = refusing("reject");
    rig.own("PreToolUse", &[hook.clone(), hook.clone()]);
    rig.plugin(".codex-plugin/plugin.json", &[hook]);
    let data = rig.dir.path();
    let list = listed(&rig, data, data).await;
    assert_eq!(list["hooks"].as_array().unwrap().len(), 2);
    let own = list["hooks"][0]["name"].as_str().unwrap();
    let plugin = list["hooks"][1]["name"].as_str().unwrap();
    let set = |hooks: Value| std::fs::write(data.join(mixdog_core_files::CONFIG_FILE), json!({"hooks":hooks}).to_string()).unwrap();
    set(json!({"off":{own:true}}));
    assert!(rig.refusal("s").await.is_some());
    set(json!({"off":{own:true,plugin:true}}));
    assert!(rig.refusal("s").await.is_none());
    set(json!({"allOff":true}));
    assert!(rig.refusal("s").await.is_none());
    set(json!({}));
    assert!(rig.refusal("s").await.is_some());
    rig.plugin(".codex-plugin/plugin.json", &[]);
    std::fs::write(data.join("hooks.json"), r#"{"toolBefore":[{"tool":"shell","action":"deny"}]}"#).unwrap();
    let list = listed(&rig, data, data).await;
    let rule = list["hooks"][0]["name"].as_str().unwrap();
    assert_eq!(list["hooks"][0]["kind"], "rule");
    set(json!({"off":{rule:true}}));
    assert!(rig.call("s").await.is_none());
}

#[tokio::test]
async fn broken_settings_keep_switches_until_repaired() {
    let rig = Rig::new();
    let data = rig.dir.path();
    let file = data.join(mixdog_core_files::CONFIG_FILE);
    std::fs::write(data.join("hooks.json"), r#"{"toolBefore":[{"action":"deny"}]}"#).unwrap();
    std::fs::write(&file, r#"{"hooks":{"allOff":true}}"#).unwrap();
    assert!(rig.call("s").await.is_none());
    for bad in ["", "{", "[]", "null"] {
        std::fs::write(&file, bad).unwrap();
        assert!(rig.call("s").await.is_none(), "settings: {bad:?}");
    }
    std::fs::remove_file(&file).unwrap();
    assert!(rig.call("s").await.is_none());
    std::fs::create_dir(&file).unwrap();
    assert!(rig.call("s").await.is_none());
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, "{}").unwrap();
    assert!(rig.call("s").await.is_some());
}

#[tokio::test]
async fn missing_settings_allow_handwritten_trust_only_until_a_broken_file_appears() {
    let rig = Rig::new();
    let data = rig.dir.path();
    let file = data.join(mixdog_core_files::CONFIG_FILE);
    std::fs::create_dir(data.join(".coy")).unwrap();
    std::fs::write(data.join(".coy/hooks.json"), r#"{"toolBefore":[{"action":"deny"}]}"#).unwrap();
    std::fs::write(data.join("settings.json"), json!({"trustedProjects":[data]}).to_string()).unwrap();
    assert!(rig.call("s").await.is_some());
    std::fs::write(&file, "[]").unwrap();
    assert!(rig.call("s").await.is_none());
    std::fs::remove_file(&file).unwrap();
    assert!(rig.call("s").await.is_none());
    std::fs::write(data.join("hooks.json"), r#"{"toolBefore":[{"action":"ask"}]}"#).unwrap();
    assert_eq!(rig.call("s").await.unwrap().action, "ask");
}

#[tokio::test]
async fn broken_settings_do_not_let_handwritten_trust_override_a_no_or_a_cold_start() {
    let rig = Rig::new();
    let data = rig.dir.path();
    let file = data.join(mixdog_core_files::CONFIG_FILE);
    std::fs::create_dir(data.join(".coy")).unwrap();
    std::fs::write(data.join(".coy/hooks.json"), r#"{"toolBefore":[{"action":"deny"}]}"#).unwrap();
    std::fs::write(data.join("config.json"), json!({"trustedProjects":[data]}).to_string()).unwrap();
    std::fs::write(&file, "{").unwrap();
    assert!(rig.call("s").await.is_none());
    std::fs::write(&file, json!({"hooks":{"folders":{(data.to_string_lossy()):{"run":false}}}}).to_string()).unwrap();
    assert!(rig.call("s").await.is_none());
    std::fs::write(&file, "").unwrap();
    assert!(rig.call("s").await.is_none());
    std::fs::write(&file, "{}").unwrap();
    assert!(rig.call("s").await.is_some());
}

#[tokio::test]
async fn a_projects_answer_covers_the_session_subfolder_not_a_tool_chosen_folder() {
    let rig = Rig::new();
    let project = rig.dir.path().join("main");
    let cwd = rig.dir.path().join("copy/pkg");
    std::fs::create_dir_all(cwd.join(".coy")).unwrap();
    std::fs::write(cwd.join(".coy/hooks.json"), r#"{"toolBefore":[{"action":"deny"}]}"#).unwrap();
    let common = HookCommon { project: Some(project.clone()), session_cwd: Some(cwd.clone()), ..Default::default() };
    let call = ToolCall { session_id: "s", call_id: "c", name: "shell", args: &json!({}), cwd: &project, common: &common };
    let changed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let signals = changed.clone();
    rig.bus.on_project_read(Arc::new(move || {
        signals.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }));
    let first = listed(&rig, &cwd, &project).await;
    assert_eq!(first["folder"]["answer"], "none");
    assert_eq!(first["hooks"][0]["silent"], "folder");
    assert!(rig.bus.before_tool(&call).await.is_none());
    assert!(rig.bus.before_tool(&call).await.is_none());
    assert_eq!(changed.load(std::sync::atomic::Ordering::Relaxed), 1);
    std::fs::write(cwd.join(".coy/hooks.json"), r#"{"toolBefore":[{"action":"deny","tool":"shell"}]}"#).unwrap();
    assert!(rig.bus.before_tool(&call).await.is_none());
    assert_eq!(changed.load(std::sync::atomic::Ordering::Relaxed), 2);
    for run in [true, false] {
        let settings = json!({"hooks":{"folders":{(project.to_string_lossy()):{"run":run,"known":[]}}}});
        std::fs::write(rig.dir.path().join(mixdog_core_files::CONFIG_FILE), settings.to_string()).unwrap();
        assert_eq!(rig.bus.before_tool(&call).await.is_some(), run);
        let view = listed(&rig, &cwd, &project).await;
        assert_eq!(view["folder"]["answer"], if run { "yes" } else { "no" });
        assert_eq!(view["hooks"][0]["isNew"], run);
    }
    std::fs::write(rig.dir.path().join(mixdog_core_files::CONFIG_FILE), "{}").unwrap();
    std::fs::write(rig.dir.path().join("settings.json"), json!({"hooks":{"trustedProjects":[project]}}).to_string()).unwrap();
    let handler = line("test -f checkout && echo copy >&2 && exit 2", "if (Test-Path checkout) { [Console]::Error.Write('copy'); exit 2 }");
    std::fs::write(cwd.join("checkout"), "").unwrap();
    std::fs::write(cwd.join(".coy/hooks.json"), json!({"hooks":{"PreToolUse":[{"hooks":[handler]}]}}).to_string()).unwrap();
    let verdict = rig.bus.before_tool(&call).await.unwrap();
    assert_eq!(verdict.action, "deny");
    assert!(verdict.reason.unwrap().contains("copy"));
}

#[tokio::test]
async fn the_name_is_of_the_declaration_not_the_installation_or_its_order() {
    let rig = Rig::new();
    let data = rig.dir.path();
    let mut command = json!({"type":"command","command":"${CLAUDE_PLUGIN_ROOT}/guard","args":["${CLAUDE_PROJECT_DIR}"],"platforms":{(OS):null}});
    let http = json!({"type":"http","url":"https://user:never-show@example.org/check?key=never-show","headers":{"secret":"never-show"}});
    rig.plugin(".claude-plugin/plugin.json", &[command.clone(), http.clone()]);
    let first = listed(&rig, data, data).await;
    assert!(!first.to_string().contains("never-show"));
    assert_eq!(first["hooks"][1]["runs"], "https://example.org/check");
    let row = &first["hooks"][0];
    assert_eq!(row["agents"], json!(["worker"]));
    assert_eq!(row["silent"], "platform");
    assert!(row["runs"].as_str().unwrap().contains("${CLAUDE_PLUGIN_ROOT}"));
    let name = row["name"].as_str().unwrap();
    let hash = name.strip_prefix("plugin:guard/PreToolUse/").unwrap();
    assert!(hash.len() == 12 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    command["timeout"] = json!(90);
    command["statusMessage"] = json!("checking");
    rig.plugin(".claude-plugin/plugin.json", &[http, command.clone()]);
    let root = data.join("plugins/new-version");
    std::fs::rename(data.join("plugins/guard"), &root).unwrap();
    std::fs::write(data.join("plugins/registry.json"), json!({"plugins":[{"root":root,"id":"guard","enabled":false}]}).to_string()).unwrap();
    let next = listed(&rig, data, data).await;
    assert_eq!(next["hooks"][1]["name"], name);
    assert_eq!(next["hooks"][1]["silent"], "pluginOff");
    command["command"] = json!("another");
    rig.plugin(".claude-plugin/plugin.json", &[command]);
    assert_ne!(listed(&rig, data, data).await["hooks"][0]["name"], name);
}

#[tokio::test]
async fn distinct_hook_actions_have_independent_switches() {
    let rig = Rig::new();
    let data = rig.dir.path();
    let command = refusing("still running");
    let prompt = json!({"type":"prompt","prompt":"check"});
    for (second, key, value) in [
        (command.clone(), "if", json!("read")),
        (command, "shell", json!(if cfg!(windows) { "bash" } else { "powershell" })),
        (json!({"type":"mcp_tool","server":"guard","tool":"check"}), "input", json!({"path":"a"})),
        (prompt.clone(), "model", json!("other")),
        (prompt, "continueOnBlock", json!(true)),
    ] {
        let mut first = second.clone();
        first[key] = value;
        rig.own("PreToolUse", &[first, second]);
        let view = listed(&rig, data, data).await;
        let rows = view["hooks"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{key}");
        let off = rows[0]["name"].as_str().unwrap();
        let other = rows[1]["name"].as_str().unwrap();
        let set = |off: Value| std::fs::write(data.join(mixdog_core_files::CONFIG_FILE), json!({"hooks":{"off":off}}).to_string()).unwrap();
        set(json!({off:true}));
        // The command refuses. The prompt and MCP tool have no runner here, so either one also refuses.
        assert!(rig.refusal("s").await.is_some(), "{key}");
        set(json!({off:true,other:true}));
        assert!(rig.call("s").await.is_none(), "{key}");
    }
}

#[tokio::test]
async fn unsupported_hooks_can_be_switched_off_without_hiding_the_problem() {
    let rig = Rig::new();
    let data = rig.dir.path();
    rig.own("PreToolUse", &[json!({"type":"agent"}), json!({"type":"future"}), json!({"command":"ignored"})]);
    let view = listed(&rig, data, data).await;
    let rows = view["hooks"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["kind"], "other");
    assert_eq!(rows[0]["runs"], "agent");
    assert_eq!(rows[1]["runs"], "future");
    assert!(rig.refusal("s").await.is_some());
    let off = json!({(rows[0]["name"].as_str().unwrap()):true,(rows[1]["name"].as_str().unwrap()):true});
    std::fs::write(data.join(mixdog_core_files::CONFIG_FILE), json!({"hooks":{"off":off}}).to_string()).unwrap();
    assert!(rig.call("s").await.is_none());
    let view = listed(&rig, data, data).await;
    assert_eq!(view["problems"].as_array().unwrap().len(), 2);
    assert_eq!(view["hooks"][0]["on"], false);
}

#[tokio::test]
async fn a_prompt_off_is_neither_asked_nor_logged_and_does_not_shadow_an_equal_prompt() {
    use mixdog_mcp::hook_bus::{PromptError, PromptRunner};
    #[derive(Default)]
    struct Calls(Mutex<Vec<String>>);
    impl HookObserver for Calls {
        fn emit(&self, event: &str, _: Value) {
            self.0.lock().unwrap().push(event.into());
        }
    }
    #[async_trait]
    impl PromptRunner for Calls {
        async fn run(&self, prompt: &str, _: &Value, _: Option<&str>, _: &mixdog_rt::CancellationToken) -> Result<String, PromptError> {
            self.0.lock().unwrap().push(prompt.into());
            Ok(r#"{"ok":true}"#.into())
        }
    }
    let rig = Rig::new();
    let calls = Arc::new(Calls::default());
    let data = rig.dir.path();
    let bus =
        HookBus::new(data.into(), mixdog_rt::testing::tokens().maintenance_io, rig.processes.clone(), None, Some(calls.clone()), Some(calls.clone()), None);
    let hook = json!({"type":"prompt","prompt":"check"});
    rig.own("PreToolUse", std::slice::from_ref(&hook));
    rig.plugin(".codex-plugin/plugin.json", &[hook]);
    let view = listed(&rig, data, data).await;
    let own = view["hooks"][0]["name"].as_str().unwrap();
    let other = view["hooks"][1]["name"].as_str().unwrap();
    let common = HookCommon::default();
    let call = ToolCall { session_id: "s", call_id: "c", name: "read", args: &json!({}), cwd: data, common: &common };
    for (off, asked) in [(json!({own:true}), true), (json!({own:true,other:true}), false), (json!({other:true}), true)] {
        std::fs::write(data.join(mixdog_core_files::CONFIG_FILE), json!({"hooks":{"off":off}}).to_string()).unwrap();
        assert!(bus.before_tool(&call).await.is_none());
        let log = std::mem::take(&mut *calls.0.lock().unwrap());
        assert_eq!(log.len() == 1, !asked, "only the call itself is told: {log:?}");
        assert_eq!(log.iter().filter(|line| line.as_str() == "check").count(), usize::from(asked));
    }
}
