//! Coy's Windows shell. The archive has each program once. Only the copy in the person's data folder gets hard links.
//! All I/O runs on the hook bus's blocking I/O threads.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use mixdog_fsio as fs;
use mixdog_fsio::Unlaned;
use mixdog_statefile::rename_with_retry;
use serde::Deserialize;
use uuid::Uuid;

/// As `scripts/shell/tools.mjs` builds them.
const PROGRAMS: [&str; 7] = ["awk", "bash", "jq", "lines", "perl", "unixtools", "winuxcmd"];
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnShell {
    pub bash: PathBuf,
    pub bin: PathBuf,
}

/// The hook bus keeps one of these for its lifetime. A removed copy is made again on the next call.
pub struct ShellLayout {
    shipped: PathBuf,
    data: PathBuf,
    cache: Mutex<LayoutCache>,
}

enum LayoutCache {
    Empty,
    Ready(OwnShell),
    Failed { retry_at: Instant, error: io::Error },
}

impl ShellLayout {
    pub fn new(shipped: PathBuf, data: PathBuf) -> Self {
        Self { shipped, data, cache: Mutex::new(LayoutCache::Empty) }
    }

    /// Blocking. Whether this copy of Coy came with a shell.
    pub fn shipped(&self) -> bool {
        fs::is_file(&Unlaned, self.shipped.join("shell.json"))
    }

    /// Blocking. A drive without hard links should not pay for another copy on every hook.
    pub fn get(&self) -> io::Result<Option<OwnShell>> {
        self.get_with_clock(Instant::now)
    }

    fn get_with_clock(&self, now: impl Fn() -> Instant) -> io::Result<Option<OwnShell>> {
        let mut cache = self.cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let retry = match &*cache {
            LayoutCache::Empty => true,
            LayoutCache::Ready(shell) => !fs::is_file(&Unlaned, &shell.bash),
            LayoutCache::Failed { retry_at, .. } => now() >= *retry_at,
        };
        if retry {
            *cache = match own_shell(&self.shipped, &self.data) {
                Ok(Some(shell)) => LayoutCache::Ready(shell),
                Ok(None) => LayoutCache::Empty,
                Err(error) => LayoutCache::Failed { retry_at: now() + Duration::from_secs(5 * 60), error },
            };
        }
        match &*cache {
            LayoutCache::Empty => Ok(None),
            LayoutCache::Ready(shell) => Ok(Some(shell.clone())),
            LayoutCache::Failed { error, .. } => Err(match error.raw_os_error() {
                Some(code) => io::Error::from_raw_os_error(code),
                None => io::Error::new(error.kind(), error.to_string()),
            }),
        }
    }
}

#[derive(Deserialize)]
struct Manifest {
    id: String,
    links: BTreeMap<String, Vec<String>>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

fn directory(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(&Unlaned, path) else { return false };
    // A Windows junction, like a symbolic link, could put cleanup outside the shell folder.
    #[cfg(windows)]
    if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
        return false;
    }
    meta.is_dir()
}

/// The files below `folder` of the shipped shell, by their paths in it.
fn files_below(shipped: &Path, folder: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(&Unlaned, shipped.join(folder))? {
        let entry = entry?;
        let path = folder.join(entry.file_name());
        if entry.file_type(&Unlaned)?.is_dir() { files_below(shipped, &path, found)? } else { found.push(path) }
    }
    Ok(())
}

fn prune(root: &Path, current: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(&Unlaned, root) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == current || !directory(&path) {
            continue;
        }
        let Ok(modified) = entry.metadata(&Unlaned).and_then(|meta| meta.modified()) else { continue };
        if now.duration_since(modified).is_ok_and(|age| age >= DAY) {
            // A different version may still run a program from it. Windows then refuses the new name, and nothing of it is deleted. What a
            // deletion leaves is as old as the folder was, so a later start goes on with it.
            let old = root.join(format!(".old-{}", Uuid::new_v4()));
            if fs::rename(&Unlaned, &path, &old).is_ok() {
                let _ = fs::remove_dir_all(&Unlaned, old);
            }
        }
    }
}

fn intact(target: &Path, bytes: &[u8], manifest: &Manifest, sizes: &[u64]) -> bool {
    let bin = target.join("usr/bin");
    directory(target)
        && directory(&target.join("usr"))
        && directory(&bin)
        && directory(&target.join("usr/lib"))
        && fs::read(&Unlaned, target.join("shell.json")).is_ok_and(|saved| saved == bytes)
        && PROGRAMS.into_iter().zip(sizes).all(|(program, size)| {
            let valid = |name: &str| fs::symlink_metadata(&Unlaned, bin.join(format!("{name}.exe"))).is_ok_and(|meta| meta.is_file() && meta.len() == *size);
            valid(program) && manifest.links.get(program).is_none_or(|names| names.iter().all(|name| valid(name)))
        })
}

