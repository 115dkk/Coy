//! `coy-engine`: Servo for Coy's core and desktop. `--serve` is how the core starts it, `--self-test` is what CI runs.
mod adapter;
mod guest;

use std::path::Path;
use std::process::ExitCode;

use coy_engine_host::self_test::reach::Part;
use coy_engine_host::{EngineError, self_test};

use adapter::ServoEngine;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [mode] if mode == "--serve" => coy_engine_host::serve(|start, waker| ServoEngine::new(start.shows, &start.profile, move || waker.wake())),
        [mode, folder] if mode == "--self-test" => match self_test::run(Path::new(folder)) {
            Ok(true) => Ok(()),
            // The steps have said what failed.
            Ok(false) => return ExitCode::FAILURE,
            Err(error) => Err(error.into()),
        },
        [mode, part, name, url, profile] if mode == "--guest" => {
            let (Some(name), Some(url)) = (name.to_str(), url.to_str()) else {
                return ExitCode::FAILURE;
            };
            let Some(part) = part.to_str().and_then(Part::named) else {
                return ExitCode::FAILURE;
            };
            guest::run(part, name, url, Path::new(profile)).map_err(|EngineError(error)| {
                self_test::metrics::emit(serde_json::json!({"error": error}));
                error
            })
        }
        #[cfg(feature = "the-web")]
        [mode, folder, steps] if mode == "--trial" => {
            let build = |profile: &Path, wake: coy_engine_host::trial::Wake| ServoEngine::new(coy_engine_host::Shows::Web, profile, move || wake());
            coy_engine_host::trial::run(Path::new(folder), &steps.to_string_lossy(), build).map_err(|EngineError(error)| error)
        }
        _ => {
            eprintln!("Usage: coy-engine --serve | --self-test <folder>");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
