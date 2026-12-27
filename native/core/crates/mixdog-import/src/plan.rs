use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::{CONFIG, Journal, Roots, checks, database, refuse};

const HASH_LIMIT: u64 = 64 * 1024 * 1024;
const TREES: &[&str] = &[
    "rules",
    "prompt-layers",
    "output-styles",
    "sessions",
    "blobs",
    "agents",
    "bots",
    "workflows",
    "schedules",
    "webhooks",
    "hooks",
    "goals",
    "human-gate",
    "prompts",
    "events",
    "plugins",
    "skills",
    "tool-results",
    "heartbeat",
    "tui-prompt-history",
];
const FILES: &[&str] = &[
    CONFIG,
    ".mcp.json",
    "project-connectors.json",
    "session-hidden.json",
    "core-memory.json",
    "routine-results.json",
    "work-provenance.json",
    "heartbeat.json",
    "harness.json",
    "hooks.json",
    "userdata/ssh-hosts.json",
    "userdata/port-forwards.json",
    "desktop/ssh-hosts.json",
    "desktop/port-forwards.json",
];
pub const WORKSPACE: &str = "userdata/workspace/unclassified";

/// The unclassified workspace under a data folder, joined part by part so that on Windows it has the platform's separators:
/// it becomes the folder of the sessions the import moves, in their headers.
pub fn unclassified(data: &Path) -> PathBuf {
    WORKSPACE.split('/').fold(data.to_path_buf(), |path, part| path.join(part))
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    size: u64,
    modified: SystemTime,
    sha256: Option<String>,
    link: Option<PathBuf>,
    directory: bool,
}
#[derive(Serialize, Deserialize)]
pub struct Plan {
    pub source: PathBuf,
    pub home: PathBuf,
    pub data: PathBuf,
    pub memory: String,
    pub files: Vec<Entry>,
    // WALs contribute to the backup but are never installed as files.
    wal: BTreeMap<PathBuf, Option<(u64, SystemTime)>>,
    pub excluded: BTreeMap<String, usize>,
}

fn desktop_state(name: &str) -> bool {
    matches!(name, "server-windows.json" | "window-state.json" | "pane-layout.json" | "desktop-pet.json")
        || ["window-state-ssh-", "pane-layout-ssh-"].iter().any(|prefix| {
            name.strip_prefix(prefix).and_then(|s| s.strip_suffix(".json")).is_some_and(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        })
}

// Keep the check shallow: neither a walk through history nor a hash of the
// stores is needed to identify a new store. Names are relative to the home.
pub fn unlisted(source: &Path) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for dir in ["", "data"] {
        for entry in fs::read_dir(source.join(dir))? {
            let path = Path::new(dir).join(entry?.file_name());
            if path == Path::new("data") {
                continue;
            }
            if matches!(classify(&path, true), Err("home" | "other")) {
                names.insert(path.to_string_lossy().into_owned());
            }
        }
    }
    Ok(names)
}

fn classify(path: &Path, memory: bool) -> Result<(), &'static str> {
    if path == Path::new("projects.json") {
        return Ok(());
    }
    if path.components().count() == 1 && desktop_state(category(path)) {
        return Err("desktop-state");
    }
    let Ok(rel) = path.strip_prefix("data") else {
        return Err(if path.starts_with("projects") { "transcripts" } else { "home" });
    };
    let root = category(rel);
    let name = rel.file_name().and_then(|s| s.to_str()).unwrap_or_default();
    if rel.iter().filter_map(|part| part.to_str()).any(|name| {
        name.ends_with(".tmp")
            || name.ends_with(".part")
            || name.starts_with(".tmp-")
            || name.ends_with(".staging")
            || name.ends_with(".bak")
            || name.contains(".tmp.")
            || name.contains("-tmp-")
            || name.ends_with(".old")
            || name.starts_with(".tmp_")
    }) {
        return Err("temporary");
    }
    if desktop_state(name) && (rel.components().count() == 1 || (rel.components().count() == 2 && matches!(root, "desktop" | "userdata"))) {
        return Err("desktop-state");
    }
    if rel == Path::new("userdata/remote-hosts.json") || rel == Path::new("desktop/remote-hosts.json") {
        return Err("identity");
    }
    if rel == Path::new("pgdata/postmaster.pid") {
        return Err("postmaster");
    }
    if rel.starts_with(WORKSPACE) {
        return Ok(());
    }
    if TREES.contains(&root) || FILES.iter().any(|s| rel == Path::new(s)) || [database::STATE, database::LEDGER].iter().any(|s| rel == Path::new(s)) {
        return Ok(());
    }
    match root {
        "projects" if rel.components().count() == 2 && name.ends_with(".md") => Ok(()),
        "secrets" if rel.components().count() == 2 && crate::keys::api_file(name) => Ok(()),
        "pgdata" if memory => Ok(()),
        "pgdata" => Err("memory"),
        "state" | "usage" if name.ends_with("-wal") || name.ends_with("-shm") => Err("sqlite-sidecars"),
        "connector-accounts-by-conversation.json" | "connector-accounts-in-use.json" => Err("sign-ins"),
        "quota-resume.json" | "gateway-session-routes.json" => Err("in-flight"),
        "projects" | "state" | "usage" | "desktop" | "userdata" if rel.components().count() == 1 => Err("container"),
        // brand-keep-next-line: Mixdog's own user-data marker, in the Mixdog folder the import reads.
        "sessions-rewrite" | ".mixdog-user-data.json" | mixdog_core_config::config::secret_changes::MARKER_FILE => Err("bookkeeping"),
        "first-start.json" | "last-exit.json" | "watchdog-exit.json" => Err("lifecycle"),
        "index" | "cache" | "runtime" | "runtimes" | "helpers" | "update-check-cache.json" | "channels" => Err("derived"),
        "remote" | "remote-hosts.json" | "installation-id" | "installation_id" => Err("identity"),
        "migration" | "quarantine" | "user-data-backups" | "backups" => Err("bookkeeping"),
        "worktrees" | "worktrees-v1" | "worktrees.json" => Err("worktrees"),
        "logs" | "diagnostics" | "daemon-crash" => Err("logs"),
        "acp" | "acp-agents" | "mcp" | "oauth" | "provider-accounts" | "provider-accounts.json" | "secrets" => Err("sign-ins"),
        "prompt-attachments" | "session-meta.json" | "session-summaries.json" => Err("legacy"),
        "tmp" | "temp" => Err("temporary"),
        _ if root.contains("oauth") => Err("sign-ins"),
        _ if root.starts_with("daemon") || root.starts_with("process-lifecycle") || root.ends_with(".log") => Err("lifecycle"),
        _ => Err("other"),
    }
}

