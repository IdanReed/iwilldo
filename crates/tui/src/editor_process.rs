//! Running the editor's command line on a file ([`crate::external`]): the
//! one part of it that differs between Unix and Windows.

use std::{
    io,
    path::Path,
    process::{Command, ExitStatus},
};

/// The editor when nothing names one.
pub const DEFAULT_EDITOR: &str = if cfg!(windows) { "notepad" } else { "vi" };

/// Runs `command`, a shell command line, with `file` as its last argument
/// and waits for it.
#[cfg(not(windows))]
pub fn run(command: &str, file: &Path) -> io::Result<ExitStatus> {
    Command::new("sh")
        .arg("-c")
        .arg(format!("{command} \"$1\""))
        .arg("iwilldo-editor")
        .arg(file)
        .status()
}

/// Runs `command`, a `cmd` command line, with `file` as its last argument
/// and waits for it.
#[cfg(windows)]
pub fn run(command: &str, file: &Path) -> io::Result<ExitStatus> {
    use std::os::windows::process::CommandExt;
    // With /s, cmd drops the outer quotes and takes the rest as it is.
    Command::new("cmd")
        .raw_arg(format!("/d /s /c \"{command} \"{}\"\"", file.display()))
        .status()
}
