//! On Windows the starter has Coy's icon: a shortcut, the taskbar and "Installed apps" show the one of the program that they lead to.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // The starter is alone in its folder with what an update brings, and takes no library from there.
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
        .set("OriginalFilename", "Coy.exe")
        .set_icon(icon)
        .compile()
        .expect("the resources of the program can be compiled");
}
