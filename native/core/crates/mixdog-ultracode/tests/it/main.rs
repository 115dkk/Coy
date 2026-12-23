//! The crate from outside: scripts run against a host that does what a test says.
//!
//! No test waits for time. An agent that must be slow waits at a gate the test opens, and a test waits for an event of the run.

mod agents;
mod bounds;
mod ending;
mod language;
mod meta;
mod order;
mod process;
mod resume;
mod schemas;
mod support;
