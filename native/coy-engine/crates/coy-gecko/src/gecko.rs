//! The application belongs to this executable, not to a previous run of the browser.
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use coy_engine_fence::{Grounds, Kind};
use coy_engine_host::EngineError;
use sha2::{Digest, Sha256};

use crate::link::Link;

macro_rules! app {
    ($($file:literal),+ $(,)?) => { &[$(($file, include_bytes!(concat!("../app/", $file)) as &[u8])),+] };
}
const APP: &[(&str, &[u8])] = app![
    "application.ini",
    "chrome.manifest",
    "defaults/preferences/coy.js",
    "content/start.xhtml",
    "content/start.js",
    "content/page.xhtml",
    "actors/CoyPageChild.sys.mjs",
    "actors/CoyPageParent.sys.mjs",
    "modules/Link.sys.mjs",
    "modules/Pages.sys.mjs",
    "modules/Frames.sys.mjs",
    "modules/Questions.sys.mjs",
    "modules/Pickers.sys.mjs",
    "modules/Input.sys.mjs",
];

// Gecko's content sandbox cannot import the actors out of the profile. Keep the application under its read-only installation instead.
// Several guests may use it at once. Publish one complete folder, and never overwrite a file another process might be reading.
fn install(gecko: &Path) -> io::Result<PathBuf> {
    let root = gecko.join("coy-gecko-app");
    fs::create_dir_all(&root)?;
    let mut hash = Sha256::new();
    for (name, bytes) in APP {
        hash.update(name);
        hash.update(bytes);
    }
    let folder = root.join(format!("app-{:x}", hash.finalize()));
    let lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(root.join("install"))?;
    lock.lock()?;
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.path() != folder
            && name.to_str().and_then(|s| s.strip_prefix("app-")).is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    if !folder.exists() {
        let stage = root.join(crate::link::random()?);
        fs::create_dir(&stage)?;
        for (name, bytes) in APP {
            let path = stage.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, bytes)?;
        }
        fs::rename(stage, &folder)?;
    }
    Ok(folder.join("application.ini"))
}

pub fn frames(profile: &Path) -> PathBuf {
    profile.with_file_name("gecko-frames")
}

fn grounds(profile: &Path) -> Grounds {
    Grounds { kind: Kind::Web, read: vec![profile.with_file_name("picked")], write: vec![profile.into()], share: vec![frames(profile)], others: vec![] }
}

pub struct Child {
    #[cfg(target_os = "linux")]
    process: std::process::Child,
    #[cfg(windows)]
    process: coy_engine_fence::Child,
}

impl Child {
    pub fn start(folder: &Path, profile: &Path, link: &Link) -> Result<(Self, String), EngineError> {
        let failed = |error| EngineError(format!("Gecko could not start behind its fence: {error}"));
        // NSS changes the mode of a new database by path. Make both private to begin with, so no process needs chmod.
        #[cfg(target_os = "linux")]
        for name in ["cert9.db", "key4.db"] {
            use std::os::unix::fs::OpenOptionsExt;
            if let Err(error) = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(profile.join(name))
                && error.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(failed(error));
            }
        }
        let app = install(folder).map_err(failed)?;
        let shared = frames(profile);
        if let Ok(info) = shared.symlink_metadata() {
            if !info.is_dir() {
                return Err(EngineError("the folder for Gecko's frames is not a directory".into()));
            }
            fs::remove_dir_all(&shared).map_err(failed)?;
        }
        let builder = &mut fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(builder, 0o700);
        builder.create(&shared).map_err(failed)?;
        let program = folder.join(if cfg!(windows) { "firefox.exe" } else { "firefox-bin" });
        if !program.is_absolute() || !program.is_file() {
            return Err(EngineError("Gecko's program is not in its folder".into()));
        }
        let mut command = Command::new(&program);
        command.arg("-app").arg(app).arg("-no-remote").arg("-profile").arg(profile).env_clear();
        for key in ["SystemRoot", "WINDIR", "LANG", "LC_ALL", "LC_CTYPE", "TZ", "COY_GECKO_LANGUAGES"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        command
            .env("MOZ_HEADLESS", "1")
            .env("MOZ_CRASHREPORTER_DISABLE", "1")
            .env("HOME", profile)
            .env("XDG_CACHE_HOME", profile.join("own-cache"))
            .env("COY_GECKO_AT", link.at.to_string())
            .env("COY_GECKO_KEY", &link.key);
        for key in ["TMPDIR", "TEMP", "TMP"] {
            command.env(key, profile.join("own-temp"));
        }
        let (child, how, log) = launch(command, profile).map_err(failed)?;
        std::thread::Builder::new().spawn(move || log_lines(log)).map_err(failed)?;
        Ok((child, how))
    }

    pub fn ended(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        return !matches!(self.process.try_wait(), Ok(None));
        #[cfg(windows)]
        return self.process.ended();
        #[cfg(not(any(windows, target_os = "linux")))]
        true
    }

