use std::fs::{self, File};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use mixdog_app_protocol::v2::reach::ReachWay;
use mixdog_reach_wire::clean_name;
use serde::{Deserialize, Serialize};

use super::{AssociationId, KeyDigest};

/// Times in this file are seconds since the Unix epoch.
pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub endpoint: SocketAddr,
    /// None for an address from the invitation that has not answered yet.
    pub last_worked: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Association {
    pub id: AssociationId,
    pub host: KeyDigest,
    pub host_name: Option<String>,
    pub name: Option<String>,
    pub addresses: Vec<Address>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ways: Vec<ReachWay>,
    pub paired_at: u64,
    pub last_online: Option<u64>,
}

impl Association {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().or(self.host_name.as_deref()).unwrap_or(self.id.as_str())
    }

    pub(super) fn worked(&mut self, endpoint: SocketAddr, at: u64) {
        self.addresses.retain(|address| address.endpoint != endpoint);
        self.addresses.insert(0, Address { endpoint, last_worked: Some(at) });
        // A roaming host can have a new address every day. Keep eight successes and every untried invitation address.
        let mut successes = 0;
        self.addresses.retain(|address| {
            if address.last_worked.is_none() {
                return true;
            }
            successes += 1;
            successes <= 8
        });
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("the host file: {0}")]
    File(#[from] io::Error),
    #[error("no such host")]
    Missing,
    #[error("the id already belongs to another host")]
    Conflict,
    #[error("the host file is of version {0}")]
    Version(u64),
    #[error("the host file is damaged")]
    Damaged,
}

#[derive(Debug)]
pub struct Problem {
    pub saved_as: PathBuf,
    pub why: StoreError,
}

const VERSION: u64 = 1;

#[derive(Serialize, Deserialize)]
struct Book {
    version: u64,
    hosts: Vec<Association>,
}

/// Held while a file of `folder` is read and replaced. The lock is on the folder: one on the file would protect the old copy.
pub(crate) fn lock_folder(folder: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        let folder = File::open(folder)?;
        rustix::fs::flock(&folder, rustix::fs::FlockOperation::LockExclusive)?;
        Ok(folder)
    }
    #[cfg(not(unix))]
    {
        let lock = File::options().create(true).truncate(false).read(true).write(true).open(folder.join("hosts.lock"))?;
        lock.lock()?;
        Ok(lock)
    }
}

/// The beginning of the name that the next version of the file at `path` has until it is whole.
fn unfinished(path: &Path) -> String {
    format!("{}.", path.file_name().unwrap_or_default().to_string_lossy())
}

/// Puts `value` in the place of the file at `path` in `folder`, whole or not at all.
pub(crate) fn replace(folder: &Path, path: &Path, value: &impl Serialize) -> io::Result<()> {
    let mut next = tempfile::Builder::new().prefix(&unfinished(path)).tempfile_in(folder)?;
    serde_json::to_writer(&mut next, value).map_err(io::Error::other)?;
    next.flush()?;
    next.as_file().sync_all()?;
    next.persist(path).map_err(|error| error.error)?;
    #[cfg(unix)]
    File::open(folder)?.sync_all()?;
    Ok(())
}

/// Takes away what a [`replace`] of the file at `path` left when the app was ended in the middle of it. Nobody else may be replacing it now.
pub(crate) fn remove_unfinished(folder: &Path, path: &Path) {
    let begins = unfinished(path);
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&begins) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Each change reads the current file under the same lock as the rename. Locking the file itself would protect the old
/// copy, not the name to which the next writer comes.
#[derive(Clone, Debug)]
pub struct Hosts {
    folder: PathBuf,
}

impl Hosts {
    pub fn open(folder: impl AsRef<Path>) -> Result<(Self, Vec<Problem>), StoreError> {
        fs::create_dir_all(folder.as_ref())?;
        let store = Self { folder: folder.as_ref().to_owned() };
        let _lock = store.lock()?;
        let mut problems = Vec::new();
        if let Err(why) = store.read() {
            // A retry or a newer app may still be able to read the file under its own name.
            match why {
                StoreError::Damaged => {}
                StoreError::Version(version) if version < VERSION => {}
                _ => return Err(why),
            }
            let saved_as = store.folder.join(format!("hosts.{}.bad", AssociationId::random().map_err(io::Error::other)?));
            fs::rename(store.path(), &saved_as)?;
            problems.push(Problem { saved_as, why });
        }
        Ok((store, problems))
    }

    fn lock(&self) -> io::Result<File> {
        lock_folder(&self.folder)
    }

    fn path(&self) -> PathBuf {
        self.folder.join("hosts.json")
    }

