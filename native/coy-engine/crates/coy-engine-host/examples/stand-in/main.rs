//! An engine that draws without Servo. The desktop and the core are built and tried with it: `COY_ENGINE_BIN=<this program>`. Every page is
//! the same: its address, a field that takes keys, the input method and a paste, and a button for each thing a page can ask of a desktop. The
//! right button brings up a menu everywhere.
mod draw;
mod engine;

use std::process::ExitCode;

fn main() -> ExitCode {
    match coy_engine_host::serve(|start, _| Ok(engine::StandIn::new(start.shows))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
