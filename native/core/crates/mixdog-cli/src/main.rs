//! `coyd serve | ctl | migrate | server-ensure` (SPEC §3.2). Argument parsing only; every
//! subcommand body lives in the daemon, migrate, client or spawn crate it names.

#[cfg(feature = "crash-gates")]
mod boot_fault;
mod log_filter;
#[cfg(target_os = "macos")]
mod nano_zone;
mod projector;

#[cfg(all(feature = "alloc-profile", windows))]
mod alloc_profile;
#[cfg(all(feature = "alloc-profile", windows))]
#[global_allocator]
static ALLOCATOR: alloc_profile::ProfilingAllocator = alloc_profile::ProfilingAllocator;
// The ordinary build uses the system heap. mimalloc was tried (2026-11-17): with ~150 threads its per-thread segments held
// 650-790 MB private at idle where the system heap held 294 MB for the same core a minute after boot.

use mixdog_cli::exec;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use mixdog_exthost::ExtDocumentText;
use mixdog_exthost::ExtHostPool;
use mixdog_migrate::run::cli::MigrateArgs;
use mixdog_migrate::session::context_blobs::OfficeExtractor;
use mixdog_rt::Backend;
use mixdog_rt::CancellationToken;
use mixdog_rt::LaneToken;
use mixdog_rt::TaskClass;

use clap::ArgGroup;
use clap::Args;
use clap::Parser;
use clap::Subcommand;

#[derive(Parser)]
#[command(name = mixdog_brand::DAEMON_BINARY, version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the core in this process.
    Serve {
        /// The desktop launcher supplies a private stdin/stdout pair.
        #[arg(long, hide = true)]
        desktop_confirmation_pipe: bool,
        /// The launcher owns the core and holds the other end of its stdin pipe: the core ends with that process (the desktop on
        /// Windows, which starts it outside its job).
        #[arg(long, hide = true)]
        owner_stdin: bool,
    },
    /// Manage the running core over its control listener.
    Ctl(CtlArgs),
    /// Convert a 1.4.5 data directory (one-shot).
    Migrate(MigrateCliArgs),
    /// Copy a stopped Mixdog installation into an empty Coy folder. Keep Mixdog closed until this finishes.
    ImportMixdog {
        /// Mixdog home folder (defaults to the current user's Mixdog home).
        #[arg(long)]
        from: Option<PathBuf>,
        /// Check readiness without starting a copy.
        #[arg(long, conflicts_with = "abandon")]
        check: bool,
        /// Emit progress and the result as JSON lines on stdout.
        #[arg(long)]
        json: bool,
        /// Discard an interrupted import before the first move.
        #[arg(long)]
        abandon: bool,
    },
    /// Install-time entry run on an SSH server.
    ServerEnsure {
        /// The desktop's base64 JSON `RemoteProgramArgs`.
        argument: String,
    },
    /// Headless one-shot: ask once on a pristine root, print the answer.
    Exec(exec::ExecArgs),
    /// The helper processes a core starts as this program (`mixdog_cli::helpers`).
    #[command(flatten)]
    Helper(mixdog_cli::helpers::Helper),
    /// The process that ends a core's children when the core ends (`mixdog_spawn::warden`); started by the core.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[command(hide = true)]
    Warden,
}

#[derive(Args)]
struct MigrateCliArgs {
    /// Default: `$COY_DATA_DIR`, else `<$COY_HOME or ~/.coy>/data`.
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Default: `$COY_HOME`, else `~/.coy`.
    #[arg(long)]
    home: Option<PathBuf>,
    /// The desktop profile directory (the launcher's `--desktop-profile`).
    #[arg(long)]
    desktop_profile: Option<PathBuf>,
}

#[derive(Args)]
struct CtlArgs {
    /// Print the reply as JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    action: CtlAction,
}

#[derive(Subcommand)]
enum CtlAction {
    Status,
    /// Hold new work for an update; `--off` releases the hold.
    Hold {
        #[arg(long)]
        off: bool,
    },
    Stop(StopArgs),
    CancelDrain {
        #[arg(long)]
        drain_id: String,
    },
    /// Decide an `undecidable` prior owner.
    Release {
        #[arg(long)]
        pid: u32,
        #[arg(long)]
        confirm_token: String,
    },
    /// Exit a stalled core.
    Terminate {
        #[arg(long)]
        confirm_token: String,
    },
    /// Return when the process with this identity exits (updater, fast deploy).
    WaitExit {
        #[arg(long)]
        pid: u32,
        /// The discovery `core.processStartTime`.
        #[arg(long)]
        start_time: u64,
        /// The discovery `core.control.port`: tells the core when the system's clock was set after it started.
        #[arg(long)]
        control_port: Option<u16>,
    },
}

