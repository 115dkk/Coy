#![allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "folder picker bodies run on the interactive lane")]
//! The computer's folder picker, before a Project has been chosen.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::browse::validated_path;
use crate::error::{Reason, WsError, WsResult};
use crate::pathguard::{canonical_as_named, comparable};

const LIMIT: usize = 1_000;

fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

// A domain error's message goes to the paired phone too. Keep OS text and resolved paths out of it.
fn refusal(error: std::io::Error) -> WsError {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::NotFound => WsError::new(Reason::PathMissing, "Folder not found."),
        ErrorKind::NotADirectory => WsError::new(Reason::NotADirectory, "Not a directory."),
        ErrorKind::InvalidInput => WsError::invalid("path is invalid."),
        _ => WsError::denied("Folder is not accessible."),
    }
}

fn visible(entry: &std::fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
        let Ok(meta) = entry.metadata() else { return false };
        if meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0 {
            return false;
        }
    }
    entry.path().is_dir()
}

fn directory(raw: &str) -> WsResult<PathBuf> {
    let given = validated_path(raw)?;
    let path = canonical_as_named(Path::new(&given)).map_err(refusal)?;
    if path.to_str().is_none() || path.to_string_lossy().starts_with(r"\\?\") {
        return Err(WsError::invalid("path is invalid."));
    }
    if !std::fs::metadata(&path).map_err(refusal)?.is_dir() {
        return Err(WsError::new(Reason::NotADirectory, "Not a directory."));
    }
    Ok(path)
}

fn portable(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 200
        || name.ends_with('.')
        || name.ends_with(mixdog_js::is_js_space)
        || name.chars().any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }
    // A device stays reserved with a space before the extension or a superscript digit.
    let stem = name.split('.').next().unwrap_or_default().trim_end_matches(' ').to_ascii_uppercase();
    let number = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        && !matches!(number, Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}

fn creation_error(error: std::io::Error) -> WsError {
    match error.kind() {
        std::io::ErrorKind::AlreadyExists => WsError::new(Reason::AlreadyExists, "That name is already in use."),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => refusal(error),
        _ => WsError::coded("notWritable", "Cannot create a folder here."),
    }
}

pub(super) fn make_folder(parent: &str, name: &str) -> WsResult<Value> {
    if !portable(name) {
        return Err(WsError::coded("invalidName", "Folder name is not allowed."));
    }
    if mixdog_js::js_trim(parent).is_empty() {
        return Err(WsError::invalid("parent must be absolute."));
    }
    let parent = directory(parent)?;
    // A write-only directory is not a place the picker can show.
    std::fs::read_dir(&parent).map_err(refusal)?;
    let child = parent.join(name);
    std::fs::create_dir(&child).map_err(creation_error)?;
    look(&child.to_string_lossy())
}

pub(super) fn look(raw: &str) -> WsResult<Value> {
    let path = directory(raw)?;
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&path).map_err(refusal)?.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !name.starts_with('.') && visible(&entry) {
            names.push((name.to_lowercase(), name));
        }
    }
    names.sort_by(|(a, left), (b, right)| mixdog_js::locale_compare(a, b).then_with(|| mixdog_js::locale_compare(left, right)));
    let truncated = names.len() > LIMIT;
    let folders: Vec<_> = names
        .into_iter()
        .take(LIMIT)
        .map(|(_, name)| {
            let child = path.join(&name);
            json!({ "name": name, "path": child, "git": child.join(".git").exists() })
        })
        .collect();
    Ok(json!({ "path": path, "name": name(&path), "parent": path.parent(), "folders": folders, "truncated": truncated }))
}

#[derive(Default)]
struct Places {
    seen: HashSet<PathBuf>,
    rows: Vec<Value>,
}

impl Places {
    fn folder(&mut self, kind: &str, path: &Path) {
        if path.is_absolute()
            && path.is_dir()
            && let Ok(real) = canonical_as_named(path)
        {
            self.add(kind, &real, name(path));
        }
    }

