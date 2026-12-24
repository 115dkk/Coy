//! `coy-setup`. All of it is in the library beside this file.
// Started from Explorer it opens no console window.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    coy_setup::main(coy_setup::Setup::usual)
}
