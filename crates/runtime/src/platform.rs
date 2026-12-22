//! The core's fire-and-forget `Platform` requests on the desktop, after the
//! shell had its say ([`crate::Shell::platform`]):
//!
//! - `OpenUrl`: `xdg-open`; on Windows the shell's own open.
//! - `CopyText`: `wl-copy` on Wayland, else `xclip` or `xsel` on X11 (the
//!   wrapped binaries carry them on `PATH`). These keep serving the
//!   selection after a short-lived process (`iwilldo add`) exits. On Windows
//!   the system clipboard, which keeps the text itself.
//! - `ListenEvents` / `StopEvents`: the [`crate::sse`] client.
//! - `Haptic`: nothing on a desktop. `CloseWindow`: only the shell can.

#[cfg(not(windows))]
use std::{
    io::Write,
    process::{Command, Stdio},
};

/// Puts `text` on the system clipboard.
///
/// # Errors
/// If the clipboard couldn't take it.
#[cfg(windows)]
pub fn copy_text(text: &str) -> Result<(), String> {
    crate::windows::copy_text(text).map_err(|e| format!("clipboard: {e}"))
}

/// Puts `text` on the system clipboard.
///
/// # Errors
/// If no clipboard tool could take it.
#[cfg(not(windows))]
pub fn copy_text(text: &str) -> Result<(), String> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let x11 = std::env::var_os("DISPLAY").is_some();
    let mut tools: Vec<(&str, &[&str])> = Vec::new();
    if wayland {
        tools.push(("wl-copy", &[]));
    }
    if x11 {
        tools.push(("xclip", &["-selection", "clipboard"]));
        tools.push(("xsel", &["--clipboard", "--input"]));
    }
    if tools.is_empty() {
        return Err("no display: there is no clipboard".into());
    }
    let mut problems = Vec::new();
    for (program, args) in tools {
        match pipe_to(program, args, text) {
            Ok(()) => return Ok(()),
            Err(e) => problems.push(format!("{program}: {e}")),
        }
    }
    Err(problems.join("; "))
}

#[cfg(not(windows))]
fn pipe_to(program: &str, args: &[&str], text: &str) -> Result<(), String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("no stdin")?
        .write_all(text.as_bytes())
        .map_err(|e| e.to_string())?;
    // wl-copy and xclip fork to serve the selection; reap the parent.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

// The Windows clipboard is tested in `crate::windows`.
#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn copy_uses_wl_copy_on_wayland_and_reports_failures() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("clipboard");
        let tool = dir.path().join("wl-copy");
        std::fs::write(&tool, format!("#!/bin/sh\ncat > {}\n", out.display())).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: nextest runs each test in its own process.
        unsafe {
            std::env::set_var(
                "PATH",
                format!(
                    "{}:{}",
                    dir.path().display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            );
            std::env::set_var("WAYLAND_DISPLAY", "wayland-test");
            std::env::remove_var("DISPLAY");
        }
        copy_text("Buy milk\nCall mum").unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::fs::read_to_string(&out).unwrap_or_default() != "Buy milk\nCall mum" {
            assert!(std::time::Instant::now() < deadline, "wl-copy got nothing");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
        assert!(copy_text("x").unwrap_err().contains("no display"));
        unsafe {
            std::env::set_var("DISPLAY", ":99");
            std::env::set_var("PATH", dir.path());
        }
        let err = copy_text("x").unwrap_err();
        assert!(err.contains("xclip") && err.contains("xsel"), "{err}");
    }
}