/// Blocking. `None` if no shell came with this copy of Coy.
pub fn own_shell(shipped: &Path, data: &Path) -> io::Result<Option<OwnShell>> {
    install(shipped, data, |from, to| fs::hard_link(&Unlaned, from, to))
}

fn install(shipped: &Path, data: &Path, link: impl Fn(&Path, &Path) -> io::Result<()>) -> io::Result<Option<OwnShell>> {
    let bytes = match fs::read(&Unlaned, shipped.join("shell.json")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("invalid shell.json: {error}")))?;
    if !valid_name(&manifest.id)
        || manifest.links.iter().any(|(program, names)| !PROGRAMS.contains(&program.as_str()) || names.iter().any(|name| name != "[" && !valid_name(name)))
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "shell.json has an invalid folder or program name"));
    }
    let source = shipped.join("usr/bin");
    let sizes =
        PROGRAMS.iter().map(|name| fs::metadata(&Unlaned, source.join(format!("{name}.exe"))).map(|meta| meta.len())).collect::<io::Result<Vec<_>>>()?;
    let root = std::path::absolute(data)?.join("shell");
    fs::create_dir_all(&Unlaned, &root)?;
    if !directory(&root) {
        return Err(io::Error::other("the shell folder in Coy's data must be a directory, not a link"));
    }
    // Serialize repairs as well as first installs: a second core must not remove the first one's new copy.
    // The operating system releases this lock even on a crash. Recheck the winner's layout under the lock.
    let lock = fs::OpenOptions::new().read(true).write(true).create(true).open(&Unlaned, root.join(".lock"))?;
    lock.lock(&Unlaned)?;
    let target = root.join(&manifest.id);
    prune(&root, &target, SystemTime::now());
    let bin = target.join("usr/bin");
    let shell = OwnShell { bash: bin.join("bash.exe"), bin };
    if intact(&target, &bytes, &manifest, &sizes) {
        return Ok(Some(shell));
    }

    let stage = root.join(format!(".making-{}", Uuid::new_v4()));
    fs::create_dir(&Unlaned, &stage)?;
    let result = (|| {
        let bin = stage.join("usr/bin");
        fs::create_dir_all(&Unlaned, &bin)?;
        fs::create_dir(&Unlaned, stage.join("etc"))?;
        // A read-only installation must not leave read-only files that Windows cannot remove later.
        let copy = |path: &Path| {
            let mut original = fs::File::open(&Unlaned, shipped.join(path))?;
            let mut copy = fs::File::create_new(&Unlaned, stage.join(path))?;
            io::copy(&mut original, &mut copy)
        };
        copy(Path::new("etc/fstab"))?;
        // Perl's modules are hundreds of files in folders of their own.
        let mut files = Vec::new();
        files_below(shipped, Path::new("licenses"), &mut files)?;
        files_below(shipped, Path::new("usr/lib"), &mut files)?;
        for file in &files {
            if let Some(folder) = file.parent() {
                fs::create_dir_all(&Unlaned, stage.join(folder))?;
            }
            copy(file)?;
        }
        for name in PROGRAMS {
            copy(&Path::new("usr/bin").join(format!("{name}.exe")))?;
        }
        for (program, names) in &manifest.links {
            let from = bin.join(format!("{program}.exe"));
            for name in names {
                link(&from, &bin.join(format!("{name}.exe"))).map_err(|error| {
                    io::Error::new(error.kind(), format!("cannot make hard links for Coy's bash. Use a drive that supports hard links, such as NTFS: {error}"))
                })?;
            }
        }
        fs::write(&Unlaned, stage.join("shell.json"), &bytes)?;
        if !intact(&stage, &bytes, &manifest, &sizes) {
            return Err(io::Error::other("the copy of Coy's bash is incomplete"));
        }
        if fs::exists(&Unlaned, &target)? {
            if !directory(&target) {
                return Err(io::Error::other("a file or link stands where Coy needs its shell folder"));
            }
            let broken = root.join(format!(".broken-{}", Uuid::new_v4()));
            rename_with_retry(&Unlaned, &target, &broken)?;
            let _ = fs::remove_dir_all(&Unlaned, broken);
        }
        // A virus scanner looks at programs that were just written, and as long as it does the folder keeps its name.
        rename_with_retry(&Unlaned, &stage, &target)
    })();
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&Unlaned, stage);
        return Err(error);
    }
    Ok(Some(shell))
}

#[cfg(test)]
mod tests;
