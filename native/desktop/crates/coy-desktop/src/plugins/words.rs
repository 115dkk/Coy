//! Why the core did not take a plugin or a marketplace, in words for the person. The core answers with English sentences that are
//! written for who works on it, some with a path or the number of a process in them. They are sorted here into the few reasons that
//! a person can do something about. What none of them fits goes to the log, and the page says only that something went wrong.

use coy_i18n::Arg;
use gpui_kit::{App, SharedString};

use super::is_path;
use crate::strings::{t, t_with};

pub const SOURCES: &str = "Enter a Git address that ends in .git, owner/name for GitHub, or a folder on this computer.";

/// What is told: a catalog key where Coy has words for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    Words(&'static str),
    NoGit,
    Unknown,
}

impl Refusal {
    pub fn words(self, cx: &App) -> SharedString {
        match self {
            Refusal::Words(key) => t(cx, key),
            Refusal::NoGit => t_with(cx, "{{name}} was not found. Install it, then check again.", &[("name", Arg::Str("Git"))]),
            Refusal::Unknown => t(cx, "Something went wrong."),
        }
    }
}

const PRIVATE: &str =
    "There is no such repository, or it is private. Check the address. For a private one, sign in with Git on this computer first, then try again.";
const OFFLINE: &str = "The server cannot be reached. Check the address and the internet connection.";
const NO_BRANCH: &str = "The repository has no branch or tag with that name.";
const UNKNOWN_HOST: &str = "This computer does not know the SSH server yet. Connect to it once with ssh in a terminal, then try again.";
const GIT_FAILED: &str = "Git could not get the repository. Check the address, the internet connection and the settings of Git.";
const TOO_LARGE: &str = "It is larger than Coy accepts.";
const BUSY: &str = "Coy is still working on other plugins. Try again in a moment.";
const NOTHING_THERE: &str = "There is neither a plugin nor a marketplace at that address.";
const NAME_TAKEN: &str = "A marketplace with the same name was already added from another address. Remove that one first.";
pub const NO_MARKETPLACE: &str = "Its marketplace was removed, so it gets no more updates. Add the marketplace again to get them.";
const NOT_LISTED: &str = "The marketplace no longer has this plugin.";
const RENAMED: &str = "The marketplace has another name now. Remove it, then add it again.";
const LATER: &str = "A task was running, so Coy will try again later.";
const DISK_FULL: &str = "There is not enough space on the disk.";
const NOT_ALLOWED: &str = "Coy was not allowed to read or change a file.";
const INSTALLER: &str = "It is installed by a command or a package manager, which Coy does not run.";
const NO_FOLDER: &str = "Its folder is missing from the marketplace.";
const NO_ADDRESS: &str = "The marketplace gives an address for it that Coy cannot use.";
const MISTAKE: &str = "Its description file has a mistake, which only the publisher can correct.";

/// What the core's sentences have in them, the first that fits counts. `core_sentences` below holds them to the core's own.
const REASONS: [(&[&str], &str); 24] = [
    (&["plugin Git URLs must use"], "The address must begin with https:// or ssh://."),
    (&["plugin Git URLs must not contain"], "The address must not hold a user name or password."),
    (&["plugin source must be", "plugin Git URL is invalid", "expected owner/repo", "plugin URL/path is required"], SOURCES),
    (&["Repository not found or access denied"], PRIVATE),
    (&["Cannot reach the Git host"], OFFLINE),
    (&["branch or tag not found", "duplicate Git ref"], NO_BRANCH),
    (&["host key verification failed"], UNKNOWN_HOST),
    (&["timed out"], "The server did not respond in time."),
    (&["atomic lock", "queueFull"], BUSY),
    (&["os error 28", "os error 112"], DISK_FULL),
    (&["os error 13", "Access is denied"], NOT_ALLOWED),
    (&["exceeds ", "too large", "too many", "too deep", "excessively deep", "at most 2 MiB", "too much"], TOO_LARGE),
    (&["not a plugin:", "missing .claude-plugin/marketplace.json"], NOTHING_THERE),
    (&["marketplace name already registered", "source already registered"], NAME_TAKEN),
    (&["marketplace not registered", "marketplace source has changed"], NO_MARKETPLACE),
    (&["plugin no longer listed", "plugin not listed"], NOT_LISTED),
    (&["marketplace name changed"], RENAMED),
    (&["turn started"], LATER),
    (&["unsupported plugin source"], INSTALLER),
    (&["plugin source directory is missing", "plugin source is not a directory"], NO_FOLDER),
    (
        &[
            "expected github owner/repo",
            "relative source must start",
            "belong inside a Git source",
            "sha must be",
            "requested sha",
            "missing or invalid repo",
            "missing or invalid url",
            "missing or invalid path",
            "missing or invalid source",
            "unsafe plugin path",
        ],
        NO_ADDRESS,
    ),
    (
        &[
            "invalid .claude-plugin",
            "missing or invalid",
            "marketplace needs",
            "manifest",
            "marketplace hooks",
            "plugin version",
            "duplicate plugin name",
            "strict must",
            "marketplace or plugin name",
            "reserved marketplace name",
        ],
        MISTAKE,
    ),
    (&["Git failed", "Could not start Git", "Git: ", "Git tree", "Git entry", "Git SSH", "Git path"], GIT_FAILED),
    (&["not a regular file", "reparse points", "plugin file disappeared", "Permission denied"], NOT_ALLOWED),
];