#[derive(Args)]
#[command(group(ArgGroup::new("mode").required(true).args(["when_idle", "abort", "force"])))]
struct StopArgs {
    #[arg(long)]
    when_idle: bool,
    #[arg(long)]
    abort: bool,
    /// Drain and abort the running work in one request, no token (the desktop's quit).
    #[arg(long)]
    force: bool,
    #[arg(long)]
    reason: String,
    #[arg(long)]
    confirm_token: Option<String>,
    /// The replacing build's id; with `--version`, required for `update`, `restart`, `fastDeploy` and `sshReplace`.
    #[arg(long, requires = "version")]
    revision: Option<String>,
    #[arg(long, requires = "revision")]
    version: Option<String>,
}

fn main() -> ExitCode {
    mixdog_rt::abort_on_panic();
    mixdog_rt::set_app_version(mixdog_cli::VERSION);
    let cli = Cli::parse();
    #[cfg(target_os = "macos")]
    nano_zone::leave();
    match cli.command {
        Command::Serve { desktop_confirmation_pipe, owner_stdin } => {
            #[cfg(all(feature = "alloc-profile", windows))]
            alloc_profile::enable_from_env();
            // What a command leaves running goes on after this core, and holds nothing of what the app gave it.
            #[cfg(target_os = "linux")]
            mixdog_spawn::left::keep_inherited_descriptors();
            if let Err(code) = tie_children() {
                return code;
            }
            serve(desktop_confirmation_pipe, owner_stdin)
        }
        Command::Ctl(args) => ctl(args),
        Command::ImportMixdog { from, check, json, abandon } => import_mixdog(from, check, json, abandon),
        Command::Migrate(args) => {
            let args = MigrateArgs { data_dir: args.data_dir, home: args.home, desktop_profile: args.desktop_profile };
            migrate(&args)
        }
        Command::ServerEnsure { argument } => {
            // Prints its own result lines; the status is 0 or 3.
            ExitCode::from(mixdog_app_server_daemon::server_ensure::main(&argument) as u8)
        }
        Command::Exec(args) => {
            #[cfg(target_os = "linux")]
            mixdog_spawn::left::keep_inherited_descriptors();
            match tie_children() {
                Ok(()) => exec_command(args),
                Err(code) => code,
            }
        }
        Command::Helper(helper) => mixdog_cli::helpers::run(helper),
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        Command::Warden => mixdog_spawn::warden::serve(),
    }
}

/// Linux and macOS: the warden that ends every child this core starts when the core ends, however it ends
/// (`mixdog_spawn::warden`). Windows has the children's kill-on-close jobs.
fn tie_children() -> Result<(), ExitCode> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::io::Write;
        let installed = std::env::current_exe().and_then(|program| mixdog_spawn::warden::install(&program, &["warden"]));
        if let Err(error) = installed {
            let _ = writeln!(std::io::stderr(), "coyd: the warden of this core's children did not start: {error}");
            return Err(ExitCode::FAILURE);
        }
    }
    Ok(())
}

