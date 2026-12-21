//! A synced intent precedes each rename. If the process dies between rename
//! and receipt, exactly one of the two names still exists.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{KeyResult, Report, Roots, checks, keys, refuse};

pub fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    #[cfg(windows)]
    let _ = dir;
    Ok(())
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let dir = path.parent().unwrap();
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    sync_dir(dir)
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Event {
    Copied { path: PathBuf },
    Rehomed { id: String, segment: u32, sha256: String },
    Omitted { id: String, reason: String },
    Key { account: String, result: KeyResult },
    Prepared { report: Box<Report>, moves: Vec<Move> },
    Moving { index: usize },
    Moved { index: usize },
}
#[derive(Serialize, Deserialize, Clone)]
struct Move {
    path: PathBuf,
    aside: bool,
}
impl Move {
    fn paths(&self, work: &Path, roots: &Roots) -> Result<(PathBuf, PathBuf)> {
        let path = &self.path;
        ensure!(path.components().all(|c| matches!(c, Component::Normal(_))), "Invalid move");
        if path == Path::new("projects.json") {
            ensure!(!self.aside, "Invalid move");
            return Ok((home_staged(roots), roots.home.join(path)));
        }
        let name = path.strip_prefix("data")?;
        ensure!(name.components().count() == 1 && name != Path::new("import"), "Invalid publish path");
        let destination = roots.data.join(name);
        Ok(if self.aside { (destination, work.join("previous").join(path)) } else { (work.join("stage").join(path), destination) })
    }
}

/// Where the publish takes `projects.json` from: a copy beside its destination in Coy's home, made and synced before the moves
/// are journaled. The home and the data folder can be on different volumes (`COY_HOME`, `COY_DATA_DIR`), and a rename cannot
/// cross volumes, so the staged file under the data folder is never the one renamed into the home: that last move would fail
/// after the data folder's moves, on every resume, with abandoning already refused.
fn home_staged(roots: &Roots) -> PathBuf {
    roots.home.join(".projects.json.importing")
}

#[derive(Default)]
pub struct Journal {
    work: PathBuf,
    copied: BTreeSet<PathBuf>,
    pub rehomed: BTreeMap<String, (u32, String)>,
    pub omitted: BTreeMap<String, String>,
    report: Option<Report>,
    moves: Vec<Move>,
    next: usize,
    moving: bool,
    trim_to: Option<u64>,
}
#[cfg(test)]
thread_local! {pub static STOP:std::cell::Cell<usize>=const { std::cell::Cell::new(0) };}

