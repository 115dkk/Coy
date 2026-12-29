//! The cookies that the person's own Firefox keeps for one site (seen in Firefox ESR 153.9, December 2026).
//!
//! Firefox goes on running and holds its database for itself. So the database is copied together with what has not found its way into it
//! yet (`cookies.sqlite-wal`), and the copy is read. Nothing is written into Firefox's folder.

use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::SystemTime;

use mixdog_app_protocol::v2::browser_sign_ins::CookieSameSite;
use mixdog_app_protocol::v2::browser_sign_ins::HostBrowserSignInCookie;
use mixdog_fsio as fs;
use mixdog_fsio::ReadProof;
use mixdog_fsio::WriteProof;
#[allow(clippy::disallowed_types, reason = "Firefox's own database, of which a maintenance-lane job reads a copy")]
use rusqlite::Connection;
use rusqlite::OpenFlags;
use rusqlite::Row;
use zeroize::Zeroizing;

const STORE: &str = "cookies.sqlite";
const LATEST: &str = "cookies.sqlite-wal";
/// The folder of a copy is called so, with letters after it that are new each time.
pub(super) const COPY: &str = "read-";
/// Firefox may be moving rows from one file into the other while both are copied. So often is it tried again, and so long lies in between.
const TRIES: usize = 5;
const BETWEEN: Duration = Duration::from_millis(100);
/// A time above this is in milliseconds, which Firefox counts in today. It used to be seconds, and in those this is the year 5138.
const MILLISECONDS: i64 = 100_000_000_000;

/// Where the systems keep what belongs to the person.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// Linux: the person's folder and that of the settings (`XDG_CONFIG_HOME`).
    pub home: Option<PathBuf>,
    pub config: Option<PathBuf>,
    /// Windows: `%APPDATA%` and `%LOCALAPPDATA%`.
    pub roaming: Option<PathBuf>,
    pub local: Option<PathBuf>,
}

impl Places {
    pub fn of_this_computer() -> Self {
        let folder = |name| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
        if cfg!(windows) {
            Self { roaming: folder("APPDATA"), local: folder("LOCALAPPDATA"), ..Self::default() }
        } else {
            let home = dirs::home_dir();
            Self { config: folder("XDG_CONFIG_HOME").or_else(|| Some(home.as_ref()?.join(".config"))), home, ..Self::default() }
        }
    }

    /// Every folder that a Firefox may keep its profiles in, whether or not it is there.
    fn folders(&self, lane: &impl ReadProof) -> Vec<PathBuf> {
        let mut folders = Vec::new();
        if let Some(home) = &self.home {
            // Firefox itself, that of the snap and that of the flatpak.
            for own in [home.clone(), home.join("snap/firefox/common"), home.join("snap/firefox/current"), home.join(".var/app/org.mozilla.firefox")] {
                folders.push(own.join(".mozilla/firefox"));
                folders.push(own.join(".config/mozilla/firefox"));
                folders.push(own.join("config/mozilla/firefox"));
            }
        }
        folders.extend(self.config.iter().map(|config| config.join("mozilla/firefox")));
        folders.extend(self.roaming.iter().map(|roaming| roaming.join("Mozilla/Firefox")));
        // The Microsoft Store's own copy is shut off from the others.
        if let Some(packages) = self.local.as_ref().map(|local| local.join("Packages"))
            && let Ok(entries) = fs::read_dir(lane, packages)
        {
            let firefox = entries.flatten().filter(|entry| entry.file_name().to_string_lossy().starts_with("Mozilla.Firefox_"));
            folders.extend(firefox.map(|entry| entry.path().join("LocalCache/Roaming/Mozilla/Firefox")));
        }
        folders
    }

