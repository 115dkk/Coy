use super::*;
use mixdog_fsio::{self as fs, WriteProof};
use std::io;
#[cfg(windows)]
use std::io::Write;
use std::path::PathBuf;

pub(super) trait Registration {
    fn found(&self, lane: &impl WriteProof, browser: Browser) -> bool;
    fn register(&self, lane: &impl WriteProof, browser: Browser, manifest: Option<Value>) -> io::Result<()>;
    fn program(&self) -> &Path;
}

fn manifest(browser: Browser, program: &Path) -> Value {
    let mut doc = json!({"name":HOST_NAME,"description":"Share a tab with Coy","path":program,"type":"stdio"});
    if browser == Browser::Firefox {
        doc["allowed_extensions"] = json!(FIREFOX_IDS);
    } else {
        doc["allowed_origins"] = json!(CHROME_IDS.iter().map(|id| format!("chrome-extension://{id}/")).collect::<Vec<_>>());
    }
    doc
}

pub(super) fn apply(system: &impl Registration, lane: &impl WriteProof, config: &Value, edit: Option<Browser>) -> (Vec<BrowserLinkStatus>, bool) {
    let mut failed = false;
    let rows = Browser::ALL
        .into_iter()
        .map(|browser| {
            let found = system.found(lane, browser);
            let on = config[browser.key()] == true;
            if edit.is_none_or(|b| b == browser) {
                let wanted = (on && found).then(|| manifest(browser, system.program()));
                failed |= system.register(lane, browser, wanted).is_err();
            }
            BrowserLinkStatus { browser, on, found, joined: 0 }
        })
        .collect();
    (rows, failed)
}

#[derive(Clone)]
pub(crate) struct System {
    program: PathBuf,
    #[cfg(windows)]
    folder: PathBuf,
}

impl System {
    pub(super) fn new(_data: &Path, program: &Path) -> Self {
        Self {
            program: program.with_file_name(if cfg!(windows) { "coy.exe" } else { "coy" }),
            #[cfg(windows)]
            folder: _data.join("browser-link"),
        }
    }
}

#[cfg(unix)]
impl Registration for System {
    fn program(&self) -> &Path {
        &self.program
    }

    fn found(&self, lane: &impl WriteProof, browser: Browser) -> bool {
        let names: &[&str] = match browser {
            Browser::Chrome => &["google-chrome", "google-chrome-stable"],
            Browser::Edge => &["microsoft-edge", "microsoft-edge-stable"],
            Browser::Firefox => &["firefox", "firefox-esr"],
        };
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .chain([PathBuf::from("/usr/bin"), PathBuf::from("/snap/bin")])
            .any(|dir| dir.is_absolute() && names.iter().any(|name| fs::is_file(lane, dir.join(name))))
    }

    fn register(&self, _lane: &impl WriteProof, browser: Browser, manifest: Option<Value>) -> io::Result<()> {
        let folder = match browser {
            Browser::Chrome => ".config/google-chrome/NativeMessagingHosts",
            Browser::Edge => ".config/microsoft-edge/NativeMessagingHosts",
            Browser::Firefox => ".mozilla/native-messaging-hosts",
        };
        let home = dirs::home_dir().ok_or(io::ErrorKind::NotFound)?;
        replace(&home.join(folder), manifest)
    }
}

// Hold each directory open. Checking the path and then writing by name would let a swapped link redirect the registration.
#[cfg(unix)]
fn replace(folder: &Path, manifest: Option<Value>) -> io::Result<()> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags, mkdirat, open, openat, renameat, statat, unlinkat};
    use rustix::io::Errno;
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
    let mut dir = open("/", flags, Mode::empty())?;
    for part in folder.strip_prefix("/").map_err(io::Error::other)?.components() {
        let std::path::Component::Normal(name) = part else { return Err(io::ErrorKind::InvalidInput.into()) };
        dir = match openat(&dir, name, flags, Mode::empty()) {
            Err(Errno::NOENT) if manifest.is_none() => return Ok(()),
            Err(Errno::NOENT) => {
                mkdirat(&dir, name, Mode::RWXU)?;
                openat(&dir, name, flags, Mode::empty())?
            }
            other => other?,
        };
    }
    let name = format!("{HOST_NAME}.json");
    match statat(&dir, &name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile => return Err(io::ErrorKind::InvalidInput.into()),
        Ok(_) if manifest.is_none() => return Ok(unlinkat(&dir, &name, AtFlags::empty())?),
        Err(Errno::NOENT) | Ok(_) => {}
        Err(e) => return Err(e.into()),
    }
    let Some(doc) = manifest else { return Ok(()) };
    let temp = format!(".{name}.{:032x}", rand::random::<u128>());
    let file = openat(&dir, &temp, OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW, Mode::RUSR | Mode::WUSR)?;

    let result = (|| {
        let text = doc.to_string();
        let mut bytes = text.as_bytes();
        while !bytes.is_empty() {
            let count = rustix::io::write(&file, bytes)?;
            if count == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            bytes = &bytes[count..];
        }
        rustix::fs::fsync(&file)?;
        renameat(&dir, &temp, &dir, &name)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = unlinkat(&dir, &temp, AtFlags::empty());
    }
    result
}

