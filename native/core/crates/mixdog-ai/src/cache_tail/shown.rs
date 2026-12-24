//! What a session's book says of its entry to whoever only shows it (`crate::cache_keep::status`): the last use the provider's
//! usage proved. Nothing is admitted, judged or changed here.

use serde_json::Value;

use super::book::Book;
use super::{Books, lock};
use crate::cache_keep::Entry;

fn last_proven(book: &Book) -> Option<Entry> {
    book.receipts().iter().max_by_key(|receipt| receipt.touched_at).map(|receipt| Entry { touched_at: receipt.touched_at, ttl_ms: receipt.ttl_ms })
}

impl Books {
    /// The last proven use of `session_id`'s entry: from its open book, else from the one its next open reads (kept, or
    /// `persisted`, the header's `cacheTailBook`) as of `now`.
    pub fn proven(&self, session_id: &str, persisted: Option<&Value>, now: i64) -> Option<Entry> {
        match self.held(session_id) {
            Some(held) => last_proven(&lock(&held.book)),
            None => match self.opened(session_id, persisted, now, None) {
                Some(kept) => last_proven(&kept),
                None => persisted.and_then(|book| last_proven(&Book::from_json(book, now, None))),
            },
        }
    }
}
