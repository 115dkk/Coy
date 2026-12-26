//! The fence around an engine that was built without one, to find out which rules a new Servo or another system's libraries need:
//!
//! ```text
//! cargo build -p coy-engine-fence --features around --example around
//! around <program> <arguments>
//! ```
//!
//! On Windows `around <how> <profile> <program> <arguments>`, where `<how>` is one of the names of `How`: `fence` is all of it, `low` the low
//! level alone. `around held <process>…` says what holds each of these.
//!
//! On Linux, with `--serve` it stands in for `coy-engine` (`COY_ENGINE_BIN` names a script that calls it) and takes the profile from the core's line, which
//! it hands on. With `--guest <channel> <address> <profile>` it is the engine of a self test. What such an engine makes in the temporary folder it
//! finds in its folder for frames.
#![allow(clippy::unwrap_used, reason = "a trial stops with a panic")]

#[cfg(target_os = "linux")]
fn main() {
    use std::fs;
    use std::io::{self, BufRead, Write};
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;

    use coy_engine_fence::{Grounds, enter_around};

    let mut args = std::env::args_os().skip(1);
    let program = PathBuf::from(args.next().expect("the program that the fence is for"));
    let args: Vec<_> = args.collect();
    let mut line = String::new();
    let profile = if args.first().is_some_and(|mode| mode == "--serve") {
        io::stdin().lock().read_line(&mut line).unwrap();
        let start: serde_json::Value = serde_json::from_str(&line).unwrap();
        PathBuf::from(start["profile"].as_str().unwrap())
    } else {
        PathBuf::from(args.last().unwrap())
    };
    let beside = |name: &str| profile.parent().unwrap().join(name);
    let (cache, frames, picked) = (profile.join("cache"), beside("frames"), beside("picked"));
    for folder in [&profile, &cache, &frames, &picked] {
        fs::create_dir_all(folder).unwrap();
    }
    let grounds = Grounds { read: vec![picked], write: vec![profile], share: vec![frames.clone()], ..Grounds::default() };
    enter_around(&grounds, &program).unwrap();
    let mut engine = Command::new(program);
    engine.args(args).env("XDG_CACHE_HOME", cache).env("TMPDIR", frames);
    if !line.is_empty() {
        let (read, mut write) = io::pipe().unwrap();
        // It is shorter than what a pipe holds.
        write.write_all(line.as_bytes()).unwrap();
        engine.stdin(read);
    }
    panic!("the engine did not start: {}", engine.exec());
}

#[cfg(windows)]
fn main() {
    use std::path::PathBuf;

    use coy_engine_fence::{Grounds, How, around, held};

    let mut args = std::env::args_os().skip(1);
    let how = args.next().and_then(|how| how.into_string().ok()).expect("how");
    if how == "held" {
        for process in args {
            let process = process.to_str().unwrap();
            eprintln!("{process}: {}", held(process.parse().unwrap()).unwrap_or_else(|error| error.to_string()));
        }
        return;
    }
    let how = How::named(&how).expect("a name of `How`");
    let profile = PathBuf::from(args.next().expect("the profile"));
    let program = PathBuf::from(args.next().expect("the program that the fence is for"));
    let beside = |name: &str| profile.parent().unwrap().join(name);
    let grounds = Grounds { read: vec![beside("picked")], write: vec![profile.clone()], share: vec![beside("frames")], ..Grounds::default() };
    let code = around(&grounds, how, &program, &args.collect::<Vec<_>>()).unwrap();
    eprintln!("behind the fence it ended with {code:#x}");
    std::process::exit(code);
}

#[cfg(not(any(target_os = "linux", windows)))]
fn main() {}
