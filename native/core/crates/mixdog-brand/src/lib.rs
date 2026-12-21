//! Coy’s publication and shared runtime identities (ADR 0007).

pub const PRODUCT_NAME: &str = "Coy";
pub const PRODUCT_SLUG: &str = "coy";

/// Settings and environment contracts between Coy programs.
pub const ENV_PREFIX: &str = "COY_";
/// The terminal program, without the platform suffix.
pub const CLI_BINARY: &str = "coy";
/// The daemon, without the platform suffix.
pub const DAEMON_BINARY: &str = "coyd";
/// The SSH prompt helper, without the platform suffix.
pub const ASKPASS_BINARY: &str = "coy-askpass";
/// Under the person's home folder.
pub const DATA_FOLDER: &str = ".coy";
/// Under a project's root.
pub const PROJECT_FOLDER: &str = ".coy";
/// Mixdog's project folder, read only when Coy has no such entry.
pub const MIXDOG_PROJECT_FOLDER: &str = ".mixdog"; // brand-keep: Mixdog's folder, read only
/// Under the temp folder, and under %LOCALAPPDATA% on Windows.
pub const RUNTIME_FOLDER: &str = "coy";
/// The service under which accounts are stored.
pub const KEYCHAIN_SERVICE: &str = "coy";
/// Windows taskbar grouping of the core and its helpers.
pub const APP_USER_MODEL_ID: &str = "io.github._115dkk.coy.desktop";
/// The GNOME Shell extension and its exported D-Bus object.
pub const GNOME_UUID: &str = "coy-windows@115dkk.github.io";
pub const GNOME_INTERFACE: &str = "io.github._115dkk.coy.Windows";
pub const GNOME_PATH: &str = "/io/github/_115dkk/coy/Windows";

/// `coy-<uid>` under the Unix temporary folder.
pub fn discovery_folder_name(uid: u32) -> String {
    format!("{RUNTIME_FOLDER}-{uid}")
}

pub mod project {
    use std::path::{Path, PathBuf};

    /// Prefer the Coy entry, then the Mixdog entry, else return the missing Coy path.
    /// A dangling link or a permission error must not expose a lower-priority setting.
    #[allow(clippy::disallowed_methods, reason = "the caller probes project files on its filesystem lane")]
    pub fn entry_to_read(root: &Path, entry: impl AsRef<Path>) -> PathBuf {
        let own = entry_to_write(root, &entry);
        let absent = |path: &Path| path.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        // An ancestor walk can reach home. The personal data folder is never a project fallback.
        if !absent(&own) || std::env::home_dir().as_deref() == Some(root) {
            return own;
        }
        let legacy = root.join(super::MIXDOG_PROJECT_FOLDER).join(entry);
        if absent(&legacy) { own } else { legacy }
    }

    /// Writes always go to the project's Coy folder, even if a read would fall back.
    pub fn entry_to_write(root: &Path, entry: impl AsRef<Path>) -> PathBuf {
        root.join(super::PROJECT_FOLDER).join(entry)
    }
}

macro_rules! repository {
    () => {
        "115dkk/coy"
    };
}

pub const REPOSITORY: &str = repository!();
pub const HOMEPAGE: &str = concat!("https://github.com/", repository!());
pub const ISSUES_URL: &str = concat!("https://github.com/", repository!(), "/issues");
pub const NEW_ISSUE_URL: &str = concat!("https://github.com/", repository!(), "/issues/new");
pub const RELEASES_PAGE: &str = concat!("https://github.com/", repository!(), "/releases");
/// Unlike `/releases/latest`, this includes pre-releases. Anonymous callers do not see drafts.
pub const RELEASES_API_URL: &str = concat!("https://api.github.com/repos/", repository!(), "/releases?per_page=30");

pub fn release_page(tag: &str) -> String {
    format!("{RELEASES_PAGE}/tag/{tag}")
}

pub fn release_asset_url(tag: &str, asset: &str) -> String {
    format!("{RELEASES_PAGE}/download/{tag}/{asset}")
}

pub fn user_agent(version: &str) -> String {
    format!("{PRODUCT_SLUG}/{version}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_urls_agree_with_the_repository() {
        assert_eq!(HOMEPAGE, format!("https://github.com/{REPOSITORY}"));
        assert_eq!(ISSUES_URL, format!("{HOMEPAGE}/issues"));
        assert_eq!(NEW_ISSUE_URL, format!("{ISSUES_URL}/new"));
        assert_eq!(RELEASES_PAGE, format!("{HOMEPAGE}/releases"));
        assert_eq!(RELEASES_API_URL, format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=30"));
    }

    #[test]
    fn release_links_use_the_tag_as_given() {
        assert_eq!(release_page("v0.1.0-pre.3"), format!("{RELEASES_PAGE}/tag/v0.1.0-pre.3"));
        assert_eq!(release_asset_url("v0.2.0", "server.tgz"), format!("{RELEASES_PAGE}/download/v0.2.0/server.tgz"));
    }

    #[test]
    fn user_agent_names_the_running_version() {
        assert_eq!(PRODUCT_NAME.to_lowercase(), PRODUCT_SLUG);
        assert_eq!(user_agent("0.1.0-pre.3"), "coy/0.1.0-pre.3");
    }

    #[test]
    fn shared_names_are_distinct_from_upstream() {
        assert_eq!(discovery_folder_name(42), "coy-42");
        assert_eq!([CLI_BINARY, DAEMON_BINARY, ASKPASS_BINARY], ["coy", "coyd", "coy-askpass"]);
        assert_eq!(ENV_PREFIX, "COY_");
        assert_eq!(KEYCHAIN_SERVICE, PRODUCT_SLUG);
        assert_ne!(PROJECT_FOLDER, MIXDOG_PROJECT_FOLDER);
    }

    #[test]
    #[allow(clippy::disallowed_methods, reason = "private test fixture")]
    fn project_fallback_is_per_entry_and_read_only() {
        use std::fs;
        use std::hash::{DefaultHasher, Hash, Hasher};
        let root = std::env::temp_dir().join(format!("coy-brand-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let legacy = root.join(MIXDOG_PROJECT_FOLDER);
        let fingerprint = || {
            let mut hash = DefaultHasher::new();
            for file in fs::read_dir(&legacy).unwrap() {
                let file = file.unwrap();
                file.file_name().hash(&mut hash);
                fs::read(file.path()).unwrap().hash(&mut hash);
            }
            hash.finish()
        };
        let own = root.join(PROJECT_FOLDER).join("project.id");
        assert_eq!(project::entry_to_read(&root, "project.id"), own);
        fs::create_dir(&legacy).unwrap();
        fs::write(legacy.join("project.id"), b"original").unwrap();
        let before = fingerprint();
        fs::create_dir(root.join(PROJECT_FOLDER)).unwrap();
        fs::write(project::entry_to_write(&root, "hooks.json"), "{}").unwrap();
        assert_eq!(project::entry_to_read(&root, "project.id"), legacy.join("project.id"));
        fs::write(project::entry_to_write(&root, "project.id"), b"new").unwrap();
        assert_eq!(project::entry_to_read(&root, "project.id"), own);
        assert_eq!(fingerprint(), before);
        fs::remove_dir_all(root).unwrap();
    }
}
