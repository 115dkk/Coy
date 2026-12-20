//! `--smoke`: the pre-release workflow starts the spike this way on the system it was built for. The program runs until
//! it has shown [`FRAMES`] producer frames and resolved one input round trip, prints its measurements and quits with
//! status 0; when that has not happened before the deadline it exits with status 1.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Producer frames to show before a smoke run passes.
pub const FRAMES: u64 = 30;

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Reads `--smoke` from the command line. With it, a watchdog thread ends the process with status 1 unless the program
/// has quit by itself within `limit`.
pub fn start(program: &'static str, limit: Duration) {
    if !std::env::args().skip(1).any(|arg| arg == "--smoke") {
        return;
    }
    ACTIVE.store(true, Ordering::Relaxed);
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        eprintln!("smoke: {program} did not show {FRAMES} frames and one input round trip within {} s", limit.as_secs());
        std::process::exit(1);
    });
}

/// Whether the program runs in smoke mode.
pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}
