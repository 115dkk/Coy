//! The Mixdog import gate (ADR 0016) and the desktop's own preferences file, without a window.

#![allow(clippy::disallowed_methods, reason = "the import runs beside the window; the preferences are a few kilobytes beside the core's own data")]

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use serde::{Deserialize, Serialize};

use crate::automations::row::{Awaited, awaited_leniently};
use crate::conversation_width::ConversationWidth;
use crate::fonts::FontPrefs;
use crate::last_window::LastWindow;
use crate::standby::WhenClosed;
use crate::updates::state::UpdatePrefs;
use crate::workbench::BenchPrefs;
use crate::workbench::page::engines::SiteEngines;

/// Mixdog's home folder under the user's home, the import's default source.
pub const MIXDOG_HOME_FOLDER: &str = ".mixdog"; // brand-keep: Mixdog's home, read only by the import
/// Coy's home folder under the user's home (`mixdog_brand::DATA_FOLDER`).
pub const COY_HOME_FOLDER: &str = ".coy";
/// The desktop's preferences file in Coy's home.
pub const PREFS_FILE: &str = "desktop.json";

/// Where Coy and Mixdog keep their data, found the way the core finds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// `COY_HOME`, else `<home>/.coy`.
    pub coy_home: PathBuf,
    /// `COY_DATA_DIR`, else `<coy_home>/data`.
    pub coy_data: PathBuf,
    /// `<home>/.mixdog`, or `None` without a home folder.
    pub mixdog_home: Option<PathBuf>,
}

impl Folders {
    /// Reads nonempty overrides from `env`. Returns `None` if neither `COY_HOME` nor the user's home is available.
    pub fn resolve(env: &dyn Fn(&str) -> Option<OsString>, home: Option<PathBuf>) -> Option<Folders> {
        let set = |name: &str| env(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let coy_home = set("COY_HOME").or_else(|| home.as_ref().map(|dir| dir.join(COY_HOME_FOLDER)))?;
        let coy_data = match set("COY_DATA_DIR") {
            Some(dir) => dir,
            None => coy_home.join("data"),
        };
        let mixdog_home = home.map(|dir| dir.join(MIXDOG_HOME_FOLDER));
        Some(Self { coy_home, coy_data, mixdog_home })
    }

    /// Calls [`Folders::resolve`] with the process environment and `std::env::home_dir()`.
    pub fn from_process() -> Option<Folders> {
        Self::resolve(&|name| std::env::var_os(name), std::env::home_dir())
    }

    /// Returns `<coy_home>/desktop.json`, outside the default data folder.
    pub fn prefs_path(&self) -> PathBuf {
        self.coy_home.join(PREFS_FILE)
    }
}

/// What Coy's data folder holds, as far as the import cares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoyData {
    /// Missing or holding only what a first start creates.
    Unused,
    /// The first path that indicates someone has used Coy.
    Used(PathBuf),
    /// An import plan without a completion marker. The core cannot start yet.
    ImportUnfinished,
    /// A finished import, marked by `import/mixdog/done.json`.
    Imported,
}

// Keep in step with mixdog-import's checks::empty. Only the core inspects the databases.
const FIRST_START_NAMES: &[&str] = &[
    "daemon-owner.lock",
    "daemon-owner.json",
    "daemon-owner.json.claim.lock",
    "daemon.log",
    "memory-runtime-proxy.log",
    "diagnostics",
    "last-exit.json",
    "watchdog-exit.json",
    "daemon-crash",
    "migration",
    "installation_id",
    "installation-id",
    ".coy-user-data.json",
    "import",
    "process-lifecycle.jsonl",
    "process-lifecycle.jsonl.1",
    "process-lifecycle.active",
    "process-lifecycle.active.json",
    "process-lifecycle.lock",
    "state",
    "usage",
    "index",
];

/// Checks completion, then the plan, then `projects.json`, without writing anything. In the data folder, skips
/// first-start entries, the three databases and empty directories. Even `shipped` counts as use if it is not empty.
pub fn coy_data_state(folders: &Folders) -> io::Result<CoyData> {
    let work = folders.coy_data.join("import/mixdog");
    if work.join("done.json").try_exists()? {
        return Ok(CoyData::Imported);
    }
    if work.join("plan.json").try_exists()? {
        return Ok(CoyData::ImportUnfinished);
    }
    let projects = folders.coy_home.join("projects.json");
    if projects.try_exists()? {
        return Ok(CoyData::Used(projects));
    }
    let entries = match fs::read_dir(&folders.coy_data) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(CoyData::Unused),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_name().to_str().is_some_and(|name| FIRST_START_NAMES.contains(&name)) {
            continue;
        }
        let path = entry.path();
        if entry.file_type()?.is_dir() && fs::read_dir(&path)?.next().transpose()?.is_none() {
            continue;
        }
        return Ok(CoyData::Used(path));
    }
    Ok(CoyData::Unused)
}

/// Whether `<mixdog_home>/data` is a directory.
pub fn mixdog_present(mixdog_home: &Path) -> bool {
    mixdog_home.join("data").is_dir()
}

/// What the desktop does before starting or finding a core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// Start or find the core as usual.
    Start,
    /// Offer Import and Not now.
    Offer,
    /// Offer to finish or abandon an unfinished import before starting the core.
    Resume,
}

/// Always resume an unfinished import. Offer a new one only for unused Coy data when Mixdog is present and the user has not declined.
pub fn gate(data: &CoyData, mixdog_present: bool, declined: bool) -> Gate {
    match data {
        CoyData::ImportUnfinished => Gate::Resume,
        CoyData::Unused if mixdog_present && !declined => Gate::Offer,
        _ => Gate::Start,
    }
}

/// The desktop's appearance setting, defaulting to Dark as in Mixdog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Appearance {
    /// Follow the operating system.
    System,
    /// Always use the dark theme.
    #[default]
    Dark,
    /// Always use the light theme.
    Light,
}

/// How many prompts that came back are remembered. A session repeats its last one alone.
const PROMPTS_BACK: usize = 200;

