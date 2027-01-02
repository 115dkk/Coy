//! The application belongs to this executable, not to a previous run of the browser.
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use coy_engine_fence::{Grounds, Kind};
use coy_engine_host::EngineError;
use sha2::{Digest, Sha256};

use crate::link::{Body, Link, Message, START};

macro_rules! app {
    ($($file:literal),+ $(,)?) => { &[
        ("actors/page-agent.js", include_bytes!("../../../../page-agent/page-agent.js") as &[u8]),
        $(($file, include_bytes!(concat!("../app/", $file)) as &[u8])),+
    ] };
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
    "modules/Askers.sys.mjs",
    "modules/Frames.sys.mjs",
    "modules/Questions.sys.mjs",
    "modules/Pickers.sys.mjs",
    "modules/SignIns.sys.mjs",
    "modules/Input.sys.mjs",
    "modules/Layout.sys.mjs",
    "modules/Output.sys.mjs",
    "actors/CoyLayoutChild.sys.mjs",
];

// Gecko's content sandbox cannot import the actors out of the profile. Keep the application under its read-only installation instead.
// Several guests may use it at once. Publish one complete folder, and never overwrite a file another process might be reading.
fn lock_file(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(path)
}

fn retire(folder: &Path, remove: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    // An interrupted removal must never leave half an application under its published name.
    let retired = folder.with_file_name(format!("retired-{}", crate::link::random()?));
    fs::rename(folder, &retired)?;
    remove(&retired)
}

fn install(gecko: &Path) -> io::Result<(PathBuf, fs::File)> {
    let root = gecko.join("coy-gecko-app");
    fs::create_dir_all(&root)?;
    let mut hash = Sha256::new();
    for (name, bytes) in APP {
        hash.update(name);
        hash.update(bytes);
    }
    let folder = root.join(format!("app-{:x}", hash.finalize()));
    let lock = lock_file(&root.join("install"))?;
    lock.lock()?;
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = entry.file_name();
        let named =
            |prefix: &str| name.to_str().and_then(|s| s.strip_prefix(prefix)).is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        if named("retired-") && entry.file_type()?.is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        } else if entry.path() != folder && named("app-") {
            // The installation lock keeps a new user out while we look. The shared lock covers later reads by new page processes.
            if entry.file_type()?.is_dir()
                && let Ok(usage) = lock_file(&entry.path().join("use"))
                && usage.try_lock().is_ok()
            {
                drop(usage);
                let _ = retire(&entry.path(), |path| fs::remove_dir_all(path));
            }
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
        let until = Instant::now() + Duration::from_secs(2);
        loop {
            match fs::rename(&stage, &folder) {
                Ok(()) => break,
                // A scanner on Windows may still have one of the files open.
                Err(_) if cfg!(windows) && Instant::now() < until => std::thread::sleep(Duration::from_millis(50)),
                Err(error) => {
                    let _ = fs::remove_dir_all(stage);
                    return Err(error);
                }
            }
        }
    }
    let usage = lock_file(&folder.join("use"))?;
    usage.lock_shared()?;
    Ok((folder.join("application.ini"), usage))
}

/// `Vendor` and `Name` of application.ini.
#[cfg(any(windows, test))]
const NAMED: [&str; 2] = ["Coy", "Gecko engine"];

/// On Windows Gecko makes folders with these names below both kinds of the person's application data before anything else, and behind the fence it may
/// not. It does not end then, and does not open our window either: it stands still. Empty ones are enough, because what it keeps goes into the profile.
/// The setup takes them away with Coy.
#[cfg(windows)]
fn application_data() -> io::Result<()> {
    use std::os::windows::io::{FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Security::{TOKEN_IMPERSONATE, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, FOLDERID_RoamingAppData};
    let mut token = std::ptr::null_mut();
    // SAFETY: the process is this one, and the output is a writable handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_IMPERSONATE, &raw mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call has just given it, and nobody else has it.
    let person = unsafe { OwnedHandle::from_raw_handle(token) };
    [FOLDERID_RoamingAppData, FOLDERID_LocalAppData]
        .iter()
        .try_for_each(|id| fs::create_dir_all(NAMED.iter().fold(known_folder(id, &person)?, |folder, name| folder.join(name))))
}

/// Where Gecko looks: its first thread has a token of its own, and then Windows goes by the person's account. Without one it would go by this
/// process's `USERPROFILE`, which somebody may have set to another folder.
#[cfg(windows)]
fn known_folder(id: &windows_sys::core::GUID, person: &std::os::windows::io::OwnedHandle) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    let mut found = std::ptr::null_mut();
    // SAFETY: the id and the token are borrowed, and the output is a writable pointer.
    let answer = unsafe { SHGetKnownFolderPath(id, 0, person.as_raw_handle(), &raw mut found) };
    let folder = (answer == 0).then(|| {
        // SAFETY: on success this is a text that ends with a zero.
        let text = unsafe { std::slice::from_raw_parts(found, (0..).take_while(|&at| *found.add(at) != 0).count()) };
        PathBuf::from(std::ffi::OsString::from_wide(text))
    });
    // SAFETY: the caller gives the memory back whatever the answer is, and null is nothing to give back.
    unsafe { CoTaskMemFree(found.cast()) };
    folder.ok_or_else(|| io::Error::other(format!("the person's application data are nowhere: {answer:#x}")))
}

