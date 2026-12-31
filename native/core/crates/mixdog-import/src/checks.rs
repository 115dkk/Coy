use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use mixdog_daemon_lifecycle::{
    discovery, ownership,
    verdict::{OsProcessTable, ProcessTable},
};
use serde_json::Value;

use crate::{Roots, database, read_json, refuse};

pub fn no_link(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_symlink() => Err(refuse("unsafe_path", format!("Use a real file or folder, not a link: {}", path.display()))),
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn resolved(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    if !absolute.try_exists()? && absolute.components().any(|c| c == std::path::Component::ParentDir) {
        return Err(refuse("unsafe_path", "Use an absolute path without unresolved parent components."));
    }
    for parent in absolute.ancestors() {
        if parent.try_exists()? {
            return Ok(fs::canonicalize(parent)?.join(absolute.strip_prefix(parent)?));
        }
        no_link(parent)?;
    }
    anyhow::bail!("Cannot resolve {}", path.display())
}

pub fn disjoint(source: &Path, roots: &Roots) -> Result<()> {
    let source = resolved(source)?;
    let data = resolved(&roots.data)?;
    let home = resolved(&roots.home)?;
    if data.starts_with(&source) || source.starts_with(&data) || home.starts_with(&source) || source.starts_with(&home) {
        return Err(refuse("overlap", "Select separate Mixdog and Coy folders; neither may contain the other."));
    }
    Ok(())
}

pub fn quiet(source: &Path, record: &Path) -> Result<ownership::ReadOnlyLock> {
    if record.try_exists()? {
        let live = (|| -> Result<bool> {
            let doc = read_json(record)?;
            let pid = u32::try_from(doc["pid"].as_u64().context("missing pid")?)?;
            let time = &doc["core"]["processStartTime"];
            let start = time.as_str().map(str::to_owned).or_else(|| time.as_u64().map(|n| n.to_string())).context("missing process start time")?;
            ensure!(start.parse::<u64>().is_ok(), "bad process start time");
            // Without the port, only the process and its start time tell whether it still runs.
            let port = doc["core"]["control"]["port"].as_u64().and_then(|port| u16::try_from(port).ok()).unwrap_or(0);
            Ok(discovery::running_core(pid, &start, port)?.is_some())
        })()
        .map_err(|e| refuse("discovery", format!("Start and quit Mixdog to refresh its discovery record: {e}")))?;
        if live {
            return Err(refuse("daemon_running", "Quit Mixdog, including its daemon, before importing."));
        }
    }
    let data = source.join("data");
    no_link(&data)?;
    no_link(&data.join(ownership::LOCK_FILE))?;
    let lock = ownership::lock_existing_read_only(&data)
        .map_err(|e| refuse("source_locked", format!("Quit Mixdog and check that --from names its home with an existing readable lock: {e}")))?;
    let pg = data.join("pgdata");
    no_link(&pg)?;
    let pid = pg.join("postmaster.pid");
    no_link(&pid)?;
    if pid.try_exists()? {
        let text = fs::read_to_string(&pid).unwrap_or_default();
        // A complete pid file lets the cluster distinguish a reused pid. For a partial
        // one we need positive evidence that the process itself is gone.
        let gone = if text.lines().nth(2).is_some() {
            mixdog_services::memory::pg::cluster::postmaster_gone(&text, &pg).unwrap_or(false)
        } else {
            text.lines().next().and_then(|s| s.trim().parse::<u32>().ok()).is_some_and(|p| p > 0 && matches!(OsProcessTable.query(p.into()), Ok(None)))
        };
        if !gone {
            return Err(refuse("postmaster_running", "Wait for Mixdog's memory server to exit, or start and quit Mixdog cleanly."));
        }
    }
    let rewrite = data.join("sessions-rewrite");
    no_link(&rewrite)?;
    if rewrite.try_exists()? && fs::read_dir(rewrite)?.next().is_some() {
        return Err(refuse("rewrite_pending", "Start and quit Mixdog once to finish its session rewrite."));
    }
    Ok(lock)
}

pub fn versions(source: &Path) -> Result<String> {
    let data = source.join("data");
    no_link(&data.join("migration"))?;
    no_link(&data.join(mixdog_store::schema::migration::COMPLETE_PATH))?;
    if !data.join(mixdog_store::schema::migration::COMPLETE_PATH).is_file() {
        return Err(refuse("migration_incomplete", "Start Mixdog and let its upgrade finish, then quit it."));
    }
    for name in [database::STATE, database::LEDGER] {
        database::validate(&data, name, false)?;
    }
    let manifest: Value = serde_json::from_str(include_str!("../../../../../src/runtime/memory/data/runtime-manifest.json"))?;
    let major = manifest["pg"]["major"].as_u64().context("Missing Postgres pin")?.to_string();
    let path = data.join("pgdata/PG_VERSION");
    no_link(&path)?;
    if !path.try_exists()? {
        return Ok("omitted: no PG_VERSION".into());
    }
    let version = fs::read_to_string(path)?;
    if version.trim() == major {
        Ok(format!("compatible: PostgreSQL {major}"))
    } else {
        Ok(format!("omitted: PostgreSQL {} differs from Coy {major}", version.trim()))
    }
}

fn used(path: &Path) -> anyhow::Error {
    refuse("coy_not_empty", format!("{} already exists. Use a new Coy folder; histories cannot be merged.", path.display()))
}

pub fn empty(roots: &Roots) -> Result<()> {
    let projects = roots.home.join("projects.json");
    no_link(&projects)?;
    if projects.try_exists()? {
        return Err(used(&projects));
    }
    for entry in fs::read_dir(&roots.data)? {
        let entry = entry?;
        let path = entry.path();
        no_link(&path)?;
        let name = entry.file_name();
        let db = match name.to_str().unwrap_or_default() {
            // The import publishes a completion record into a folder without one (stage::completion): a migration of Coy's own
            // that never finished would sit under it.
            "migration" if !roots.data.join(mixdog_store::schema::migration::COMPLETE_PATH).try_exists()? && fs::read_dir(&path)?.next().is_some() => {
                return Err(refuse("coy_migration_unfinished", "Coy's own upgrade of this folder did not finish. Start and quit Coy once, then import."));
            }
            // ADR 0016: taking the destination lock can itself leave this folder's first-start note.
            "first-start.json" if entry.file_type()?.is_file() && ownership::is_new_installation(&roots.data) => continue,
            ownership::LOCK_FILE
            | "daemon-owner.json"
            | "daemon-owner.json.claim.lock"
            | "daemon.log"
            | "memory-runtime-proxy.log"
            | "diagnostics"
            | "last-exit.json"
            | "watchdog-exit.json"
            | "daemon-crash"
            | "migration"
            | "installation_id"
            | "installation-id"
            | ".coy-user-data.json"
            | "import"
            | "process-lifecycle.jsonl"
            | "process-lifecycle.jsonl.1"
            | "process-lifecycle.active"
            | "process-lifecycle.active.json"
            | "process-lifecycle.lock" => continue,
            "index" => database::INDEX,
            "state" => database::STATE,
            "usage" => database::LEDGER,
            _ if path.is_dir() && fs::read_dir(&path)?.next().is_none() => continue,
            _ => return Err(used(&path)),
        };
        let file = roots.data.join(db);
        for child in fs::read_dir(&path)? {
            let child = child?;
            let base = file.file_name().unwrap().to_string_lossy();
            if !child.file_type()?.is_file()
                || ![base.to_string(), format!("{base}-shm"), format!("{base}-wal")].iter().any(|s| s.as_str() == child.file_name())
            {
                return Err(used(&child.path()));
            }
        }
        if file.try_exists()? {
            database::validate(&roots.data, db, true)?;
        } else if fs::read_dir(&path)?.next().is_some() {
            return Err(used(&path));
        }
    }
    Ok(())
}
