//! What the process of the engine holds itself to: a script that computes on and on without asking for anything is ended by the
//! process itself, whatever native code it is in. The core has a clock of its own for a process that no longer does this.

use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

/// How often a process that computes looks at itself.
const LOOK: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 20 } else { 100 });

/// Why the process is to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    Computing,
    Memory,
}

#[derive(Default)]
pub(crate) struct Watch {
    work: Mutex<Work>,
    changed: Condvar,
}

#[derive(Default)]
struct Work {
    /// Threads at work.
    busy: u32,
    /// How often the core was told something: what was computed before does not count any more.
    told: u64,
}

impl Watch {
    fn lock(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn busy(&self) {
        let mut work = self.lock();
        work.busy += 1;
        work.told += 1;
        self.changed.notify_all();
    }

    pub fn rests(&self) {
        let mut work = self.lock();
        work.busy -= 1;
        work.told += 1;
    }

    /// The script asked for something, and goes on.
    pub fn told(&self) {
        self.lock().told += 1;
    }

    /// Returns when the process has computed for `computing` without a word, or holds more than `memory` bytes.
    pub fn patrol(&self, computing: Duration, memory: u64) -> Over {
        let mut work = self.lock();
        loop {
            while work.busy == 0 {
                work = self.changed.wait(work).unwrap_or_else(PoisonError::into_inner);
            }
            let (told, since) = (work.told, processor_time());
            loop {
                drop(work);
                #[allow(clippy::disallowed_methods, reason = "the patrol has a thread of its own, in a process that has no runtime")]
                std::thread::sleep(LOOK);
                work = self.lock();
                if work.busy == 0 || work.told != told {
                    break;
                }
                if processor_time().saturating_sub(since) >= computing {
                    return Over::Computing;
                }
                if most_memory().is_some_and(|most| most > memory) {
                    return Over::Memory;
                }
            }
        }
    }
}

/// What this process has used of the processors.
#[cfg(unix)]
fn processor_time() -> Duration {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a plain out-parameter. The clock is there on every system this builds for; without it nothing would count.
    if unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut time) } != 0 {
        return Duration::ZERO;
    }
    Duration::new(u64::try_from(time.tv_sec).unwrap_or(0), u32::try_from(time.tv_nsec).unwrap_or(0))
}

#[cfg(windows)]
fn processor_time() -> Duration {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let [mut created, mut exited, mut kernel, mut user] = [zero; 4];
    // SAFETY: the pseudo-handle of this process is always valid, and the rest are out-parameters.
    if unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return Duration::ZERO;
    }
    // In units of 100 ns.
    let time = |part: FILETIME| (u64::from(part.dwHighDateTime) << 32) | u64::from(part.dwLowDateTime);
    Duration::from_nanos((time(kernel) + time(user)).saturating_mul(100))
}

/// The most memory this process ever had, where nothing else bounds it: on Linux and Windows the core sets a limit as it starts
/// the process.
#[cfg(target_os = "macos")]
fn most_memory() -> Option<u64> {
    // SAFETY: an all-zero `rusage` is a valid one, and it is a plain out-parameter.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: as above.
    let read = unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } == 0;
    // In bytes here, where Linux counts kilobytes.
    read.then(|| u64::try_from(usage.ru_maxrss).ok()).flatten()
}

#[cfg(not(target_os = "macos"))]
fn most_memory() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::Ordering::SeqCst;

    use super::*;

    /// Other tests of this program compute at the same time, so only what must come is timed: the end, and that a word puts it off.
    #[test]
    fn a_thread_that_computes_without_a_word_is_noticed_and_one_that_rests_is_not() {
        let (watch, over) = (Arc::new(Watch::default()), Arc::new(AtomicBool::new(false)));
        let patrol = std::thread::spawn({
            let (watch, over) = (watch.clone(), over.clone());
            move || {
                let why = watch.patrol(Duration::from_millis(300), u64::MAX);
                over.store(true, SeqCst);
                why
            }
        });
        watch.busy();
        watch.rests();
        let since = processor_time();
        while processor_time() - since < Duration::from_millis(500) {}
        assert!(!over.load(SeqCst), "nobody was at work");
        watch.busy();
        while !over.load(SeqCst) {}
        assert_eq!(patrol.join().unwrap(), Over::Computing);
    }
}
