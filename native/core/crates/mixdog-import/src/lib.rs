//! Offline, one-way import. Nothing in this crate opens a Mixdog store for writing.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "synchronous offline command on a dedicated durability lane; requires direct file handles for sync and read-only opens"
)]

mod checks;
mod database;
mod journal;
mod keys;
mod plan;
mod sessions;
mod stage;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use mixdog_daemon_lifecycle::ownership;
use mixdog_rt::{DurabilityIo, InLane};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use journal::Journal;
use plan::Plan;

const SOURCE_HOME_FOLDER: &str = ".mixdog"; // brand-keep: Mixdog's home, read only by the import
const SOURCE_SERVICE: &str = "mixdog"; // Mixdog's keychain service and discovery directory stem.
const CONFIG: &str = "mixdog-config.json";
const WORK: &str = "import/mixdog";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Check,
    Import,
    Abandon,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PathRewrite {
    pub file: String,
    pub old_path: String,
    pub new_path: String,
}

#[derive(Debug, Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub copied: BTreeMap<String, usize>,
    pub excluded: BTreeMap<String, usize>,
    pub omitted_sessions: BTreeMap<String, String>,
    pub paused: BTreeSet<String>,
    #[serde(default)]
    pub unlisted_entries: BTreeSet<String>,
    #[serde(default)]
    pub path_rewrites: Vec<PathRewrite>,
    pub unknown_config_keys: BTreeSet<String>,
    pub memory: String,
    pub account_references: BTreeSet<String>,
    pub keychain_accounts: BTreeSet<String>,
    #[serde(default)]
    pub keychain_results: BTreeMap<String, KeyResult>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum KeyResult {
    Copied,
    Equal,
    Conflict,
    FileCopied,
    Reenter,
}

#[derive(Debug, Serialize)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
}
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Refusal {}
fn refuse(code: &'static str, message: impl Into<String>) -> anyhow::Error {
    Refusal { code, message: message.into() }.into()
}

#[derive(Clone)]
struct Roots {
    home: PathBuf,
    data: PathBuf,
    discovery: PathBuf,
}
impl Roots {
    fn process() -> Result<Self> {
        let user = std::env::home_dir();
        let home = std::env::var_os("COY_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| user.map(|h| h.join(mixdog_brand::DATA_FOLDER)))
            .context("Set COY_HOME to the Coy home folder")?;
        let data = mixdog_store::paths::Paths::from_process(Path::new("")).context("Set COY_DATA_DIR to the Coy data folder")?.data_dir;
        #[cfg(unix)]
        // SAFETY: getuid has no preconditions.
        let name = format!("{SOURCE_SERVICE}-{}", unsafe { libc::getuid() });
        #[cfg(windows)]
        let name = SOURCE_SERVICE;
        Ok(Self { home: std::path::absolute(home)?, data: std::path::absolute(data)?, discovery: std::env::temp_dir().join(name).join("daemon.json") })
    }
}

/// The callback receives only progress, never config values or credentials.
pub fn run(
    lane: &InLane<DurabilityIo>,
    runtime: &tokio::runtime::Handle,
    from: Option<PathBuf>,
    mode: Mode,
    mut progress: impl FnMut(&str),
) -> Result<Report, Refusal> {
    Roots::process()
        .and_then(|roots| execute(lane, &roots, from, mode, &mut progress, &mut |account| runtime.block_on(keys::copy(&keys::System(lane), account))))
        .map_err(|error| {
            let code = error.downcast_ref::<Refusal>().map_or("import_failed", |e| e.code);
            Refusal { code, message: format!("{error:#}") }
        })
}

fn execute(
    lane: &InLane<DurabilityIo>,
    roots: &Roots,
    from: Option<PathBuf>,
    mode: Mode,
    progress: &mut dyn FnMut(&str),
    copy_key: &mut dyn FnMut(&str) -> KeyResult,
) -> Result<Report> {
    let work = roots.data.join(WORK);
    // Check aliases before even creating Coy's lock. A resume uses the source recorded in its plan.
    let default = std::env::home_dir().map(|h| h.join(SOURCE_HOME_FOLDER));
    if let Some(path) = from.as_ref().or(default.as_ref()) {
        checks::disjoint(path, roots)?;
    }
    let owner =
        std::sync::Arc::new(ownership::acquire(&roots.data).map_err(|e| refuse("coy_locked", format!("Quit Coy and check its data folder permissions: {e}")))?);
    for path in [
        roots.data.join("import"),
        work.clone(),
        work.join("stage"),
        work.join("stage/data"),
        work.join("previous"),
        work.join("previous/data"),
        work.join("journal.jsonl"),
        work.join("plan.json"),
        work.join("done.json"),
    ] {
        checks::no_link(&path)?;
    }
    let file = work.join("plan.json");
    if work.join("done.json").try_exists()? {
        return Err(refuse("already_imported", "This Coy folder already has a completed import."));
    }
    if mode == Mode::Abandon {
        return journal::abandon(&work, roots);
    }
    let existing: Option<Plan> = if file.try_exists()? { Some(serde_json::from_slice(&fs::read(&file)?)?) } else { None };
    let source = from.or_else(|| existing.as_ref().map(|p| p.source.clone())).or(default).context("Specify the Mixdog home with --from")?;
    checks::disjoint(&source, roots)?;
    let source = fs::canonicalize(source).map_err(|e| refuse("source_missing", format!("Specify an installed Mixdog home with --from: {e}")))?;
    if let Some(plan) = &existing {
        plan.validate(&source, roots)?;
    }
    progress("Checking both folders. Mixdog cannot start until this command exits.");
    let _lock = checks::quiet(&source, &roots.discovery)?;
    let memory = checks::versions(&source)?;
    let mut journal = Journal::load(&work)?;
    if !journal.started(roots)? {
        checks::empty(roots)?;
        if let Some(plan) = &existing {
            plan.unchanged()?;
        }
    }
    if mode == Mode::Check {
        let mut report = Report { memory, unlisted_entries: plan::unlisted(&source)?, ..Report::default() };
        stage::configuration(&source, roots, None, &mut report)?;
        return Ok(report);
    }
    let plan = match existing {
        Some(plan) => plan,
        None => {
            ensure!(journal.empty(), "Orphan import journal; inspect the Coy data folder");
            ensure!(!work.join("stage").try_exists()?, "Unexpected stage without an import plan");
            progress("Planning files");
            let plan = Plan::build(source, roots, memory)?;
            fs::create_dir_all(&work)?;
            journal::sync_dir(&roots.data)?;
            journal::sync_dir(work.parent().unwrap())?;
            journal::write_json(&file, &plan)?;
            plan
        }
    };
    if !journal.publishing() {
        plan.unchanged()?;
        progress("Copying and verifying files");
        let stage = work.join("stage");
        fs::create_dir_all(&stage)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&stage, fs::Permissions::from_mode(0o700))?;
        }
        plan.copy(&stage, &mut journal)?;
        plan.verify_stage(&stage, &journal)?;
        progress("Reading staged logs and pausing automation");
        let report = stage::prepare(lane, &stage, &plan, roots, &mut journal, owner.clone())?;
        plan.unchanged()?;
        checks::empty(roots)?;
        journal.ready(report, roots)?;
    }
    progress("Publishing the staged stores");
    journal.publish(roots, copy_key)
}

fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path)?).with_context(|| format!("Check the JSON in {}", path.display()))
}
