//! GPUI's own log lines (its X11, Wayland and Windows input method code reports failures only there), kept for the report
//! and echoed to stderr. Without this a failed input method connection would leave no trace.

use std::sync::Mutex;
use std::time::Instant;

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static STARTED: Mutex<Option<Instant>> = Mutex::new(None);

struct PlatformLog;

impl log::Log for PlatformLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        // Everything at warn and above; the platform, input method and windowing crates down to debug.
        metadata.level() <= log::Level::Warn || ["gpui", "xim", "zed_xim", "wayland", "x11"].iter().any(|prefix| metadata.target().starts_with(prefix))
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let millis = STARTED.lock().ok().and_then(|started| started.map(|at| at.elapsed().as_millis())).unwrap_or(0);
        let line = format!("{millis:>8} ms  {:<5} {}: {}", record.level(), record.target(), record.args());
        eprintln!("{line}");
        if let Ok(mut lines) = LINES.lock()
            && lines.len() < 5_000
        {
            lines.push(line);
        }
    }

    fn flush(&self) {}
}

pub fn install() {
    if let Ok(mut started) = STARTED.lock() {
        *started = Some(Instant::now());
    }
    if log::set_boxed_logger(Box::new(PlatformLog)).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
}

#[cfg(test)]
pub fn push(line: &str) {
    if let Ok(mut lines) = LINES.lock() {
        lines.push(line.to_owned());
    }
}

pub fn lines() -> Vec<String> {
    LINES.lock().map(|lines| lines.clone()).unwrap_or_default()
}