/// The desktop's preferences, kept in Coy's home so a first launch does not make the data folder look used.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopPrefs {
    /// Which theme to use.
    pub appearance: Appearance,
    /// The fonts and their sizes.
    pub fonts: FontPrefs,
    /// Whether the user chose Not now and should not see the offer again.
    pub mixdog_import_declined: bool,
    /// The first-run wizard step to resume at, or zero when none.
    pub onboarding_step: usize,
    /// Whether the computer may go to sleep by itself while a session works.
    pub sleep_while_working: bool,
    /// Whether a conversation goes without the dots that stand for the person's messages. Written only when it does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hide_message_rail: bool,
    /// How wide the text of a conversation runs. Written only when it is not as at first.
    #[serde(skip_serializing_if = "ConversationWidth::is_plain")]
    pub conversation_width: ConversationWidth,
    /// Whether a website that is typed into the page tab opens in the person's browser. Written only when it does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub web_in_browser: bool,
    /// Whether the message field goes without the button that takes dictation. Written only when it does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_dictation: bool,
    /// The sites for which the person has chosen the engine in the page tab. Written only when there are some.
    #[serde(skip_serializing_if = "SiteEngines::is_plain")]
    pub site_engines: SiteEngines,
    /// Whether the page Plugins no longer says what Claude Code has on this computer. Written only when it does not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hide_claude_plugins: bool,
    /// The last prompts of this device that the core gave back unasked, by the names of the hand-backs, the newest last: every
    /// snapshot repeats a session's last one, also to the next run of the app. Written only when there are some.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prompts_back: Vec<String>,
    /// The workbench beside the conversation. Written only when something was set there.
    #[serde(skip_serializing_if = "BenchPrefs::is_plain")]
    pub workbench: BenchPrefs,
    /// What becomes of newer versions. Written only when it is not as at first.
    #[serde(deserialize_with = "UpdatePrefs::leniently", skip_serializing_if = "UpdatePrefs::is_plain")]
    pub updates: UpdatePrefs,
    /// The window that was closed last, for the next one that opens.
    #[serde(deserialize_with = "LastWindow::leniently", skip_serializing_if = "Option::is_none")]
    pub last_window: Option<LastWindow>,
    /// Those that closed together with it, because the program ended. Written only when there are some.
    #[serde(deserialize_with = "LastWindow::all_leniently", skip_serializing_if = "Vec::is_empty")]
    pub windows_beside: Vec<LastWindow>,
    /// What closing the last window does. `None` until the person has said so.
    #[serde(deserialize_with = "WhenClosed::leniently", skip_serializing_if = "Option::is_none")]
    pub when_closed: Option<WhenClosed>,
    /// What the person was told of that needs a Coy that is open, when they quit (`leaving.rs`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub told_at_quit: Vec<String>,
    /// When each automation was to run next as this desktop last saw it, by their names: the core does not note a time at which it did not
    /// run. Written only when there are some.
    #[serde(deserialize_with = "awaited_leniently", skip_serializing_if = "BTreeMap::is_empty")]
    pub automations: BTreeMap<String, Awaited>,
    /// The last deletion of stored data whose end was on the screen (`storage.rs`), by its id: the core tells of it until there is another one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_run_seen: Option<String>,
    /// Keys this version does not know, kept across saves.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

impl DesktopPrefs {
    /// Returns defaults for missing, unreadable or malformed preferences. One that this version cannot read, because a later one has written it
    /// or a hand, is back at its default, and the others stay.
    pub fn load(path: &Path) -> DesktopPrefs {
        Self::read(path).unwrap_or_default()
    }

    /// The same, but `None` where [`DesktopPrefs::load`] gives defaults for all of it.
    pub fn read(path: &Path) -> Option<DesktopPrefs> {
        let serde_json::Value::Object(mut fields) = serde_json::from_slice(&fs::read(path).ok()?).ok()? else { return None };
        let of = |fields: serde_json::Map<_, _>| serde_json::from_value(serde_json::Value::Object(fields)).ok();
        of(fields.clone()).or_else(|| {
            fields.retain(|key, value| of([(key.clone(), value.clone())].into_iter().collect()).is_some_and(|_: DesktopPrefs| true));
            of(fields)
        })
    }

    /// Notes a prompt that is back in its field. The oldest is forgotten when there are many.
    pub fn note_prompt_back(&mut self, hand_back: String) {
        self.prompts_back.push(hand_back);
        let many = self.prompts_back.len().saturating_sub(PROMPTS_BACK);
        self.prompts_back.drain(..many);
    }

    /// Creates the parent folders, writes `<file>.tmp-<pid>` beside the destination, then renames it into place.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut temp = path.as_os_str().to_owned();
        temp.push(".tmp-");
        temp.push(std::process::id().to_string());
        let bytes = serde_json::to_vec_pretty(self)?;
        // The messages of commits that were not made yet are in it, which are nobody else's business.
        let mut making = fs::OpenOptions::new();
        making.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut making, 0o600);
        let mut file = making.open(&temp)?;
        let written = file.write_all(&bytes);
        drop(file);
        let result = written.and_then(|()| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
}

/// Which operation to request from the import command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    /// Check whether an import is possible now.
    Check,
    /// Start or resume the import.
    Import,
    /// Remove an unfinished import before its first move.
    Abandon,
}

/// The core's import report. Missing fields have empty values.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImportReport {
    /// Counts brought over, by category.
    pub copied: BTreeMap<String, usize>,
    /// Counts left out, by category.
    pub excluded: BTreeMap<String, usize>,
    /// Session IDs and the reasons they were left out.
    pub omitted_sessions: BTreeMap<String, String>,
    /// Items paused during the import.
    pub paused: Vec<String>,
    /// Settings the core did not recognize.
    pub unknown_config_keys: Vec<String>,
    /// Whether the memory store is compatible or why it was omitted.
    pub memory: String,
    /// References to accounts that need a new sign-in.
    pub account_references: Vec<String>,
    /// The API-key accounts the import looked for in the keychain.
    pub keychain_accounts: Vec<String>,
    /// Per API-key account, what the import did with it: `copied`, `equal`, `conflict`, `fileCopied` or `reenter`.
    pub keychain_results: BTreeMap<String, String>,
    /// Top-level entries of the Mixdog folder in neither of the import's lists, so not brought over.
    pub unlisted_entries: Vec<String>,
}

