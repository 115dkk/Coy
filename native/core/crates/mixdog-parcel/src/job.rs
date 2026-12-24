//! The blocking half of each end: a job on the caller's thread that takes orders and answers them, one after the other.
//!
//! When the transfer's future is dropped, both channels close. The job then ends after the call it is in, without a checkpoint.

use std::io;
use std::time::Duration;
use std::time::Instant;

use tokio::sync::mpsc;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::UnboundedSender;

use crate::ends::Held;
use crate::ends::Landed;
use crate::ends::Source;
use crate::ends::Store;
use crate::ends::Worker;
use crate::offer::Facts;
use crate::wire::Sha;
use crate::wire::Tail;

/// A job at work. The channels need no bound of their own: the driver bounds the bytes that are in them.
pub(crate) struct Job<O, A> {
    orders: UnboundedSender<O>,
    answers: UnboundedReceiver<A>,
}

impl<O: Send + 'static, A: Send + 'static> Job<O, A> {
    /// Runs `work` for every order until the transfer lets go of the job.
    fn start(worker: &dyn Worker, mut work: impl FnMut(O) -> A + Send + 'static) -> io::Result<Self> {
        let (orders, mut ordered) = mpsc::unbounded_channel();
        let (answer, answers) = mpsc::unbounded_channel();
        worker.run(Box::new(move || {
            while let Some(order) = ordered.blocking_recv() {
                // What is still queued is nobody's any more.
                if answer.is_closed() || answer.send(work(order)).is_err() {
                    return;
                }
            }
        }))?;
        Ok(Self { orders, answers })
    }

    pub(crate) fn order(&self, order: O) {
        // A job that is gone shows in the answers.
        let _ = self.orders.send(order);
    }

    /// The next answer, in the order of the orders; `None` when the job is gone. Dropping the future loses nothing.
    pub(crate) async fn answer(&mut self) -> Option<A> {
        self.answers.recv().await
    }
}

/// What the sending job is asked.
pub(crate) enum Read {
    Facts,
    /// Whether the bytes before `held` are the ones of `tail`.
    Compare {
        held: u64,
        tail: Tail,
    },
    Piece {
        at: u64,
        length: usize,
    },
    /// Whether the source is still what it was.
    Check,
}

pub(crate) enum ReadAnswer {
    Facts(Facts),
    Same,
    Piece { at: u64, bytes: Vec<u8> },
    Whole,
    Changed(&'static str),
    Failed(io::Error),
}

pub(crate) type Reading = Job<Read, ReadAnswer>;

/// The facts are read again after so long, however few bytes were read since. A receiver may allow the next byte when it likes, and
/// must not get what was written to the source meanwhile.
const FACTS_AFTER: Duration = Duration::from_secs(1);

pub(crate) fn read(worker: &dyn Worker, source: Box<dyn Source>, facts_every: u64) -> io::Result<Reading> {
    let mut reader = Reader { source, facts: None, unchecked: 0, facts_every, checked_at: Instant::now() };
    Job::start(worker, move |order| reader.work(order).unwrap_or_else(ReadAnswer::Failed))
}

struct Reader {
    source: Box<dyn Source>,
    /// What `Source` says.
    facts: Option<Facts>,
    /// The bytes read since the facts were.
    unchecked: u64,
    facts_every: u64,
    checked_at: Instant,
}

impl Reader {
    fn work(&mut self, order: Read) -> io::Result<ReadAnswer> {
        const SHORTER: ReadAnswer = ReadAnswer::Changed("it is shorter than it was");
        const OTHER: ReadAnswer = ReadAnswer::Changed("it was written to");
        Ok(match order {
            Read::Facts => {
                let facts = self.source.facts()?;
                self.facts = Some(facts.clone());
                ReadAnswer::Facts(facts)
            }
            Read::Compare { held, tail } => {
                let length = usize::try_from(tail.length).map_err(io::Error::other)?;
                match self.piece(held - tail.length, length)? {
                    None => SHORTER,
                    Some(bytes) if Sha::of(&bytes) == tail.sha256 => ReadAnswer::Same,
                    Some(_) => ReadAnswer::Changed("the receiver holds other bytes"),
                }
            }
            Read::Piece { at, length } => {
                let Some(bytes) = self.piece(at, length)? else { return Ok(SHORTER) };
                self.unchecked += length as u64;
                // After the read, so that what was read before a change never leaves as if it were read before it.
                let is_due = self.unchecked >= self.facts_every || self.checked_at.elapsed() >= FACTS_AFTER;
                if is_due && !self.is_the_same()? {
                    return Ok(OTHER);
                }
                ReadAnswer::Piece { at, bytes }
            }
            Read::Check if self.is_the_same()? => ReadAnswer::Whole,
            Read::Check => OTHER,
        })
    }

