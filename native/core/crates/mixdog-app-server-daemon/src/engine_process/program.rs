//! The program itself: where it is, what it is given, and what becomes of what it says.

use std::io;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;

use async_trait::async_trait;
use mixdog_ai::netproxy::NetworkProxy;
use mixdog_ai::netproxy::setting::Mode;
use mixdog_app_protocol::v2::browser_surface::BrowserSurfaceEngine;
use mixdog_core::run_host::native_tools::NativeTool;
use mixdog_core::run_host::native_tools::NativeToolPaths;
use mixdog_core_base::support::on_lane_wait;
use mixdog_fsio::ReadProof;
use mixdog_rt::CancellationToken;
use mixdog_rt::InteractiveIo;
use mixdog_rt::MaintenanceIo;
use mixdog_spawn::owned::OwnedChild;
use mixdog_spawn::owned::OwnedCommand;
use mixdog_spawn::owned::OwnedPipes;
use mixdog_spawn::owned::Reaped;
use tokio::sync::oneshot;

use super::Launcher;
use super::NameServers;
use super::StartLine;
use super::Started;

/// The longest line that is read of what the program says; the rest of a longer one is passed over.
const LONGEST_LINE: usize = 4096;
/// This many lines in [`LINES_WITHIN`] reach the core's log. A page in a loop can make an engine say more than anybody reads.
const MOST_LINES: u32 = 120;
const LINES_WITHIN: Duration = Duration::from_secs(60);
/// How much of what it said last is told of an engine that ended.
const LAST_WORDS: usize = 2048;
/// How long the end of its standard error may come after its own: something it started may hold on to it.
const LAST_WORDS_WAIT: Duration = Duration::from_secs(1);
const NAME_SERVERS: &str = "/etc/resolv.conf";

/// The program of the package, or the one `COY_ENGINE_BIN` names.
pub struct EngineProgram {
    paths: Arc<NativeToolPaths>,
    proxy: Arc<NetworkProxy>,
    io: InteractiveIo,
    writes: MaintenanceIo,
    installer: Arc<super::gecko::Installer>,
}

impl EngineProgram {
    pub(super) fn new(
        paths: Arc<NativeToolPaths>,
        proxy: Arc<NetworkProxy>,
        io: InteractiveIo,
        writes: MaintenanceIo,
        installer: Arc<super::gecko::Installer>,
    ) -> Self {
        Self { paths, proxy, io, writes, installer }
    }
}

#[async_trait]
impl Launcher for EngineProgram {
    async fn find(&self) -> Option<PathBuf> {
        self.paths.resolve(NativeTool::Engine).await
    }

    async fn find_gecko(&self) -> Option<PathBuf> {
        if !self.installer.supported() {
            return None;
        }
        self.paths.resolve(NativeTool::Gecko).await
    }

    async fn gecko_folder(&self) -> Result<PathBuf, super::NoPage> {
        self.installer.folder().await
    }

    async fn name_servers(&self) -> Option<NameServers> {
        on_lane_wait(self.io, &CancellationToken::new(), |lane| name_servers(lane, Path::new(NAME_SERVERS))).await.ok().flatten()
    }

    fn proxies(&self) -> u64 {
        self.proxy.epoch()
    }

    /// Of a link in there the link goes, and not what it leads to: the program may have been in the hands of a page.
    async fn throw_away(&self, profile: &Path) -> Result<(), String> {
        let profile = profile.to_owned();
        let thrown = on_lane_wait(self.writes, &CancellationToken::new(), move |lane| mixdog_fsio::remove_dir_all(lane, profile)).await;
        match thrown.map_err(|error| error.to_string())? {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.to_string()),
            _ => Ok(()),
        }
    }

    async fn start(&self, program: &Path, line: StartLine) -> Result<Box<dyn Started>, String> {
        let mut command = OwnedCommand::new(program).arg("--serve").bare();
        for (name, value) in std::env::vars_os().filter(|(name, _)| name.to_str().is_some_and(given)) {
            command = command.env(name, value);
        }
        // The pages of this computer are not behind a proxy.
        if line.shows != BrowserSurfaceEngine::Here {
            for (name, value) in proxies(&self.proxy, line.gecko.is_some()).await? {
                command = command.env(name, value);
            }
        }
        start(&command, line).await.map(|running| Box::new(running) as Box<dyn Started>).map_err(|error| error.to_string())
    }
}