    fn read(&self) -> Result<Book, StoreError> {
        let bytes = match fs::read(self.path()) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Book { version: VERSION, hosts: Vec::new() }),
            result => result?,
        };
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| StoreError::Damaged)?;
        let version = value["version"].as_u64().ok_or(StoreError::Damaged)?;
        if version != VERSION {
            return Err(StoreError::Version(version));
        }
        serde_json::from_value(value).map_err(|_| StoreError::Damaged)
    }

    fn change(&self, edit: impl FnOnce(&mut Vec<Association>) -> Result<bool, StoreError>) -> Result<(), StoreError> {
        let lock = self.lock()?;
        let mut book = self.read()?;
        if edit(&mut book.hosts)? {
            replace(&self.folder, &self.path(), &book)?;
        }
        drop(lock);
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Association>, StoreError> {
        let _lock = self.lock()?;
        Ok(self.read()?.hosts)
    }

    pub fn get(&self, id: &str) -> Result<Association, StoreError> {
        self.list()?.into_iter().find(|host| host.id.as_str() == id).ok_or(StoreError::Missing)
    }

    pub fn add(&self, mut host: Association) -> Result<(), StoreError> {
        self.change(|hosts| {
            if hosts.iter().any(|old| old.id == host.id && old.host != host.host) {
                return Err(StoreError::Conflict);
            }
            if let Some(old) = hosts.iter_mut().find(|old| old.host == host.host) {
                host.name = host.name.or_else(|| old.name.take());
                *old = host;
            } else {
                hosts.push(host);
            }
            Ok(true)
        })
    }

    /// An empty name goes back to the one the host gave.
    pub fn rename(&self, id: &str, name: &str) -> Result<(), StoreError> {
        self.change(|hosts| {
            let host = hosts.iter_mut().find(|host| host.id.as_str() == id).ok_or(StoreError::Missing)?;
            host.name = clean_name(name);
            Ok(true)
        })
    }

    pub fn remove(&self, id: &str) -> Result<(), StoreError> {
        self.change(|hosts| {
            let at = hosts.iter().position(|host| host.id.as_str() == id).ok_or(StoreError::Missing)?;
            hosts.remove(at);
            Ok(true)
        })
    }

    pub(super) fn ways(&self, id: &AssociationId, key: KeyDigest, ways: Vec<ReachWay>) -> Result<(), StoreError> {
        self.change(|hosts| {
            let host = hosts.iter_mut().find(|host| host.id == *id && host.host == key).ok_or(StoreError::Missing)?;
            if host.ways == ways {
                return Ok(false);
            }
            host.ways = ways;
            Ok(true)
        })
    }

    pub(super) fn online(&self, id: &AssociationId, key: KeyDigest, endpoint: SocketAddr, at: u64) -> Result<(), StoreError> {
        self.change(|hosts| {
            let host = hosts.iter_mut().find(|host| host.id == *id && host.host == key).ok_or(StoreError::Missing)?;
            if host.addresses.first().is_some_and(|a| a.endpoint == endpoint) && host.last_online.is_some_and(|last| at >= last && at - last < 60) {
                return Ok(false);
            }
            host.worked(endpoint, at);
            host.last_online = Some(at);
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(n: u8) -> Association {
        Association {
            id: AssociationId::random().unwrap(),
            host: KeyDigest::from_bytes([n; 32]),
            host_name: Some("Host".into()),
            name: None,
            addresses: vec![],
            ways: Vec::new(),
            paired_at: 1,
            last_online: None,
        }
    }

    #[test]
    fn a_torn_file_and_an_old_version_are_kept_apart() {
        let folder = tempfile::tempdir().unwrap();
        for bytes in ["{", r#"{"version":0}"#] {
            fs::write(folder.path().join("hosts.json"), bytes).unwrap();
            let (store, problems) = Hosts::open(folder.path()).unwrap();
            assert_eq!(problems.len(), 1);
            assert_eq!(matches!(problems[0].why, StoreError::Version(0)), bytes != "{");
            store.add(host(1)).unwrap();
            assert_eq!(fs::read_to_string(&problems[0].saved_as).unwrap(), bytes);
        }
    }

    #[test]
    fn an_unreadable_file_stays_in_place() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("hosts.json");
        fs::create_dir(&path).unwrap();
        assert!(matches!(Hosts::open(folder.path()), Err(StoreError::File(_))));
        assert!(path.is_dir());
    }

    #[test]
    fn a_newer_book_is_left_for_the_newer_app() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("hosts.json");
        let bytes = r#"{"version":2,"entries":[]}"#;
        fs::write(&path, bytes).unwrap();
        assert!(matches!(Hosts::open(folder.path()), Err(StoreError::Version(2))));
        assert_eq!(fs::read_to_string(path).unwrap(), bytes);
    }

    #[test]
    fn two_writers_keep_each_others_changes_and_a_late_connection_cannot_restore_a_removed_host() {
        let folder = tempfile::tempdir().unwrap();
        let a = Hosts::open(folder.path()).unwrap().0;
        let b = Hosts::open(folder.path()).unwrap().0;
        let first = host(1);
        std::thread::scope(|scope| {
            scope.spawn(|| a.add(first.clone()).unwrap());
            scope.spawn(|| b.add(host(2)).unwrap());
        });
        assert_eq!(a.list().unwrap().len(), 2);
        let id = first.id.as_str();
        a.rename(id, "Home").unwrap();
        let online = |at| b.online(&first.id, first.host, "127.0.0.1:10".parse().unwrap(), at);
        online(10).unwrap();
        online(69).unwrap();
        assert_eq!(b.get(id).unwrap().last_online, Some(10));
        online(70).unwrap();
        assert_eq!(a.get(id).unwrap().last_online, Some(70));
        assert_eq!(b.get(id).unwrap().display_name(), "Home");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(a.path()).unwrap().permissions().mode() & 0o077, 0);
        }
        a.remove(id).unwrap();
        assert!(matches!(online(130), Err(StoreError::Missing)));
    }
}
