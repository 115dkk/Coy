//! What tests of this crate and of its stores share: a source and a store in memory, a worker, and the checks every store has to
//! pass ([`store_kit`]).

mod kit;
mod memory;

use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

pub use kit::store_kit;
pub use memory::Disk;
pub use memory::MemoryFile;

use crate::ends::Worker;

/// A thread for every job.
#[derive(Clone, Default)]
pub struct Threads(Arc<AtomicUsize>);

impl Threads {
    /// The jobs that have not ended.
    pub fn at_work(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

/// Counts a job until it is gone, also when it panics.
struct AtWork(Arc<AtomicUsize>);

impl Drop for AtWork {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Worker for Threads {
    fn run(&self, job: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let at_work = AtWork(self.0.clone());
        let work = move || {
            // The job goes first, with the source or the store in it.
            job();
            drop(at_work);
        };
        std::thread::Builder::new().name("parcel".to_owned()).spawn(work).map(drop)
    }
}
