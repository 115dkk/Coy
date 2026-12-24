//! Puts the starter into the setup, and on Windows what Windows wants to know of a program: its icon, its name and its manifest.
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
    let is_release = starter.file_name() != Some("no-starter".as_ref());
    assert!(starter.is_file(), "COY_SETUP_STARTER names no file: {}", starter.display());
    println!("cargo:rerun-if-changed={}", starter.display());
    println!("cargo:rustc-env=COY_SETUP_STARTER_FILE={}", starter.display());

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
