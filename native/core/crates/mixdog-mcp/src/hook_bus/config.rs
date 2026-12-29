//! The merged hooks configuration for a working directory: every hooks file in scope (user
//! data, project, plugins) parsed once per file-stamp set, standard events merged, legacy rules
//! collected, and the parse problems recorded (Node `config-loader.mjs`).

use super::control::{Catalog, Controls, name};
use mixdog_protocol::hooks::*;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use mixdog_rt::InLane;
use mixdog_rt::MaintenanceIo;
use serde_json::Map;
use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;

use super::rules::normalize_rules;
use crate::connector_merges;
use crate::connector_merges::Merges;
use crate::hooks::Dialect;
use crate::hooks::HookConfigEntry;
use crate::hooks::HookEvents;
use crate::hooks::HookSources;
use crate::hooks::SourceType;
use crate::hooks::config_entries;
use crate::hooks::config_report;
use crate::hooks::merge_events;
use crate::hooks::parse_standard;
use crate::plugins::RegisteredPlugin;
use crate::plugins::parse_registered_plugins;
use crate::plugins::read_registry;

#[derive(Default)]
pub struct HookConfig {
    /// The file stamps this was parsed from; empty when it must not be reused.
    pub key: String,
    project_file: bool,
    pub standard: bool,
    pub disabled: bool,
    pub events: HookEvents,
    pub(super) legacy_rules: Vec<(Option<String>, Value)>,
    /// Those of the folder, while the files are read. They go behind the others.
    folder_rules: Vec<(Option<String>, Value)>,
    /// `(file, problem)` in words that quote nothing of the file, reported once when the configuration is (re)parsed: a
    /// status or a `hook:error` shown outside the hook bus never carries the file's text, a credential in it included.
    pub problems: Vec<(PathBuf, FileProblem)>,
    /// The unfiltered rule list for the legacy setup tool. Its indices must still address the original file.
    pub fallback_rules: Vec<Value>,
    /// Why every connector tool call is denied: a hooks file reached through a link is in scope while the connector merge
    /// record does not read, so a rule of it naming a merged-away server cannot be judged.
    pub connectors_denied: Option<String>,
}

/// What became of a hooks file in scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileProblem {
    /// Nothing of the file was read.
    Unread(String),
    /// The file was read and part of it left out.
    Partial(String),
}

impl HookConfig {
    fn unread(&mut self, path: &Path, unreadable: Unreadable) {
        let shown = unreadable.message();
        self.problems.push((path.to_path_buf(), FileProblem::Unread(shown)));
    }

    fn partial(&mut self, path: &Path, shown: String) {
        self.problems.push((path.to_path_buf(), FileProblem::Partial(shown)));
    }

    /// The `hook:error` payload of each problem, in the problem's own words.
    pub fn problem_errors(&self) -> Vec<Value> {
        self.problems
            .iter()
            .map(|(file, problem)| {
                let (FileProblem::Unread(shown) | FileProblem::Partial(shown)) = problem;
                serde_json::json!({ "error": format!("failed to parse hooks file {}: {shown}", file.display()) })
            })
            .collect()
    }
}

pub struct Loaded {
    pub config: Arc<HookConfig>,
    /// The working directory exists (otherwise commands run in the process directory).
    pub project_exists: bool,
    /// Parsed now rather than served from the previous load.
    pub fresh: bool,
    pub project_read: bool,
}

/// Files modified within this window of `SystemTime::now()` (or with a missing/future mtime)
/// include a SHA-256 content digest in their stamp so rapid or coarse-mtime same-length edits
/// cannot collide with a cached `(len, mtime)` pair.
const RACY_WINDOW: Duration = Duration::from_secs(2);