#[cfg(windows)]
impl Registration for System {
    fn program(&self) -> &Path {
        &self.program
    }

    fn found(&self, lane: &impl WriteProof, browser: Browser) -> bool {
        use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
        let exe = match browser {
            Browser::Chrome => "chrome.exe",
            Browser::Edge => "msedge.exe",
            Browser::Firefox => "firefox.exe",
        };
        let key = format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
        [CURRENT_USER, LOCAL_MACHINE]
            .into_iter()
            .any(|hive| hive.open(&key).and_then(|k| k.get_string("")).is_ok_and(|p| fs::is_file(lane, p.trim_matches('"'))))
    }

    fn register(&self, lane: &impl WriteProof, browser: Browser, manifest: Option<Value>) -> io::Result<()> {
        use std::os::windows::fs::MetadataExt;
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
        for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            match fs::symlink_metadata(lane, ancestor) {
                Ok(meta) if meta.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound && manifest.is_none() => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound && ancestor == self.folder => fs::create_dir(lane, ancestor)?,
                Err(e) if ancestor != path => return Err(e),
                _ => {}
            }
        }
        let Some(doc) = manifest else { return fs::remove_file(lane, path) };
        let mut temp = tempfile::NamedTempFile::new_in(&self.folder)?;
        temp.write_all(doc.to_string().as_bytes())?;
        temp.flush()?;
        temp.persist(&path)?;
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
        fn found(&self, _: &impl WriteProof, b: Browser) -> bool {
            b != Browser::Edge
        }
        fn register(&self, _: &impl WriteProof, b: Browser, m: Option<Value>) -> io::Result<()> {
            self.0.borrow_mut().push((b, m));
            Ok(())
        }
    }
    #[test]
    fn only_installed_and_enabled_browsers_get_a_manifest() {
        let pc = Computer(RefCell::default());
        let (rows, failed) = apply(&pc, &fs::Unlaned, &json!({"chrome":true,"edge":true}), None);
        assert!(!failed && !rows[1].found && !rows[2].on);
        let offers = pc.0.borrow();
        let doc = offers[0].1.as_ref().unwrap();
        assert_eq!(doc["path"], "/version/coy");
        assert_eq!(doc["allowed_origins"][0], format!("chrome-extension://{}/", CHROME_IDS[0]));
        assert!(offers[1].1.is_none() && offers[2].1.is_none());
        let ff = manifest(Browser::Firefox, pc.program());
        assert_eq!(ff["allowed_extensions"], json!(FIREFOX_IDS));
        assert!(ff.get("allowed_origins").is_none());
    }
    #[cfg(unix)]
    #[test]
    fn neither_the_folder_nor_the_file_can_be_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("dir");
        let path = folder.join(format!("{HOST_NAME}.json"));
        replace(&folder, Some(json!(1))).unwrap();
        replace(&folder, Some(json!(2))).unwrap();
        assert_eq!(fs::read(&fs::Unlaned, &path).unwrap(), b"2");
        replace(&folder, None).unwrap();
        fs::symlink_file(&fs::Unlaned, "elsewhere", &path).unwrap();
        assert!(replace(&folder, Some(json!(1))).is_err());
        let alias = tmp.path().join("alias");
        fs::symlink_dir(&fs::Unlaned, &folder, &alias).unwrap();
        assert!(replace(&alias, Some(json!(1))).is_err());
    }
}
