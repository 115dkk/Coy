use super::super::own_shell::ShellLayout;
use super::*;
use serde_json::json;
use std::path::PathBuf;

struct Source(Arc<ShellLayout>);

impl ShellSource for Source {
    fn layout(&self) -> Option<Arc<ShellLayout>> {
        Some(self.0.clone())
    }
    fn configured(&self) -> String {
        "coy-bash".into()
    }
    fn kept_default(&self) -> Option<String> {
        Some("pwsh.exe".into())
    }
    fn resolve_default(&self) -> String {
        panic!("no probe needed")
    }
    fn keep_default(&self, _: &str, _: String) {}
}

fn windows(rig: &Rig, package: PathBuf) -> (Arc<ExecRuntime>, Arc<dyn Tool>) {
    let mut config = rig.runtime.config.clone_for_test();
    config.windows = true;
    config.powershell = true;
    let layout = ShellLayout::new(package, rig.dir.path().join("Coy data"));
    config.shell = Arc::new(Source(Arc::new(layout)));
    let runtime = ExecRuntime::new(config);
    let shell = Arc::new(ShellTool::with_background(runtime.clone(), true));
    (runtime, shell)
}

fn stub(rig: &Rig) -> PathBuf {
    let shipped = rig.dir.path().join("native-tools/shell");
    for folder in ["usr/bin", "etc", "licenses"] {
        std::fs::create_dir_all(shipped.join(folder)).unwrap();
    }
    for name in ["bash", "awk", "jq", "winuxcmd"] {
        std::fs::write(shipped.join(format!("usr/bin/{name}.exe")), name).unwrap();
    }
    std::fs::write(shipped.join("shell.json"), r#"{"id":"stub","links":{}}"#).unwrap();
    std::fs::write(shipped.join("etc/fstab"), "").unwrap();
    shipped
}

#[tokio::test]
async fn one_pool_serves_both_windows_shells_without_switching_an_existing_call() {
    let rig = rig();
    rig.processes.exit_at_once.store(true, std::sync::atomic::Ordering::SeqCst);
    let (runtime, ps) = windows(&rig, stub(&rig));
    let bash = ShellKind::CoyBash.bind(&ps);
    let line = json!({"command": "Start-Sleep 5"});
    assert_eq!(ps.command_line(&line).unwrap().languages, &[ShellLanguage::PowerShell]);
    assert_eq!(bash.command_line(&line).unwrap().languages, &[ShellLanguage::Posix]);
    assert!(bash.command_line(&line).unwrap().windows);
    assert!(body(ps.call(&ctx(&rig, "blocked"), line.clone()).await).contains("Blocked"));
    let mut line = line;
    line["requestedShellType"] = json!("powershell");
    bash.call(&ctx(&rig, "plain"), line).await.unwrap();
    ps.call(&ctx(&rig, "ps"), json!({"command":"echo hi"})).await.unwrap();
    let posix = super::super::shell::shell_spec(ShellKind::Posix, true);
    assert_eq!(bash.spec().input_schema, posix.input_schema);
    let extra = "This is Bash on Windows: C:/dir and /c/dir both work, and Windows programs run by name.";
    assert_eq!(bash.spec().description, format!("{} {extra}", posix.description));
    assert_eq!(ps.spec().description, super::super::shell::shell_spec(ShellKind::PowerShell, true).description);
    let command = "printf '%s' '한글' | cat";
    for foreign in ForeignShellTool::of(&Arc::new(ShellTool::new(runtime))) {
        let tool = ShellKind::CoyBash.bind(&foreign);
        let args = json!({"command":command, "requestedShellType":"powershell"});
        assert_eq!(tool.command_line(&args).unwrap().languages, &[ShellLanguage::Posix]);
        tool.call(&ctx(&rig, &tool.spec().name), args).await.unwrap();
    }
    let bin = rig.dir.path().join("Coy data/shell/stub/usr/bin");
    let seen = rig.processes.seen.lock().unwrap();
    for (index, (spec, env)) in seen.iter().enumerate() {
        let variable = |key: &str| env.set.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, value)| value.as_str());
        if index == 1 {
            assert!(matches!(spec, CommandSpec::Shell { shell: Some(program), .. } if program == "pwsh.exe"));
            assert!(variable("COY_SHELL_SCRIPT").is_none());
        } else {
            let CommandSpec::Argv { program, args } = spec else { panic!("{spec:?}") };
            assert_eq!(program, bin.join("bash.exe").to_string_lossy().as_ref());
            assert_eq!(args[0], "-c");
            assert!(!args[1].contains('\n') && !args[1].contains(command), "an error names the lines of the script");
            assert!(variable("COY_SHELL_LOOKUP").unwrap().starts_with("command_not_found_handle"));
            assert_eq!(variable("PATH").unwrap().split(';').next().unwrap(), bin.to_string_lossy());
            assert_eq!(variable("COY_SHELL_SCRIPT"), Some(if index == 0 { "Start-Sleep 5" } else { command }));
            assert_eq!(variable("LC_ALL"), Some("C.UTF-8"));
        }
    }
}

