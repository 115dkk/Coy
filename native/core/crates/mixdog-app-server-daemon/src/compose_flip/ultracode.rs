//! What the scripts of the ultracode runs are run by.

use std::path::Path;

use mixdog_core::run_host::ultracode::Engine;

/// This executable run as `ultracode-worker`, once for each run (`coyd ultracode-worker`, mixdog-cli's `helpers.rs`).
#[cfg(not(test))]
pub(super) fn script_engine(core_program: &Path) -> Engine {
    Engine::new(mixdog_core::run_host::ultracode::OwnedCommand::new(core_program).arg("ultracode-worker"))
}

/// The program of a test of this crate has no such subcommand.
#[cfg(test)]
pub(super) fn script_engine(_: &Path) -> Engine {
    Engine::on_threads()
}
