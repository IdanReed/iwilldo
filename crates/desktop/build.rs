//! The Windows exe's icon and version info. The application manifest comes
//! from gpui (its `windows-manifest` feature), so none is set here.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // The target's OS, not the host's: this also cross-compiles.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let icon = "windows/iwilldo.ico";
        println!("cargo::rerun-if-changed={icon}");
        winresource::WindowsResource::new()
            // gpui takes the windows' icon from resource 1.
            .set_icon_with_id(icon, "1")
            .set("FileDescription", "IWillDo")
            .set("ProductName", "IWillDo")
            .set("OriginalFilename", "iwilldo-desktop.exe")
            .compile()
            .expect("compile the Windows resources");
    }
}
