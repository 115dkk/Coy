//! A GitHub on this computer that has a newer version than the real one, for a trial of a program that was built with the feature `stand-in`:
//!
//! ```sh
//! cargo run --release --features stand-in --example stand-in-github -- <version> <archive> <file>
//! ```
//!
//! Into the file it writes how it is reached (`StandIn::from_text`), and it goes on until it is ended. With `--unproven` after them the proof is
//! about something else than the archive.
#![allow(clippy::print_stdout, reason = "a program for the command line")]

use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let ([version, archive, file], proven) = (match &arguments[..] {
        [given @ .., last] if last == "--unproven" => (given, false),
        given => (given, true),
    }) else {
        eprintln!("usage: stand-in-github <version> <archive> <file> [--unproven]");
        return ExitCode::from(2);
    };
    let version = coy_release::version(version).expect("the first argument is a version");
    let archive = std::fs::read(archive).expect("the archive can be read");
    let said = coy_release::stand_in::serve(&version, archive, proven);
    // The file is there only when it is whole.
    let beside = format!("{file}.new");
    std::fs::write(&beside, said).and_then(|()| std::fs::rename(&beside, file)).expect("the file can be written");
    println!("{version} can be had as {file} says");
    loop {
        std::thread::park();
    }
}