pub fn refusal(message: &str) -> Refusal {
    if message.starts_with("Git was not found") || message.contains("program not found") {
        return Refusal::NoGit;
    }
    let fits = |parts: &[&str]| parts.iter().any(|part| message.contains(part));
    REASONS.iter().find(|(parts, _)| fits(parts)).map_or(Refusal::Unknown, |(_, key)| Refusal::Words(key))
}

/// [`refusal`] for the page. What Coy has no words for is kept in the log.
pub fn told(message: &str, cx: &App) -> SharedString {
    let refusal = refusal(message);
    if refusal == Refusal::Unknown {
        log::warn!("plugins: no words for: {message}");
    }
    refusal.words(cx)
}

/// [`told`] about `source`. A folder that is not there is named: the core then says only what a source may be.
pub fn told_of(message: &str, source: &str, cx: &App) -> SharedString {
    match refusal(message) {
        Refusal::Words(SOURCES) if is_path(source) => format!("{}: {source}", t(cx, "Not found")).into(),
        _ => told(message, cx),
    }
}

/// Why an entry of a marketplace cannot be installed. An entry that the core turns down for a reason of its own has a mistake in it.
pub fn cannot_be_installed(reason: &str) -> &'static str {
    match refusal(reason) {
        Refusal::Words(key) if [INSTALLER, NO_FOLDER, NO_ADDRESS, TOO_LARGE].contains(&key) => key,
        Refusal::Words(key) if [SOURCES, NO_BRANCH].contains(&key) => NO_ADDRESS,
        _ => MISTAKE,
    }
}

/// Whether somebody else has the core's list of marketplaces at the moment: another window or phone, or the core's own daily check.
pub fn is_busy(message: &str) -> bool {
    refusal(message) == Refusal::Words(BUSY)
}

#[allow(clippy::disallowed_methods, reason = "a test may wait")]
#[cfg(test)]
mod tests {
    use coy_i18n::{Locale, Strings};

    use super::*;

    #[test]
    fn a_source_that_is_not_taken_is_told_in_plain_words() {
        for (message, key) in [
            ("plugin source must be a Git URL, owner/repo, or existing local path", SOURCES),
            ("expected owner/repo or a credential-free HTTPS or SSH Git URL", SOURCES),
            ("plugin Git URLs must use HTTPS or SSH", "The address must begin with https:// or ssh://."),
            ("Repository not found or access denied. Check the URL and sign in with Git.", PRIVATE),
            ("Cannot reach the Git host. Check the address, network and proxy settings.", OFFLINE),
            ("Git branch or tag not found. Check the requested ref or commit.", NO_BRANCH),
            ("invalid or duplicate Git ref", NO_BRANCH),
            ("SSH host key verification failed. Verify the host in your SSH configuration.", UNKNOWN_HOST),
            ("Git failed. Check the repository address and your Git settings.", GIT_FAILED),
            ("Git timed out", "The server did not respond in time."),
            ("Git pack exceeds 256 MiB", TOO_LARGE),
            ("atomic lock contended (try-once): /data/plugins/marketplace-writer.lock [holder pid=3743 token=32 age=306ms live]", BUSY),
            ("not a plugin: no marketplace, plugin manifest, skills, hooks or MCP servers found", NOTHING_THERE),
            ("marketplace name already registered from another source", NAME_TAKEN),
            ("Git: No space left on device (os error 28)", DISK_FULL),
            ("Permission denied (os error 13)", NOT_ALLOWED),
        ] {
            assert_eq!(refusal(message), Refusal::Words(key), "{message}");
        }
        assert_eq!(refusal("Git was not found. Install Git and make sure it is on PATH."), Refusal::NoGit);
        assert_eq!(refusal("something of another day"), Refusal::Unknown);
    }

