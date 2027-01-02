//! The program the core starts for a tab shown by Gecko (ADR 0040).
mod engine;
mod gecko;
mod guest;
mod layout;
mod link;
mod proxy;

use std::path::Path;
use std::process::ExitCode;

use coy_engine_host::self_test::reach::Part;
use coy_engine_host::{EngineError, self_test};

use engine::Gecko;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [mode, folder, rest @ ..] if mode == "--layout" => layout::run(Path::new(folder), rest).map_err(|error| error.to_string()),
        [mode] if mode == "--layout-home" => layout::home().map_err(|error| error.to_string()),
        [mode] if mode == "--serve" => coy_engine_host::serve_child(|start, waker| {
            let folder = start.gecko.as_deref().ok_or_else(|| EngineError("the core has not named Gecko's folder".into()))?;
            let kind = match start.fence_kind() {
                coy_engine_fence::Kind::AgentGecko => coy_engine_fence::Kind::AgentGecko,
                _ => coy_engine_fence::Kind::Gecko,
            };
            Gecko::new(folder, &start.profile, kind, None, std::sync::Arc::new(move || waker.wake()))
        }),
        [mode, folder] if mode == "--self-test" => match self_test::run_with_ratio(Path::new(folder), gecko_ratio) {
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
            let build = |profile: &Path, wake| {
                let gecko = std::env::var_os("COY_GECKO_DIR").ok_or_else(|| EngineError("COY_GECKO_DIR does not say where Gecko is".into()))?;
                let _lock = coy_engine_host::for_child(profile).map_err(|error| EngineError(format!("the engine's folders: {error}")))?;
                Gecko::new(Path::new(&gecko), profile, coy_engine_fence::Kind::Gecko, None, wake).map(|(engine, _)| engine)
            };
            coy_engine_host::trial::run(Path::new(folder), &steps.to_string_lossy(), build).map_err(|EngineError(error)| error)
        }
        #[cfg(target_os = "linux")]
        [mode, parent, program, args @ ..] if mode == "--gecko" => gecko::guard(&parent.to_string_lossy(), Path::new(program), args).map_err(|e| e.to_string()),
        #[cfg(target_os = "linux")]
        [mode, parent, program, args @ ..] if mode == "--exec" => gecko::exec(&parent.to_string_lossy(), Path::new(program), args),
        _ => {
            eprintln!("Usage: coy-gecko --serve | --self-test <folder> | --layout <folder>");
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

// Gecko lays out one CSS pixel in 60 units and needs a whole number of them for one device pixel.
fn gecko_ratio(milli: u32) -> f64 {
    60. / (60000. / f64::from(milli)).round()
}
