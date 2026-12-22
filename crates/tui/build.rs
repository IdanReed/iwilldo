//! The Windows exe's icon and version info.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // The target's OS, not the host's: this also cross-compiles.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let icon = "../desktop/windows/iwilldo.ico";
        println!("cargo::rerun-if-changed={icon}");
        winresource::WindowsResource::new()
            .set_icon(icon)
            .set("FileDescription", "IWillDo in the terminal")
            .set("ProductName", "IWillDo")
            .set("OriginalFilename", "iwilldo.exe")
            .compile()
            .expect("compile the Windows resources");
    }
}
