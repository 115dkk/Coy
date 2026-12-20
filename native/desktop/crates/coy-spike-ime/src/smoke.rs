//! `--smoke`: the pre-release workflow starts the spike this way on the system it was built for. The window opens, draws
//! one frame and the program quits with status 0; when no frame is drawn before the deadline it exits with status 1.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static PENDING: AtomicBool = AtomicBool::new(false);

/// Reads `--smoke` from the command line. With it, a watchdog thread ends the process with status 1 unless the program
/// has quit by itself within `limit`.
pub fn start(program: &'static str, limit: Duration) {
    if !std::env::args().skip(1).any(|arg| arg == "--smoke") {
        return;
    }
    PENDING.store(true, Ordering::Relaxed);
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        eprintln!("smoke: {program} drew no frame within {} s", limit.as_secs());
        std::process::exit(1);
    });
}

/// True once in smoke mode, at the first call: the caller is rendering the first frame and quits after it.
pub fn first_render() -> bool {
    PENDING.swap(false, Ordering::Relaxed)
}