/// The proxies that the engine of the web goes by, as the variables that Servo reads: the same as the core's own connections (the person's
/// setting, the variables, the system). Servo knows one proxy for each scheme and hosts to leave out, so where the system answers for each
/// host by itself, the answer for a host that is nobody's counts for all. What the engine cannot use stops it, for a page that goes out
/// beside the proxy would tell the network what the person has set the proxy to hide.
async fn proxies(policy: &NetworkProxy, gecko: bool) -> Result<Vec<(&'static str, String)>, String> {
    let setting = policy.current().map_err(|error| error.to_string())?;
    let mut given = Vec::new();
    for (name, target) in [("https_proxy", "https://example.com/"), ("http_proxy", "http://example.com/")] {
        let Some(proxy) = policy.route_with(target, &setting).await.map_err(|error| error.to_string())?.proxy else { continue };
        if !["http://", "https://"].iter().any(|scheme| proxy.starts_with(scheme)) {
            return Err("The page tab cannot use a SOCKS proxy.".to_owned());
        }
        if gecko && proxy.starts_with("https://") {
            return Err("The Gecko engine cannot use a proxy that is reached over HTTPS.".to_owned());
        }
        if proxy.contains('@') {
            // It shows pages that it cannot trust, and a password would lie in its memory.
            return Err("The page tab cannot use a proxy that asks for a password.".to_owned());
        }
        given.push((name, proxy));
    }
    let variable = |name: &str| policy.env().get(name).or_else(|| policy.env().get(&name.to_lowercase()));
    let beside = if setting.mode == Mode::Manual { Some(setting.exceptions) } else { variable("NO_PROXY") };
    // For Servo `example.org` names what is below it as well, which the person may have written as `*.example.org`.
    let hosts: Vec<_> = beside.iter().flat_map(|hosts| hosts.split([',', ';', ' ', '\n'])).map(|host| host.trim().trim_start_matches("*.")).collect();
    let hosts = hosts.into_iter().filter(|host| !host.is_empty()).collect::<Vec<_>>().join(",");
    if !given.is_empty() && !hosts.is_empty() {
        given.push(("no_proxy", hosts));
    }
    Ok(given)
}

/// What the engine's fence opens for them (`name_servers` in `coy-engine-fence/src/linux/grounds.rs`): the folder where that is one for such
/// files alone, which stays when they are replaced, and otherwise the file itself. The number tells them apart although systems give those
/// of deleted files out again: a fence holds on to what it has opened, so its number stays taken.
#[cfg(target_os = "linux")]
fn name_servers(lane: &impl ReadProof, file: &Path) -> Option<NameServers> {
    use std::os::unix::fs::MetadataExt;
    let real = mixdog_fsio::canonicalize(lane, file).ok()?;
    let opened = real.parent().filter(|folder| folder.starts_with("/run") && *folder != Path::new("/run")).unwrap_or(&real);
    let about = mixdog_fsio::metadata(lane, opened).ok()?;
    Some(NameServers { device: about.dev(), number: about.ino() })
}

/// Elsewhere no file says it, or no fence is in its way.
#[cfg(not(target_os = "linux"))]
fn name_servers(_: &impl ReadProof, _: &Path) -> Option<NameServers> {
    None
}