    #[test]
    fn a_plugin_that_got_no_update_says_why() {
        for (message, key) in [
            ("marketplace not registered: team-tools", NO_MARKETPLACE),
            ("the marketplace source has changed", NO_MARKETPLACE),
            ("plugin no longer listed", NOT_LISTED),
            ("plugin not listed: a@b", NOT_LISTED),
            ("marketplace name changed", RENAMED),
            ("turn started; plugin update deferred", LATER),
            ("invalid .claude-plugin/marketplace.json: expected value at line 1 column 1", MISTAKE),
        ] {
            assert_eq!(refusal(message), Refusal::Words(key), "{message}");
        }
    }

    #[test]
    fn an_entry_that_cannot_be_installed_has_one_of_a_few_reasons() {
        for (reason, key) in [
            ("unsupported plugin source: npm", INSTALLER),
            ("unsupported plugin source: command", INSTALLER),
            ("plugin source directory is missing or its link cannot be resolved inside the repository", NO_FOLDER),
            ("expected github owner/repo", NO_ADDRESS),
            ("expected owner/repo or a credential-free HTTPS or SSH Git URL", NO_ADDRESS),
            ("a relative source must start with ./", NO_ADDRESS),
            ("unsafe plugin path component: \"..\"", NO_ADDRESS),
            ("sha must be a full 40-character lowercase Git commit ID", NO_ADDRESS),
            ("missing or invalid url", NO_ADDRESS),
            ("missing or invalid name", MISTAKE),
            ("conflicting manifests with strict: false", MISTAKE),
            ("invalid marketplace or plugin name: \"a b\"", MISTAKE),
            ("invalid .claude-plugin/plugin.json: EOF", MISTAKE),
            ("a reason of another day", MISTAKE),
        ] {
            assert_eq!(cannot_be_installed(reason), key, "{reason}");
        }
    }

    /// The sentences are the core's, and change there without a word to the desktop.
    #[test]
    fn the_core_still_says_what_is_looked_for() {
        let core = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../core/crates");
        let files = ["mixdog-mcp/src/plugin_admin.rs", "mixdog-mcp/src/marketplaces.rs", "mixdog-statefile/src/lock.rs"].map(str::to_owned);
        let parts = ["catalog", "files", "git", "install", "updates"].map(|name| format!("mixdog-mcp/src/marketplaces/{name}.rs"));
        let read = |file: String| std::fs::read_to_string(format!("{core}/{file}"));
        // The shared build tree and an archive of the desktop alone may be without the core's sources, or with older ones.
        let Ok(text) = files.into_iter().chain(parts).map(read).collect::<Result<String, _>>() else { return };
        // Made there from parts, or by the system.
        let made = ["os error", "Access is denied", "queueFull", "missing .claude-plugin", "invalid .claude-plugin", "missing or invalid", "Permission denied"];
        let looked_for = REASONS.iter().flat_map(|(parts, _)| *parts).filter(|part| !made.iter().any(|made| part.starts_with(made)));
        let gone: Vec<_> = looked_for.filter(|part| !text.contains(**part)).collect();
        assert!(gone.is_empty(), "{gone:?}");
    }

    #[test]
    fn the_words_kept_in_the_table_are_in_the_catalogs() {
        let ko = Strings::new(Locale::Ko);
        for (_, key) in REASONS {
            assert_ne!(ko.t(key), key);
        }
    }
}