pub fn category(path: &Path) -> &str {
    path.iter().next().and_then(|s| s.to_str()).unwrap_or_default()
}
pub fn digest(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}
fn changed(path: &Path) -> anyhow::Error {
    refuse("source_changed", format!("{} changed since planning. Quit Mixdog and abandon the unpublished import before retrying.", path.display()))
}

impl Entry {
    pub fn relative(&self) -> &Path {
        self.path.strip_prefix("data").unwrap_or(&self.path)
    }
    pub fn is_file(&self) -> bool {
        !self.directory
    }
    fn check(&self, source: &Path) -> Result<()> {
        let path = source.join(&self.path);
        let m = fs::symlink_metadata(&path).map_err(|_| changed(&path))?;
        if m.len() != self.size
            || m.modified()? != self.modified
            || m.is_dir() != self.directory
            || m.is_symlink() != self.link.is_some()
            || (m.is_symlink() && fs::read_link(&path)? != *self.link.as_ref().unwrap())
        {
            return Err(changed(&path));
        }
        Ok(())
    }
    fn copy(&self, source: &Path, stage: &Path) -> Result<()> {
        self.check(source)?;
        let src = source.join(&self.path);
        let dst = stage.join(&self.path);
        let parent = dst.parent().unwrap();
        for ancestor in parent.strip_prefix(stage)?.ancestors() {
            checks::no_link(&stage.join(ancestor))?;
        }
        fs::create_dir_all(parent)?;
        if self.directory {
            checks::no_link(&dst)?;
            fs::create_dir_all(&dst)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = src.metadata()?.permissions().mode();
                fs::set_permissions(&dst, fs::Permissions::from_mode((mode & 0o777) | 0o700))?;
            }
        } else if let Some(target) = &self.link {
            if dst.is_symlink() {
                fs::remove_file(&dst)?;
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, &dst)?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::{self as win, FileTypeExt};
                if src.symlink_metadata()?.file_type().is_symlink_dir() {
                    win::symlink_dir(target, &dst)?;
                } else {
                    win::symlink_file(target, &dst)?;
                }
            }
            ensure!(fs::read_link(&dst)? == *target, "Link copy failed");
        } else {
            // Unfinished writes must never be swept up by a directory publish.
            let mut tmp = tempfile::NamedTempFile::new_in(stage.parent().unwrap())?;
            if [database::STATE, database::LEDGER].iter().any(|p| self.relative() == Path::new(p)) {
                database::backup(&src, tmp.path())?;
            } else {
                io::copy(&mut File::open(&src)?, &mut tmp)?;
                let out = tmp.as_file();
                out.set_modified(self.modified)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = if self.relative().starts_with("secrets") { 0o600 } else { src.metadata()?.permissions().mode() & 0o777 };
                    out.set_permissions(fs::Permissions::from_mode(mode))?;
                }
                self.check(source)?;
                let m = out.metadata()?;
                ensure!(m.len() == self.size && m.modified()? == self.modified, "Size or time verification failed: {}", src.display());
                if let Some(expected) = &self.sha256
                    && digest(tmp.path())? != *expected
                {
                    return Err(changed(&src));
                }
            }
            tmp.as_file().sync_all()?;
            tmp.persist(&dst)?;
        }
        self.check(source)?;
        crate::journal::sync_dir(parent)
    }
}