fn is_racy(modified: Option<SystemTime>, now: SystemTime) -> bool {
    match modified.and_then(|mtime| now.duration_since(mtime).ok()) {
        Some(age) => age <= RACY_WINDOW,
        None => true,
    }
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn hex_digest(digest: &[u8; 32]) -> String {
    mixdog_js::hex_encode(digest)
}

/// A file's size and mtime (plus content digest inside the racy-clean window), `None` without a
/// file; `Err` when it cannot be stat'ed.
pub(crate) fn stamp(path: &Path) -> Result<Option<String>, ()> {
    match read_file_stamp_and_bytes(path).0 {
        FileStamp::Present { len, modified_nanos, digest: Some(digest) } => Ok(Some(format!("{len}:{modified_nanos}:{}", hex_digest(&digest)))),
        FileStamp::Present { len, modified_nanos, digest: None } => Ok(Some(format!("{len}:{modified_nanos}"))),
        FileStamp::Missing => Ok(None),
        FileStamp::Error => Err(()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FileStamp {
    Missing,
    Present { len: u64, modified_nanos: u128, digest: Option<[u8; 32]> },
    Error,
}

impl FileStamp {
    fn matches(self, other: Self) -> bool {
        !matches!(self, Self::Error) && self == other
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ContentStamp {
    Missing,
    Present([u8; 32]),
    Error,
}

fn read_content_stamp(path: &Path) -> (ContentStamp, Option<Vec<u8>>) {
    match mixdog_statefile::read_content(path) {
        Ok(Some(bytes)) => (ContentStamp::Present(sha256_bytes(&bytes)), Some(bytes)),
        Ok(None) => (ContentStamp::Missing, None),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => (ContentStamp::Missing, None),
        Err(_) => (ContentStamp::Error, None),
    }
}

#[allow(clippy::disallowed_methods, reason = "runs on the dedicated hooks I/O pool or maintenance lane")]
fn read_file_stamp_and_bytes(path: &Path) -> (FileStamp, Option<Vec<u8>>) {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let modified = meta.modified().ok();
            let modified_nanos = modified.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
            if is_racy(modified, SystemTime::now()) {
                match mixdog_statefile::read_content(path) {
                    Ok(Some(bytes)) => {
                        let digest = sha256_bytes(&bytes);
                        (FileStamp::Present { len: bytes.len() as u64, modified_nanos, digest: Some(digest) }, Some(bytes))
                    }
                    Ok(None) => (FileStamp::Missing, None),
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => (FileStamp::Missing, None),
                    Err(_) => (FileStamp::Error, None),
                }
            } else {
                (FileStamp::Present { len: meta.len(), modified_nanos, digest: None }, None)
            }
        }
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => (FileStamp::Missing, None),
        Err(_) => (FileStamp::Error, None),
    }
}

#[allow(clippy::disallowed_methods, reason = "runs on the dedicated hooks I/O pool or maintenance lane")]
fn file_present_or_error(path: &Path) -> bool {
    match std::fs::metadata(path) {
        Ok(_) => true,
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => false,
        Err(_) => true,
    }
}

#[allow(clippy::disallowed_methods, reason = "runs on the dedicated hooks I/O pool or maintenance lane")]
fn path_exists(path: &Path) -> bool {
    path.exists()
}

#[allow(clippy::disallowed_methods, reason = "runs on the dedicated hooks I/O pool")]
pub(crate) fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

#[allow(clippy::disallowed_methods, reason = "runs on the dedicated hooks I/O pool")]
pub(crate) fn link_below_fast(base: &Path, path: &Path) -> Option<PathBuf> {
    let mut at = base.to_path_buf();
    for part in path.strip_prefix(base).ok()?.components() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return Some(at),
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => return None,
            Err(_) => return Some(at),
        }
    }
    None
}

fn read_merges_fast(path: &Path) -> Merges {
    match mixdog_statefile::read_content(path) {
        Ok(None) => Merges::Groups(Vec::new()),
        Ok(Some(bytes)) => {
            if mixdog_statefile::holds_no_data(&bytes) {
                return Merges::Unreadable;
            }
            match mixdog_statefile::parse_json_text(&bytes) {
                Ok(document) => connector_merges::groups_of(&document).map_or(Merges::Unreadable, Merges::Groups),
                Err(_) => Merges::Unreadable,
            }
        }
        Err(error) if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => Merges::Groups(Vec::new()),
        Err(_) => Merges::Unreadable,
    }
}

/// Signals that the damaged state file at this path needs atomic `.bak` quarantine/recovery on the maintenance lane.
#[derive(Debug)]
pub(crate) struct NeedsRecovery(PathBuf);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Settings {
    NotYetCreated,
    Readable,
    Unreadable,
}

#[derive(Clone)]
struct CachedControls {
    stamps: [ContentStamp; 3],
    settings: Settings,
    controls: Arc<Controls>,
}

impl CachedControls {
    fn read(data_dir: &Path, previous: Option<&Self>, adopted: &Map<String, Value>) -> Self {
        // Coy writes the first. The others are the person's, by hand, for the projects they trust.
        let read = [mixdog_core_files::CONFIG_FILE, "config.json", "settings.json"].map(|name| read_content_stamp(&data_dir.join(name)));
        let stamps = [read[0].0, read[1].0, read[2].0];
        if let Some(cached) = previous
            && cached.stamps == stamps
        {
            return cached.clone();
        }
        let by_hand = [read[1].1.as_deref(), read[2].1.as_deref()];
        let parsed = read[0].1.as_deref().and_then(|bytes| mixdog_statefile::parse_json_text(bytes).ok());
        let (settings, controls) = if let Some(Value::Object(doc)) = parsed {
            (Settings::Readable, Arc::new(Controls::read(&doc, by_hand)))
        } else if let Some(cached) = previous.filter(|c| c.settings != Settings::NotYetCreated) {
            // Keep the whole choice, including a no that overrides a handwritten yes, until an object reads again.
            (Settings::Unreadable, Arc::clone(&cached.controls))
        } else if !adopted.is_empty() {
            (Settings::Unreadable, Arc::new(Controls::read(adopted, by_hand)))
        } else if stamps[0] == ContentStamp::Missing {
            (Settings::NotYetCreated, Arc::new(Controls::read(adopted, by_hand)))
        } else {
            // No readable settings yet: the broken file could hold a no for any handwritten yes.
            (Settings::Unreadable, Arc::new(Controls::default()))
        };
        Self { stamps, settings, controls }
    }
}

struct CachedRegistry {
    stamp: FileStamp,
    entries: Arc<Vec<RegisteredPlugin>>,
}

/// Content-hashed cache for the person's settings and the older `config.json` / `settings.json`, and racy-safe
/// metadata-fingerprinted cache for `plugins/registry.json` so unchanged files skip JSON parsing.
#[derive(Default)]
pub(crate) struct SourceCache {
    switches: Option<CachedControls>,
    registry: Option<CachedRegistry>,
}

impl SourceCache {
    pub(crate) fn clear_registry(&mut self) {
        self.registry = None;
    }

    fn controls(&mut self, data_dir: &Path) -> Arc<Controls> {
        let cached = CachedControls::read(data_dir, self.switches.as_ref(), &Map::new());
        Arc::clone(&self.switches.insert(cached).controls)
    }

    fn plugins(&mut self, data_dir: &Path) -> Result<Vec<RegisteredPlugin>, NeedsRecovery> {
        let reg_path = data_dir.join("plugins").join("registry.json");
        let (reg_stamp, prefetched_bytes) = read_file_stamp_and_bytes(&reg_path);
        if let Some(cached) = &self.registry
            && cached.stamp.matches(reg_stamp)
        {
            return Ok(cached.entries.iter().filter(|plugin| path_exists(&plugin.root)).cloned().collect());
        }
        if matches!(reg_stamp, FileStamp::Missing) {
            self.registry = Some(CachedRegistry { stamp: reg_stamp, entries: Arc::new(Vec::new()) });
            return Ok(Vec::new());
        }
        let bytes = match prefetched_bytes {
            Some(bytes) => bytes,
            None => match mixdog_statefile::read_content(&reg_path) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => {
                    self.registry = Some(CachedRegistry { stamp: FileStamp::Missing, entries: Arc::new(Vec::new()) });
                    return Ok(Vec::new());
                }
                Err(_) => {
                    self.registry = None;
                    return Ok(Vec::new());
                }
            },
        };
        if mixdog_statefile::holds_no_data(&bytes) {
            self.registry = None;
            return Err(NeedsRecovery(reg_path));
        }
        let Ok(parsed) = mixdog_statefile::parse_json_text(&bytes) else {
            self.registry = None;
            return Err(NeedsRecovery(reg_path));
        };
        let Some(list) = parsed.get("plugins").and_then(Value::as_array) else {
            self.registry = None;
            return Err(NeedsRecovery(reg_path));
        };
        let entries = Arc::new(parse_registered_plugins(list));
        if !matches!(reg_stamp, FileStamp::Error) {
            self.registry = Some(CachedRegistry { stamp: reg_stamp, entries: Arc::clone(&entries) });
        } else {
            self.registry = None;
        }
        Ok(entries.iter().filter(|plugin| path_exists(&plugin.root)).cloned().collect())
    }
}

pub(crate) enum FastLoad {
    Ready(Loaded),
    /// The damaged file a load must restore from its `.bak` first.
    NeedsRecovery(PathBuf),
}

fn cache_key(entries: &[HookConfigEntry]) -> (String, bool) {
    let mut cacheable = true;
    let parts: Vec<String> = entries
        .iter()
        .map(|e| {
            let stamp = stamp(&e.path).unwrap_or_else(|()| {
                cacheable = false;
                Some("error".to_owned())
            });
            format!(
                "{}|{}|{:?}|{:?}|{:?}|{:?}|{}|{:?}",
                e.path.display(),
                stamp.unwrap_or_default(),
                e.source_type,
                e.plugin_id,
                e.plugin_root,
                e.plugin_data,
                e.untrusted,
                e.dialect
            )
        })
        .collect();
    (parts.join("\n"), cacheable)
}

/// Why a hooks file gave no document.
pub enum Unreadable {
    /// Damaged (empty, NUL-filled or not JSON): reported once, holds no hooks.
    Damaged(Damage),
    /// A real I/O error: the load is not cached, so it is retried.
    Io(String),
}

impl Unreadable {
    fn message(self) -> String {
        match self {
            Self::Damaged(damage) => damage.shown,
            Self::Io(error) => format!("could not be read: {error}"),
        }
    }
}

/// A damaged hooks file, in words that quote none of its text.
pub struct Damage {
    pub shown: String,
}

fn parse_document_bytes(content: &[u8]) -> Result<Value, Damage> {
    if mixdog_statefile::holds_no_data(content) {
        Err(Damage { shown: "the file holds no data (empty or NUL-filled)".to_owned() })
    } else {
        mixdog_statefile::parse_json_text(content).map_err(|_| Damage {
            shown: mixdog_statefile::json_text_damage(content).map_or_else(|| "not valid JSON".to_owned(), |damage| format!("not valid JSON: {damage}")),
        })
    }
}

/// A hooks file's document (`readHookDocument`): `Ok(None)` when it is missing. A damaged rules
/// file (`restore`) goes through `readJsonStateSync` with `keepWithoutBackup`: a valid `.bak` is
/// restored and read, the damaged bytes kept aside as `<file>.corrupt-<ts>`; without one the
/// file stays in place. Hooks files the user or a plugin owns are never moved or locked.
pub fn read_document(lane: &InLane<MaintenanceIo>, path: &Path, restore: bool) -> Result<Option<Value>, Unreadable> {
    let content = match mixdog_statefile::read_content(path) {
        Ok(Some(content)) => content,
        Ok(None) => return Ok(None),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotADirectory) => return Ok(None),
        Err(e) => return Err(Unreadable::Io(e.to_string())),
    };
    let damage = match parse_document_bytes(&content) {
        Ok(value) => return Ok(Some(value)),
        Err(damage) => damage,
    };
    if restore {
        let opts = mixdog_statefile::Opts { keep_without_backup: true, ..mixdog_statefile::Opts::default() };
        match mixdog_statefile::read_json(lane, path, None, &opts) {
            Ok(Some(value)) => return Ok(Some(value)),
            Ok(None) => {}
            Err(e) => return Err(Unreadable::Io(e.to_string())),
        }
    }
    Err(Unreadable::Damaged(damage))
}