    pub fn finish(&mut self, link: &Link) {
        let until = Instant::now() + Duration::from_secs(4);
        if !link.closed() && link.say(serde_json::json!({"type":"end"})).is_ok() {
            while !self.ended() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

fn log_lines(mut stream: BufReader<io::PipeReader>) {
    let mut left = 200;
    let mut line = Vec::new();
    loop {
        line.clear();
        if !matches!(stream.by_ref().take(4096).read_until(b'\n', &mut line), Ok(1..)) {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        if left > 0 && ["Sandbox", "crash", "exited"].iter().any(|word| text.contains(word)) {
            let clean: String = text.chars().filter(|c| !c.is_control()).collect();
            eprintln!("INFO gecko: {clean}");
            left -= 1;
        }
    }
}

type Launched = (Child, String, BufReader<io::PipeReader>);

#[cfg(windows)]
fn launch(command: Command, profile: &Path) -> io::Result<Launched> {
    let (process, log) = coy_engine_fence::start_child(&grounds(profile), &command)?;
    Ok((Child { process }, "low level, restricted token with the person's name, private desktop and job".into(), BufReader::new(log)))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn launch(_: Command, _: &Path) -> io::Result<Launched> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(target_os = "linux")]
fn launch(command: Command, _: &Path) -> io::Result<Launched> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let (reader, writer) = io::pipe()?;
    let process = Command::new(std::env::current_exe()?)
        .arg("--gecko")
        .arg(std::process::id().to_string())
        .arg(command.get_program())
        .args(command.get_args())
        .env_clear()
        .envs(command.get_envs().filter_map(|(k, v)| Some((k, v?))))
        .current_dir("/")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .spawn()?;
    let child = Child { process };
    let mut log = BufReader::new(reader);
    let mut first = String::new();
    log.by_ref().take(4096).read_line(&mut first)?;
    let how = first.strip_prefix("fenced: ").ok_or_else(|| io::Error::other(format!("no fence: {}", first.trim())))?;
    Ok((child, how.trim().into(), log))
}

#[cfg(target_os = "linux")]
impl Drop for Child {
    fn drop(&mut self) {
        if !self.ended() {
            // SAFETY: the unreaped leader owns this group. It cannot be a group of another program.
            unsafe {
                libc::kill(-(self.process.id() as i32), libc::SIGKILL);
            }
            let _ = self.process.wait();
        }
    }
}

/// A parent-death signal goes to one process, not to its children. Keep the group leader to receive it, even when Gecko is busy or stuck.
#[cfg(target_os = "linux")]
pub fn guard(parent: &str, program: &Path, arguments: &[std::ffi::OsString]) -> io::Result<()> {
    use std::os::unix::process::parent_id;
    extern "C" fn end(_: i32) {
        // SAFETY: both calls are signal-safe. The group was made for this start alone.
        unsafe {
            libc::kill(0, libc::SIGKILL);
            libc::_exit(1);
        }
    }
    // SAFETY: these calls read no pointers. Only a leader in its own group may arrange to end the group.
    if unsafe { libc::getpgrp() } != std::process::id() as i32 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // SAFETY: `end` has the calling convention and lifetime of a signal handler. The last call takes the signal's number alone.
    if unsafe {
        libc::signal(libc::SIGUSR1, end as *const () as libc::sighandler_t) == libc::SIG_ERR || libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGUSR1) != 0
    } || parent_id().to_string() != parent
    {
        return Err(io::ErrorKind::BrokenPipe.into());
    }
    Command::new(std::env::current_exe()?).arg("--exec").arg(std::process::id().to_string()).arg(program).args(arguments).status()?;
    end(0);
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn exec(parent: &str, program: &Path, arguments: &[std::ffi::OsString]) -> Result<(), String> {
    use std::os::unix::process::{CommandExt, parent_id};
    // SAFETY: the signal is a number. Check for the loss of the parent before the call as well.
    if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) } != 0 || parent_id().to_string() != parent {
        return Err("parent ended".into());
    }
    let profile = Path::new(arguments.last().ok_or("no profile")?);
    let port = std::env::var("COY_GECKO_AT").ok().and_then(|a| a.parse::<std::net::SocketAddr>().ok()).ok_or("no listener")?.port();
    let how = coy_engine_fence::enter_child(&grounds(profile), program.parent().ok_or("no program folder")?, port).map_err(|error| error.0)?;
    eprintln!("fenced: {how}");
    Err(Command::new(program).args(arguments).exec().to_string())
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_application_supplies_the_protections_that_gecko_alone_lacks() {
        let prefs = include_str!("../app/defaults/preferences/coy.js");
        for (key, value) in [
            ("security.mixed_content.block_active_content", "true"),
            ("security.allow_parent_unrestricted_js_loads", "false"),
            ("dom.disable_open_during_load", "true"),
            ("xpinstall.enabled", "false"),
            ("xpinstall.signatures.required", "true"),
            ("privacy.globalprivacycontrol.functionality.enabled", "true"),
            ("privacy.globalprivacycontrol.pbmode.enabled", "true"),
            ("network.http.max-connections", "400"),
        ] {
            let line = format!(r#"pref("{key}", {value});"#);
            assert!(prefs.lines().any(|pref| pref.starts_with(&line)), "{key}");
        }
    }
}
