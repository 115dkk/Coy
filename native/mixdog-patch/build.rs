#[cfg(windows)]
fn main() {
    if std::env::var_os("CARGO_FEATURE_RESOURCE").is_none() {
        return;
    }
    println!("cargo:rerun-if-changed=../core/crates/mixdog-cli/assets/mixdog.ico");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set("ProductName", "Mixdog")
        .set("CompanyName", "Mixdog")
        .set("FileDescription", "Mixdog")
        .set("OriginalFilename", "mixdog-patch.exe")
        .set("LegalCopyright", "Copyright (C) Mixdog")
        .set_icon("../core/crates/mixdog-cli/assets/mixdog.ico");
    if let Err(error) = resource.compile() {
        println!("cargo:warning=mixdog-patch version resource skipped: {error}");
    }
}

#[cfg(not(windows))]
fn main() {}