fn backup_path(path: &Path) -> PathBuf {
    let mut backup = path.as_os_str().to_owned();
    backup.push(".bak");
    PathBuf::from(backup)
}

fn read_document_fast(path: &Path, restore: bool) -> Result<Result<Option<Value>, Unreadable>, NeedsRecovery> {
    let content = match mixdog_statefile::read_content(path) {
        Ok(Some(content)) => content,
        Ok(None) => return Ok(Ok(None)),
        Err(e) if matches!(e.kind(), std::io::ErrorKind::NotADirectory) => return Ok(Ok(None)),
        Err(e) => return Ok(Err(Unreadable::Io(e.to_string()))),
    };
    let damage = match parse_document_bytes(&content) {
        Ok(value) => return Ok(Ok(Some(value))),
        Err(damage) => damage,
    };
    if restore && file_present_or_error(&backup_path(path)) {
        return Err(NeedsRecovery(path.to_path_buf()));
    }
    Ok(Err(Unreadable::Damaged(damage)))
}

/// The rules file reached through a link, read where it is: a damaged one is read from its last good copy `<file>.bak`,
/// which is not restored, so nothing there is renamed or written (`crate::permissions` reads a linked policy so).
fn read_in_place(lane: &InLane<MaintenanceIo>, path: &Path) -> Result<Option<Value>, Unreadable> {
    match read_document(lane, path, false) {
        Err(Unreadable::Damaged(problem)) => match read_document(lane, &backup_path(path), false) {
            Ok(Some(value)) => Ok(Some(value)),
            _ => Err(Unreadable::Damaged(problem)),
        },
        read => read,
    }
}

