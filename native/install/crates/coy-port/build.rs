//! The program the firewall names has the same icon as the starter.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // The listener is alone in its folder with what an update brings, and takes no library from there.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    let icon = "../../icon/coy.ico";
    println!("cargo:rerun-if-changed={icon}");
    winresource::WindowsResource::new()
        .set("ProductName", "Coy")
        // The name that the task manager and the question of the firewall show.
        .set("FileDescription", "Coy")
        .set("CompanyName", "115dkk")
        .set("LegalCopyright", "Copyright (c) 2026 115dkk")
        .set("OriginalFilename", "coy-port.exe")
        .set_icon(icon)
        .compile()
        .expect("the resources of the program can be compiled");
}
