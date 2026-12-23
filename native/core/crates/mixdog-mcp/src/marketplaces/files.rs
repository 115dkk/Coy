//! Read untrusted trees without resolving a path through a link. Only the selected subtree is staged.
#![allow(clippy::disallowed_types, reason = "bounded streaming file copies run on the maintenance lane")]
use super::*;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::io::Write;

pub(super) const MARKET: &str = ".claude-plugin/marketplace.json";
pub(super) const MANIFEST: &str = ".claude-plugin/plugin.json";

pub(super) fn component(name: &str) -> Result<()> {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    if name.is_empty()
        || name.ends_with([' ', '.'])
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
        || name.eq_ignore_ascii_case(".git")
        || matches!(stem.as_str(), "NUL" | "CON" | "AUX" | "PRN" | "CONIN$" | "CONOUT$")
        || stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")).is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
    {
        return fail(format!("unsafe plugin path component: {name:?}"));
    }
    Ok(())
}

pub(super) fn identifier(name: &str) -> Result<()> {
    component(name)?;
    if name.len() > 128 || name.starts_with('-') || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return fail(format!("invalid marketplace or plugin name: {name:?}"));
    }
    Ok(())
}

pub(super) fn relative(value: &str) -> Result<PathBuf> {
    if value == "." || value == "./" {
        return Ok(PathBuf::new());
    }
    let mut path = PathBuf::new();
    let value = value.strip_prefix("./").unwrap_or(value);
    for part in value.strip_suffix('/').unwrap_or(value).split('/') {
        component(part)?;
        path.push(part);
    }
    Ok(path)
}

fn check(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() || !(meta.is_dir() || meta.is_file()) => fail(format!("not a regular file or directory: {}", path.display())),
        Ok(meta) => {
            #[cfg(windows)]
            if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
                return fail("plugin paths cannot contain reparse points");
            }
            Ok(Some(meta))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(e)),
    }
}

pub(super) fn inside(root: &Path, path: &Path) -> Result<PathBuf> {
    let mut full = root.to_path_buf();
    check(&full)?;
    for part in path {
        component(part.to_str().unwrap_or_default())?;
        full.push(part);
        check(&full)?;
    }
    Ok(full)
}

pub(super) fn document(root: &Path, path: &str) -> Result<Option<Value>> {
    let full = inside(root, &relative(path)?)?;
    let Some(meta) = check(&full)? else { return Ok(None) };
    const MAX: u64 = 2 * 1024 * 1024;
    if !meta.is_file() || meta.len() > MAX {
        return fail(format!("{path} is not a file of at most 2 MiB"));
    }
    let mut bytes = Vec::new();
    fs::File::open(&full).map_err(io)?.take(MAX + 1).read_to_end(&mut bytes).map_err(io)?;
    if bytes.len() as u64 > MAX {
        return fail("plugin document too large");
    }
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).map(Some).map_err(|e| PluginAdminError(format!("invalid {path}: {e}")))
}

pub(super) struct Stage(pub PathBuf);
impl Stage {
    pub(super) fn new(lane: &Lane, parent: &Path) -> Result<Self> {
        create_private_dir_all(lane, parent).map_err(io)?;
        Ok(Self(parent.join(format!(".stage-{}", uuid::Uuid::new_v4()))))
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = remove_tree(&self.0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Directory,
    File,
    Link,
}

// Git writes links as text. Only the tree listing distinguishes them from ordinary files.
pub(super) struct Tree {
    pub root: PathBuf,
    paths: Option<HashMap<PathBuf, Kind>>,
}

pub(super) struct Folder {
    pub tree: Tree,
    pub path: PathBuf,
    pub hops: usize,
}

impl Tree {
    pub fn open(root: &Path, local: bool) -> Result<Self> {
        let mut tree = Self { root: root.to_owned(), paths: None };
        check(root)?;
        if !local {
            let file = inside(&root.join(".git"), Path::new("plugin-paths"))?;
            // Checkouts from before link support have no inventory and contain no links.
            if let Some(meta) = check(&file)? {
                if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
                    return fail("invalid Git path inventory");
                }
                let mut paths = HashMap::new();
                for line in fs::read_to_string(file).map_err(io)?.lines() {
                    let Some((mode, path)) = line.split_once('\t') else { return fail("invalid Git path inventory") };
                    let kind = match mode {
                        "120000" => Kind::Link,
                        "040000" => Kind::Directory,
                        "100644" | "100755" => Kind::File,
                        _ => return fail("invalid Git path inventory"),
                    };
                    paths.insert(relative(path)?, kind);
                }
                tree.paths = Some(paths);
            }
        }
        Ok(tree)
    }

    fn kind(&self, path: &Path) -> Option<Kind> {
        if let Some(paths) = &self.paths {
            return paths.get(path).copied();
        }
        let meta = fs::symlink_metadata(self.root.join(path)).ok()?;
        if meta.is_symlink() {
            return Some(Kind::Link);
        }
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return None;
        }
        if meta.is_dir() { Some(Kind::Directory) } else { meta.is_file().then_some(Kind::File) }
    }

    fn target(&self, path: &Path) -> Option<String> {
        if self.paths.is_none() {
            let path = fs::read_link(self.root.join(path)).ok()?;
            let text = path.to_str()?;
            return Some(if cfg!(windows) { text.replace('\\', "/") } else { text.to_owned() });
        }
        let file = inside(&self.root, path).ok()?;
        let mut text = String::new();
        fs::File::open(file).ok()?.take(4097).read_to_string(&mut text).ok()?;
        (text.len() <= 4096).then_some(text)
    }

