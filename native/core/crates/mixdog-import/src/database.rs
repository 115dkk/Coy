//! SQLite can create -shm even for SQLITE_OPEN_READONLY. Use immutable for a
//! checkpointed store; recover a leftover WAL only on a private scratch copy.
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use mixdog_store::schema::sql;
use rusqlite::{Connection, OpenFlags, backup::Backup};

use crate::{checks, refuse};

pub const STATE: &str = "state/core.sqlite";
pub const LEDGER: &str = "usage/ledger.sqlite";
pub const INDEX: &str = "index/store.sqlite";

fn read_only<T>(path: &Path, read: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    checks::no_link(path)?;
    ensure!(path.is_file(), "Missing {}", path.display());
    let sidecar = |suffix: &str| path.with_file_name(format!("{}{suffix}", path.file_name().unwrap().to_string_lossy()));
    let wal = sidecar("-wal");
    let rollback = sidecar("-journal");
    checks::no_link(&wal)?;
    checks::no_link(&rollback)?;
    ensure!(!rollback.try_exists()? || rollback.metadata()?.len() == 0, "Close the database cleanly before importing {}", path.display());
    let scratch;
    let file = if wal.try_exists()? && wal.metadata()?.len() != 0 {
        scratch = tempfile::tempdir()?;
        let copy = scratch.path().join("snapshot");
        fs::copy(path, &copy)?;
        fs::copy(wal, scratch.path().join("snapshot-wal"))?;
        // A read-only connection can rebuild the WAL index here, never at the source.
        copy
    } else {
        let mut url = url::Url::from_file_path(fs::canonicalize(path)?).map_err(|_| anyhow::anyhow!("Invalid database path"))?;
        url.set_query(Some("immutable=1"));
        url.to_string().into()
    };
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
    db.pragma_update(None, "trusted_schema", false)?;
    read(&db)
}

pub fn validate(root: &Path, name: &str, empty: bool) -> Result<()> {
    let path = root.join(name);
    checks::no_link(path.parent().unwrap())?;
    read_only(&path, |db| {
        let app: i32 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let known = match name {
            STATE => app == sql::STATE_APPLICATION_ID && matches!(version, 1 | sql::STATE_USER_VERSION),
            LEDGER => {
                app == sql::LEDGER_APPLICATION_ID
                    && mixdog_ledger::schema::classify(db).is_ok_and(|state| !matches!(state, mixdog_ledger::schema::LedgerState::Empty))
            }
            INDEX => app == sql::INDEX_APPLICATION_ID && version == sql::INDEX_USER_VERSION,
            _ => unreachable!(),
        };
        if !empty && ((name == STATE && version > sql::STATE_USER_VERSION) || (name == LEDGER && version > sql::LEDGER_V5_USER_VERSION)) {
            anyhow::bail!("Mixdog is newer than this Coy (user_version {version})");
        }
        ensure!(known, "unknown application_id {app} or user_version {version}");
        if name == STATE {
            db.prepare("SELECT key,value FROM meta LIMIT 0")?;
        }
        if empty {
            require_empty(db, name)?;
        }
        Ok(())
    })
    .map_err(|e| {
        if empty {
            refuse("coy_not_empty", format!("Use an empty Coy folder: {name}: {e:#}"))
        } else {
            refuse(
                if name == STATE { "state_version" } else { "ledger_version" },
                format!("Cannot read {name}: {e:#}. Update Coy for a newer Mixdog or check the Mixdog installation."),
            )
        }
    })
}

fn require_empty(db: &Connection, name: &str) -> Result<()> {
    let mut tables = db.prepare("SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'")?;
    for table in tables.query_map([], |r| r.get::<_, String>(0))? {
        let table = table?;
        let filter = match (name, table.as_str()) {
            (INDEX, "sessions") => "",
            (INDEX, _) => continue, // derived tables, including the FTS structures
            (STATE, "meta") => "WHERE key NOT IN ('migration:legacyRoutines','migration:legacyDeliveries','import:projects.json')",
            (LEDGER, "usage_session_days_state") => "WHERE complete != 1 OR next != 0",
            (LEDGER, "usage_membership_revision") => "WHERE rev != 0",
            (LEDGER, "metadata") => "WHERE key NOT LIKE 'migration:%' AND key NOT IN ('importReceipt','importedThrough','lastUsageRepair')",
            _ => "",
        };
        let query = format!("SELECT EXISTS(SELECT 1 FROM \"{}\" {filter})", table.replace('"', "\"\""));
        ensure!(!db.query_row(&query, [], |r| r.get::<_, bool>(0))?, "{table} contains data");
    }
    Ok(())
}

pub fn backup(path: &Path, to: &Path) -> Result<()> {
    read_only(path, |source| {
        let mut target = Connection::open(to)?;
        Backup::new(source, &mut target)?.run_to_completion(256, Duration::from_millis(10), None)?;
        target.execute_batch("PRAGMA journal_mode=DELETE;")?;
        Ok(())
    })
    .with_context(|| format!("Backing up {}", path.display()))
}
