#![allow(clippy::disallowed_types, reason = "a test writes the database of its Firefox")]

use mixdog_fsio::Unlaned;

use super::*;

/// As Firefox ESR 153.9 made it on Linux (2026-12-29): the profile in use is that of the section `[Install…]`, and `Default=1` stands at
/// one that is empty.
const LIST: &str = "[Profile1]\nName=default\nIsRelative=1\nPath=nee95ldl.default\nDefault=1\n\n[Profile0]\nName=default-esr\nIsRelative=1\n\
    Path=58lbq2ue.default-esr\n\n[General]\nStartWithLastProfile=1\nVersion=2\n\n[InstallCF0A1AAF2B2A2062]\nDefault=58lbq2ue.default-esr\nLocked=1\n";
const IN_USE: &str = "58lbq2ue.default-esr";
/// The same Firefox's own words for its table.
const TABLE: &str = "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '', name TEXT, value TEXT, host TEXT, \
    path TEXT, expiry INTEGER, lastAccessed INTEGER, creationTime INTEGER, isSecure INTEGER, isHttpOnly INTEGER, inBrowserElement INTEGER DEFAULT 0, \
    sameSite INTEGER DEFAULT 0, schemeMap INTEGER DEFAULT 0, isPartitionedAttributeSet INTEGER DEFAULT 0, updateTime INTEGER, \
    CONSTRAINT moz_uniqueid UNIQUE (name, host, path, originAttributes))";
/// Before partitioned cookies and before a site's silence about `SameSite` was kept.
const OLD_TABLE: &str = "CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '', name TEXT, value TEXT, host TEXT, \
    path TEXT, expiry INTEGER, lastAccessed INTEGER, creationTime INTEGER, isSecure INTEGER, isHttpOnly INTEGER, inBrowserElement INTEGER DEFAULT 0, \
    sameSite INTEGER DEFAULT 0, rawSameSite INTEGER DEFAULT 0, CONSTRAINT moz_uniqueid UNIQUE (name, host, path, originAttributes))";
const NOW: i64 = 1_798_556_907_975;
const LATER: i64 = NOW + 86_400_000;

/// Writes a store of cookies into `profile`: `kept` lies in the database, `latest` only in the file beside it, as while Firefox runs.
fn store(profile: &Path, table: &str, version: u32, kept: &[&str], latest: &[&str]) {
    fs::create_dir_all(&Unlaned, profile).unwrap();
    let work = tempfile::tempdir().unwrap();
    let file = work.path().join(STORE);
    let db = Connection::open(&file).unwrap();
    db.execute_batch(&format!("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; {table}; PRAGMA user_version={version};")).unwrap();
    let insert = |rows: &[&str]| rows.iter().for_each(|row| db.execute_batch(&format!("INSERT INTO moz_cookies {row};")).unwrap());
    insert(kept);
    db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    insert(latest);
    // It is open, so nothing moves from the second file into the first. The third one is not copied: Firefox has none.
    for name in [STORE, LATEST] {
        fs::copy(&Unlaned, work.path().join(name), profile.join(name)).unwrap();
    }
}

fn row(host: &str, name: &str, expiry: i64, more: &str, values: &str) -> String {
    format!(
        "(host, name, value, path, expiry, isSecure, isHttpOnly, lastAccessed{more}) VALUES ('{host}', '{name}', 'value-of-{name}', '/', {expiry}, 1, 1, 1{values})"
    )
}

/// A Firefox of this person's home that is signed in at `a.test`, and where it was made.
pub(crate) fn signed_in(home: &Path) -> Places {
    let folder = home.join(".config/mozilla/firefox");
    let rows = [row(".a.test", "user", LATER * 10, "", ""), row("www.a.test", "session", LATER * 10, "", ""), row("b.test", "other", LATER * 10, "", "")];
    store(&folder.join(IN_USE), TABLE, 17, &[], &rows.each_ref().map(String::as_str));
    fs::write(&Unlaned, folder.join("profiles.ini"), LIST).unwrap();
    Places { home: Some(home.to_owned()), config: Some(home.join(".config")), ..Places::default() }
}

struct Here {
    _folder: tempfile::TempDir,
    home: PathBuf,
    room: PathBuf,
}

impl Here {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        Self { home: folder.path().join("home"), room: folder.path().join("coy/sign-ins"), _folder: folder }
    }

    fn linux(&self) -> Places {
        Places { home: Some(self.home.clone()), config: Some(self.home.join(".config")), ..Places::default() }
    }

    fn read(&self, places: &Places, site: &str) -> io::Result<Vec<HostBrowserSignInCookie>> {
        let profile = places.profile(&Unlaned).expect("a profile");
        let read = cookies(&Unlaned, &profile, &self.room, site, NOW).map(|cookies| cookies.iter().map(Cookie::wire).collect());
        assert_eq!(fs::read_dir(&Unlaned, &self.room).unwrap().count(), 0, "no copy stays behind");
        read
    }
}