impl Journal {
    pub fn load(work: &Path) -> Result<Self> {
        let mut journal = Self { work: work.to_owned(), ..Self::default() };
        let path = work.join("journal.jsonl");
        if path.try_exists()? {
            let bytes = fs::read(&path)?;
            let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |n| n + 1);
            for line in bytes[..end].split_inclusive(|b| *b == b'\n') {
                journal.apply(serde_json::from_slice(line)?)?;
            }
            // A partial final record was never acknowledged.
            if end < bytes.len() {
                journal.trim_to = Some(end as u64);
            }
        }
        Ok(journal)
    }
    fn apply(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Copied { path } => {
                self.copied.insert(path);
            }
            Event::Rehomed { id, segment, sha256 } => {
                self.rehomed.insert(id, (segment, sha256));
            }
            Event::Omitted { id, reason } => {
                self.omitted.insert(id, reason);
            }
            Event::Prepared { report, moves } => {
                self.report = Some(*report);
                self.moves = moves;
            }
            Event::Key { account, result } => {
                let report = self.report.as_mut().ok_or_else(|| anyhow::anyhow!("Key receipt before preparation"))?;
                ensure!(self.next == self.moves.len() && report.keychain_accounts.contains(&account), "Invalid key receipt");
                report.keychain_results.insert(account, result);
            }
            Event::Moving { index } => {
                ensure!(index == self.next && index < self.moves.len(), "Invalid move intent");
                self.moving = true;
            }
            Event::Moved { index } => {
                ensure!(self.moving && index == self.next, "Invalid move receipt");
                self.next += 1;
                self.moving = false;
            }
        }
        Ok(())
    }
    fn append(&mut self, event: Event) -> Result<()> {
        let mut bytes = serde_json::to_vec(&event)?;
        bytes.push(b'\n');
        let path = self.work.join("journal.jsonl");
        // A torn final record is cut through a handle of its own: an append handle on Windows lacks the write-data access
        // that changing a file's length takes ("Access is denied"), so a resume after a crash mid-append would fail there.
        if let Some(len) = self.trim_to.take() {
            let torn = OpenOptions::new().write(true).open(&path)?;
            torn.set_len(len)?;
            torn.sync_all()?;
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        if self.empty() {
            sync_dir(&self.work)?;
        }
        self.apply(event)?;
        #[cfg(test)]
        if STOP.with(|n| n.replace(n.get().saturating_sub(1)) == 1) {
            return Err(refuse("interrupted", "test interruption"));
        }
        Ok(())
    }
    pub fn empty(&self) -> bool {
        self.copied.is_empty() && self.report.is_none()
    }
    pub fn copied(&self, path: &Path) -> bool {
        self.copied.contains(path)
    }
    pub fn record_copy(&mut self, path: &Path) -> Result<()> {
        self.append(Event::Copied { path: path.to_owned() })
    }
    pub fn rehome(&mut self, id: String, segment: u32, sha256: String) -> Result<()> {
        self.append(Event::Rehomed { id, segment, sha256 })
    }
    pub fn omit(&mut self, id: String, reason: String) -> Result<()> {
        self.append(Event::Omitted { id, reason })
    }
    pub fn started(&self, roots: &Roots) -> Result<bool> {
        if self.next != 0 {
            return Ok(true);
        }
        if !self.moving {
            return Ok(false);
        }
        let (src, _) = self.moves[0].paths(&self.work, roots)?;
        Ok(!src.try_exists()? && !src.is_symlink())
    }
    pub fn publishing(&self) -> bool {
        self.report.is_some()
    }
    pub fn ready(&mut self, report: Report, roots: &Roots) -> Result<()> {
        let stage = self.work.join("stage");
        let mut moves = Vec::new();
        for name in ["index", "state", "usage"] {
            if roots.data.join(name).try_exists()? {
                moves.push(Move { path: Path::new("data").join(name), aside: true });
            }
        }
        let mut entries = fs::read_dir(stage.join("data"))?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = Path::new("data").join(entry.file_name());
            let destination = roots.data.join(entry.file_name());
            if destination.try_exists()? && !moves.iter().any(|m| m.path == path) {
                ensure!(destination.is_dir() && fs::read_dir(&destination)?.next().is_none(), "Destination is no longer empty");
                moves.push(Move { path: path.clone(), aside: true });
            }
            moves.push(Move { path, aside: false });
        }
        if stage.join("projects.json").try_exists()? {
            // Copied again when an interrupted import prepares again: nothing has moved before `Prepared` is journaled.
            let staged = home_staged(roots);
            fs::create_dir_all(&roots.home)?;
            checks::no_link(&staged)?;
            fs::copy(stage.join("projects.json"), &staged)?;
            OpenOptions::new().write(true).open(&staged)?.sync_all()?;
            sync_dir(&roots.home)?;
            moves.push(Move { path: "projects.json".into(), aside: false });
        }
        self.append(Event::Prepared { report: Box::new(report), moves })
    }
    pub fn publish(&mut self, roots: &Roots, copy_key: &mut dyn FnMut(&str) -> KeyResult) -> Result<Report> {
        let previous = self.work.join("previous");
        checks::no_link(&previous)?;
        while self.next < self.moves.len() {
            let (src, dst) = self.moves[self.next].paths(&self.work, roots)?;
            let parent = dst.parent().unwrap();
            fs::create_dir_all(parent)?;
            if !self.moving {
                ensure!(src.try_exists()? || src.is_symlink(), "Missing staged path: {}", src.display());
                ensure!(!dst.try_exists()? && !dst.is_symlink(), "Destination occupied: {}", dst.display());
                self.append(Event::Moving { index: self.next })?;
            }
            if src.try_exists()? || src.is_symlink() {
                ensure!(!dst.try_exists()? && !dst.is_symlink(), "Destination occupied: {}", dst.display());
                fs::rename(&src, &dst)?;
            }
            ensure!(dst.try_exists()? || dst.is_symlink(), "Missing published path: {}", dst.display());
            sync_dir(parent)?;
            sync_dir(src.parent().unwrap())?;
            self.append(Event::Moved { index: self.next })?;
        }
        if previous.try_exists()? {
            fs::remove_dir_all(previous)?;
        }
        // The home received its own copy (`home_staged`); the staged original under the data folder is left over.
        if let Err(error) = fs::remove_file(self.work.join("stage").join("projects.json"))
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
        // Prepared is the intent. A stop after insertion but before the receipt
        // is safe: a retry finds an equal destination and does not write again.
        let report = self.report.as_ref().unwrap();
        let pending: Vec<_> = report.keychain_accounts.iter().filter(|a| !report.keychain_results.contains_key(*a)).cloned().collect();
        for account in pending {
            ensure!(keys::api_account(&account), "Invalid API key account");
            let mut result = copy_key(&account);
            if result == KeyResult::Reenter && keys::has_file(&roots.data, &account) {
                result = KeyResult::FileCopied;
            }
            self.append(Event::Key { account, result })?;
        }
        let report = self.report.take().unwrap();
        write_json(&self.work.join("done.json"), &report)?;
        Ok(report)
    }
}

pub fn abandon(work: &Path, roots: &Roots) -> Result<Report> {
    let journal = Journal::load(work)?;
    if journal.started(roots)? {
        return Err(refuse("publish_started", "Files have already moved. Run `coyd import-mixdog` to resume."));
    }
    if !work.join("plan.json").try_exists()? {
        return Err(refuse("no_import", "No unfinished import to abandon."));
    }
    let staged = home_staged(roots);
    checks::no_link(&staged)?;
    if staged.try_exists()? {
        fs::remove_file(&staged)?;
        sync_dir(&roots.home)?;
    }
    fs::remove_dir_all(work)?;
    sync_dir(work.parent().unwrap())?;
    Ok(Report::default())
}
