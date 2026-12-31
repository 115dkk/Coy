use super::*;
use mixdog_fsio::{self as fs, WriteProof};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

pub(super) trait Registration {
    fn found(&self, lane: &impl WriteProof, browser: Browser) -> Option<PathBuf>;
    fn register(&self, lane: &impl WriteProof, browser: Browser, manifest: Option<Value>) -> io::Result<()>;
    fn program(&self) -> &Path;
    fn extension(&self, lane: &impl WriteProof, browser: Browser, on: bool) -> io::Result<Option<String>>;
}

fn manifest(browser: Browser, program: &Path) -> Value {
    let mut doc = json!({"name":HOST_NAME,"description":"Share a tab with Coy","path":program,"type":"stdio"});
    if browser == Browser::Firefox {
        doc["allowed_extensions"] = json!(IDS.firefox);
    } else {
        doc["allowed_origins"] = json!(IDS.chrome.iter().map(|id| format!("chrome-extension://{id}/")).collect::<Vec<_>>());
    }
    doc
}

pub(super) struct Scan {
    pub rows: Vec<BrowserLinkStatus>,
    pub programs: HashMap<Browser, PathBuf>,
    pub failed: bool,
}

pub(super) fn apply(system: &impl Registration, lane: &impl WriteProof, config: &Value) -> Scan {
    let mut scan = Scan { rows: vec![], programs: HashMap::new(), failed: false };
    for browser in Browser::ALL {
        let on = config[browser.key()] == true;
        let program = system.found(lane, browser);
        let found = program.is_some();
        if let Some(program) = program {
            scan.programs.insert(browser, program);
        }
        let wanted = (on && found).then(|| manifest(browser, system.program()));
        scan.failed |= system.register(lane, browser, wanted).is_err();
        let folder = system.extension(lane, browser, on).unwrap_or_else(|_| {
            scan.failed = true;
            None
        });
        let sites = sites(config, browser);
        scan.rows.push(BrowserLinkStatus { browser, on, found, joined: 0, sites, folder });
    }
    scan
}

#[derive(Clone)]
pub(crate) struct System {
    program: PathBuf,
    folder: PathBuf,
}

impl System {
    pub(super) fn new(data: &Path, program: &Path) -> Self {
        Self { program: program.with_file_name(if cfg!(windows) { "coy.exe" } else { "coy" }), folder: data.join("browser-link") }
    }

    pub(super) fn data(&self) -> &Path {
        self.folder.parent().expect("a folder in the data")
    }
}