/// Makes `profile` the one that was written to at that second.
fn written_at(profile: &Path, second: u64) {
    for name in [STORE, LATEST] {
        let file = fs::File::options().append(true).open(&Unlaned, profile.join(name)).unwrap();
        file.set_modified(&Unlaned, SystemTime::UNIX_EPOCH + Duration::from_secs(second)).unwrap();
    }
}

fn names(cookies: &[HostBrowserSignInCookie]) -> Vec<&str> {
    cookies.iter().map(|cookie| cookie.name.as_str()).collect()
}

#[test]
fn the_profile_in_use_is_that_of_the_installed_firefox() {
    let here = Here::new();
    assert_eq!(here.linux().profile(&Unlaned), None, "there is no Firefox");
    let places = signed_in(&here.home);
    let folder = here.home.join(".config/mozilla/firefox");
    assert_eq!(places.profile(&Unlaned), Some(folder.join(IN_USE)));
    // The other one has no store. Where it gets one, it is still not the one that Firefox opens.
    store(&folder.join("nee95ldl.default"), TABLE, 17, &[], &[]);
    written_at(&folder.join(IN_USE), 1000);
    assert_eq!(places.profile(&Unlaned), Some(folder.join(IN_USE)));
}

#[test]
fn of_several_the_one_that_was_written_to_last_counts() {
    let here = Here::new();
    signed_in(&here.home);
    let new = here.home.join(".config/mozilla/firefox").join(IN_USE);
    // The folder that Firefox had before version 147, with two installations in it.
    let folder = here.home.join(".mozilla/firefox");
    let list = "[Install1]\nDefault=one.default\n[Install2]\nDefault=two.default\n[Profile0]\nPath=one.default\nIsRelative=1\n";
    for name in ["one.default", "two.default"] {
        store(&folder.join(name), TABLE, 17, &[], &[]);
    }
    fs::write(&Unlaned, folder.join("profiles.ini"), list).unwrap();
    let all = [new, folder.join("one.default"), folder.join("two.default")];
    for last in &all {
        all.iter().for_each(|profile| written_at(profile, if profile == last { 2000 } else { 1000 }));
        assert_eq!(here.linux().profile(&Unlaned).as_ref(), Some(last));
    }
    // What Firefox has just written stands in the second file alone.
    all.iter().for_each(|profile| written_at(profile, 1000));
    let latest = fs::File::options().append(true).open(&Unlaned, all[0].join(LATEST)).unwrap();
    latest.set_modified(&Unlaned, SystemTime::UNIX_EPOCH + Duration::from_secs(3000)).unwrap();
    assert_eq!(here.linux().profile(&Unlaned).as_ref(), Some(&all[0]));
}

#[test]
fn a_firefox_of_long_ago_has_its_default_and_no_installation() {
    let here = Here::new();
    let folder = here.home.join(".mozilla/firefox");
    let elsewhere = here.home.join("elsewhere");
    store(&folder.join("first"), TABLE, 17, &[], &[]);
    store(&elsewhere, TABLE, 17, &[], &[]);
    let list = |default: &str| format!("[Profile0]\nPath=first\nIsRelative=1\n{default}[Profile1]\nPath={}\nIsRelative=0\nDefault=1\n", elsewhere.display());
    fs::write(&Unlaned, folder.join("profiles.ini"), list("")).unwrap();
    assert_eq!(here.linux().profile(&Unlaned), Some(elsewhere));
}

#[test]
fn on_windows_firefox_may_come_from_the_store_or_from_mozilla() {
    let here = Here::new();
    let (roaming, local) = (here.home.join("Roaming"), here.home.join("Local"));
    let places = Places { roaming: Some(roaming.clone()), local: Some(local.clone()), ..Places::default() };
    let folders = [roaming.join("Mozilla/Firefox"), local.join("Packages/Mozilla.Firefox_n80bbvh6b1yt2/LocalCache/Roaming/Mozilla/Firefox")];
    for (folder, second) in folders.iter().zip([1000, 2000]) {
        store(&folder.join("Profiles/x.default-release"), TABLE, 17, &[], &[]);
        written_at(&folder.join("Profiles/x.default-release"), second);
        fs::write(&Unlaned, folder.join("profiles.ini"), "[Install308046B0AF4A39CB]\r\nDefault=Profiles/x.default-release\r\nLocked=1\r\n").unwrap();
        assert_eq!(places.profile(&Unlaned), Some(folder.join("Profiles/x.default-release")));
    }
}

#[test]
fn the_cookies_of_a_site_are_read_also_when_firefox_has_only_just_written_them() {
    let here = Here::new();
    let places = signed_in(&here.home);
    let found = here.read(&places, "a.test").unwrap();
    assert_eq!(names(&found), ["user", "session"]);
    let user = &found[0];
    assert_eq!((user.url.as_str(), user.domain.as_deref(), user.value.as_str()), ("https://a.test/", Some("a.test"), "value-of-user"));
    assert_eq!((user.expires, user.secure, user.http_only, user.path.as_str()), (LATER * 10, true, true, "/"));
    assert_eq!((found[1].url.as_str(), found[1].domain.as_deref()), ("https://www.a.test/", None), "it counts for this host alone");
    assert!(here.read(&places, "c.test").unwrap().is_empty());
    assert!(here.read(&places, "test").unwrap().len() == 3, "the reader takes any name. What a site is `site.rs` decides");
}

