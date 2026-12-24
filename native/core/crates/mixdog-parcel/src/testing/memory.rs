//! A source and a store in memory.

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use crate::clean_file_name;
use crate::ends::Held;
use crate::ends::Landed;
use crate::ends::Source;
use crate::ends::Store;
use crate::offer::Facts;
use crate::offer::From;
use crate::offer::Offer;
use crate::offer::OfferId;
use crate::offer::Stamp;
use crate::other_name;
use crate::volume::Volume;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A file on the sending side that a test can write to at any time. Clones are the same file.
#[derive(Clone)]
pub struct MemoryFile(Arc<Mutex<Version>>);

/// What another program does to a file.
type Change = Box<dyn FnOnce(&mut Vec<u8>) + Send>;

struct Version {
    bytes: Vec<u8>,
    written_at: u64,
    /// The end of the last read.
    read_to: u64,
    /// Every read fails.
    broken: bool,
    /// Done just before the read that reaches so far.
    at_read: Option<(u64, Change)>,
}

impl MemoryFile {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(Arc::new(Mutex::new(Version { bytes: bytes.into(), written_at: 1, read_to: 0, broken: false, at_read: None })))
    }

    /// Changes the bytes as a program would: the time of the change moves too.
    pub fn write(&self, change: impl FnOnce(&mut Vec<u8>)) {
        let mut version = lock(&self.0);
        change(&mut version.bytes);
        version.written_at += 1;
    }

    /// Changes the bytes and hides it from the facts, as a clock that was set back does.
    pub fn write_unseen(&self, change: impl FnOnce(&mut Vec<u8>)) {
        change(&mut lock(&self.0).bytes);
    }

    /// Writes to the file just before the byte at `at` is read.
    pub fn write_at_read(&self, at: u64, change: impl FnOnce(&mut Vec<u8>) + Send + 'static) {
        lock(&self.0).at_read = Some((at, Box::new(change)));
    }

    pub fn break_it(&self) {
        lock(&self.0).broken = true;
    }

    pub fn bytes(&self) -> Vec<u8> {
        lock(&self.0).bytes.clone()
    }

    /// How far it has been read.
    pub fn read_to(&self) -> u64 {
        lock(&self.0).read_to
    }

    pub fn facts(&self) -> Facts {
        let version = lock(&self.0);
        let stamp = Stamp::new(version.written_at.to_string()).expect("a short stamp");
        Facts { size: version.bytes.len() as u64, stamp }
    }

    /// The offer of the file as it is now.
    pub fn offer(&self, id: OfferId, name: &str) -> Offer {
        let Facts { size, stamp } = self.facts();
        Offer { id, name: name.to_owned(), size, stamp, from: From::Person, note: None }
    }

    pub fn source(&self) -> Box<dyn Source> {
        Box::new(self.clone())
    }
}

impl Source for MemoryFile {
    fn facts(&mut self) -> io::Result<Facts> {
        Ok(MemoryFile::facts(self))
    }

    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<usize> {
        let mut version = lock(&self.0);
        if version.broken {
            return Err(io::Error::other("the disk is broken"));
        }
        if let Some((_, change)) = version.at_read.take_if(|(reached, _)| *reached < at + into.len() as u64) {
            change(&mut version.bytes);
            version.written_at += 1;
        }
        let rest = usize::try_from(at).ok().and_then(|at| version.bytes.get(at..)).unwrap_or_default();
        let read = rest.len().min(into.len());
        into[..read].copy_from_slice(&rest[..read]);
        version.read_to = at + read as u64;
        Ok(read)
    }
}

/// A disk on the receiving side. It outlives its stores, and in a [`crash`](Self::crash) it loses what was written since each
/// store's last checkpoint. Clones are the same disk.
#[derive(Clone, Default)]
pub struct Disk(Arc<Mutex<Content>>);

#[derive(Default)]
struct Content {
    /// Counts the crashes: a store of an earlier life does nothing any more.
    life: u32,
    partial: BTreeMap<OfferId, Partial>,
    landed: Vec<(String, Vec<u8>)>,
    /// What the disk holds at most.
    capacity: Option<u64>,
    /// Whether it says how much room is left.
    says_room: bool,
    /// What other programs hold of it, and what they will once a write reaches so far.
    others: u64,
    others_come: Option<(u64, u64)>,
    begun: Vec<u64>,
    /// The write that begins here fails, once.
    fails_at: Option<u64>,
}

#[derive(Clone)]
struct Partial {
    bytes: Vec<u8>,
    facts: Facts,
    /// The bytes and the number of the last checkpoint.
    saved: Vec<u8>,
}

impl Disk {
    pub fn new() -> Self {
        Self::default()
    }

    /// A disk that takes `capacity` bytes, and that says so beforehand or not. One that says so keeps its reserve.
    pub fn of(capacity: u64, says_room: bool) -> Self {
        let disk = Self::new();
        {
            let mut content = lock(&disk.0);
            (content.capacity, content.says_room) = (Some(capacity), says_room);
        }
        disk
    }

    pub fn store(&self, offer: &Offer) -> Box<dyn Store> {
        Box::new(MemoryStore { disk: self.clone(), life: lock(&self.0).life, id: offer.id, name: clean_file_name(&offer.name) })
    }

    /// Other programs hold so many bytes of it from now on.
    pub fn others_hold(&self, bytes: u64) {
        lock(&self.0).others = bytes;
    }