fn read_in_place_fast(path: &Path) -> Result<Option<Value>, Unreadable> {
    match read_document_fast(path, false).expect("restore=false never requires recovery") {
        Err(Unreadable::Damaged(problem)) => match read_document_fast(&backup_path(path), false).expect("restore=false never requires recovery") {
            Ok(Some(value)) => Ok(Some(value)),
            _ => Err(Unreadable::Damaged(problem)),
        },
        read => read,
    }
}

struct Selection<'a> {
    controls: &'a Controls,
    project: &'a str,
}

impl Selection<'_> {
    /// Filter as written. Even a connector rename for a linked file must not change the name of a switch.
    fn select(&self, entry: &HookConfigEntry, doc: &mut Value) {
        if self.controls.section["off"].as_object().is_none_or(|off| off.is_empty()) {
            return;
        }
        if let Some(events) = doc.get_mut("hooks").and_then(Value::as_object_mut) {
            for (event, groups) in events {
                for group in groups.as_array_mut().into_iter().flatten() {
                    let matcher = group.get("matcher").and_then(Value::as_str).map(str::to_owned);
                    if let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                        handlers.retain(|raw| self.controls.on(&name(entry, self.project, event, matcher.as_deref(), raw, false)));
                    }
                }
            }
        }
        if let Some(rules) = super::rules::rule_list_mut(doc) {
            rules.retain(|raw| self.controls.on(&name(entry, self.project, "PreToolUse", None, raw, true)));
        }
    }
}