    /// The profile that Firefox used last, of those that it opens by itself.
    pub(super) fn profile(&self, lane: &impl ReadProof) -> Option<PathBuf> {
        let mut found: Option<(SystemTime, PathBuf)> = None;
        for folder in self.folders(lane) {
            let Ok(list) = fs::read(lane, folder.join("profiles.ini")) else { continue };
            for profile in opened_by_itself(&folder, &String::from_utf8_lossy(&list)) {
                if let Some(at) = written(lane, &profile)
                    && found.as_ref().is_none_or(|(before, _)| at > *before)
                {
                    found = Some((at, profile));
                }
            }
        }
        found.map(|(_, profile)| profile)
    }
}

/// When a cookie was last kept there. None: it has no store of cookies.
fn written(lane: &impl ReadProof, profile: &Path) -> Option<SystemTime> {
    let at = |name: &str| fs::metadata(lane, profile.join(name)).ok().filter(|file| file.is_file())?.modified().ok();
    let store = at(STORE)?;
    Some(at(LATEST).map_or(store, |latest| latest.max(store)))
}

/// The profiles that `profiles.ini` names as those of an installed Firefox (`[Install…]`). `Default=1` of a `[Profile…]` counts only where
/// there is no such section, in the file of a Firefox before version 67: since then it stands at a profile that nobody uses.
fn opened_by_itself(folder: &Path, list: &str) -> Vec<PathBuf> {
    let (mut installs, mut chosen, mut others) = (Vec::new(), Vec::new(), Vec::new());
    let mut section = "";
    let (mut path, mut default) = (None, None);
    // The end of the file ends its last section too.
    for line in list.lines().map(str::trim).chain(["[]"]) {
        if let Some(next) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            let (path, default) = (Option::take(&mut path), Option::take(&mut default));
            // A whole path takes the place of the folder.
            let place = |path: &str| folder.join(path);
            if section.starts_with("Install") {
                installs.extend(default.map(place));
            } else if section.starts_with("Profile") {
                let list = if default == Some("1") { &mut chosen } else { &mut others };
                list.extend(path.map(place));
            }
            section = next;
        } else if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "Path" => path = Some(value.trim()),
                "Default" => default = Some(value.trim()),
                _ => {}
            }
        }
    }
    [installs, chosen, others].into_iter().find(|list| !list.is_empty()).unwrap_or_default()
}

/// A cookie as Firefox keeps it. Neither its value nor its name prints.
pub(crate) struct Cookie {
    /// Without the dot in front that says `whole`.
    host: String,
    /// It counts for everything below the host as well.
    whole: bool,
    name: Zeroizing<String>,
    value: Zeroizing<String>,
    path: String,
    /// In milliseconds since 1970.
    expires: i64,
    secure: bool,
    http_only: bool,
    same_site: Option<CookieSameSite>,
}

impl std::fmt::Debug for Cookie {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cookie").finish_non_exhaustive()
    }
}

impl Cookie {
    /// As an engine is given it. That copy lives as long as the request.
    pub fn wire(&self) -> HostBrowserSignInCookie {
        // An engine takes a cookie for an encrypted connection from no other address, and one for any connection from this too.
        let mut url = url::Url::parse(&format!("https://{}/", self.host)).ok();
        if let Some(url) = &mut url {
            url.set_path(&self.path);
        }
        HostBrowserSignInCookie {
            url: url.map(String::from).unwrap_or_default(),
            name: self.name.to_string(),
            value: self.value.to_string(),
            domain: self.whole.then(|| self.host.clone()),
            path: self.path.clone(),
            expires: self.expires,
            secure: self.secure,
            http_only: self.http_only,
            same_site: self.same_site,
        }
    }
}

/// Only the person can open it, and it goes with the value, whichever way out is taken.
fn own_folder(lane: &impl WriteProof, room: &Path) -> io::Result<tempfile::TempDir> {
    mixdog_statefile::create_private_dir_all(lane, room)?;
    let mut folder = tempfile::Builder::new();
    // On Windows it has the rights of the one it is in.
    #[cfg(unix)]
    folder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    folder.prefix(COPY).tempdir_in(room)
}

