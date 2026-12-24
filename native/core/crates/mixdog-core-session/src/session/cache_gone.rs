//! A conversation whose prompt cache is gone when its next turn begins (ADR 0026, decision 5). Sending it whole costs the full
//! price once, whatever is done; what is done instead is the person's choice, and the host's to judge: it knows the entry, the
//! settings and the size of the context. The session asks at the point where upstream's idle rule looked at the clock, and
//! holds the start until the answer.

use async_trait::async_trait;
use mixdog_core_api::ids::ThreadId;

/// What the session does before the turn that waits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gone {
    /// Nothing: the entry lives, or the conversation stays as it is.
    Leave,
    /// A summary takes the history's place, the one written before the end where there is one.
    Summarise,
}

#[async_trait]
pub trait WhenGone: Send + Sync {
    /// What happens to the conversation of `thread` before its next turn.
    async fn before_turn(&self, thread: &ThreadId) -> Gone;
}
