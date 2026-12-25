//! Automations: tasks that begin by themselves at a time. The core runs them (`mixdog-services`, `scheduler`), only while it runs itself:
//! without a window of Coy it ends after a few seconds, whatever is due.

pub mod calls;
// The core's own source, so that the times that the page tells are the core's.
#[allow(dead_code, clippy::unwrap_used, clippy::items_after_test_module, reason = "the core's file, of which the app needs a part")]
#[path = "../../../../core/crates/mixdog-services/src/scheduler/cron.rs"]
mod cron;
pub mod row;
pub mod when;
#[allow(dead_code, reason = "the core's file, of which the app needs a part")]
#[path = "../../../../core/crates/mixdog-services/src/scheduler/zone.rs"]
mod zone;
