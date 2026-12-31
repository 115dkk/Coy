//! Puts the starter into the setup, and on Windows what Windows wants to know of a program: its icon, its name and its manifest.
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let is_release = embed("COY_SETUP_STARTER", "no-starter");
    embed("COY_SETUP_TERMINAL", "no-terminal");

    let set = |name: &str| std::env::var(name).unwrap_or_default();
    if set("CARGO_CFG_TARGET_ENV") == "msvc" {
        let has_its_own = set("CARGO_CFG_TARGET_FEATURE").split(',').any(|feature| feature == "crt-static");
        assert!(has_its_own || !is_release, "without `crt-static` (../../.cargo/config.toml) this starts only where somebody has installed VCRUNTIME140.dll");
        // Libraries come from Windows' own folder alone. Otherwise one that a web page has put into the downloads folder, beside this program,
        // would be taken first.
        println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");
    }
    if set("CARGO_CFG_TARGET_OS") == "windows" {
        let icon = "../../icon/coy.ico";
        for file in [icon, "coy-setup.manifest"] {
            println!("cargo:rerun-if-changed={file}");
        }
        // Without the manifest there is no task dialog: Windows gives a program the old controls if it does not ask for the new ones, and then
        // it does not even start. So a build that cannot put it in ends here.
        winresource::WindowsResource::new()
            .set("ProductName", "Coy")
            .set("FileDescription", "Coy Setup")
            .set("CompanyName", "115dkk")
            .set("LegalCopyright", "Copyright (c) 2026 115dkk")
            .set("OriginalFilename", "coy-setup.exe")
            .set_icon(icon)
            .set_manifest_file("coy-setup.manifest")
            .compile()
            .expect("the resources of the program can be compiled");
    }
}

// Tests supply the programs at run time.
fn embed(variable: &str, missing: &str) -> bool {
    println!("cargo:rerun-if-env-changed={variable}");
    let given = std::env::var_os(variable).filter(|path| !path.is_empty());
    let file = match &given {
        Some(path) => std::path::absolute(path).expect("the program has a path"),
        None => {
            let none = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo says where to")).join(missing);
            std::fs::write(&none, b"").expect("the folder of the build can be written to");
            none
        }
    };
    assert!(file.is_file(), "{variable} names no file: {}", file.display());
    println!("cargo:rerun-if-changed={}", file.display());
    println!("cargo:rustc-env={variable}_FILE={}", file.display());
    given.is_some()
}