fn replace(lane: &impl WriteProof, path: &Path, manifest: Option<Value>) -> io::Result<()> {
    let Some(doc) = manifest else {
        return match fs::remove_file(lane, path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    };
    let text = doc.to_string();
    if !fs::is_symlink(lane, path) && fs::read(lane, path).is_ok_and(|bytes| bytes == text.as_bytes()) {
        return Ok(());
    }
    fs::create_dir_all(lane, path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    mixdog_statefile::write_file(lane, path, text.as_bytes(), &Default::default()).map_err(io::Error::other)?;
    Ok(())
}

#[cfg(unix)]
impl Registration for System {
    fn extension(&self, lane: &impl WriteProof, browser: Browser, on: bool) -> io::Result<Option<String>> {
        extension::folder(lane, &self.program, &self.folder, browser, on)
    }

    fn program(&self) -> &Path {
        &self.program
    }

    fn found(&self, lane: &impl WriteProof, browser: Browser) -> Option<PathBuf> {
        let names: &[&str] = match browser {
            Browser::Chrome => &["google-chrome", "google-chrome-stable"],
            Browser::Edge => &["microsoft-edge", "microsoft-edge-stable"],
            Browser::Firefox => &["firefox", "firefox-esr"],
        };
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .chain([PathBuf::from("/usr/bin"), PathBuf::from("/snap/bin")])
            .filter(|dir| dir.is_absolute())
            .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
            .find(|path| fs::is_file(lane, path))
    }

    fn register(&self, lane: &impl WriteProof, browser: Browser, manifest: Option<Value>) -> io::Result<()> {
        let folder = match browser {
            Browser::Chrome => ".config/google-chrome/NativeMessagingHosts",
            Browser::Edge => ".config/microsoft-edge/NativeMessagingHosts",
            Browser::Firefox => ".mozilla/native-messaging-hosts",
        };
        let home = dirs::home_dir().ok_or(io::ErrorKind::NotFound)?;
        replace(lane, &home.join(folder).join(format!("{HOST_NAME}.json")), manifest)
    }
}

#[cfg(windows)]
impl Registration for System {
    fn extension(&self, lane: &impl WriteProof, browser: Browser, on: bool) -> io::Result<Option<String>> {
        extension::folder(lane, &self.program, &self.folder, browser, on)
    }

    fn program(&self) -> &Path {
        &self.program
    }

    fn found(&self, lane: &impl WriteProof, browser: Browser) -> Option<PathBuf> {
        use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
        let exe = match browser {
            Browser::Chrome => "chrome.exe",
            Browser::Edge => "msedge.exe",
            Browser::Firefox => "firefox.exe",
        };
        let key = format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
        [CURRENT_USER, LOCAL_MACHINE]
            .into_iter()
            .filter_map(|hive| hive.open(&key).and_then(|k| k.get_string("")).ok())
            .map(|p| PathBuf::from(p.trim_matches('"')))
            .find(|path| path.is_absolute() && fs::is_file(lane, path))
    }

    fn register(&self, lane: &impl WriteProof, browser: Browser, manifest: Option<Value>) -> io::Result<()> {
        use windows_registry::CURRENT_USER;
        let vendor = match browser {
            Browser::Chrome => r"Google\Chrome",
            Browser::Edge => r"Microsoft\Edge",
            Browser::Firefox => "Mozilla",
        };
        let key = format!(r"Software\{vendor}\NativeMessagingHosts\{HOST_NAME}");
        let path = self.folder.join(format!("{}.json", browser.key()));
        if manifest.is_none() && CURRENT_USER.open(&key).is_ok() {
            CURRENT_USER.remove_tree(&key).map_err(io::Error::other)?;
        }
        let remove = manifest.is_none();
        replace(lane, &path, manifest)?;
        if remove || CURRENT_USER.open(&key).and_then(|k| k.get_string("")).is_ok_and(|value| value == path.to_string_lossy()) {
            return Ok(());
        }
        CURRENT_USER.create(key).and_then(|k| k.set_string("", path.to_string_lossy())).map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Computer(RefCell<Vec<(Browser, Option<Value>)>>);
    impl Registration for Computer {
        fn program(&self) -> &Path {
            Path::new("/version/coy")
        }
        fn extension(&self, _: &impl WriteProof, _: Browser, _: bool) -> io::Result<Option<String>> {
            Ok(None)
        }
        fn found(&self, _: &impl WriteProof, b: Browser) -> Option<PathBuf> {
            (b != Browser::Edge).then(|| PathBuf::from("/browser"))
        }
        fn register(&self, _: &impl WriteProof, b: Browser, m: Option<Value>) -> io::Result<()> {
            self.0.borrow_mut().push((b, m));
            Ok(())
        }
    }
    #[test]
    fn only_installed_and_enabled_browsers_get_a_manifest() {
        let pc = Computer(RefCell::default());
        let Scan { rows, failed, .. } = apply(&pc, &fs::Unlaned, &json!({"chrome":true,"edge":true}));
        assert!(!failed && !rows[1].found && !rows[2].on);
        let offers = pc.0.borrow();
        let doc = offers[0].1.as_ref().unwrap();
        assert_eq!(doc["path"], "/version/coy");
        assert_eq!(doc["allowed_origins"][0], format!("chrome-extension://{}/", IDS.chrome[0]));
        assert!(offers[1].1.is_none() && offers[2].1.is_none());
        let ff = manifest(Browser::Firefox, pc.program());
        assert_eq!(ff["allowed_extensions"], json!(IDS.firefox));
        assert!(ff.get("allowed_origins").is_none());
    }
    #[cfg(unix)]
    #[test]
    fn a_linked_config_directory_is_used_without_replacing_an_unchanged_file() {
        use std::os::unix::fs::MetadataExt;
        let tmp = tempfile::tempdir().unwrap();
        let lane = &fs::Unlaned;
        let alias = tmp.path().join("alias");
        fs::symlink_dir(lane, tmp.path(), &alias).unwrap();
        let path = alias.join("dir/host.json");
        replace(lane, &path, Some(json!(1))).unwrap();
        let inode = fs::metadata(lane, &path).unwrap().ino();
        replace(lane, &path, Some(json!(1))).unwrap();
        assert_eq!(fs::metadata(lane, &path).unwrap().ino(), inode);
        replace(lane, &path, Some(json!(2))).unwrap();
        assert_eq!(fs::read(lane, &path).unwrap(), b"2");
        replace(lane, &path, None).unwrap();
        assert!(!fs::is_file(lane, &path));
    }
}
