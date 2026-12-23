mod child;
mod fixture;
mod guest;
mod metrics;
mod pixels;
mod probe;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [mode, folder] if mode == "--self-test" => match probe::run(Path::new(folder)) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::FAILURE,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
        [mode, name, url, profile] if mode == "--guest" => {
            let (Some(name), Some(url)) = (name.to_str(), url.to_str()) else {
                return ExitCode::FAILURE;
            };
            match guest::run(name, url, Path::new(profile)) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    metrics::emit(serde_json::json!({"error":error}));
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("Usage: coy-engine-spike --self-test <folder>");
            ExitCode::from(2)
        }
    }
}