/// The lasting cookies of `site` and of everything below it, the ones used last at the end. `room` is a folder of the core's own.
///
/// What Firefox keeps for a container, or for a site inside another one, belongs to that place and stays there. What it keeps only until it
/// is closed is not in its files.
pub(super) fn cookies(lane: &impl WriteProof, profile: &Path, room: &Path, site: &str, now: i64) -> io::Result<Vec<Cookie>> {
    let copy = own_folder(lane, room)?;
    let mut left = TRIES;
    loop {
        left -= 1;
        let store = || fs::metadata(lane, profile.join(STORE)).and_then(|file| Ok((file.len(), file.modified()?)));
        let before = store()?;
        // That of a try before this one. Firefox may have none any more.
        let _ = fs::remove_file(lane, copy.path().join(LATEST));
        fs::copy(lane, profile.join(STORE), copy.path().join(STORE))?;
        match fs::copy(lane, profile.join(LATEST), copy.path().join(LATEST)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        // The two belong together as long as Firefox has moved nothing into the first of them meanwhile.
        if left == 0 || store()? == before {
            break;
        }
        fs::sleep(lane, BETWEEN);
    }
    // The error says nothing but its kind: its own words may quote a row.
    read(&copy.path().join(STORE), site, now).map_err(|error| io::Error::other(format!("the copy cannot be read ({:?})", error.sqlite_error_code())))
}

#[allow(clippy::disallowed_methods, clippy::disallowed_types, reason = "Firefox's own database, of which a maintenance-lane job reads a copy")]
fn read(store: &Path, site: &str, now: i64) -> rusqlite::Result<Vec<Cookie>> {
    // Not read-only: SQLite has to take the rows of the second file in first, for which it writes a third one beside them.
    let db = Connection::open_with_flags(store, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let columns: Vec<String> = db.prepare("PRAGMA table_info(moz_cookies)")?.query_map([], |row| row.get(1))?.collect::<rusqlite::Result<_>>()?;
    // An older Firefox does not have all of them.
    let or = |name: &str, otherwise: &str| if columns.iter().any(|column| column == name) { name.to_owned() } else { otherwise.to_owned() };
    let mut statement = db.prepare(&format!(
        "SELECT host, name, value, path, expiry, isSecure, isHttpOnly, {} FROM moz_cookies \
         WHERE (host = ?1 OR substr(host, -length(?2)) = ?2) AND {} = '' AND {} = 0 ORDER BY {}",
        or("sameSite", "256"),
        or("originAttributes", "''"),
        or("isPartitionedAttributeSet", "0"),
        or("lastAccessed", "rowid"),
    ))?;
    let rows = statement.query_map((site, format!(".{site}")), cookie)?;
    // One that is no text is no cookie that a site could have set.
    Ok(rows.flatten().filter(|cookie| cookie.expires > now).collect())
}

fn cookie(row: &Row<'_>) -> rusqlite::Result<Cookie> {
    let host: String = row.get(0)?;
    let expires: i64 = row.get(4)?;
    let secure = row.get(5)?;
    let same_site = match row.get::<_, i64>(7)? {
        // Before Firefox could keep that a site had not said it, it kept this. A site that says it has to say `Secure` too.
        0 if secure => Some(CookieSameSite::None),
        1 => Some(CookieSameSite::Lax),
        2 => Some(CookieSameSite::Strict),
        _ => None,
    };
    Ok(Cookie {
        whole: host.starts_with('.'),
        host: host.trim_start_matches('.').to_owned(),
        name: Zeroizing::new(row.get(1)?),
        value: Zeroizing::new(row.get(2)?),
        path: row.get(3)?,
        expires: if expires > MILLISECONDS { expires } else { expires.saturating_mul(1000) },
        secure,
        http_only: row.get(6)?,
        same_site,
    })
}

#[cfg(test)]
#[path = "firefox_tests.rs"]
pub(crate) mod tests;