    fn is_the_same(&mut self) -> io::Result<bool> {
        (self.unchecked, self.checked_at) = (0, Instant::now());
        Ok(Some(self.source.facts()?) == self.facts)
    }

    /// `None` when the source ends before the piece does.
    fn piece(&mut self, at: u64, length: usize) -> io::Result<Option<Vec<u8>>> {
        let mut bytes = vec![0; length];
        let mut read = 0;
        while read < length {
            match self.source.read_at(at + read as u64, &mut bytes[read..]) {
                Ok(0) => return Ok(None),
                Ok(more) => read += more,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Some(bytes))
    }
}

/// What the receiving job is asked.
pub(crate) enum Write {
    /// What an earlier try left.
    Look,
    Begin {
        facts: Facts,
        from: u64,
    },
    Bytes(Vec<u8>),
    Checkpoint,
    Finish,
    /// The transfer ended without its file: keep what is held, or throw it away.
    Leave {
        keep: bool,
    },
}

pub(crate) enum WriteAnswer {
    Found {
        held: Held,
        tail: Option<Tail>,
        room: Option<u64>,
    },
    Began,
    /// Everything below is written.
    Wrote(u64),
    /// Everything below is held.
    Saved(u64),
    Landed(Landed),
    Left,
    Failed(io::Error),
}

pub(crate) type Writing = Job<Write, WriteAnswer>;

/// `tail` is the longest last piece to compare, and `look_after` the time after which the volume is asked again how much is free.
pub(crate) fn write(worker: &dyn Worker, store: Box<dyn Store>, tail: u64, look_after: Duration) -> io::Result<Writing> {
    let mut writer = Writer { store, tail, written: None, room: None, look_after, failed: false };
    Job::start(worker, move |order| writer.work(order))
}

struct Writer {
    store: Box<dyn Store>,
    tail: u64,
    /// The end of what is written, once the store has begun.
    written: Option<u64>,
    /// What may still be written, by the last look at the volume, and when that was.
    room: Option<(u64, Instant)>,
    look_after: Duration,
    /// A call failed. Bytes behind the ones that are missing must not be written: the number would count the gap as held.
    failed: bool,
}

impl Writer {
    fn work(&mut self, order: Write) -> WriteAnswer {
        if let Write::Leave { keep } = order {
            // How the transfer ended is known already, and a store that fails now adds nothing to it.
            let _ = match (keep, self.written) {
                (false, _) => self.store.discard(),
                (true, Some(written)) => self.store.checkpoint(written),
                (true, None) => Ok(()),
            };
            return WriteAnswer::Left;
        }
        if self.failed {
            return WriteAnswer::Failed(io::Error::other("an earlier call failed"));
        }
        self.try_work(order).unwrap_or_else(|error| {
            self.failed = true;
            WriteAnswer::Failed(error)
        })
    }

    fn try_work(&mut self, order: Write) -> io::Result<WriteAnswer> {
        let not_begun = || io::Error::other("the store has not begun");
        Ok(match order {
            Write::Look => {
                let held = self.store.held()?;
                let length = held.bytes.min(self.tail);
                let tail = if length == 0 {
                    None
                } else {
                    let bytes = self.store.tail(held.bytes, usize::try_from(length).map_err(io::Error::other)?)?;
                    (bytes.len() as u64 == length).then(|| Tail { length, sha256: Sha::of(&bytes) })
                };
                WriteAnswer::Found { held, tail, room: self.store.volume()?.map(|volume| volume.room(0)) }
            }
            Write::Begin { facts, from } => {
                self.store.begin(&facts, from)?;
                self.written = Some(from);
                WriteAnswer::Began
            }
            Write::Bytes(bytes) => {
                let written = self.written.ok_or_else(not_begun)?;
                self.take_room(bytes.len() as u64)?;
                self.store.write(written, &bytes)?;
                let written = written + bytes.len() as u64;
                self.written = Some(written);
                WriteAnswer::Wrote(written)
            }
            Write::Checkpoint => {
                let written = self.written.ok_or_else(not_begun)?;
                self.store.checkpoint(written)?;
                WriteAnswer::Saved(written)
            }
            Write::Finish => {
                let landed = self.store.finish()?;
                WriteAnswer::Landed(landed)
            }
            Write::Leave { .. } => WriteAnswer::Left,
        })
    }