fn fold_document(config: &mut HookConfig, entry: &HookConfigEntry, parsed: &Value) {
    // A plugin or an unanswered repository must not take the person's guards away.
    if let Some(off) = parsed.get("disableAllHooks").filter(|_| entry.source_type != SourceType::Plugin) {
        config.disabled = *off == Value::Bool(true);
    }
    let report = config_report(parsed);
    let rules = normalize_rules(parsed);
    if report.standard {
        if !report.invalid_events.is_empty() {
            config.partial(&entry.path, format!("{} malformed hook event(s) ignored", report.invalid_events.len()));
        }
        merge_events(&mut config.events, parse_standard(parsed, &entry.path, entry));
    } else if !report.invalid_events.is_empty() && rules.is_empty() {
        config.partial(&entry.path, format!("no usable hooks: {} malformed event(s) under \"hooks\"", report.invalid_events.len()));
    }
    // The first matching rule decides. A folder's allow must not precede the person's deny.
    let rules = rules.into_iter().map(|rule| (entry.plugin_id.clone(), rule));
    if entry.source_type == SourceType::Project { config.folder_rules.extend(rules) } else { config.legacy_rules.extend(rules) }
}

/// A Claude manifest holds event maps; only hook files have a `hooks` wrapper.
fn documents(entry: &HookConfigEntry, parsed: Value, mut visit: impl FnMut(Value)) {
    if entry.dialect == Dialect::Claude && entry.path.ends_with(".claude-plugin/plugin.json") {
        let hooks = &parsed["hooks"];
        for item in hooks.as_array().map_or(std::slice::from_ref(hooks), Vec::as_slice).iter().filter(|v| v.is_object()) {
            visit(serde_json::json!({"hooks":item}));
        }
    } else {
        visit(parsed);
    }
}

/// How a load reads its files: on the hooks I/O pool without writing anything, where a damaged rules file a `.bak` could
/// restore stops the load ([`NeedsRecovery`]), or on a maintenance lane, which restores it in place.
trait LoadReads {
    /// What stops a load before it ends.
    type Stop;
    fn linked(&self, data_dir: &Path, path: &Path) -> bool;
    fn merges(&self, path: &Path) -> Merges;
    /// The rules file: read where it is when it is reached through a link, else repaired.
    fn rules(&self, path: &Path, linked: bool) -> Result<Result<Option<Value>, Unreadable>, Self::Stop>;
    fn document(&self, path: &Path) -> Result<Option<Value>, Unreadable>;
}

struct PoolReads;

impl LoadReads for PoolReads {
    type Stop = NeedsRecovery;

    fn linked(&self, data_dir: &Path, path: &Path) -> bool {
        link_below_fast(data_dir, path).is_some()
    }

    fn merges(&self, path: &Path) -> Merges {
        read_merges_fast(path)
    }

    fn rules(&self, path: &Path, linked: bool) -> Result<Result<Option<Value>, Unreadable>, NeedsRecovery> {
        if linked { Ok(read_in_place_fast(path)) } else { read_document_fast(path, true) }
    }

    fn document(&self, path: &Path) -> Result<Option<Value>, Unreadable> {
        read_document_fast(path, false).expect("restore=false never requires recovery")
    }
}

struct LaneReads<'l>(&'l InLane<MaintenanceIo>);

