//! Pull requests. GitHub is asked by way of the core, which has its program `gh` and never shows anybody a token.
//!
//! - `model.rs` says what follows from what GitHub tells, without a window: groups, the order of the checks, why something cannot be merged, and
//!   what is written into the message field.
//! - `gh.rs` makes the calls, and knows why something was refused.
//! - `known.rs` keeps what is known of each folder, for all who show some of it.

mod gh;
pub(super) mod known;
mod model;
