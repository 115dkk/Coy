//! Brings a Coy in a folder of your own up to date, from the real GitHub: asks what comes after a version, downloads it, checks it, unpacks it and
//! has it started from the next start on. Then it says how long that took and how much memory.
//!
//! ```sh
//! cargo run --release --example update -- <folder> <version>
//! ```
//!
//! The folder can be empty or not there yet. `COY_UPDATE_STOPS_AT=<percent>` ends the program there as a crash would. Started again, it goes on.
#![allow(clippy::print_stdout, reason = "a program for the command line")]

use coy_release::{Answer, GitHub, Home, Progress, Stop, Work, version};
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let [folder, from] = &arguments[..] else {
        eprintln!("usage: update <folder> <version>");
        return ExitCode::from(2);
    };
    let Some(from) = version(from) else {
        eprintln!("{from} is no version");
        return ExitCode::from(2);
    };
    log::set_logger(&Log).map(|()| log::set_max_level(log::LevelFilter::Info)).expect("nobody else logs here");
    match update(&Home::at(std::path::absolute(folder).expect("the folder has a path")), &from) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn update(home: &Home, from: &coy_release::Version) -> Result<(), coy_release::Error> {
    let begun = Instant::now();
    let asked = GitHub::new().ask(home, from);
    let after = |since: Instant| format!("{:.1} s", since.elapsed().as_secs_f32());
    let release = match asked.answer {
        Answer::Newer(release) => release,
        Answer::Newest => {
            println!("nothing newer than {from}; ask again in {:?}", asked.again);
            return Ok(());
        }
        Answer::Unknown(error) => return Err(error),
    };
    println!("{} follows on {from} ({}, {} bytes): {}", release.version, release.page(), release.archive.size, after(begun));
    let work = Work::begin(home)?;
    let stops_at = std::env::var("COY_UPDATE_STOPS_AT").ok().and_then(|percent| percent.parse::<u64>().ok());
    let (mut step, mut since, mut tenth) = ("", Instant::now(), 0);
    work.take(&release, &Stop::new(), &mut |progress| {
        let (name, done, of) = match progress {
            Progress::Downloading { done, of } => ("downloaded", done, of),
            Progress::Copying { done, of } => ("copied", done, of),
            Progress::Checking { done, of } => ("compared with the proof", done, of),
            Progress::Unpacking { done, of } => ("unpacked", done, of),
        };
        if name != step {
            (step, since, tenth) = (name, Instant::now(), done * 10 / of);
            println!("{name}: from {} %", done * 100 / of);
        }
        if done * 10 / of > tenth {
            tenth = done * 10 / of;
            println!("{name}: {} % after {}", tenth * 10, after(since));
        }
        if name == "downloaded" && stops_at.is_some_and(|percent| done * 100 / of >= percent) {
            println!("ends here");
            std::process::abort();
        }
    })?;
    let left = work.tidy()?;
    println!("{} is there after {}; left to delete: {left:?}", release.version, after(begun));
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        status.lines().filter(|line| line.starts_with("VmHWM")).for_each(|line| println!("the most memory at once: {}", line[6..].trim()));
    }
    Ok(())
}

struct Log;

impl log::Log for Log {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().starts_with("coy")
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            println!("[{}] {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}