fn frames(profile: &Path) -> io::Result<PathBuf> {
    let parent = profile.parent().ok_or(io::ErrorKind::InvalidInput)?;
    for entry in fs::read_dir(parent)?.flatten() {
        let name = entry.file_name();
        let ours = name.to_str().and_then(|s| s.strip_prefix("gecko-frames-")).is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        if (name == "gecko-frames" || ours) && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            // On Windows a previous mapping may still be going away.
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    let folder = parent.join(format!("gecko-frames-{}", crate::link::random()?));
    let builder = &mut fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(builder, 0o700);
    builder.create(&folder)?;
    Ok(folder)
}

fn grounds(profile: &Path, shared: &Path, kind: Kind) -> Grounds {
    Grounds { kind, read: vec![profile.with_file_name("picked")], write: vec![profile.into()], share: vec![shared.into()], others: kind.siblings(profile) }
}

// The system names from the core's given(). The temporary folders are still the profile's own.
fn inherited(windows: bool) -> impl Iterator<Item = &'static str> {
    let system = [
        "SYSTEMROOT",
        "SYSTEMDRIVE",
        "WINDIR",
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
        "PATH",
    ];
    ["LANG", "LC_ALL", "LC_CTYPE", "TZ", "COY_GECKO_LANGUAGES"].into_iter().chain(system.into_iter().filter(move |_| windows))
}

fn headless(command: &mut Command) {
    command.env("MOZ_HEADLESS", "1").env("MOZ_HEADLESS_WIDTH", "3840").env("MOZ_HEADLESS_HEIGHT", "2400").env("MOZ_CRASHREPORTER_DISABLE", "1");
}

/// What Gecko writes until it is ready, to be told if it never is. Later lines can name pages, and nobody keeps them.
type Early = Arc<Mutex<Option<Vec<String>>>>;

pub struct Child {
    #[cfg(target_os = "linux")]
    process: std::process::Child,
    #[cfg(windows)]
    process: coy_engine_fence::Child,
    _application: fs::File,
    pub frames: PathBuf,
    early: Early,
}