impl ImportReport {
    /// The API keys to enter again: those the import could not copy. An account without a result comes from a core that
    /// copied no keys at all.
    pub fn keys_to_reenter(&self) -> Vec<String> {
        self.keychain_accounts.iter().filter(|account| self.keychain_results.get(*account).is_none_or(|result| result == "reenter")).cloned().collect()
    }

    /// The API keys Coy already held with another value: Coy's were kept.
    pub fn key_conflicts(&self) -> Vec<String> {
        self.keychain_results.iter().filter(|(_, result)| *result == "conflict").map(|(account, _)| account.clone()).collect()
    }
}

/// One JSON line of `coyd import-mixdog --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ImportLine {
    /// A live progress update.
    Progress {
        /// The current operation.
        message: String,
    },
    /// The core refused the operation.
    Error {
        /// Stable refusal identifier.
        code: String,
        /// The core's explanation.
        message: String,
    },
    /// The operation succeeded.
    Result {
        /// The core's summary of the operation.
        status: String,
        /// The details of the import or check, boxed: the report is far larger than the other variants.
        report: Box<ImportReport>,
    },
}

/// How a run of the command ended.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportOutcome {
    /// Exit 0 with a result line.
    Done {
        /// The success status as printed by the core.
        status: String,
        /// The accompanying report, boxed as in [`ImportLine::Result`].
        report: Box<ImportReport>,
    },
    /// Exit 1 with an error line.
    Refused {
        /// The code used to select refusal wording.
        code: String,
        /// The core's own explanation.
        message: String,
    },
    /// The command did not start, exited unexpectedly or omitted the promised line.
    Failed {
        /// The last diagnostics, the launch error or a description of the exit.
        message: String,
    },
}

/// Builds `import-mixdog [--from <folder>] [--check | --abandon] --json` without converting paths to text.
pub fn import_args(mode: ImportMode, from: Option<&Path>) -> Vec<OsString> {
    let mut args = Vec::from([OsString::from("import-mixdog")]);
    if let Some(folder) = from {
        args.push("--from".into());
        args.push(folder.into());
    }
    match mode {
        ImportMode::Check => args.push("--check".into()),
        ImportMode::Import => (),
        ImportMode::Abandon => args.push("--abandon".into()),
    }
    args.push("--json".into());
    args
}

/// Parses one stdout line, ignoring anything outside the three JSON shapes.
pub fn parse_line(line: &str) -> Option<ImportLine> {
    serde_json::from_str(line).ok()
}

/// Pairs exit 0 with the last result and exit 1 with the last error. Any other combination, including a signal, is a failure.
pub fn outcome_of(lines: &[ImportLine], exit_code: Option<i32>, stderr: &str) -> ImportOutcome {
    for line in lines.iter().rev() {
        match (exit_code, line) {
            (Some(0), ImportLine::Result { status, report }) => return ImportOutcome::Done { status: status.clone(), report: report.clone() },
            (Some(1), ImportLine::Error { code, message }) => return ImportOutcome::Refused { code: code.clone(), message: message.clone() },
            _ => (),
        }
    }
    let mut message = stderr_tail(stderr.as_bytes());
    if message.is_empty() {
        message = match exit_code {
            Some(0) => "The import command exited with code 0 without a result.".into(),
            Some(1) => "The import command exited with code 1 without an error message.".into(),
            Some(code) => ["The import command exited with code ", &code.to_string(), "."].concat(),
            None => "The import command was terminated by a signal.".into(),
        };
    }
    ImportOutcome::Failed { message }
}

// Drain the whole stream even for a noisy child, retaining only the last few useful diagnostics.
fn stderr_tail(reader: impl io::Read) -> String {
    const KEEP: usize = 5;
    let mut tail = VecDeque::with_capacity(KEEP);
    for bytes in BufReader::new(reader).split(b'\n').map_while(Result::ok) {
        let line = String::from_utf8_lossy(&bytes);
        if !line.trim().is_empty() {
            if tail.len() == KEEP {
                tail.pop_front();
            }
            tail.push_back(line.trim().to_owned());
        }
    }
    tail.make_contiguous().join("\n")
}

/// Runs the core with [`import_args`], delivering progress as it arrives and draining stderr on a separate thread.
/// Blocks until the child exits, so the caller should run this on a worker thread. A launch error becomes a failure.
pub fn run_import(program: &Path, mode: ImportMode, from: Option<&Path>, progress: &mut dyn FnMut(&str)) -> ImportOutcome {
    match run_command(program, mode, from, progress) {
        Ok(outcome) => outcome,
        Err(error) => ImportOutcome::Failed { message: error.to_string() },
    }
}

fn run_command(program: &Path, mode: ImportMode, from: Option<&Path>, progress: &mut dyn FnMut(&str)) -> io::Result<ImportOutcome> {
    let mut command = Command::new(program);
    command.args(import_args(mode, from)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    // A console program started from the desktop opens no console window of its own.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let mut child = command.spawn()?;
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.wait();
        return Err(io::Error::other("The import command's output pipes were not available."));
    };
    let diagnostics = match thread::Builder::new().spawn(move || stderr_tail(stderr)) {
        Ok(handle) => handle,
        Err(error) => {
            drop(stdout);
            let _ = child.wait();
            return Err(error);
        }
    };
    let mut lines = Vec::new();
    for bytes in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
        match std::str::from_utf8(&bytes).ok().and_then(parse_line) {
            Some(ImportLine::Progress { message }) => progress(&message),
            Some(line) => lines.push(line),
            None => (),
        }
    }
    let status = child.wait();
    let stderr = diagnostics.join().map_err(|_| io::Error::other("Could not read the import command's diagnostics."))?;
    Ok(outcome_of(&lines, status?.code(), &stderr))
}