#[test]
fn what_is_not_the_sites_or_does_not_last_stays_with_firefox() {
    let here = Here::new();
    let folder = here.home.join(".mozilla/firefox");
    let all = [
        row("a.test", "kept", LATER, "", ""),
        row(".www.a.test", "below", LATER, "", ""),
        row("a.test", "container", LATER, ", originAttributes", ", '^userContextId=2'"),
        row("a.test", "inside", LATER, ", originAttributes, isPartitionedAttributeSet", ", '^partitionKey=%28https%2Cb.test%29', 1"),
        row("a.test", "marked", LATER, ", isPartitionedAttributeSet", ", 1"),
        row("a.test", "expired", NOW - 1, "", ""),
        row("nota.test", "neighbour", LATER, "", ""),
        row("a_test", "wildcard", LATER, "", ""),
        row("a.test.b.test", "elsewhere", LATER, "", ""),
    ];
    store(&folder.join("p"), TABLE, 17, &all.each_ref().map(String::as_str), &[]);
    fs::write(&Unlaned, folder.join("profiles.ini"), "[Install1]\nDefault=p\n").unwrap();
    assert_eq!(names(&here.read(&here.linux(), "a.test").unwrap()), ["kept", "below"]);
}

#[test]
fn a_site_that_says_nothing_of_other_sites_is_not_made_to_say_it() {
    let here = Here::new();
    let folder = here.home.join(".mozilla/firefox");
    let said = |name, number| row("a.test", name, LATER, ", sameSite", &format!(", {number}"));
    let all = [said("a", 0), said("b", 1), said("c", 2), said("d", 256)];
    store(&folder.join("p"), TABLE, 17, &all.each_ref().map(String::as_str), &[]);
    fs::write(&Unlaned, folder.join("profiles.ini"), "[Install1]\nDefault=p\n").unwrap();
    let found: Vec<_> = here.read(&here.linux(), "a.test").unwrap().iter().map(|cookie| cookie.same_site).collect();
    assert_eq!(found, [Some(CookieSameSite::None), Some(CookieSameSite::Lax), Some(CookieSameSite::Strict), None]);
}

#[test]
fn an_older_store_counts_in_seconds_and_lacks_columns() {
    let here = Here::new();
    let folder = here.home.join(".mozilla/firefox");
    let all = [row("a.test", "kept", LATER / 1000, "", ""), row("a.test", "expired", NOW / 1000 - 1, "", "")];
    store(&folder.join("p"), OLD_TABLE, 12, &all.each_ref().map(String::as_str), &[]);
    fs::write(&Unlaned, folder.join("profiles.ini"), "[Profile0]\nPath=p\nDefault=1\n").unwrap();
    let found = here.read(&here.linux(), "a.test").unwrap();
    assert_eq!((names(&found), found[0].expires), (vec!["kept"], LATER / 1000 * 1000));
}

#[test]
fn a_store_that_cannot_be_read_is_not_quoted_and_leaves_no_copy() {
    let here = Here::new();
    let places = signed_in(&here.home);
    let profile = places.profile(&Unlaned).unwrap();
    fs::write(&Unlaned, profile.join(STORE), "value-of-user, and no database").unwrap();
    fs::remove_file(&Unlaned, profile.join(LATEST)).unwrap();
    let error = here.read(&places, "a.test").unwrap_err().to_string();
    assert!(!error.contains("user"), "{error}");
}

#[test]
fn nothing_is_written_into_firefoxs_folder() {
    let here = Here::new();
    let places = signed_in(&here.home);
    let profile = places.profile(&Unlaned).unwrap();
    let look = || {
        let mut files: Vec<_> = fs::read_dir(&Unlaned, &profile).unwrap().map(|entry| entry.unwrap().path()).collect();
        files.sort();
        files.into_iter().map(|file| (fs::read(&Unlaned, &file).unwrap(), fs::metadata(&Unlaned, &file).unwrap().modified().unwrap(), file)).collect::<Vec<_>>()
    };
    let before = look();
    here.read(&places, "a.test").unwrap();
    assert!(look() == before && before.len() == 2);
}

#[cfg(unix)]
#[test]
fn nobody_else_can_open_the_copy() {
    use std::os::unix::fs::PermissionsExt;
    let here = Here::new();
    let copy = own_folder(&Unlaned, &here.room).unwrap();
    for folder in [here.room.as_path(), copy.path()] {
        assert_eq!(fs::metadata(&Unlaned, folder).unwrap().permissions().mode() & 0o777, 0o700);
    }
}

#[test]
fn a_cookie_is_not_printed() {
    let here = Here::new();
    let places = signed_in(&here.home);
    let all = cookies(&Unlaned, &places.profile(&Unlaned).unwrap(), &here.room, "a.test", NOW).unwrap();
    let printed = format!("{all:?}");
    assert!(!printed.contains("value") && !printed.contains("user") && !printed.contains("a.test"), "{printed}");
}