fn wal_snapshot(source: &Path) -> Result<BTreeMap<PathBuf, Option<(u64, SystemTime)>>> {
    let mut result = BTreeMap::new();
    for name in [database::STATE, database::LEDGER] {
        let rel = Path::new("data").join(format!("{name}-wal"));
        let path = source.join(&rel);
        checks::no_link(&path)?;
        let info = if path.try_exists()? {
            let meta = path.metadata()?;
            Some((meta.len(), meta.modified()?))
        } else {
            None
        };
        result.insert(rel, info);
    }
    Ok(result)
}

impl Plan {
    pub fn build(source: PathBuf, roots: &Roots, memory: String) -> Result<Self> {
        let mut files = Vec::new();
        let mut excluded = BTreeMap::new();
        for item in WalkDir::new(&source).min_depth(1).sort_by_file_name().follow_links(false) {
            let item = item?;
            let path = item.path().strip_prefix(&source)?;
            if path == Path::new("data") {
                continue;
            }
            if let Err(reason) = classify(path, memory.starts_with("compatible")) {
                if !item.file_type().is_dir() {
                    *excluded.entry(reason.to_owned()).or_default() += 1;
                }
                continue;
            }
            let meta = item.metadata()?;
            ensure!(meta.is_dir() || meta.is_file() || meta.is_symlink(), "Unsupported file: {}", path.display());
            let link = if meta.is_symlink() { Some(fs::read_link(item.path())?) } else { None };
            let sha256 = if meta.is_file() && meta.len() < HASH_LIMIT { Some(digest(item.path())?) } else { None };
            files.push(Entry { path: path.to_owned(), size: meta.len(), modified: meta.modified()?, sha256, link, directory: meta.is_dir() });
        }
        let plan = Self { wal: wal_snapshot(&source)?, source, home: roots.home.clone(), data: roots.data.clone(), memory, files, excluded };
        plan.validate(&plan.source, roots)?;
        Ok(plan)
    }
    pub fn validate(&self, source: &Path, roots: &Roots) -> Result<()> {
        if source != self.source || roots.home != self.home || roots.data != self.data {
            return Err(refuse("different_roots", "Resume with the same Mixdog and Coy folders."));
        }
        let mut leaves = BTreeSet::new();
        for entry in &self.files {
            let path = &entry.path;
            ensure!(
                path.components().all(|c| matches!(c, Component::Normal(_))) && classify(path, self.memory.starts_with("compatible")).is_ok(),
                "Invalid plan path"
            );
            if !entry.directory {
                leaves.insert(path);
            }
            let rel = entry.relative();
            let needs_inspection = match category(rel) {
                "blobs" | CONFIG | ".mcp.json" | "project-connectors.json" | "secrets" | "state" | "usage" => true,
                "sessions" => rel.components().count() <= 2 || rel.file_name().is_some_and(|s| s.to_string_lossy().starts_with("log.")),
                "schedules" | "webhooks" => rel.extension().is_none_or(|s| s == "json"),
                "bots" | "agents" => rel.components().count() <= 2 || rel.ends_with("agent.json"),
                "plugins" => rel == Path::new("plugins/registry.json") || rel == Path::new("plugins"),
                _ => false,
            };
            if entry.link.is_some() && needs_inspection {
                return Err(refuse("unsafe_path", format!("Cannot safely inspect or pause a linked store: {}", path.display())));
            }
        }
        for entry in &self.files {
            ensure!(!entry.path.ancestors().skip(1).any(|p| leaves.contains(&p.to_owned())), "Invalid plan ancestor");
        }
        Ok(())
    }
    pub fn unchanged(&self) -> Result<()> {
        if self.wal != wal_snapshot(&self.source)? {
            return Err(changed(&self.source));
        }
        for file in &self.files {
            file.check(&self.source)?;
        }
        Ok(())
    }
    /// A resumed stage is no longer private to this process. Never follow a substituted
    /// directory or open a linked database for a staged edit.
    pub fn verify_stage(&self, stage: &Path, journal: &Journal) -> Result<()> {
        for entry in &self.files {
            let rel = entry.relative();
            if rel.starts_with("sessions") && rel.iter().nth(1).and_then(|s| s.to_str()).is_some_and(|id| journal.omitted.contains_key(id)) {
                continue;
            }
            let path = stage.join(&entry.path);
            let m = fs::symlink_metadata(&path)?;
            ensure!(m.is_dir() == entry.directory && m.is_symlink() == entry.link.is_some(), "Staged file type changed: {}", rel.display());
            if let Some(target) = &entry.link {
                ensure!(fs::read_link(&path)? == *target, "Staged link changed: {}", rel.display());
            }
        }
        Ok(())
    }
    pub fn copy(&self, stage: &Path, journal: &mut Journal) -> Result<()> {
        for name in ["state", "usage", "projects", "secrets", "userdata", "userdata/workspace", "desktop"] {
            checks::no_link(&stage.join("data").join(name))?;
        }
        for entry in &self.files {
            if !journal.copied(&entry.path) {
                entry.copy(&self.source, stage).with_context(|| format!("Copying {}", entry.path.display()))?;
                journal.record_copy(&entry.path)?;
            }
        }
        Ok(())
    }
}