#[tokio::test]
async fn oversized_utf16_entry_goes_to_a_utf8_file() {
    let rig = rig();
    let mut env = EnvSpec::default();
    let script = "🚀".repeat(16_380);
    let shell = super::super::own_shell::OwnShell { bash: "bin/bash.exe".into(), bin: "bin".into() };
    let (spec, path) = super::super::windows_bash::invocation(rig.tokens.spawn_io, &CancellationToken::new(), &shell, &script, &mut env, "old").await.unwrap();
    let path = path.unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), script);
    std::fs::remove_file(path).unwrap();
    assert!(matches!(spec, CommandSpec::Argv { args, .. } if args[1].contains("COY_SHELL_FILE")));
    assert!(!env.set.iter().any(|(key, _)| key == "COY_SHELL_SCRIPT"));
}

#[test]
fn windows_rules_read_the_same_line_in_the_chosen_language() {
    use crate::policy::command_rules::{Reading, check};
    let rules = json!({"deny":["npm test"]});
    let verdict = |command| serde_json::to_value(check(r"npm te\st", &rules, Reading::configured(true, command))).unwrap()["verdict"].clone();
    assert_eq!(verdict("coy-bash"), "forbidden");
    assert_eq!(verdict("pwsh"), "neither");
}

#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_windows_bash_runs_batch_files_pipes_and_jobs_and_ends_the_tree() {
    let Some(shipped) = std::env::var_os("COY_TEST_SHELL") else { return };
    let mut rig = rig();
    rig.manager = Arc::new(mixdog_spawn::LocalProcessManager::new(rig.tokens.spawn_io, mixdog_spawn::ProcessConfig::default()));
    let (runtime, ps) = windows(&rig, shipped.into());
    let bash = ShellKind::CoyBash.bind(&ps);
    let command = "cat <<'END' | grep '한글'\n한글 'single' \"double\"\nEND";
    let out = body(bash.call(&ctx(&rig, "pipe"), json!({"command":command})).await);
    assert!(out.contains("한글 'single' \"double\""), "{out}");
    std::fs::write(rig.dir.path().join("coy-npm.cmd"), "@echo %~1\r\n@exit /b 17\r\n").unwrap();
    for (call, name) in [("path", "coy-npm"), ("slash", "./coy-npm")] {
        let command = format!("export PATH=\"$PWD:$PATH\"; {name} 'a b'");
        let out = body(bash.call(&ctx(&rig, call), json!({"command":command})).await);
        assert!(out.contains("a b") && out.contains("exit code: 17"), "{out}");
    }
    let out = body(bash.call(&ctx(&rig, "bg"), json!({"command":"sleep 1; echo ready", "background":true})).await);
    assert!(out.contains("task-bg"), "{out}");
    let job = runtime.get_by_id("task-bg").unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(15), job.settled()).await.unwrap();
    assert!(job.viewer_tail_lines(5, 1000).contains("ready"));
    let command = "bash -c 'echo started; sleep 3; echo leaked > leaked' & wait";
    let out = body(bash.call(&ctx(&rig, "kill"), json!({"command":command, "timeout_ms":1200})).await);
    assert!(out.contains("started") && out.contains("[timeout: 1200ms"), "{out}");
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert!(!rig.dir.path().join("leaked").exists());
}

#[test]
fn bash_drive_mounts_are_native_when_coy_moves_cd_into_cwd() {
    use super::super::windows_bash::native_cwd;
    assert_eq!(native_cwd("/c/dir".into()), "C:/dir");
    assert_eq!(native_cwd("/tmp".into()), "/tmp");
}

#[test]
fn a_called_path_gets_a_function_and_an_argument_none() {
    use super::super::windows_bash::lookup;
    let called = |command: &str| {
        let text = lookup(command);
        text.lines().filter_map(|line| Some(line.strip_prefix("function ")?.split(' ').next()?.to_owned())).collect::<Vec<_>>()
    };
    assert_eq!(called("cd app && ./gradlew build src/main.rs | tee out/log.txt"), ["./gradlew"]);
    assert_eq!(called("if ! CI=1 ./a/run; then C:/tools/b x/y; fi\nout=$(node_modules/.bin/tsc); ./a/run"), ["./a/run", "C:/tools/b", "node_modules/.bin/tsc"]);
    assert_eq!(called("cat <<'END' > notes.txt\n./not/run\nEND\necho './nor/this' https://example.com/a; build/"), [""; 0]);
}