/// Whether the engine is given the variable `name` of the core's environment. It shows pages it cannot trust, so it gets what it needs to
/// run and draw, by name, and never a key, a token or a proxy's password. Nor does it hear of the person's screen and of the session's bus
/// (ADR 0029): it draws into memory, and through either it could reach every other program.
fn given(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "PATH",
        "LANG",
        "LANGUAGE",
        "TZ",
        "RUST_LOG",
        "RUST_BACKTRACE",
        // Unix: the person's folders and the graphics driver.
        "HOME",
        "USER",
        "LOGNAME",
        "TMPDIR",
        "LD_LIBRARY_PATH",
        // Windows: without these its libraries do not find the system's folders or the person's.
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "USERNAME",
        "HOMEDRIVE",
        "HOMEPATH",
        "APPDATA",
        "LOCALAPPDATA",
        "PROGRAMDATA",
        "ALLUSERSPROFILE",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMW6432",
        "COMMONPROGRAMFILES",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "OS",
    ];
    const FAMILIES: &[&str] = &["LC_", "XDG_", "FONTCONFIG_", "MESA_", "LIBGL_", "GALLIUM_", "EGL_", "__EGL_", "__GL", "VK_"];
    let name = name.to_ascii_uppercase();
    let secret = ["TOKEN", "SECRET", "PASSWORD", "KEY"].iter().any(|end| name.ends_with(end));
    !secret && (NAMES.contains(&name.as_str()) || FAMILIES.iter().any(|family| name.starts_with(family)))
}

struct Running {
    child: OwnedChild,
    last_words: oneshot::Receiver<String>,
    went_well: bool,
}

/// Starts `command`, gives it its line and reads what it says.
async fn start(command: &OwnedCommand, line: StartLine) -> io::Result<Running> {
    let mut written = serde_json::to_vec(&line)?;
    written.push(b'\n');
    let (child, pipes) = OwnedChild::spawn(command).await?;
    let OwnedPipes { mut input, output, errors } = pipes;
    let pid = child.id();
    let (tell, last_words) = oneshot::channel();
    // A page's own console may come out here: it is nobody's log. It is read, or the program would wait for room.
    thread("engine-output", move || drop(io::copy(&mut { output }, &mut io::sink())))?;
    // One that does not read it ends, or never claims.
    thread("engine-line", move || drop(input.write_all(&written)))?;
    thread("engine-log", move || {
        let words = listen(errors, &line.token, |level, text| match level {
            Level::Error => tracing::error!(target: "helper", helper = "browser engine", helper_pid = pid, "{text}"),
            Level::Warn => tracing::warn!(target: "helper", helper = "browser engine", helper_pid = pid, "{text}"),
            Level::Info => tracing::info!(target: "helper", helper = "browser engine", helper_pid = pid, "{text}"),
            Level::Debug => tracing::debug!(target: "helper", helper = "browser engine", helper_pid = pid, "{text}"),
        });
        let _ = tell.send(words);
    })?;
    Ok(Running { child, last_words, went_well: false })
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name(name.to_owned()).spawn(work).map(drop)
}

#[async_trait]
impl Started for Running {
    async fn ended(&mut self) -> String {
        let reaped = self.child.reaped().wait().await;
        self.went_well = matches!(&reaped, Reaped::Exited(status) if status.success());
        match mixdog_rt::time::timeout(LAST_WORDS_WAIT, &mut self.last_words).await {
            Ok(Ok(words)) if !words.is_empty() => words,
            _ => fate(&reaped),
        }
    }

    fn went_well(&self) -> bool {
        self.went_well
    }

    fn kill(&self) {
        self.child.kill();
    }
}