/// Runs the migration on this thread, outside every async context: the runtime only carries the
/// extension host, whose office extractor signs a recovered turn's context as Node does, and the
/// migration drives it with the runtime's handle. The host stops when the migration returns.
fn import_mixdog(from: Option<PathBuf>, check: bool, json: bool, abandon: bool) -> ExitCode {
    use mixdog_import::{Mode, Refusal};
    let mode = if check {
        Mode::Check
    } else if abandon {
        Mode::Abandon
    } else {
        Mode::Import
    };
    let failure = |message: String| Refusal { code: "executor", message };
    let run = || {
        let (executors, tokens) = mixdog_app_server_daemon::boot_executors().map_err(|e| failure(e.to_string()))?;
        let runtime = executors.handle(TaskClass::Work);
        runtime.clone().block_on(async move {
            tokens
                .durability_io
                .submit(&CancellationToken::new(), move |lane| {
                    mixdog_import::run(lane, &runtime, from, mode, |message| {
                        if json { println!("{}", serde_json::json!({"type":"progress","message":message})) } else { println!("{message}") }
                    })
                })
                .map_err(|e| failure(e.to_string()))?
                .await
                .map_err(|e| failure(e.to_string()))?
        })
    };
    match run() {
        Err(error) => {
            if json {
                println!("{}", serde_json::json!({"type":"error","code":error.code,"message":error.message}));
            } else {
                eprintln!("coyd import-mixdog [{}]: {}", error.code, error.message);
            }
            ExitCode::FAILURE
        }
        Ok(report) => {
            let status = if check {
                "Ready to import"
            } else if abandon {
                "Import abandoned"
            } else {
                "Import complete"
            };
            if json {
                println!("{}", serde_json::json!({"type":"result","status":status,"report":report}));
            } else {
                println!("{status}");
                if !abandon {
                    println!("Memory: {}", report.memory);
                    for change in report.path_rewrites {
                        println!("{}: {} -> {}", change.file, change.old_path, change.new_path);
                    }
                    for name in report.unlisted_entries {
                        println!("Unlisted, not copied: {name}");
                    }
                }
                if mode == Mode::Import {
                    for (label, counts) in [("Copied", report.copied), ("Left out", report.excluded)] {
                        for (name, count) in counts {
                            println!("{label} {name}: {count}");
                        }
                    }
                    for (id, reason) in report.omitted_sessions {
                        println!("Left out session {id}: {reason}");
                    }
                    for (account, result) in report.keychain_results {
                        use mixdog_import::KeyResult;
                        let label = match result {
                            KeyResult::Copied => "API key copied",
                            KeyResult::Equal => "API key already present",
                            KeyResult::Conflict => "API key conflict; kept the existing key",
                            KeyResult::FileCopied => "API key file copied",
                            KeyResult::Reenter => "API key not copied; enter this key again",
                        };
                        println!("{label}: {account}");
                    }
                    for (label, items) in
                        [("Paused", report.paused), ("Unknown config key", report.unknown_config_keys), ("Sign in again", report.account_references)]
                    {
                        for item in items {
                            println!("{label}: {item}");
                        }
                    }
                }
            }
            ExitCode::SUCCESS
        }
    }
}