    /// They will once a write begins at `at` or behind it.
    pub fn others_will_hold(&self, bytes: u64, at: u64) {
        lock(&self.0).others_come = Some((at, bytes));
    }

    /// The power goes. The stores that are open do nothing any more. Says how many bytes were lost.
    pub fn crash(&self) -> usize {
        let mut content = lock(&self.0);
        content.life += 1;
        let mut lost = 0;
        for partial in content.partial.values_mut() {
            lost += partial.bytes.len().saturating_sub(partial.saved.len());
            partial.bytes = partial.saved.clone();
        }
        lost
    }

    /// The files that landed, with their names.
    pub fn landed(&self) -> Vec<(String, Vec<u8>)> {
        lock(&self.0).landed.clone()
    }

    /// The bytes held for an offer, as the next store will find them.
    pub fn held(&self, id: OfferId) -> Vec<u8> {
        lock(&self.0).partial.get(&id).map(|partial| partial.saved.clone()).unwrap_or_default()
    }

    /// The bytes that were written for an offer and that a crash would cost.
    pub fn unsaved(&self, id: OfferId) -> usize {
        lock(&self.0).partial.get(&id).map_or(0, |partial| partial.bytes.len() - partial.saved.len())
    }

    /// Lets the write that begins at `at` fail, once.
    pub fn fail_at(&self, at: u64) {
        lock(&self.0).fails_at = Some(at);
    }

    /// Where every store began, in order.
    pub fn begun(&self) -> Vec<u64> {
        lock(&self.0).begun.clone()
    }
}

impl Content {
    fn used(&self) -> u64 {
        let partial = self.partial.values().map(|partial| partial.bytes.len());
        partial.chain(self.landed.iter().map(|(_, bytes)| bytes.len())).sum::<usize>() as u64 + self.others
    }
}

struct MemoryStore {
    disk: Disk,
    life: u32,
    id: OfferId,
    name: String,
}

impl MemoryStore {
    fn content(&self) -> io::Result<MutexGuard<'_, Content>> {
        let content = lock(&self.disk.0);
        if content.life == self.life { Ok(content) } else { Err(io::Error::other("the computer crashed")) }
    }

    fn with<T>(&self, work: impl FnOnce(&mut Partial) -> io::Result<T>) -> io::Result<T> {
        work(self.content()?.partial.get_mut(&self.id).ok_or(io::ErrorKind::NotFound)?)
    }
}

impl Store for MemoryStore {
    fn held(&mut self) -> io::Result<Held> {
        let content = self.content()?;
        let held = content.partial.get(&self.id).filter(|partial| !partial.saved.is_empty());
        Ok(held.map(|partial| Held { bytes: partial.saved.len() as u64, facts: Some(partial.facts.clone()) }).unwrap_or_default())
    }

    fn tail(&mut self, held: u64, length: usize) -> io::Result<Vec<u8>> {
        self.with(|partial| Ok(partial.saved[..held as usize][held as usize - length..].to_vec()))
    }

    fn volume(&mut self) -> io::Result<Option<Volume>> {
        let content = self.content()?;
        let size = content.capacity.filter(|_| content.says_room);
        Ok(size.map(|size| Volume { number: 1, free: size.saturating_sub(content.used()), size }))
    }

    fn begin(&mut self, facts: &Facts, from: u64) -> io::Result<()> {
        let mut content = self.content()?;
        content.begun.push(from);
        let mut saved = content.partial.remove(&self.id).map(|partial| partial.saved).unwrap_or_default();
        assert!(from <= saved.len() as u64, "a transfer began at {from} with {} bytes held", saved.len());
        saved.truncate(from as usize);
        content.partial.insert(self.id, Partial { bytes: saved.clone(), facts: facts.clone(), saved });
        Ok(())
    }

    fn write(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let mut content = self.content()?;
        if content.capacity.is_some_and(|capacity| content.used() + bytes.len() as u64 > capacity) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        if content.fails_at.take_if(|fails_at| *fails_at == at).is_some() {
            return Err(io::Error::other("the disk hiccups"));
        }
        if let Some((_, bytes)) = content.others_come.take_if(|(from, _)| *from <= at) {
            content.others = bytes;
        }
        let partial = content.partial.get_mut(&self.id).ok_or(io::ErrorKind::NotFound)?;
        assert_eq!(at, partial.bytes.len() as u64, "bytes were written out of order");
        partial.bytes.extend_from_slice(bytes);
        Ok(())
    }

    fn checkpoint(&mut self, held: u64) -> io::Result<()> {
        self.with(|partial| {
            partial.saved = partial.bytes[..held as usize].to_vec();
            Ok(())
        })
    }

    fn finish(&mut self) -> io::Result<Landed> {
        let mut content = self.content()?;
        let partial = content.partial.remove(&self.id).ok_or(io::ErrorKind::NotFound)?;
        assert_eq!(partial.bytes.len() as u64, partial.facts.size, "a file was finished that is not whole");
        let is_taken = |name: &String| content.landed.iter().any(|(taken, _)| taken == name);
        let name = (1..).map(|nth| other_name(&self.name, nth)).find(|name| !is_taken(name)).expect("a free name");
        content.landed.push((name.clone(), partial.bytes));
        Ok(Landed { place: format!("memory:{name}"), name })
    }

    fn discard(&mut self) -> io::Result<()> {
        self.content()?.partial.remove(&self.id);
        Ok(())
    }
}