impl LoadReads for LaneReads<'_> {
    type Stop = std::convert::Infallible;

    fn linked(&self, data_dir: &Path, path: &Path) -> bool {
        mixdog_statefile::link_below(self.0, data_dir, path).is_some()
    }

    fn merges(&self, path: &Path) -> Merges {
        connector_merges::read_merges(self.0, path)
    }

    fn rules(&self, path: &Path, linked: bool) -> Result<Result<Option<Value>, Unreadable>, Self::Stop> {
        Ok(if linked { read_in_place(self.0, path) } else { read_document(self.0, path, true) })
    }

    fn document(&self, path: &Path) -> Result<Option<Value>, Unreadable> {
        read_document(self.0, path, false)
    }
}

/// The configuration `entries` make, reusing `previous` while no file changed (see [`load_config`]).
fn load_entries<R: LoadReads>(
    reads: &R,
    entries: &[HookConfigEntry],
    data_dir: &Path,
    env_file: Option<&Path>,
    selection: &Selection<'_>,
    project_exists: bool,
    previous: Option<Arc<HookConfig>>,
) -> Result<Loaded, R::Stop> {
    let linked: Vec<bool> = entries.iter().map(|entry| entry.source_type == SourceType::Data && reads.linked(data_dir, &entry.path)).collect();
    let merges = linked.contains(&true).then(|| data_dir.join(connector_merges::PENDING_FILE));
    let held = previous.as_ref().is_some_and(|previous| previous.connectors_denied.is_some());
    let (mut key, mut cacheable) = cache_key(entries);
    key.push_str(&selection.controls.stamp);
    if let Some(merges) = &merges {
        match stamp(merges) {
            Ok(found) => key.push_str(&format!("\n{}|{}", merges.display(), found.unwrap_or_default())),
            Err(()) => cacheable = false,
        }
    }
    let had_project = previous.as_ref().is_some_and(|p| p.project_file);
    if cacheable && let Some(previous) = previous.filter(|p| p.key == key) {
        // A record that did not read is read again each time, until it does.
        let unread = |merges: &PathBuf| reads.merges(merges) == Merges::Unreadable;
        if previous.connectors_denied.is_none() || merges.as_ref().is_some_and(unread) {
            return Ok(Loaded { config: previous, project_exists, fresh: false, project_read: false });
        }
    }
    let mut config = HookConfig::default();
    let renames = match merges.as_ref().map(|merges| (merges, reads.merges(merges))) {
        None => Vec::new(),
        Some((_, Merges::Groups(groups))) => connector_merges::renames(&groups),
        Some((merges, Merges::Unreadable)) => {
            let file = entries.iter().zip(&linked).find(|(_, linked)| **linked).map(|(entry, _)| entry.path.display().to_string()).unwrap_or_default();
            config.connectors_denied = Some(format!(
                "connector tools are unavailable: {} does not read, so the hooks in {file}, kept through a link, may name a connector merged since and cannot be judged; repair that record",
                merges.display()
            ));
            if !held {
                config.partial(merges, "the connector merge record does not read: connector tool calls are denied until it does".to_owned());
            }
            Vec::new()
        }
    };
    let rules_path = env_file.map_or_else(|| data_dir.join("hooks.json"), Path::to_path_buf);
    let rules_linked = reads.linked(data_dir, &rules_path);
    let rules_path = std::path::absolute(&rules_path).unwrap_or(rules_path);

    for (entry, linked) in entries.iter().zip(&linked) {
        let is_rules = entry.path == rules_path;
        let read = if is_rules { reads.rules(&entry.path, rules_linked)? } else { reads.document(&entry.path) };
        config.project_file |= entry.source_type == SourceType::Project && !matches!(read, Ok(None));
        let parsed = match read {
            Ok(Some(parsed)) => parsed,
            Ok(None) => continue,
            Err(unreadable) => {
                cacheable &= !matches!(unreadable, Unreadable::Io(_));
                config.unread(&entry.path, unreadable);
                continue;
            }
        };
        if is_rules {
            config.fallback_rules = normalize_rules(&parsed);
        }
        if entry.untrusted || selection.controls.all_off() {
            continue;
        }
        documents(entry, parsed, |mut doc| {
            selection.select(entry, &mut doc);
            if *linked {
                connector_merges::rename_in_hooks(&mut doc, &renames);
            }
            fold_document(&mut config, entry, &doc);
        });
    }
    let project_read = had_project || config.project_file;
    config.disabled |= selection.controls.all_off();
    let folder = std::mem::take(&mut config.folder_rules);
    config.legacy_rules.extend(folder);
    config.standard = !config.events.is_empty();
    config.key = if cacheable { key } else { String::new() };
    Ok(Loaded { config: Arc::new(config), project_exists, fresh: true, project_read })
}