fn migrate(args: &MigrateArgs) -> ExitCode {
    let roots = match mixdog_migrate::run::cli::roots(args) {
        Ok(roots) => roots,
        Err(status) => return ExitCode::from(status),
    };
    // The daemon's own guard of the data dir: no core serves it while this migrates.
    let ownership = match mixdog_app_server_daemon::ownership::acquire(&roots.data) {
        Ok(ownership) => Arc::new(ownership),
        Err(err) => {
            eprintln!("coyd migrate: {err}");
            return ExitCode::FAILURE;
        }
    };
    let (executors, tokens) = match mixdog_app_server_daemon::boot_executors() {
        Ok(booted) => booted,
        Err(err) => {
            eprintln!("coyd migrate: starting the executors: {err}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = executors.handle(TaskClass::Work);
    let cutover = runtime.block_on(async {
        let ownership = ownership.clone();
        tokens
            .durability_io
            .submit(&CancellationToken::new(), move |lane| mixdog_app_server_daemon::startup::require_migration_barrier(lane, ownership))
            .map_err(|error| error.to_string())?
            .await
            .map_err(|error| error.to_string())?
    });
    if let Err(error) = cutover {
        eprintln!("coyd migrate: {error}");
        return ExitCode::FAILURE;
    }
    let js = match mixdog_app_server_daemon::js_runtime::current_install().and_then(|(mut install, _)| {
        install.prepare(&roots.data, Some(&ownership))?;
        Ok(install)
    }) {
        Ok(js) => js,
        Err(err) => {
            eprintln!("coyd migrate: resolving the JS runtime: {err}");
            return ExitCode::FAILURE;
        }
    };
    let pool = {
        let _context = runtime.enter();
        ExtHostPool::new(mixdog_app_server_daemon::compose::ext_host_config(&js, &roots.data, &tokens))
    };
    let pool = match pool {
        Ok(pool) => Arc::new(pool),
        Err(err) => {
            eprintln!("coyd migrate: starting the extension host: {err}");
            return ExitCode::FAILURE;
        }
    };
    // Node's first read of a config that does not parse keeps it aside and restores the newest backup, as the daemon's boot does before its migration.
    if let Err(err) = mixdog_app_server_daemon::boot::recover_malformed_config(&roots.data, &tokens, &runtime) {
        eprintln!("coyd migrate: {err}");
        runtime.block_on(pool.close());
        return ExitCode::FAILURE;
    }
    let office = OfficeExtractor { docs: Arc::new(ExtDocumentText::new(pool.clone())), runtime: runtime.clone() };
    let status = mixdog_migrate::run::cli::main(roots, Arc::new(projector::StoreProjector), office);
    runtime.block_on(pool.close());
    ExitCode::from(status)
}

/// The usage on stdout: Node's `help` kind (`printHelp`, exit 0).
fn exec_help() -> ExitCode {
    use std::io::Write;
    let _ = std::io::stdout().lock().write_all(exec::HELP_TEXT.as_bytes());
    ExitCode::SUCCESS
}

/// Refuses what Node refuses before anything starts, then runs the exec on its own core (`runHeadlessExec`).
fn exec_command(args: exec::ExecArgs) -> ExitCode {
    let refusal = match args.into_invocation(std::env::var("COY_USAGE_LOG").ok()) {
        Ok(exec::Invocation::Help) => return exec_help(),
        Ok(exec::Invocation::React) => {
            eprint!("{}", exec::REACT_REMOVED);
            return ExitCode::FAILURE;
        }
        Ok(exec::Invocation::Run(options)) => return ExitCode::from(u8::try_from(exec::run_command(options)).unwrap_or(1)),
        Ok(exec::Invocation::Plain) => "--plain starts Node's readline REPL, which coyd exec does not have".to_owned(),
        Err(refusal) => refusal,
    };
    eprintln!("coy: {refusal}");
    ExitCode::FAILURE
}

fn ctl(args: CtlArgs) -> ExitCode {
    if let CtlAction::WaitExit { pid, start_time, control_port } = args.action {
        return match mixdog_app_server_daemon::control::wait_exit::wait_exit(pid, start_time, control_port) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("coyd: waiting for process {pid}: {err}");
                ExitCode::FAILURE
            }
        };
    }
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("coyd: starting the async runtime: {err}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(ctl_request(args.action)) {
        Ok(status) => {
            if args.json {
                println!("{}", serde_json::to_string(&status).expect("status serializes"));
            } else {
                println!(
                    "{} {} (instance {}, {} clients, {} running{}{})",
                    serde_json::to_value(status.state).expect("state serializes"),
                    status.version,
                    status.instance_id,
                    status.clients,
                    status.running.len(),
                    if status.hold { ", hold" } else { "" },
                    status.drain.as_ref().map_or(String::new(), |d| format!(", draining {}", d.drain_id)),
                );
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            // A refusal carries its machine-readable code; scripts read it from stderr.
            eprintln!("{}", err.cli_line());
            ExitCode::FAILURE
        }
    }
}

async fn ctl_request(action: CtlAction) -> Result<mixdog_app_server_client::ctl::CoreStatus, mixdog_app_server_client::ctl::CtlError> {
    use mixdog_app_server_client::ctl::CtlClient;
    use mixdog_app_server_client::ctl::{StopMode, StopReason};

    // A process table that cannot answer proves nothing: the call goes to the listener.
    let client = CtlClient::local(|core| {
        !matches!(mixdog_app_server_daemon::discovery::running_core(core.pid, &core.core.process_start_time, core.core.control.port), Ok(None))
    })
    .await?;
    match action {
        CtlAction::Status => client.status().await,
        CtlAction::Hold { off } => client.hold(!off).await,
        CtlAction::Stop(stop) => {
            let mode = if stop.force {
                StopMode::Force
            } else if stop.abort {
                StopMode::AbortConfirmed
            } else {
                StopMode::WhenIdle
            };
            let reason = serde_json::from_value(serde_json::Value::String(stop.reason.clone())).map_err(|_| {
                mixdog_app_server_client::ctl::CtlError::BadReply(format!(
                    "unknown stop reason `{}` (update, quit, restart, fastDeploy, sshReplace, userStop)",
                    stop.reason
                ))
            })?;
            let replacing = matches!(reason, StopReason::Update | StopReason::Restart | StopReason::FastDeploy | StopReason::SshReplace);
            match (stop.revision.as_deref(), stop.version.as_deref()) {
                (Some(revision), Some(version)) => client.stop_replacing(mode, reason, stop.confirm_token.as_deref(), revision, version).await,
                _ if replacing => Err(mixdog_app_server_client::ctl::CtlError::BadReply(
                    "a replacement stop names the build that replaces this one: pass --revision and --version".into(),
                )),
                _ => client.stop(mode, reason, stop.confirm_token.as_deref()).await,
            }
        }
        CtlAction::CancelDrain { drain_id } => client.cancel_drain(&drain_id).await,
        CtlAction::Release { pid, confirm_token } => client.release(pid, &confirm_token).await,
        CtlAction::Terminate { confirm_token } => client.terminate(&confirm_token).await,
        CtlAction::WaitExit { .. } => unreachable!("handled without a control connection"),
    }
}

/// Task Manager groups its Processes rows by AppUserModelID, not by the parent/child chain: a core with no identity of
/// its own is listed beside the app that started it instead of inside it. The core claims the desktop app's id (the
/// `appId` of electron-builder.yml, which the app passes to `app.setAppUserModelId`), as the native helpers do
/// (`mixdog-spawn`, `mixdog-graph`). It changes the grouping in the taskbar and Task Manager only; a call that fails
/// leaves the core listed on its own.
#[cfg(windows)]
fn adopt_desktop_app_identity() {
    let app_id: Vec<u16> = mixdog_brand::APP_USER_MODEL_ID.encode_utf16().chain([0]).collect();
    // SAFETY: `app_id` is a NUL-terminated UTF-16 string that outlives the call; the call only records it for this process.
    #[allow(unsafe_code, reason = "one Win32 call that records this process's AppUserModelID")]
    let _ = unsafe { windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr()) };
}

#[cfg(not(windows))]
fn adopt_desktop_app_identity() {}

/// A core started as an ordinary child (the desktop app's start, `detached: false`) is given a hidden console of its
/// own, and that console's window belongs to the core. Task Manager lists a process that owns a top-level window on a
/// row of its own, so the core showed inside the app's group for a moment and then left it; the helpers that stay in
/// a group (no window of their own) do not. The core needs no console: its stderr is the capture file it was handed,
/// and until this start it ran detached, with none. A failing call leaves the console where it is.
///
/// A core started in a process group of its own ignores Ctrl+C, and every process it starts inherits that: Ctrl+C stopped
/// no command of its terminals. With no console left, no Ctrl+C reaches the core itself.
#[cfg(windows)]
fn leave_console() {
    use windows_sys::Win32::System::Console::FreeConsole;
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    // SAFETY: detaches this process from its console and, with no routine named, only clears its inheritable "ignore Ctrl+C".
    #[allow(unsafe_code, reason = "two Win32 calls on this process's own console state")]
    unsafe {
        FreeConsole();
        SetConsoleCtrlHandler(None, 0);
    }
}

#[cfg(not(windows))]
fn leave_console() {}

fn serve(desktop_confirmation_pipe: bool, owner_stdin: bool) -> ExitCode {
    adopt_desktop_app_identity();
    leave_console();
    log_filter::install();
    #[cfg(feature = "crash-gates")]
    boot_fault::wait_for_launcher();
    // Node installs its recorder at module load: a start that fails on its way up (no JS runtime, no executors) is recorded too.
    mixdog_app_server_daemon::crash_record::install_for_process();
    let start = || -> Result<(), String> {
        #[cfg(feature = "crash-gates")]
        if let Some(ended) = boot_fault::run() {
            return ended;
        }
        mixdog_app_server_daemon::run(desktop_confirmation_pipe, owner_stdin).map_err(|error| error.to_string())
    };
    ExitCode::from(mixdog_app_server_daemon::crash_record::serve_recorded(start) as u8)
}

#[cfg(all(test, windows))]
mod tests {
    #[cfg(windows)]
    use super::leave_console;

    /// Regression: Ctrl+C stopped no command of a terminal whose core was started in a process group of its own. The test runs
    /// itself as that core, which runs it again as the command.
    #[test]
    fn a_command_of_a_detached_core_ends_on_ctrl_c() {
        use std::os::windows::process::CommandExt;

        use windows_sys::Win32::System::Console::CTRL_C_EVENT;
        use windows_sys::Win32::System::Console::GenerateConsoleCtrlEvent;
        const ROLE: &str = "MIXDOG_TEST_CTRL_C_ROLE";
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const STATUS_CONTROL_C_EXIT: i32 = 0xC000_013A_u32 as i32;
        let run = |role: &str, flags: u32| {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command.args(["--exact", "tests::a_command_of_a_detached_core_ends_on_ctrl_c"]).env(ROLE, role).creation_flags(flags);
            command.output().unwrap().status.code()
        };
        match std::env::var(ROLE).as_deref() {
            Ok("core") => {
                leave_console();
                assert_eq!(run("command", CREATE_NO_WINDOW), Some(STATUS_CONTROL_C_EXIT));
            }
            Ok(_) => {
                // SAFETY: signals the processes of this process's own console, which holds only itself.
                #[allow(unsafe_code, reason = "one Win32 call that presses Ctrl+C in this process's own console")]
                unsafe {
                    GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0)
                };
                // The system runs the default routine, which ends the process, on a thread of its own.
                std::thread::sleep(std::time::Duration::from_secs(10));
            }
            Err(_) => assert_eq!(run("core", CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW), Some(0)),
        }
    }
}