    /// Other programs write to the volume too, so what was free at the start is not what is free now. A write that would touch the
    /// reserve is not made.
    fn take_room(&mut self, bytes: u64) -> io::Result<()> {
        let left = self.room.filter(|(left, at)| *left >= bytes && at.elapsed() < self.look_after);
        let (left, at) = match left {
            Some(left) => left,
            None => (self.store.volume()?.map_or(u64::MAX, |volume| volume.room(0)), Instant::now()),
        };
        let rest = left.checked_sub(bytes).ok_or_else(|| io::Error::new(io::ErrorKind::StorageFull, "what is left of the disk stays free"))?;
        self.room = Some((rest, at));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::OfferId;
    use crate::testing::Disk;
    use crate::testing::MemoryFile;

    /// Keeps a job until the test runs it.
    #[derive(Default)]
    struct Holds(Mutex<Option<Box<dyn FnOnce() + Send>>>);

    impl Worker for Holds {
        fn run(&self, job: Box<dyn FnOnce() + Send>) -> io::Result<()> {
            *self.0.lock().unwrap() = Some(job);
            Ok(())
        }
    }

    #[test]
    fn a_job_that_was_let_go_leaves_its_orders_undone() {
        let holds = Holds::default();
        let job: Job<u8, ()> = Job::start(&holds, |order| panic!("{order} was done")).unwrap();
        job.order(1);
        drop(job);
        let work = holds.0.lock().unwrap().take().unwrap();
        work();
    }

    /// A receiver that allows nothing until the source has been written to gets none of what was written.
    #[test]
    fn what_was_written_during_a_long_wait_never_leaves() {
        let file = MemoryFile::new([1; 48]);
        let mut reader = Reader { source: file.source(), facts: None, unchecked: 0, facts_every: u64::MAX, checked_at: Instant::now() };
        let mut work = |order, waits: Duration| {
            reader.checked_at = reader.checked_at.checked_sub(waits).unwrap();
            reader.work(order).unwrap()
        };
        assert!(matches!(work(Read::Facts, Duration::ZERO), ReadAnswer::Facts(_)));
        assert!(matches!(work(Read::Piece { at: 0, length: 16 }, FACTS_AFTER), ReadAnswer::Piece { .. }));
        file.write(|bytes| bytes.fill(2));
        assert!(matches!(work(Read::Piece { at: 16, length: 16 }, FACTS_AFTER), ReadAnswer::Changed(_)));
    }

    /// The blocks behind the one that failed are at the job already. Written, they would stand in its place.
    #[test]
    fn nothing_is_written_behind_a_write_that_failed() {
        let (file, disk) = (MemoryFile::new([1; 48]), Disk::new());
        let offer = file.offer(OfferId::from_bytes([1; 16]), "a.bin");
        disk.fail_at(16);
        let mut writer = Writer { store: disk.store(&offer), tail: 24, written: None, room: None, look_after: Duration::ZERO, failed: false };
        assert!(matches!(writer.work(Write::Begin { facts: offer.facts(), from: 0 }), WriteAnswer::Began));
        assert!(matches!(writer.work(Write::Bytes(vec![1; 16])), WriteAnswer::Wrote(16)));
        assert!(matches!(writer.work(Write::Bytes(vec![2; 16])), WriteAnswer::Failed(_)));
        assert!(matches!(writer.work(Write::Bytes(vec![3; 16])), WriteAnswer::Failed(_)));
        assert!(matches!(writer.work(Write::Finish), WriteAnswer::Failed(_)));
        assert!(matches!(writer.work(Write::Leave { keep: true }), WriteAnswer::Left));
        assert_eq!(disk.held(offer.id), [1; 16]);
    }
}