    // Expand each link before handling the next component, including a following `..`.
    fn walk(&self, mut path: PathBuf, suffix: &str, hops: &mut usize) -> Option<PathBuf> {
        if suffix.starts_with('/') || suffix.is_empty() {
            return None;
        }
        for part in suffix.split('/') {
            if !path.as_os_str().is_empty() && self.kind(&path)? != Kind::Directory {
                return None;
            }
            match part {
                "" | "." => continue,
                ".." => {
                    if !path.pop() {
                        return None;
                    }
                }
                _ => {
                    component(part).ok()?;
                    path.push(part);
                    if self.kind(&path)? == Kind::Link {
                        *hops += 1;
                        if *hops > 8 {
                            return None;
                        }
                        let target = self.target(&path)?;
                        path.pop();
                        path = self.walk(path, &target, hops)?;
                    }
                }
            }
        }
        Some(path)
    }

    pub fn folder(&self, path: &Path) -> Result<(PathBuf, usize)> {
        let mut hops = 0;
        let path = if path.as_os_str().is_empty() {
            PathBuf::new()
        } else {
            self.walk(PathBuf::new(), &path.to_string_lossy().replace('\\', "/"), &mut hops)
                .ok_or_else(|| PluginAdminError("plugin source directory is missing or its link cannot be resolved inside the repository".into()))?
        };
        if !inside(&self.root, &path)?.is_dir() {
            return fail("plugin source is not a directory");
        }
        Ok((path, hops))
    }

    pub fn document(&self, folder: &Path, name: &str, mut hops: usize) -> Result<Option<Value>> {
        let Some(path) = self.walk(folder.to_owned(), name, &mut hops) else { return Ok(None) };
        document(&self.root, &path.to_string_lossy().replace('\\', "/"))
    }

    pub fn linked(&self, folder: &Path) -> bool {
        self.paths.as_ref().is_some_and(|paths| paths.iter().any(|(p, k)| *k == Kind::Link && p.starts_with(folder)))
    }
}

#[derive(Default)]
pub(super) struct CopyBudget {
    bytes: u64,
    entries: u32,
    ancestors: Vec<PathBuf>,
}
impl CopyBudget {
    pub fn copy(&mut self, folder: &Folder, to: &Path) -> Result<()> {
        self.directory(&folder.tree, &folder.path, to, folder.hops)
    }

    fn directory(&mut self, tree: &Tree, from: &Path, to: &Path, hops: usize) -> Result<()> {
        let full = inside(&tree.root, from)?;
        if self.ancestors.len() > 64 || to.starts_with(&full) {
            return fail("recursive or excessively deep plugin directory");
        }
        self.ancestors.push(from.to_owned());
        fs::create_dir(to).map_err(io)?;
        for item in fs::read_dir(full).map_err(io)? {
            let item = item.map_err(io)?;
            let name = item.file_name();
            let text = name.to_str().unwrap_or_default();
            if text.eq_ignore_ascii_case(".git") {
                continue;
            }
            component(text)?;
            self.entries += 1;
            if self.entries > 50_000 {
                return fail("too many plugin files");
            }
            let mut next = hops;
            let path = from.join(&name);
            let kind = tree.kind(&path);
            if tree.paths.is_some() && kind.is_none() {
                continue;
            }
            let path = if kind == Some(Kind::Link) {
                let Some(target) = tree.walk(from.to_owned(), text, &mut next) else { continue };
                if self.ancestors.iter().any(|ancestor| ancestor.starts_with(&target)) {
                    continue;
                }
                target
            } else {
                path
            };
            let source = inside(&tree.root, &path)?;
            let dest = to.join(name);
            let meta = check(&source)?.ok_or_else(|| PluginAdminError("plugin file disappeared".into()))?;
            if meta.is_dir() {
                self.directory(tree, &path, &dest, next)?;
                continue;
            }
            let remaining = 256 * 1024 * 1024 - self.bytes;
            if meta.len() > remaining {
                return fail("plugin exceeds 256 MiB");
            }
            let mut input = fs::File::open(&source).map_err(io)?.take(remaining + 1);
            let mut output = fs::File::create_new(&dest).map_err(io)?;
            let copied = std::io::copy(&mut input, &mut output).map_err(io)?;
            if copied > remaining {
                return fail("plugin exceeds 256 MiB");
            }
            self.bytes += copied;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                output.set_permissions(fs::Permissions::from_mode(0o600 | (meta.permissions().mode() & 0o100))).map_err(io)?;
            }
        }
        self.ancestors.pop();
        Ok(())
    }
}

/// A directory swap and its state-file write succeed or fail together.
pub(super) fn publish<T>(root: &Path, staged: &Stage, store: impl FnOnce() -> Result<T>) -> Result<T> {
    let _held = hold(root).map_err(io)?;
    let backup = recover_managed_root(root).map_err(io)?;
    let previous = root.exists();
    if previous {
        fs::rename(root, &backup).map_err(io)?;
    }
    let result = rename_held(&staged.0, root).map_err(io).and_then(|()| store());
    if result.is_err() {
        if root.exists() {
            rename_held(root, &staged.0).map_err(io)?;
        }
        if previous {
            rename_held(&backup, root).map_err(io)?;
        }
    } else if previous {
        let _ = remove_tree(&backup);
    }
    result
}

pub(super) fn write_manifest(root: &Path, manifest: &Value) -> Result<()> {
    let file = inside(root, Path::new(MANIFEST))?;
    fs::create_dir_all(root.join(".claude-plugin")).map_err(io)?;
    fs::File::create(file).map_err(io)?.write_all(manifest.to_string().as_bytes()).map_err(io)
}
