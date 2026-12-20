//! The one log every field writes to: what the input method asked of each field, in order, with the time since start.

use std::time::Instant;

/// Which field (or the app itself) an entry is about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    KitTextarea,
    KitInput,
    RawField,
    Keys,
    App,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::KitTextarea => "kit-textarea",
            Source::KitInput => "kit-input",
            Source::RawField => "raw-field",
            Source::Keys => "keys",
            Source::App => "app",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub millis: u128,
    pub source: Source,
    pub kind: &'static str,
    pub detail: String,
}

pub struct EventLog {
    started: Instant,
    entries: Vec<Entry>,
}

/// Entries kept for the report; the screen shows the newest of them.
const CAPACITY: usize = 20_000;

impl EventLog {
    pub fn new() -> Self {
        Self { started: Instant::now(), entries: Vec::new() }
    }

    pub fn push(&mut self, source: Source, kind: &'static str, detail: impl Into<String>) {
        if self.entries.len() == CAPACITY {
            self.entries.remove(0);
        }
        self.entries.push(Entry { millis: self.started.elapsed().as_millis(), source, kind, detail: detail.into() });
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// `"안"` -> `"안" [U+C548]`: the code points show whether a field holds composed syllables (U+AC00..U+D7A3) or loose jamo.
pub fn quoted_with_code_points(text: &str) -> String {
    let points: Vec<String> = text.chars().map(|c| format!("U+{:04X}", c as u32)).collect();
    format!("{text:?} [{}]", points.join(" "))
}

/// Whether the text holds conjoining jamo (U+1100..U+11FF) or compatibility jamo (U+3131..U+318E) where a finished
/// syllable was expected: the usual sign of a commit that went wrong.
pub fn loose_jamo(text: &str) -> usize {
    text.chars().filter(|c| matches!(*c as u32, 0x1100..=0x11FF | 0x3131..=0x318E)).count()
}