    // Drive discovery on Windows must not open a removable or remote volume.
    fn add(&mut self, kind: &str, path: &Path, name: String) {
        if path.to_str().is_some() && self.seen.insert(comparable(path)) {
            self.rows.push(json!({ "kind": kind, "path": path, "name": name }));
        }
    }
}

pub(super) fn places() -> Value {
    let mut places = Places::default();
    #[cfg(windows)]
    windows::collect(&mut places);
    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|path| path.is_absolute()) {
            places.folder("home", &home);
            #[cfg(target_os = "linux")]
            {
                let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"));
                let file = std::fs::read_to_string(config.join("user-dirs.dirs"));
                user_dirs(&mut places, &home, file.as_deref().ok());
            }
        }
        places.add("drive", Path::new("/"), String::new());
        #[cfg(target_os = "linux")]
        if let Ok(text) = std::fs::read_to_string("/proc/self/mountinfo") {
            for path in mounts(&text) {
                places.folder("drive", &path);
            }
        }
    }
    json!({ "places": places.rows })
}

#[cfg(target_os = "linux")]
fn user_dirs(places: &mut Places, home: &Path, text: Option<&str>) {
    for (kind, fallback, key) in
        [("desktop", "Desktop", "XDG_DESKTOP_DIR"), ("documents", "Documents", "XDG_DOCUMENTS_DIR"), ("downloads", "Downloads", "XDG_DOWNLOAD_DIR")]
    {
        let Some(text) = text else {
            places.folder(kind, &home.join(fallback));
            continue;
        };
        let configured = text.lines().filter_map(|line| line.trim().split_once('=')).find(|(var, _)| var.trim() == key);
        let Some((_, value)) = configured else { continue };
        let Some(quoted) = value.trim().strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { continue };
        let value = quoted.replace(r#"\""#, "\"").replace(r"\$", "$").replace(r"\\", r"\");
        let path = value.strip_prefix("$HOME/").map_or_else(|| PathBuf::from(&value), |part| home.join(part.trim_start_matches('/')));
        places.folder(kind, &path);
    }
}

#[cfg(target_os = "linux")]
fn mounts(text: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let mount = line.split_ascii_whitespace().nth(4)?;
            let path = PathBuf::from(mount.replace(r"\040", " ").replace(r"\011", "\t").replace(r"\012", "\n").replace(r"\134", "\\"));
            ["/media", "/run/media", "/mnt"].iter().any(|root| path != Path::new(root) && path.starts_with(root)).then_some(path)
        })
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_NO_ROOT_DIR, DRIVE_RAMDISK, DRIVE_UNKNOWN};
    use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Profile, SHGetKnownFolderPath};
    use windows_sys::core::GUID;

    use super::*;

    fn known(id: &GUID) -> Option<PathBuf> {
        let mut raw = null_mut();
        // SAFETY: the shell returns a terminated string allocated with CoTaskMemAlloc. Free it even on failure. No KF_FLAG_CREATE.
        unsafe {
            let status = SHGetKnownFolderPath(id, 0, null_mut(), &mut raw);
            let path = (status >= 0 && !raw.is_null()).then(|| {
                let mut len = 0;
                while *raw.add(len) != 0 {
                    len += 1;
                }
                PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len)))
            });
            CoTaskMemFree(raw.cast());
            path
        }
    }

    fn label(root: &[u16; 4]) -> String {
        let mut buffer = [0u16; 261];
        // SAFETY: a terminated root, a writable buffer of the given size and no other outputs.
        let read = unsafe { GetVolumeInformationW(root.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32, null_mut(), null_mut(), null_mut(), null_mut(), 0) };
        if read == 0 {
            return String::new();
        }
        String::from_utf16_lossy(buffer.split(|c| *c == 0).next().unwrap_or_default())
    }

    pub(super) fn collect(places: &mut Places) {
        for (kind, id) in [("home", FOLDERID_Profile), ("desktop", FOLDERID_Desktop), ("documents", FOLDERID_Documents), ("downloads", FOLDERID_Downloads)] {
            if let Some(path) = known(&id) {
                places.folder(kind, &path);
            }
        }
        // SAFETY: no arguments; each set bit names a drive letter.
        let drives = unsafe { GetLogicalDrives() };
        for letter in b'A'..=b'Z' {
            if drives & (1 << (letter - b'A')) == 0 {
                continue;
            }
            let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
            // SAFETY: root is a terminated drive path.
            let name = match unsafe { GetDriveTypeW(root.as_ptr()) } {
                DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR => continue,
                DRIVE_FIXED | DRIVE_RAMDISK => label(&root),
                _ => String::new(),
            };
            places.add("drive", Path::new(&format!(r"{}:\", char::from(letter))), name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_write_failures_have_a_code_and_no_os_text() {
        for kind in [std::io::ErrorKind::PermissionDenied, std::io::ErrorKind::ReadOnlyFilesystem] {
            let error = creation_error(std::io::Error::new(kind, "private path"));
            assert_eq!(error.reason.code(), "notWritable");
            assert!(!error.message.contains("private"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn drives_are_mount_points_below_the_media_folders_in_path_order() {
        let text = r"4 2 0:3 / /run/media/name/Tape rw - ext4 dev rw
5 2 0:4 / /mnt/Work\040Files rw - ext4 dev rw
6 2 0:5 / /media rw - ext4 dev rw
7 2 0:6 / /mnt2/not-a-drive rw - ext4 dev rw
8 2 0:7 / /media/Stick rw - ext4 dev rw
9 2 0:8 / /media/Stick rw - ext4 dev rw";
        assert_eq!(mounts(text), ["/media/Stick", "/mnt/Work Files", "/run/media/name/Tape"].map(PathBuf::from));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn places_follow_the_configured_folders_only_once() {
        let tmp = tempfile::tempdir().unwrap();
        let home = canonical_as_named(tmp.path()).unwrap();
        for dir in ["My desk", "Desktop", "Documents", "Downloads"] {
            std::fs::create_dir(home.join(dir)).unwrap();
        }
        let mut places = Places::default();
        places.folder("home", &home);
        user_dirs(
            &mut places,
            &home,
            Some(
                r#"XDG_DOWNLOAD_DIR="$HOME/"
XDG_DOCUMENTS_DIR="$HOME/My desk"
XDG_DESKTOP_DIR="$HOME/My desk""#,
            ),
        );
        assert_eq!(
            places.rows,
            [json!({"kind":"home", "name":name(&home), "path":home}), json!({"kind":"desktop", "name":"My desk", "path":home.join("My desk")})]
        );
        user_dirs(&mut places, &home, Some(r#"XDG_DOWNLOAD_DIR="$HOME/Downloads""#));
        assert_eq!(places.rows[2]["kind"], "downloads");
        let mut places = Places::default();
        user_dirs(&mut places, &home, None);
        let names: Vec<_> = places.rows.iter().map(|place| place["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Desktop", "Documents", "Downloads"]);
    }

    #[test]
    fn look_orders_visible_directories_before_truncating() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        for i in 0..LIMIT {
            std::fs::create_dir(base.join(format!("d{i:04}"))).unwrap();
        }
        std::fs::create_dir(base.join(".hidden")).unwrap();
        assert_eq!(look(base.to_str().unwrap()).unwrap()["truncated"], false);
        std::fs::create_dir(base.join("a")).unwrap();
        let result = look(base.to_str().unwrap()).unwrap();
        assert_eq!(result["truncated"], true);
        let shown = result["folders"].as_array().unwrap();
        assert_eq!(shown.len(), LIMIT);
        assert_eq!(shown[0]["name"], "a");
        assert_eq!(shown[LIMIT - 1]["name"], "d0998");
    }

    #[cfg(unix)]
    #[test]
    fn looking_at_the_root_has_no_parent() {
        let root = look("/").unwrap();
        assert_eq!(root["name"], "/");
        assert!(root["parent"].is_null());
    }
}
