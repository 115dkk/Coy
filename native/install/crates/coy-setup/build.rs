//! Puts the starter into the setup.
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=COY_SETUP_STARTER");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo says where to"));
    // The program is a release's only with the starter that the build made before it. Everybody else, as the tests, has a setup that installs
    // nothing, or hands it one at run time.
    let starter = match std::env::var_os("COY_SETUP_STARTER").filter(|starter| !starter.is_empty()) {
        Some(starter) => std::path::absolute(&starter).expect("the starter has a path"),
        None => {
            let none = out.join("no-starter");
            std::fs::write(&none, b"").expect("the folder of the build can be written to");
            none
        }
    };
    assert!(starter.is_file(), "COY_SETUP_STARTER names no file: {}", starter.display());
    println!("cargo:rerun-if-changed={}", starter.display());
    println!("cargo:rustc-env=COY_SETUP_STARTER_FILE={}", starter.display());
}