fn entries_for(data_dir: &Path, cwd: &Path, env_file: Option<&Path>, plugins: &[RegisteredPlugin], answer: FolderAnswer) -> Vec<HookConfigEntry> {
    let mut entries = config_entries(&HookSources { env_file, data_dir, project_dir: cwd, trusted_projects: &Default::default(), plugins });
    for entry in &mut entries {
        if entry.source_type == SourceType::Project {
            entry.untrusted = answer != FolderAnswer::Yes;
        }
    }
    entries
}

/// The bus reads only enabled plugins. Inspection below includes the others without adding them to the bus.
pub(crate) fn load_config_fast(
    sources: &Mutex<SourceCache>,
    data_dir: &Path,
    cwd: &Path,
    project: &Path,
    env_file: Option<&Path>,
    previous: Option<Arc<HookConfig>>,
) -> FastLoad {
    let (controls, plugins) = {
        let mut cache = sources.lock().unwrap_or_else(|e| e.into_inner());
        let controls = cache.controls(data_dir);
        let plugins = if env_file.is_some() {
            Vec::new()
        } else {
            match cache.plugins(data_dir) {
                Ok(plugins) => plugins,
                Err(NeedsRecovery(path)) => return FastLoad::NeedsRecovery(path),
            }
        };
        (controls, plugins)
    };
    let folder = controls.folder(project);
    let entries = entries_for(data_dir, cwd, env_file, &plugins, folder.answer);
    let selection = Selection { controls: &controls, project: &folder.key };
    match load_entries(&PoolReads, &entries, data_dir, env_file, &selection, path_exists(cwd), previous) {
        Ok(loaded) => FastLoad::Ready(loaded),
        Err(NeedsRecovery(path)) => FastLoad::NeedsRecovery(path),
    }
}

pub struct Inspection {
    pub entries: Vec<HookConfigEntry>,
    pub loaded: Result<Loaded, PathBuf>,
}

/// The doctor's read-only inspection, with the same cache as dispatch.
pub fn inspect_config(data_dir: &Path, cwd: &Path, env_file: Option<&Path>, previous: Option<Arc<HookConfig>>) -> Inspection {
    let sources = Mutex::new(SourceCache::default());
    let loaded = match load_config_fast(&sources, data_dir, cwd, cwd, env_file, previous) {
        FastLoad::Ready(loaded) => Ok(loaded),
        FastLoad::NeedsRecovery(path) => Err(path),
    };
    let mut cache = sources.into_inner().unwrap_or_else(|e| e.into_inner());
    let controls = cache.controls(data_dir);
    let plugins = if env_file.is_none() { cache.plugins(data_dir).unwrap_or_default() } else { Vec::new() };
    let entries = entries_for(data_dir, cwd, env_file, &plugins, controls.folder(cwd).answer);
    Inspection { entries, loaded }
}

pub fn load_config(lane: &InLane<MaintenanceIo>, data_dir: &Path, cwd: &Path, env_file: Option<&Path>, previous: Option<Arc<HookConfig>>) -> Loaded {
    load_project(lane, &Mutex::new(SourceCache::default()), data_dir, cwd, cwd, env_file, previous)
}

pub(super) fn load_project(
    lane: &InLane<MaintenanceIo>,
    sources: &Mutex<SourceCache>,
    data_dir: &Path,
    cwd: &Path,
    project: &Path,
    env_file: Option<&Path>,
    previous: Option<Arc<HookConfig>>,
) -> Loaded {
    let controls = sources.lock().unwrap_or_else(|e| e.into_inner()).controls(data_dir);
    let folder = controls.folder(project);
    let plugins = if env_file.is_none() { read_registry(lane, data_dir) } else { Vec::new() };
    let entries = entries_for(data_dir, cwd, env_file, &plugins, folder.answer);
    let selection = Selection { controls: &controls, project: &folder.key };
    match load_entries(&LaneReads(lane), &entries, data_dir, env_file, &selection, path_exists(cwd), previous) {
        Ok(loaded) => loaded,
        Err(never) => match never {},
    }
}

