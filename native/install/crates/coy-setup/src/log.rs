//! What the libraries and the system said last, for whoever wants to know more than the page says, or asks somebody for help.
use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

const LINES: usize = 12;

static LAST: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

struct Last;

impl log::Log for Last {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().starts_with("coy")
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
            last.push_back(record.args().to_string());
            let old = last.len().saturating_sub(LINES);
            last.drain(..old);
        }
    }

    fn flush(&self) {}
}

pub fn install() {
    if log::set_logger(&Last).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

/// The last lines, the newest at the end. `None` if nobody said anything.
pub fn last() -> Option<String> {
    let last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    (!last.is_empty()).then(|| last.iter().map(String::as_str).collect::<Vec<_>>().join("\n"))
}

/// What was said before does not belong to what is begun now.
pub fn forget() {
    LAST.lock().unwrap_or_else(PoisonError::into_inner).clear();
}
