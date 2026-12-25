//! On Windows the program has Coy's icon, which its window and the taskbar take from it, and a name for the task manager.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let icon = "../../../install/icon/coy.ico";
    println!("cargo:rerun-if-changed={icon}");
    winresource::WindowsResource::new()
        .set("ProductName", "Coy")
        .set("FileDescription", "Coy")
        .set("CompanyName", "115dkk")
        .set("LegalCopyright", "Copyright (c) 2026 115dkk")
        .set("OriginalFilename", "coy-desktop.exe")
        // GPUI looks for the icon of a window under this number.
        .set_icon_with_id(icon, "1")
        .compile()
        .expect("the resources of the program can be compiled");
}