/// Only the names in the project's checkouts. A plugin update cannot affect what the person has seen in a folder.
pub fn project_names(lane: &InLane<MaintenanceIo>, data_dir: &Path, project: &Path, checkouts: &[PathBuf]) -> Vec<String> {
    if std::env::var_os("COY_HOOKS_FILE").is_some() {
        return Vec::new();
    }
    let controls = Controls::default();
    let agents = crate::agent_plugins::ExtensionAgents::default();
    let mut catalog = Catalog::new(&controls, Some(project), &agents);
    for cwd in checkouts {
        for entry in entries_for(data_dir, cwd, None, &[], FolderAnswer::None) {
            if entry.source_type == SourceType::Project
                && let Ok(Some(doc)) = read_document(lane, &entry.path, false)
            {
                catalog.document(&entry, &doc, None, false);
            }
        }
    }
    let mut names = catalog.rows.into_iter().map(|row| row.name).collect::<Vec<_>>();
    names.sort();
    names
}

/// A list is a read, not an event: it neither runs a handler nor announces another change.
pub fn list(lane: &InLane<MaintenanceIo>, data_dir: &Path, location: Option<(&Path, &Path)>, agents: &crate::agent_plugins::ExtensionAgents) -> HooksList {
    list_with_settings(lane, data_dir, location, agents, &Map::new())
}

/// Prefer current choices on disk, falling back to the daemon's adopted settings if the file no longer reads.
pub fn list_with_settings(
    lane: &InLane<MaintenanceIo>,
    data_dir: &Path,
    location: Option<(&Path, &Path)>,
    agents: &crate::agent_plugins::ExtensionAgents,
    adopted: &Map<String, Value>,
) -> HooksList {
    let env = std::env::var_os("COY_HOOKS_FILE").map(PathBuf::from);
    let (cwd, project) = location.unwrap_or((data_dir, data_dir));
    let mut cache = SourceCache::default();
    let CachedControls { controls, settings, .. } = CachedControls::read(data_dir, None, adopted);
    let mut catalog = Catalog::new(&controls, location.map(|(_, p)| p), agents);
    if settings == Settings::Unreadable {
        let path = data_dir.join(mixdog_core_files::CONFIG_FILE);
        catalog.problems.push(HookProblem {
            file: std::path::absolute(&path).unwrap_or(path).display().to_string(),
            text: "This file cannot be read. The last choices that could be read still count.".into(),
        });
    }
    let mut plugins = if env.is_none() {
        cache.plugins(data_dir).unwrap_or_else(|NeedsRecovery(path)| {
            catalog.problems.push(HookProblem { file: path.display().to_string(), text: "The plugin registry could not be read.".into() });
            Vec::new()
        })
    } else {
        Vec::new()
    };
    let mut titles = std::collections::HashMap::new();
    for plugin in &mut plugins {
        let manifest = crate::plugins::manifest(lane, &plugin.root).1;
        let title = ["title", "displayName", "name"].iter().find_map(|key| manifest[*key].as_str()).unwrap_or(&plugin.id);
        titles.insert(plugin.id.clone(), (title.to_owned(), !plugin.enabled));
        plugin.enabled = true;
    }
    let entries = entries_for(data_dir, cwd, env.as_deref(), &plugins, catalog.folder.answer);
    let mut disabled = false;
    for entry in entries {
        if location.is_none() && entry.source_type == SourceType::Project {
            continue;
        }
        let parsed = match read_document(lane, &entry.path, false) {
            Ok(Some(parsed)) => parsed,
            Ok(None) => continue,
            Err(error) => {
                catalog.problems.push(HookProblem { file: entry.path.display().to_string(), text: error.message() });
                continue;
            }
        };
        let info = entry.plugin_id.as_ref().and_then(|id| titles.get(id));
        documents(&entry, parsed, |doc| {
            if !entry.untrusted
                && entry.source_type != SourceType::Plugin
                && let Some(off) = doc.get("disableAllHooks")
            {
                disabled = off == true;
            }
            let report = config_report(&doc);
            if !report.invalid_events.is_empty() && super::rules::normalize_rules(&doc).is_empty() {
                catalog.problems.push(HookProblem {
                    file: entry.path.display().to_string(),
                    text: format!("{} malformed hook event(s) ignored", report.invalid_events.len()),
                });
            }
            catalog.document(&entry, &doc, info.map(|(title, _)| title.as_str()), info.is_some_and(|(_, off)| *off));
        });
    }
    if disabled {
        for row in catalog.rows.iter_mut().filter(|row| row.on) {
            row.silent.get_or_insert(HookSilent::Disabled);
        }
    }
    let hooks = catalog.rows.iter().filter(|r| r.source.kind == HookSourceKind::Project).count();
    let folder = (hooks > 0).then(|| HookFolder { path: project.display().to_string(), answer: catalog.folder.answer, hooks: hooks as u32 });
    HooksList { all_off: controls.all_off(), hooks: catalog.rows, folder, problems: catalog.problems }
}