fn fate(reaped: &Reaped) -> String {
    let status: &ExitStatus = match reaped {
        Reaped::Exited(status) => status,
        Reaped::Lost(why) => return why.clone(),
    };
    format!("The browser engine ended ({status}) and said nothing.")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

/// The level a line names first, as the core's own helpers write theirs, and its text. Any other line is a library's, or a panic.
fn level(line: &str) -> (Level, &str) {
    match line.trim_start().split_once(' ') {
        Some(("ERROR", text)) => (Level::Error, text),
        Some(("INFO", text)) => (Level::Info, text),
        Some(("DEBUG" | "TRACE", text)) => (Level::Debug, text),
        Some(("WARN", text)) => (Level::Warn, text),
        _ => (Level::Warn, line),
    }
}

/// Reads what the program says to its end: each line goes to `log`, up to the limit and without `secret`. Returns the last of it.
fn listen(errors: impl Read, secret: &str, mut log: impl FnMut(Level, &str)) -> String {
    let mut errors = BufReader::new(errors);
    let mut last = String::new();
    let (mut since, mut lines, mut more) = (Instant::now(), 0, 0u64);
    while let Ok(Some(line)) = read_line(&mut errors, secret) {
        if line.trim().is_empty() {
            continue;
        }
        if since.elapsed() >= LINES_WITHIN {
            if more > 0 {
                log(Level::Warn, &format!("{more} more lines were left out"));
            }
            (since, lines, more) = (Instant::now(), 0, 0);
        }
        if lines < MOST_LINES {
            lines += 1;
            let (level, text) = level(&line);
            log(level, text);
        } else {
            more += 1;
        }
        last.push_str(&line);
        last.push('\n');
        last.drain(..last.ceil_char_boundary(last.len().saturating_sub(LAST_WORDS)));
    }
    if more > 0 {
        log(Level::Warn, &format!("{more} more lines were left out"));
    }
    last.trim_end().to_owned()
}

/// The next line without `secret`; `None` at the end.
fn read_line(from: &mut impl BufRead, secret: &str) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    if from.by_ref().take(LONGEST_LINE as u64).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    let cut = line.len() == LONGEST_LINE && !line.ends_with(b"\n");
    let mut text = String::from_utf8_lossy(&line).trim_end().replace(secret, "[redacted]");
    if cut {
        from.skip_until(b'\n')?;
        // The cut may have gone through the secret.
        text.truncate(text.floor_char_boundary(text.len().saturating_sub(secret.len())));
        text.push_str(" [...]");
    }
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use mixdog_ai::netproxy::SystemProxy;
    use mixdog_ai::netproxy::route::EnvLookup;
    use serde_json::json;

    use super::*;

    const SECRET: &str = "0123456789abcdef";

    fn heard(said: &str) -> (Vec<(Level, String)>, String) {
        let mut lines = Vec::new();
        let last = listen(said.as_bytes(), SECRET, |level, text| lines.push((level, text.to_owned())));
        (lines, last)
    }

    #[test]
    fn the_engine_gets_what_it_needs_to_run_and_no_key() {
        for name in ["HOME", "Path", "LC_ALL", "XDG_RUNTIME_DIR", "SystemRoot", "ProgramFiles(x86)", "LIBGL_ALWAYS_SOFTWARE"] {
            assert!(given(name), "{name}");
        }
        for name in [
            "ANTHROPIC_API_KEY",
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "COY_AGENT_XAI_APIKEY",
            "COY_DATA_DIR",
            "HTTPS_PROXY",
            "SSH_AUTH_SOCK",
            "XDG_ACTIVATION_TOKEN",
            "DATABASE_URL",
        ] {
            assert!(!given(name), "{name}");
        }
    }

    #[test]
    fn the_engine_does_not_hear_of_the_screen_or_the_sessions_bus() {
        for name in ["DISPLAY", "XAUTHORITY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DBUS_SESSION_BUS_ADDRESS", "XCURSOR_THEME", "XCURSOR_SIZE"] {
            assert!(!given(name), "{name}");
        }
    }

    struct Variables(&'static [(&'static str, &'static str)]);

    impl EnvLookup for Variables {
        fn get(&self, name: &str) -> Option<String> {
            self.0.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_owned())
        }
    }

    #[tokio::test]
    async fn gecko_can_ask_for_https_pages_but_only_over_a_plain_http_proxy() {
        let policy = NetworkProxy::new(Arc::new(Variables(&[])), SystemProxy::default());
        policy.adopt(&json!({ "mode": "manual", "url": "https://proxy.example:3128" }));
        assert_eq!(proxies(&policy, true).await.unwrap_err(), "The Gecko engine cannot use a proxy that is reached over HTTPS.");
        assert_eq!(proxies(&policy, false).await.unwrap()[0].1, "https://proxy.example:3128");
        policy.adopt(&json!({ "mode": "manual", "url": "http://proxy.example:3128" }));
        assert_eq!(proxies(&policy, true).await.unwrap()[0], ("https_proxy", "http://proxy.example:3128".into()));
    }

    #[tokio::test]
    async fn the_engine_of_the_web_goes_by_the_proxy_that_the_core_goes_by() {
        let none = json!(null);
        let ask = async |variables, setting: &serde_json::Value| {
            let policy = NetworkProxy::new(Arc::new(Variables(variables)), SystemProxy::default());
            policy.adopt(setting);
            proxies(&policy, false).await.map(|given| given.into_iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>())
        };
        assert_eq!(ask(&[], &none).await, Ok(vec![]));
        let both = &[("HTTPS_PROXY", "http://127.0.0.1:8080"), ("http_proxy", "http://127.0.0.1:8081"), ("NO_PROXY", "example.org")];
        assert_eq!(ask(both, &none).await.unwrap(), ["https_proxy=http://127.0.0.1:8080", "http_proxy=http://127.0.0.1:8081", "no_proxy=example.org"]);
        assert_eq!(ask(both, &json!({ "mode": "off" })).await, Ok(vec![]), "the person wants none");
        let own = json!({ "mode": "manual", "url": "http://proxy.example:3128", "exceptions": "*.example.org, 10.0.0.0/8" });
        let given = ["https_proxy=http://proxy.example:3128", "http_proxy=http://proxy.example:3128", "no_proxy=example.org,10.0.0.0/8"];
        assert_eq!(ask(both, &own).await.unwrap(), given);
        // It would have to go beside them.
        let socks = ask(&[], &json!({ "mode": "manual", "url": "socks5://127.0.0.1:1080" })).await;
        assert_eq!(socks, Err("The page tab cannot use a SOCKS proxy.".to_owned()));
        let locked = ask(&[("HTTPS_PROXY", "http://me:secret@127.0.0.1:8080")], &none).await;
        assert_eq!(locked, Err("The page tab cannot use a proxy that asks for a password.".to_owned()));
        assert!(ask(&[], &json!({ "mode": "manual", "url": "" })).await.is_err(), "nothing goes out before the address is set");
    }

    #[test]
    fn a_line_is_logged_at_the_level_it_names_and_the_last_ones_are_kept() {
        let (lines, last) = heard("INFO it listens\nERROR no display\n\nthread 'main' panicked\nTRACE x\n");
        let expected = [(Level::Info, "it listens"), (Level::Error, "no display"), (Level::Warn, "thread 'main' panicked"), (Level::Debug, "x")];
        assert_eq!(lines, expected.map(|(level, text)| (level, text.to_owned())));
        assert_eq!(last, "INFO it listens\nERROR no display\nthread 'main' panicked\nTRACE x");
        assert_eq!(heard(""), (Vec::new(), String::new()));
    }

    #[test]
    fn the_secret_is_in_no_line_and_not_in_the_last_words() {
        let (lines, last) = heard(&format!("WARN {{\"token\":\"{SECRET}\"}} and {SECRET}\n"));
        assert_eq!(lines[0].1, "{\"token\":\"[redacted]\"} and [redacted]");
        assert!(!last.contains(SECRET));
        // A long line is cut, here in the middle of the secret: no part of it stays.
        for before in LONGEST_LINE - SECRET.len()..=LONGEST_LINE {
            let (lines, last) = heard(&format!("{}{SECRET}{}\nnext\n", "-".repeat(before), "-".repeat(9000)));
            assert_eq!(lines.len(), 2, "the rest of a long line is no line of its own");
            assert_eq!(lines[1].1, "next");
            assert!(!lines[0].1.contains(&SECRET[..4]) && !last.contains(&SECRET[..4]), "{before}");
        }
    }

    #[test]
    fn a_flood_reaches_the_log_up_to_the_limit_and_its_end_is_still_known() {
        let said: String = (0..1000).map(|n| format!("INFO line {n}\n")).collect();
        let (lines, last) = heard(&said);
        assert_eq!(lines.len(), MOST_LINES as usize + 1);
        assert_eq!(lines.last().unwrap().1, format!("{} more lines were left out", 1000 - MOST_LINES));
        assert!(last.ends_with("INFO line 999") && last.len() <= LAST_WORDS, "{}", last.len());
    }

    /// Whoever keeps the list of name servers writes a new one and puts it into the place of the old.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[allow(clippy::disallowed_methods, reason = "a test writes its files on its own thread")]
    async fn a_list_of_name_servers_that_was_replaced_is_another_and_one_that_was_written_to_is_not() {
        let folder = tempfile::tempdir().unwrap();
        let list = folder.path().join("resolv.conf");
        let look = async |file: &Path| {
            let (io, file) = (mixdog_rt::testing::tokens().interactive_io, file.to_owned());
            on_lane_wait(io, &CancellationToken::new(), move |lane| name_servers(lane, &file)).await.unwrap()
        };
        assert_eq!(look(&list).await, None);
        std::fs::write(&list, "nameserver 192.0.2.1\n").unwrap();
        let first = look(&list).await;
        assert!(first.is_some());
        std::fs::write(&list, "nameserver 192.0.2.2\n").unwrap();
        assert_eq!(look(&list).await, first, "the engine reads it too");
        let next = folder.path().join("next");
        std::fs::write(&next, "nameserver 192.0.2.3\n").unwrap();
        std::fs::rename(&next, &list).unwrap();
        let second = look(&list).await;
        assert!(second.is_some() && second != first);
        // A link is as good as the file it leads to.
        let link = folder.path().join("link");
        std::os::unix::fs::symlink(&list, &link).unwrap();
        assert_eq!(look(&link).await, second);
    }

    /// `systemd-resolved` and others keep theirs in a folder below `/run`, which the engine is let read whole.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[allow(clippy::disallowed_methods, reason = "a test writes its files on its own thread")]
    async fn a_list_in_a_folder_of_its_own_may_be_replaced() {
        // Not every system lets a test write there.
        let Ok(folder) = tempfile::tempdir_in("/run") else { return };
        let (list, next) = (folder.path().join("resolv.conf"), folder.path().join("next"));
        let look = async || {
            let (io, file) = (mixdog_rt::testing::tokens().interactive_io, list.clone());
            on_lane_wait(io, &CancellationToken::new(), move |lane| name_servers(lane, &file)).await.unwrap()
        };
        std::fs::write(&list, "").unwrap();
        let first = look().await;
        std::fs::write(&next, "").unwrap();
        std::fs::rename(&next, &list).unwrap();
        assert!(first.is_some() && look().await == first);
    }

    fn line() -> StartLine {
        let text = |text: &str| text.to_owned();
        StartLine {
            endpoint: text("ws://127.0.0.1:1/rpc"),
            token: text(SECRET),
            host_id: text("engine-1"),
            profile: text("/data/engine/profile"),
            version: text("1.0.0"),
            shows: BrowserSurfaceEngine::Web,
            gecko: None,
        }
    }

    #[test]
    fn the_line_is_one_line_of_json_and_prints_without_its_token() {
        let given = serde_json::to_string(&line()).unwrap();
        assert_eq!(
            given,
            r#"{"endpoint":"ws://127.0.0.1:1/rpc","token":"0123456789abcdef","hostId":"engine-1","profile":"/data/engine/profile","version":"1.0.0","shows":"web"}"#
        );
        assert!(!format!("{:?}", line()).contains(SECRET));
    }

    /// A shell of the system stands in for the program: it is given the line and then the end of its input, and what it says last is
    /// told without the token.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_reads_its_line_and_its_end_tells_what_it_said() {
        let command = OwnedCommand::new("/bin/sh").args(["-c", "read line; echo \"got $line\" >&2; read more && echo more >&2; echo page >&1; exit 3"]).bare();
        let mut running = start(&command, line()).await.unwrap();
        let words = running.ended().await;
        assert!(words.starts_with("got {\"endpoint\":\"ws://127.0.0.1:1/rpc\",\"token\":\"[redacted]\""), "{words}");
        assert!(!words.contains("more") && !words.contains("page"), "{words}");

        let mut silent = start(&OwnedCommand::new("/bin/sh").args(["-c", "exit 3"]).bare(), line()).await.unwrap();
        assert_eq!(silent.ended().await, "The browser engine ended (exit status: 3) and said nothing.");
        assert!(start(&OwnedCommand::new("/nowhere/coy-engine"), line()).await.is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_killed_program_ends() {
        let mut running = start(&OwnedCommand::new("/bin/sh").args(["-c", "echo here >&2; exec sleep 600"]).bare(), line()).await.unwrap();
        running.kill();
        mixdog_rt::time::timeout(Duration::from_secs(10), running.ended()).await.expect("it ended");
    }
}