/// Catalog keys for a refusal and whether to include the core's own explanation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefusalCopy {
    /// The title shown above the advice.
    pub title: &'static str,
    /// What the user can do next.
    pub advice: &'static str,
    /// Whether to show the core's message as details.
    pub show_message: bool,
}

/// All known refusal codes in catalog order, including the fallback.
pub const REFUSAL_CODES: &[&str] = &[
    "daemon_running",
    "source_locked",
    "postmaster_running",
    "discovery",
    "rewrite_pending",
    "migration_incomplete",
    "state_version",
    "ledger_version",
    "coy_not_empty",
    "coy_migration_unfinished",
    "already_imported",
    "coy_locked",
    "source_missing",
    "overlap",
    "unsafe_path",
    "source_changed",
    "different_roots",
    "publish_started",
    "no_import",
    "executor",
    "import_failed",
];

/// Returns the wording for a refusal, using the `import_failed` wording for any unfamiliar code.
pub fn refusal_copy(code: &str) -> RefusalCopy {
    let (title, advice, show_message) = match code {
        "daemon_running" => ("Mixdog is still running", "Quit Mixdog, including its background service, then try again.", false),
        "source_locked" => ("Mixdog is still running", "Quit Mixdog, then try again. If it is closed, check that Coy can read Mixdog's folder.", true),
        "postmaster_running" => ("Mixdog's memory server is still running", "Wait for it to stop, or start and quit Mixdog once, then try again.", false),
        "discovery" => ("Mixdog's status could not be read", "Start and quit Mixdog once, then try again.", true),
        "rewrite_pending" => ("Mixdog has unfinished work", "Start and quit Mixdog once so it finishes rewriting its sessions, then try again.", false),
        "migration_incomplete" => ("Mixdog has not finished updating", "Start Mixdog, let its update finish, quit it, then try again.", false),
        "state_version" | "ledger_version" => ("This Mixdog is newer than Coy", "Update Coy, then try again. Nothing was copied.", true),
        "coy_not_empty" => (
            "Coy already has data",
            "Sessions can only be brought over into a Coy that has none; histories cannot be merged. Coy starts with the data it has.",
            true,
        ),
        "coy_migration_unfinished" => ("Coy's own update did not finish", "Coy starts without your Mixdog data.", false),
        "already_imported" => ("Your Mixdog data is already in Coy", "It was brought over before. Coy starts as usual.", false),
        "coy_locked" => ("Coy is already running", "Quit the Coy program that is running, then try again.", true),
        "source_missing" => ("Mixdog's folder was not found", "Nothing was copied. Coy starts without it.", true),
        "overlap" => ("The two folders overlap", "Coy's and Mixdog's folders must be separate; neither may contain the other.", false),
        "unsafe_path" => ("A folder is a link", "Coy copies only from and into real folders, not links.", true),
        "source_changed" => ("Mixdog changed during the copy", "Quit Mixdog, then try again.", true),
        "different_roots" => ("The unfinished import used other folders", "Finish it with the same Mixdog and Coy folders it started with.", false),
        "publish_started" => ("The import can no longer be abandoned", "Files have already moved into Coy. Finish the import instead.", false),
        "no_import" => ("There is no unfinished import", "Coy starts as usual.", false),
        "executor" => ("The import could not start", "Try again. Mixdog's folder was not changed.", true),
        _ => ("The import failed", "Mixdog's folder was not changed. Try again, or start Coy without it.", true),
    };
    RefusalCopy { title, advice, show_message }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn resolve(vars: &[(&str, &str)], home: Option<&str>) -> Option<Folders> {
        Folders::resolve(&|name| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| OsString::from(value)), home.map(PathBuf::from))
    }

    /// Coy's data folder is found as the core finds it (mixdog-store `Paths::resolve`, through mixdog-launch).
    #[test]
    fn the_data_folder_matches_the_cores() {
        type Case<'a> = (&'a [(&'a str, &'a str)], Option<&'a str>);
        let cases: [Case<'_>; 5] = [
            (&[], Some("/home/u")),
            (&[("COY_HOME", "/custom")], Some("/home/u")),
            (&[("COY_DATA_DIR", "/stores")], Some("/home/u")),
            (&[("COY_HOME", "/custom"), ("COY_DATA_DIR", "/stores")], None),
            (&[("COY_HOME", ""), ("COY_DATA_DIR", "")], Some("/home/u")),
        ];
        for (vars, home) in cases {
            let env = |name: &str| vars.iter().find(|(key, _)| *key == name).map(|(_, value)| OsString::from(value));
            let core = mixdog_launch::crash_capture::paths::data_dir_of(&env, home.map(PathBuf::from));
            assert_eq!(resolve(vars, home).map(|folders| folders.coy_data), core, "{vars:?} {home:?}");
        }
    }

    #[test]
    fn folders_default_to_user_home() {
        let folders = resolve(&[], Some("/home/u")).unwrap();
        assert_eq!(folders.coy_home, Path::new("/home/u/.coy"));
        assert_eq!(folders.coy_data, Path::new("/home/u/.coy/data"));
        assert_eq!(folders.mixdog_home.as_deref(), Some(Path::new("/home/u/.mixdog")));
    }

    #[test]
    fn coy_home_moves_default_data_but_not_mixdog() {
        let folders = resolve(&[("COY_HOME", "/custom")], Some("/home/u")).unwrap();
        assert_eq!(folders.coy_home, Path::new("/custom"));
        assert_eq!(folders.coy_data, Path::new("/custom/data"));
        assert_eq!(folders.mixdog_home.as_deref(), Some(Path::new("/home/u/.mixdog")));
    }

    #[test]
    fn data_override_does_not_move_home() {
        let folders = resolve(&[("COY_DATA_DIR", "/stores")], Some("/home/u")).unwrap();
        assert_eq!(folders.coy_home, Path::new("/home/u/.coy"));
        assert_eq!(folders.coy_data, Path::new("/stores"));
    }

    #[test]
    fn both_overrides_are_independent() {
        let folders = resolve(&[("COY_HOME", "/custom"), ("COY_DATA_DIR", "/stores")], Some("/home/u")).unwrap();
        assert_eq!(folders.coy_home, Path::new("/custom"));
        assert_eq!(folders.coy_data, Path::new("/stores"));
        assert_eq!(folders.prefs_path(), Path::new("/custom/desktop.json"));
    }

    #[test]
    fn empty_overrides_are_unset() {
        assert_eq!(resolve(&[("COY_HOME", ""), ("COY_DATA_DIR", "")], Some("/home/u")), resolve(&[], Some("/home/u")));
    }

    #[test]
    fn no_home_means_no_folders_even_with_data_override() {
        assert_eq!(resolve(&[], None), None);
        assert_eq!(resolve(&[("COY_DATA_DIR", "/stores")], None), None);
    }

    #[test]
    fn coy_home_works_without_a_user_home() {
        let folders = resolve(&[("COY_HOME", "/custom")], None).unwrap();
        assert_eq!(folders.coy_home, Path::new("/custom"));
        assert_eq!(folders.coy_data, Path::new("/custom/data"));
        assert_eq!(folders.mixdog_home, None);
    }

    fn folders_at(home: &Path) -> Folders {
        Folders::resolve(&|_| None, Some(home.to_owned())).unwrap()
    }

    #[test]
    fn missing_data_stays_missing_and_unused() {
        let dir = tempdir().unwrap();
        let folders = folders_at(dir.path());
        assert_eq!(coy_data_state(&folders).unwrap(), CoyData::Unused);
        assert!(!folders.coy_home.exists());
    }

    #[test]
    fn first_start_files_databases_and_empty_directories_are_unused() {
        let dir = tempdir().unwrap();
        let folders = folders_at(dir.path());
        let data = &folders.coy_data;
        fs::create_dir_all(data.join("blobs")).unwrap();
        for name in [
            "daemon-owner.lock",
            "daemon-owner.json",
            "daemon-owner.json.claim.lock",
            "daemon.log",
            "memory-runtime-proxy.log",
            "last-exit.json",
            "watchdog-exit.json",
            "installation_id",
            "installation-id",
            ".coy-user-data.json",
            "process-lifecycle.jsonl",
            "process-lifecycle.jsonl.1",
            "process-lifecycle.active",
            "process-lifecycle.active.json",
            "process-lifecycle.lock",
        ] {
            fs::write(data.join(name), "created at startup").unwrap();
        }
        for name in ["diagnostics", "daemon-crash", "migration", "import", "state", "usage", "index"] {
            fs::create_dir(data.join(name)).unwrap();
            fs::write(data.join(name).join("state.db"), "").unwrap();
        }
        assert_eq!(coy_data_state(&folders).unwrap(), CoyData::Unused);
    }

    #[test]
    fn config_marks_data_used() {
        let dir = tempdir().unwrap();
        let folders = folders_at(dir.path());
        fs::create_dir_all(&folders.coy_data).unwrap();
        let config = folders.coy_data.join("mixdog-config.json");
        fs::write(&config, "{}").unwrap();
        assert_eq!(coy_data_state(&folders).unwrap(), CoyData::Used(config));
    }

    #[test]
    fn session_log_marks_sessions_used() {
        let dir = tempdir().unwrap();
        let folders = folders_at(dir.path());
        let sessions = folders.coy_data.join("sessions");
        fs::create_dir_all(sessions.join("abc")).unwrap();
        fs::write(sessions.join("abc/log.0"), "").unwrap();
        assert_eq!(coy_data_state(&folders).unwrap(), CoyData::Used(sessions));
    }

    #[test]
    fn nonempty_shipped_counts_as_used() {
        let dir = tempdir().unwrap();
        let folders = folders_at(dir.path());
        let shipped = folders.coy_data.join("shipped");
        fs::create_dir_all(shipped.join("x/src")).unwrap();
        assert_eq!(coy_data_state(&folders).unwrap(), CoyData::Used(shipped));
    }

    #[test]
    fn projects_count_even_without_data_folder() {
        let dir = tempdir().unwrap();
        let folders = folders_at(dir.path());
        fs::create_dir(&folders.coy_home).unwrap();
        let projects = folders.coy_home.join("projects.json");
        fs::write(&projects, "[]").unwrap();
        assert_eq!(coy_data_state(&folders).unwrap(), CoyData::Used(projects));
    }

    #[test]
    fn plan_takes_priority_over_projects() {
        let dir = tempdir().unwrap();
        let folders = folders_at(dir.path());
        let work = folders.coy_data.join("import/mixdog");
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("plan.json"), "{}").unwrap();
        fs::write(folders.coy_home.join("projects.json"), "[]").unwrap();
        assert_eq!(coy_data_state(&folders).unwrap(), CoyData::ImportUnfinished);
    }

    #[test]
    fn done_takes_priority_over_plan() {
        let dir = tempdir().unwrap();
        let folders = folders_at(dir.path());
        let work = folders.coy_data.join("import/mixdog");
        fs::create_dir_all(&work).unwrap();
        fs::write(work.join("plan.json"), "{}").unwrap();
        fs::write(work.join("done.json"), "{}").unwrap();
        assert_eq!(coy_data_state(&folders).unwrap(), CoyData::Imported);
    }

    #[test]
    fn mixdog_requires_a_data_directory() {
        let dir = tempdir().unwrap();
        assert!(!mixdog_present(dir.path()));
        let data = dir.path().join("data");
        fs::write(&data, "").unwrap();
        assert!(!mixdog_present(dir.path()));
        fs::remove_file(&data).unwrap();
        fs::create_dir(data).unwrap();
        assert!(mixdog_present(dir.path()));
    }

    #[test]
    fn unfinished_always_resumes() {
        assert_eq!(gate(&CoyData::ImportUnfinished, false, true), Gate::Resume);
        assert_eq!(gate(&CoyData::ImportUnfinished, true, false), Gate::Resume);
    }

    #[test]
    fn unused_with_mixdog_offers_import() {
        assert_eq!(gate(&CoyData::Unused, true, false), Gate::Offer);
    }

    #[test]
    fn declined_offer_does_not_return() {
        assert_eq!(gate(&CoyData::Unused, true, true), Gate::Start);
    }

    #[test]
    fn absent_mixdog_skips_offer() {
        assert_eq!(gate(&CoyData::Unused, false, false), Gate::Start);
    }

    #[test]
    fn imported_data_starts_normally() {
        assert_eq!(gate(&CoyData::Imported, true, false), Gate::Start);
    }

    #[test]
    fn used_data_starts_normally() {
        assert_eq!(gate(&CoyData::Used("sessions".into()), true, false), Gate::Start);
    }

    #[test]
    fn missing_prefs_default_to_dark() {
        let dir = tempdir().unwrap();
        let prefs = DesktopPrefs::load(&dir.path().join("desktop.json"));
        assert_eq!(prefs, DesktopPrefs::default());
        assert_eq!(prefs.appearance, Appearance::Dark);
    }

    #[test]
    fn prefs_round_trip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        let prefs = DesktopPrefs { appearance: Appearance::Light, mixdog_import_declined: true, onboarding_step: 3, ..Default::default() };
        prefs.save(&path).unwrap();
        assert_eq!(DesktopPrefs::load(&path), prefs);
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved["appearance"], "light");
        assert_eq!(saved["mixdogImportDeclined"], true);
        assert_eq!(saved["onboardingStep"], 3);
    }

    #[test]
    fn the_message_rail_is_there_unless_the_file_says_otherwise() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        let saved = |prefs: &DesktopPrefs| {
            prefs.save(&path).unwrap();
            serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap()
        };
        assert_eq!(saved(&DesktopPrefs::default()).get("hideMessageRail"), None);
        assert!(!DesktopPrefs::load(&path).hide_message_rail);
        assert_eq!(saved(&DesktopPrefs { hide_message_rail: true, ..Default::default() })["hideMessageRail"], true);
        assert!(DesktopPrefs::load(&path).hide_message_rail);
    }

    #[test]
    fn the_end_of_a_deletion_that_was_seen_is_remembered_across_runs() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        DesktopPrefs::default().save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("storageRunSeen"));
        DesktopPrefs { storage_run_seen: Some("run-1".into()), ..Default::default() }.save(&path).unwrap();
        assert_eq!(DesktopPrefs::load(&path).storage_run_seen.as_deref(), Some("run-1"));
    }

    #[test]
    fn the_prompts_that_came_back_are_remembered_across_runs() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        let mut prefs = DesktopPrefs::default();
        prefs.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("promptsBack"));
        for n in 0..=PROMPTS_BACK {
            prefs.note_prompt_back(format!("restore-{n}"));
        }
        prefs.save(&path).unwrap();
        let kept = DesktopPrefs::load(&path).prompts_back;
        assert_eq!((kept.len(), kept[0].as_str(), kept.last().unwrap()), (PROMPTS_BACK, "restore-1", &format!("restore-{PROMPTS_BACK}")));
    }

    #[test]
    fn unknown_prefs_survive_replacement() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        fs::write(&path, r#"{"future":{"nested":[1,false,null]}}"#).unwrap();
        let mut prefs = DesktopPrefs::load(&path);
        prefs.appearance = Appearance::System;
        prefs.save(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(saved["future"].to_string(), r#"{"nested":[1,false,null]}"#);
        assert_eq!(saved["appearance"], "system");
    }

    #[test]
    fn malformed_prefs_use_defaults() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        fs::write(&path, r#"{"onboardingStep":2,"#).unwrap();
        assert_eq!(DesktopPrefs::load(&path), DesktopPrefs::default());
    }

    #[test]
    fn a_preference_that_cannot_be_read_is_at_its_default_and_the_others_stay() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        // As a later version could leave them: another kind of value, and a choice that is not known yet.
        for (key, value) in [
            ("fonts", serde_json::json!("Pretendard")),
            ("mixdogImportDeclined", serde_json::json!("later")),
            ("workbench", serde_json::json!([1])),
            ("appearance", serde_json::json!(3)),
        ] {
            let mut fields = serde_json::json!({ "appearance": "light", "onboardingStep": 3, "hideMessageRail": true, "ofALaterVersion": { "a": 1 } });
            fields[key] = value;
            fs::write(&path, fields.to_string()).unwrap();
            let prefs = DesktopPrefs::load(&path);
            assert_eq!((prefs.onboarding_step, prefs.hide_message_rail), (3, true), "{key}");
            assert_eq!(prefs.other["ofALaterVersion"], serde_json::json!({ "a": 1 }), "{key}");
            assert_eq!(prefs.appearance, if key == "appearance" { Appearance::default() } else { Appearance::Light });
        }
    }

    #[test]
    fn unknown_appearance_keeps_wizard_step() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("desktop.json");
        fs::write(&path, r#"{"appearance":"sepia","onboardingStep":2}"#).unwrap();
        let prefs = DesktopPrefs::load(&path);
        assert_eq!(prefs.appearance, Appearance::Dark);
        assert_eq!(prefs.onboarding_step, 2);
    }

    #[test]
    fn save_creates_parents_but_not_data() {
        let dir = tempdir().unwrap();
        let folders = folders_at(&dir.path().join("user"));
        DesktopPrefs::default().save(&folders.prefs_path()).unwrap();
        assert!(dir.path().join("user/.coy/desktop.json").is_file());
        assert!(!folders.coy_data.exists());
    }

    const PROGRESS: &str = r#"{"type":"progress","message":"Checking both folders. Mixdog cannot start until this command exits."}"#;
    const RUNNING: &str = r#"{"type":"error","code":"daemon_running","message":"Quit Mixdog, including its daemon, before importing."}"#;
    const NOT_EMPTY: &str =
        r#"{"type":"error","code":"coy_not_empty","message":"/x/data/sessions already exists. Use a new Coy folder; histories cannot be merged."}"#;

    #[test]
    fn parses_progress_message() {
        assert_eq!(parse_line(PROGRESS), Some(ImportLine::Progress { message: "Checking both folders. Mixdog cannot start until this command exits.".into() }));
    }

    #[test]
    fn check_result_is_done() {
        let ready = [
            r#"{"type":"result","status":"Ready to import","report":{"copied":{},"excluded":{},"omittedSessions":{},"paused":[],"#,
            r#""unknownConfigKeys":[],"memory":"omitted: no PG_VERSION","accountReferences":[],"keychainAccounts":[]}}"#,
        ]
        .concat();
        let report = ImportReport { memory: "omitted: no PG_VERSION".into(), ..Default::default() };
        assert_eq!(outcome_of(&[parse_line(&ready).unwrap()], Some(0), ""), ImportOutcome::Done { status: "Ready to import".into(), report: Box::new(report) });
    }

    #[test]
    fn complete_report_keeps_every_field() {
        let complete = [
            r#"{"type":"result","status":"Import complete","report":{"copied":{"sessions":12,"mixdog-config.json":1},"excluded":{"derived":3,"sign-ins":2},"#,
            r#""omittedSessions":{"s-9":"unknown item kind"},"paused":["schedules/nightly.json"],"unknownConfigKeys":["agent.futureKey"],"#,
            r#""memory":"compatible: PostgreSQL 16","accountReferences":["presets/workflow-lead: anthropic-oauth"],"#,
            r#""keychainAccounts":["agent.openai.apiKey","agent.groq.apiKey","agent.xai.apiKey"],"#,
            r#""keychainResults":{"agent.openai.apiKey":"reenter","agent.groq.apiKey":"copied","agent.xai.apiKey":"conflict"},"#,
            r#""unlistedEntries":["data/future.json"],"pathRewrites":[]}}"#,
        ]
        .concat();
        let report = ImportReport {
            copied: BTreeMap::from([("sessions".into(), 12), ("mixdog-config.json".into(), 1)]),
            excluded: BTreeMap::from([("derived".into(), 3), ("sign-ins".into(), 2)]),
            omitted_sessions: BTreeMap::from([("s-9".into(), "unknown item kind".into())]),
            paused: ["schedules/nightly.json".into()].into(),
            unknown_config_keys: ["agent.futureKey".into()].into(),
            memory: "compatible: PostgreSQL 16".into(),
            account_references: ["presets/workflow-lead: anthropic-oauth".into()].into(),
            keychain_accounts: ["agent.openai.apiKey".into(), "agent.groq.apiKey".into(), "agent.xai.apiKey".into()].into(),
            keychain_results: BTreeMap::from([
                ("agent.openai.apiKey".into(), "reenter".into()),
                ("agent.groq.apiKey".into(), "copied".into()),
                ("agent.xai.apiKey".into(), "conflict".into()),
            ]),
            unlisted_entries: ["data/future.json".into()].into(),
        };
        assert_eq!(report.keys_to_reenter(), ["agent.openai.apiKey"]);
        assert_eq!(report.key_conflicts(), ["agent.xai.apiKey"]);
        assert_eq!(
            outcome_of(&[parse_line(&complete).unwrap()], Some(0), ""),
            ImportOutcome::Done { status: "Import complete".into(), report: Box::new(report) }
        );
    }

    /// A core that copies no keys reports no results: every account it names is one to enter again.
    #[test]
    fn keys_without_results_are_to_enter_again() {
        let report = ImportReport { keychain_accounts: ["agent.openai.apiKey".into()].into(), ..ImportReport::default() };
        assert_eq!(report.keys_to_reenter(), ["agent.openai.apiKey"]);
        assert!(report.key_conflicts().is_empty());
    }

    #[test]
    fn error_keeps_code_and_message() {
        assert_eq!(
            outcome_of(&[parse_line(RUNNING).unwrap()], Some(1), ""),
            ImportOutcome::Refused { code: "daemon_running".into(), message: "Quit Mixdog, including its daemon, before importing.".into() }
        );
    }

    #[test]
    fn last_error_wins() {
        let lines = [parse_line(RUNNING).unwrap(), parse_line(NOT_EMPTY).unwrap()];
        assert_eq!(
            outcome_of(&lines, Some(1), ""),
            ImportOutcome::Refused {
                code: "coy_not_empty".into(),
                message: "/x/data/sessions already exists. Use a new Coy folder; histories cannot be merged.".into(),
            }
        );
    }

    #[test]
    fn zero_without_result_fails() {
        assert!(matches!(outcome_of(&[parse_line(PROGRESS).unwrap()], Some(0), ""), ImportOutcome::Failed { .. }));
    }

    #[test]
    fn one_without_error_fails() {
        assert!(matches!(outcome_of(&[], Some(1), ""), ImportOutcome::Failed { .. }));
    }

    #[test]
    fn usage_error_keeps_stderr() {
        let text = "error: unexpected argument '--bogus'";
        assert_eq!(outcome_of(&[], Some(2), text), ImportOutcome::Failed { message: text.into() });
    }

    #[test]
    fn signal_is_not_a_refusal() {
        assert!(matches!(outcome_of(&[parse_line(RUNNING).unwrap()], None, ""), ImportOutcome::Failed { .. }));
    }

    #[test]
    fn ignores_unrecognized_stdout() {
        assert_eq!(parse_line("starting core"), None);
        assert_eq!(parse_line(r#"{"type":"log","message":"hi"}"#), None);
        assert_eq!(parse_line(r#"{"type":"error","code":"source_locked"}"#), None);
    }

    #[cfg(unix)]
    fn script(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("coyd");
        fs::write(&path, ["#!/bin/sh\n", body, "\n"].concat()).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn progress_arrives_in_order() {
        let dir = tempdir().unwrap();
        let program = script(
            dir.path(),
            r#"
            echo '{"type":"progress","message":"Planning files"}'
            echo 'not JSON'
            echo '{"type":"progress","message":"Publishing the staged stores"}'
            exit 0"#,
        );
        let mut messages = Vec::new();
        run_import(&program, ImportMode::Import, None, &mut |message| messages.push(message.to_owned()));
        assert_eq!(messages, ["Planning files", "Publishing the staged stores"]);
    }

    #[cfg(unix)]
    #[test]
    fn successful_child_returns_done() {
        let dir = tempdir().unwrap();
        let program = script(
            dir.path(),
            r#"echo '{"type":"result","status":"Import complete","report":{}}'
exit 0"#,
        );
        assert_eq!(
            run_import(&program, ImportMode::Import, None, &mut |_| {}),
            ImportOutcome::Done { status: "Import complete".into(), report: Box::default() }
        );
    }

    #[cfg(unix)]
    #[test]
    fn refusing_child_returns_refusal() {
        let dir = tempdir().unwrap();
        let program = script(dir.path(), &["echo '", RUNNING, "'\nexit 1"].concat());
        assert_eq!(
            run_import(&program, ImportMode::Check, None, &mut |_| {}),
            ImportOutcome::Refused { code: "daemon_running".into(), message: "Quit Mixdog, including its daemon, before importing.".into() }
        );
    }

    #[cfg(unix)]
    #[test]
    fn noisy_child_keeps_last_diagnostic() {
        let dir = tempdir().unwrap();
        let program = script(
            dir.path(),
            r#"
            i=0
            while [ "$i" -lt 20000 ]; do
                echo "unexpected argument number $i" >&2
                i=$((i + 1))
            done
            echo '   ' >&2
            exit 2"#,
        );
        let ImportOutcome::Failed { message } = run_import(&program, ImportMode::Import, None, &mut |_| {}) else { panic!("expected failure") };
        assert!(message.ends_with("unexpected argument number 19999"));
        assert!(!message.contains("number 0"));
    }

    #[cfg(unix)]
    #[test]
    fn missing_program_reports_spawn_error() {
        let dir = tempdir().unwrap();
        let program = dir.path().join("missing");
        let error = Command::new(&program).output().unwrap_err();
        assert_eq!(run_import(&program, ImportMode::Check, None, &mut |_| {}), ImportOutcome::Failed { message: error.to_string() });
    }

    #[cfg(unix)]
    #[test]
    fn child_receives_exact_check_arguments() {
        let dir = tempdir().unwrap();
        let program = script(
            dir.path(),
            r#"printf '%s\n' "$@" > "$0.args"
exit 0"#,
        );
        run_import(&program, ImportMode::Check, None, &mut |_| {});
        assert_eq!(fs::read_to_string(dir.path().join("coyd.args")).unwrap(), "import-mixdog\n--check\n--json\n");
    }

    #[test]
    fn check_arguments() {
        assert_eq!(import_args(ImportMode::Check, None), ["import-mixdog", "--check", "--json"]);
        assert_eq!(import_args(ImportMode::Check, Some(Path::new("/old home"))), ["import-mixdog", "--from", "/old home", "--check", "--json"]);
    }

    #[test]
    fn import_arguments() {
        assert_eq!(import_args(ImportMode::Import, None), ["import-mixdog", "--json"]);
        assert_eq!(import_args(ImportMode::Import, Some(Path::new("/old home"))), ["import-mixdog", "--from", "/old home", "--json"]);
    }

    #[test]
    fn abandon_arguments() {
        assert_eq!(import_args(ImportMode::Abandon, None), ["import-mixdog", "--abandon", "--json"]);
        assert_eq!(import_args(ImportMode::Abandon, Some(Path::new("/old home"))), ["import-mixdog", "--from", "/old home", "--abandon", "--json"]);
    }

    #[test]
    fn refusal_catalog_matches_codes_in_order() {
        let expected = [
            ("daemon_running", "Mixdog is still running", false),
            ("source_locked", "Mixdog is still running", true),
            ("postmaster_running", "Mixdog's memory server is still running", false),
            ("discovery", "Mixdog's status could not be read", true),
            ("rewrite_pending", "Mixdog has unfinished work", false),
            ("migration_incomplete", "Mixdog has not finished updating", false),
            ("state_version", "This Mixdog is newer than Coy", true),
            ("ledger_version", "This Mixdog is newer than Coy", true),
            ("coy_not_empty", "Coy already has data", true),
            ("coy_migration_unfinished", "Coy's own update did not finish", false),
            ("already_imported", "Your Mixdog data is already in Coy", false),
            ("coy_locked", "Coy is already running", true),
            ("source_missing", "Mixdog's folder was not found", true),
            ("overlap", "The two folders overlap", false),
            ("unsafe_path", "A folder is a link", true),
            ("source_changed", "Mixdog changed during the copy", true),
            ("different_roots", "The unfinished import used other folders", false),
            ("publish_started", "The import can no longer be abandoned", false),
            ("no_import", "There is no unfinished import", false),
            ("executor", "The import could not start", true),
            ("import_failed", "The import failed", true),
        ];
        assert_eq!(REFUSAL_CODES, expected.map(|row| row.0));
        for (code, title, show) in expected {
            let copy = refusal_copy(code);
            assert_eq!(copy.title, title);
            assert_eq!(copy.show_message, show);
            assert!(!copy.advice.is_empty());
        }
    }

    #[test]
    fn refusal_advice_matches_catalog() {
        assert_eq!(refusal_copy("daemon_running").advice, "Quit Mixdog, including its background service, then try again.");
        assert_eq!(refusal_copy("state_version").advice, "Update Coy, then try again. Nothing was copied.");
        assert_eq!(refusal_copy("publish_started").advice, "Files have already moved into Coy. Finish the import instead.");
    }

    #[test]
    fn unknown_refusal_uses_import_failed() {
        assert_eq!(refusal_copy("future_code"), refusal_copy("import_failed"));
    }

    #[test]
    fn running_and_locked_share_title() {
        assert_eq!(refusal_copy("daemon_running").title, refusal_copy("source_locked").title);
    }
}
