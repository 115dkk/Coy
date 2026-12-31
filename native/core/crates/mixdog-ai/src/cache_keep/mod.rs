//! The prompt cache of a conversation as Coy shows and keeps it (ADR 0026): until when an entry lives and how that is known
//! ([`status`]), what is done before it ends ([`choose`]), and what the person decided about both ([`settings`]). Pure: every
//! answer is a function of its arguments. The warmer (`crate::warmer`) and the cache book (`crate::cache_tail`) are upstream's;
//! they ask here through `crate::warmer::keep`.

pub mod choose;
pub mod settings;
pub mod status;

pub use choose::{Choice, Moment, Stopped, acts_at, choose, most_refreshes};
pub use settings::{Before, PromptCache, Rule, WhenGone, WhenStopped};
pub use status::{Entry, Facts, GoneWhy, Lifetime, Proof, State, Status, entry_status};
