//! Read untrusted trees without resolving a path through a link. Only the selected subtree is staged.
#![allow(clippy::disallowed_types, reason = "bounded streaming file copies run on the maintenance lane")]
use super::*;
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

#[derive(Default)]
pub(super) struct CopyBudget {
    bytes: u64,
    entries: u32,
}
impl CopyBudget {
    pub(super) fn copy(&mut self, from: &Path, to: &Path, depth: usize) -> Result<()> {
        if depth > 64 || to.starts_with(from) {
            return fail("recursive or excessively deep plugin directory");
        }
        fs::create_dir(to).map_err(io)?;
        for item in fs::read_dir(from).map_err(io)? {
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
            let source = item.path();
            let dest = to.join(name);
            let meta = check(&source)?.ok_or_else(|| PluginAdminError("plugin file disappeared".into()))?;
            if meta.is_dir() {
                self.copy(&source, &dest, depth + 1)?;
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