impl Child {
    pub fn start(folder: &Path, profile: &Path, kind: Kind, link: &Link) -> Result<(Self, String), EngineError> {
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
        #[cfg(windows)]
        application_data().map_err(failed)?;
        let (app, usage) = install(folder).map_err(failed)?;
        let shared = frames(profile).map_err(failed)?;
        let program = folder.join(if cfg!(windows) { "firefox.exe" } else { "firefox-bin" });
        if !program.is_absolute() || !program.is_file() {
            return Err(EngineError("Gecko's program is not in its folder".into()));
        }
        let mut command = Command::new(&program);
        command.arg("-app").arg(app).arg("-no-remote").arg("-profile").arg(profile).env_clear();
        for key in inherited(cfg!(windows)) {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        if cfg!(feature = "trace") {
            command.envs(std::env::vars_os().filter(|(name, _)| name == "MOZ_LOG"));
        }
        headless(&mut command);
        if link.proxy.documents.is_some() {
            command.env("COY_GECKO_LAYOUT", "1");
        }
        let cache = profile.join("own-cache");
        #[cfg(target_os = "linux")]
        {
            use coy_engine_fence::fonts;
            // HOME is about to become the profile. Keep the reads with the guard, not in Gecko's environment.
            command.env("COY_GECKO_FONTS", serde_json::to_string(&fonts::to_read()).map_err(io::Error::other).map_err(failed)?);
            if let Some(path) = std::env::var_os("FONTCONFIG_PATH") {
                command.env("FONTCONFIG_PATH", path);
            }
            match fonts::write(&cache, kind) {
                Ok(file) => {
                    command.env("FONTCONFIG_FILE", file);
                }
                Err(error) => eprintln!("WARN Gecko is starting without its own fontconfig file: {error}"),
            }
        }
        command.env("HOME", profile).env("XDG_CACHE_HOME", cache).env("COY_GECKO_AT", link.at.to_string()).env("COY_GECKO_KEY", &link.key);
        for key in ["TMPDIR", "TEMP", "TMP"] {
            command.env(key, profile.join("own-temp"));
        }
        let (child, how, log) = launch(command, profile, usage, shared, kind).map_err(failed)?;
        let early = child.early.clone();
        std::thread::Builder::new().spawn(move || log_lines(log, &early)).map_err(failed)?;
        Ok((child, how))
    }

    /// Waits until the scripts have said that they are there. `gone`: nobody needs them any more.
    pub fn starts(&mut self, link: &Link, gone: impl Fn() -> bool) -> Result<(), String> {
        let began = Instant::now();
        let why = loop {
            // First what there is to hear: it may have said it and ended since.
            match link.heard.recv_timeout(Duration::from_millis(50)) {
                Ok(Message { body: Body::Ready { .. }, .. }) => {
                    *self.early() = None;
                    return Ok(());
                }
                Ok(_) => continue,
                Err(_) => {}
            }
            if self.ended() {
                break self.code().map_or_else(|| "it ended".into(), |code| format!("it ended with {code:#x}"));
            } else if link.closed() {
                break "its connection ended".into();
            } else if gone() {
                break "nobody waits for it".into();
            } else if began.elapsed() >= START {
                break "it is still not".into();
            }
        };
        for line in self.early().take().into_iter().flatten() {
            eprintln!("WARN gecko: {line}");
        }
        Err(format!("Gecko did not say it was ready: {why} after {:.1} s", began.elapsed().as_secs_f32()))
    }

    fn early(&self) -> MutexGuard<'_, Option<Vec<String>>> {
        self.early.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn code(&mut self) -> Option<u32> {
        #[cfg(windows)]
        return self.process.code();
        // On Linux the guard ends with its whole group, whatever Gecko has ended with.
        #[cfg(not(windows))]
        None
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

fn log_lines(mut stream: BufReader<io::PipeReader>, early: &Mutex<Option<Vec<String>>>) {
    let all = cfg!(feature = "trace");
    let mut left = if all { usize::MAX } else { 200 };
    let mut line = Vec::new();
    loop {
        line.clear();
        if !matches!(stream.by_ref().take(4096).read_until(b'\n', &mut line), Ok(1..)) {
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let clean = || text.chars().filter(|c| !c.is_control()).collect::<String>();
        if left > 0 && (all || ["Sandbox", "crash", "exited"].iter().any(|word| text.contains(word))) {
            eprintln!("INFO gecko: {}", clean());
            left -= 1;
        } else if let Some(early) = &mut *early.lock().unwrap_or_else(PoisonError::into_inner)
            && early.len() < 40
        {
            early.push(clean());
        }
    }
}

fn early() -> Early {
    Arc::new(Mutex::new(Some(Vec::new())))
}

type Launched = (Child, String, BufReader<io::PipeReader>);

#[cfg(windows)]
fn launch(command: Command, profile: &Path, usage: fs::File, shared: PathBuf, kind: Kind) -> io::Result<Launched> {
    let (process, log) = coy_engine_fence::start_child(&grounds(profile, &shared, kind), &command)?;
    Ok((
        Child { process, _application: usage, frames: shared, early: early() },
        "low level, restricted token with the person's name, private desktop and job".into(),
        BufReader::new(log),
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn launch(_: Command, _: &Path, _: fs::File, _: PathBuf, _: Kind) -> io::Result<Launched> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(target_os = "linux")]
fn launch(command: Command, _: &Path, usage: fs::File, shared: PathBuf, kind: Kind) -> io::Result<Launched> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let (reader, writer) = io::pipe()?;
    let process = Command::new(std::env::current_exe()?)
        .arg("--gecko")
        .arg(std::process::id().to_string())
        .arg(command.get_program())
        .args(command.get_args())
        .env_clear()
        .env("COY_GECKO_FRAMES", &shared)
        .env("COY_GECKO_KIND", kind.folder())
        .envs(command.get_envs().filter_map(|(k, v)| Some((k, v?))))
        .current_dir("/")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .spawn()?;
    let child = Child { process, _application: usage, frames: shared, early: early() };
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
    let shared = PathBuf::from(std::env::var_os("COY_GECKO_FRAMES").ok_or("no frame folder")?);
    let kind = match std::env::var("COY_GECKO_KIND").as_deref() {
        Ok("agent-gecko") => Kind::AgentGecko,
        Ok("gecko") => Kind::Gecko,
        _ => return Err("no Gecko kind".into()),
    };
    let mut own = grounds(profile, &shared, kind);
    let fonts = std::env::var("COY_GECKO_FONTS").map_err(|error| error.to_string())?;
    let paths: Vec<PathBuf> = serde_json::from_str(&fonts).map_err(|error| error.to_string())?;
    own.read.extend(paths.into_iter().filter(|path| path.exists()));
    let how = coy_engine_fence::enter_child(&own, program.parent().ok_or("no program folder")?, port).map_err(|error| error.0)?;
    eprintln!("fenced: {how}");
    Err(Command::new(program).args(arguments).env_remove("COY_GECKO_FONTS").exec().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_made_for_gecko_has_the_names_of_the_application() {
        let (_, ini) = APP.iter().find(|(name, _)| *name == "application.ini").unwrap();
        let ini = std::str::from_utf8(ini).unwrap();
        let said = ["Vendor", "Name"].map(|key| ini.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('=')).unwrap());
        assert_eq!(said, NAMED);
        assert!(!ini.contains("Profile="), "that would be the folder's name in place of these two");
    }

    #[test]
    fn the_headless_screen_fits_the_largest_frame() {
        let mut command = Command::new("gecko");
        headless(&mut command);
        let env: std::collections::HashMap<_, _> = command.get_envs().collect();
        for (key, value) in [("MOZ_HEADLESS_WIDTH", "3840"), ("MOZ_HEADLESS_HEIGHT", "2400")] {
            assert_eq!(env.get(std::ffi::OsStr::new(key)), Some(&Some(std::ffi::OsStr::new(value))));
        }
    }

    #[test]
    fn only_system_names_and_languages_are_inherited() {
        let common = ["LANG", "LC_ALL", "LC_CTYPE", "TZ", "COY_GECKO_LANGUAGES"];
        assert_eq!(inherited(false).collect::<Vec<_>>(), common);
        let windows = "SYSTEMROOT SYSTEMDRIVE WINDIR USERPROFILE USERNAME HOMEDRIVE HOMEPATH APPDATA LOCALAPPDATA PROGRAMDATA ALLUSERSPROFILE \
                       PROGRAMFILES PROGRAMFILES(X86) PROGRAMW6432 COMMONPROGRAMFILES NUMBER_OF_PROCESSORS PROCESSOR_ARCHITECTURE OS PATH";
        let actual: std::collections::BTreeSet<_> = inherited(true).collect();
        assert_eq!(actual, common.into_iter().chain(windows.split_whitespace()).collect());
    }

    #[test]
    fn each_start_has_its_own_frame_folder() {
        let place = std::env::temp_dir().join(crate::link::random().unwrap());
        let profile = place.join("profile");
        fs::create_dir_all(&profile).unwrap();
        let other = place.join("gecko-frames-unrelated");
        fs::create_dir(&other).unwrap();
        let previous = frames(&profile).unwrap();
        let shared = frames(&profile).unwrap();
        assert!(shared.is_dir() && !previous.exists() && other.exists());
        let own = grounds(&profile, &shared, Kind::Gecko);
        assert_eq!(own.kind, Kind::Gecko);
        assert_eq!(own.share, [shared]);
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn a_partial_removal_cannot_pass_for_an_installed_application() {
        let place = std::env::temp_dir().join(crate::link::random().unwrap());
        let (app, usage) = install(&place).unwrap();
        drop(usage);
        let result = retire(app.parent().unwrap(), |path| {
            fs::remove_file(path.join("application.ini"))?;
            Err(io::ErrorKind::PermissionDenied.into())
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        let (again, usage) = install(&place).unwrap();
        assert!(again.is_file());
        drop(usage);
        fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn another_installation_stays_while_anyone_reads_it() {
        let place = std::env::temp_dir().join(crate::link::random().unwrap());
        let old = place.join("coy-gecko-app").join(format!("app-{}", "a".repeat(64)));
        fs::create_dir_all(&old).unwrap();
        let held = lock_file(&old.join("use")).unwrap();
        held.lock_shared().unwrap();
        let (app, first) = install(&place).unwrap();
        assert!(old.exists() && app.is_file());
        drop(held);
        let (_, second) = install(&place).unwrap();
        assert!(!old.exists());
        let check = lock_file(&app.parent().unwrap().join("use")).unwrap();
        drop(first);
        assert!(matches!(check.try_lock(), Err(fs::TryLockError::WouldBlock)));
        drop(second);
        check.try_lock().unwrap();
        drop(check);
        fs::remove_dir_all(place).unwrap();
    }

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
