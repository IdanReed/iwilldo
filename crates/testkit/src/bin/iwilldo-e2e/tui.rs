//! The real TUI (`iwilldo`) in a pseudo-terminal, driven by keys: quick
//! capture (`Ctrl-a`, the name, then its place), search (`/`) to focus a task by a word of its title,
//! then the default keymap's commands (`space` done, `d` trash on a search
//! hit, `s` the date picker and its `2` for Tomorrow), `Esc` to close.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use crate::pty::Pty;

/// On screen only while a new task waits for its place.
const PLACING: &str = "Escape rename";

pub struct Tui {
    pub pty: Pty,
    pub replica: PathBuf,
}

/// The environment of a desktop binary in the e2e: its own config, data and
/// state directories, the file session store (no Secret Service), the debug
/// server override.
pub fn isolate(cmd: &mut Command, dir: &Path) {
    cmd.env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_DATA_HOME", dir.join("data"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("IWILLDO_DEBUG", "1")
        .env_remove("IWILLDO_PROFILE")
        .env_remove("DBUS_SESSION_BUS_ADDRESS");
}

impl Tui {
    /// Starts `bin` on `replica` (already enrolled) and waits for its first
    /// frame.
    pub fn start(bin: &Path, dir: &Path, replica: &Path) -> Result<Tui, String> {
        let mut cmd = Command::new(bin);
        cmd.arg("--replica")
            .arg(replica)
            .arg("--config")
            .arg(dir.join("config.toml"))
            .env("TERM", "xterm-256color");
        isolate(&mut cmd, dir);
        let pty = Pty::spawn(cmd, 200, 50);
        // The first frame (the keyboard-enhancement query goes unanswered
        // and times out first).
        if !pty.wait_for("Personal", Duration::from_secs(20)) {
            return Err(format!("the TUI never drew:\n{}", pty.screen()));
        }
        Ok(Tui {
            pty,
            replica: replica.to_path_buf(),
        })
    }

    /// Quick add: `Ctrl-a`, the line, Enter, then Enter again to drop the
    /// task in the list it highlights.
    pub fn capture(&mut self, line: &str) -> Result<(), String> {
        self.pty.keys(b"\x01");
        self.pty.keys(line.as_bytes());
        self.pty.keys(b"\r");
        if !self.pty.wait_for(PLACING, Duration::from_secs(10)) {
            return Err(format!(
                "the TUI never asked where {line:?} goes:\n{}",
                self.pty.screen()
            ));
        }
        self.pty.keys(b"\r");
        if !self.pty.wait_until_gone(PLACING, Duration::from_secs(10)) {
            return Err(format!(
                "the TUI never placed {line:?}:\n{}",
                self.pty.screen()
            ));
        }
        Ok(())
    }

    /// Searches for `word` and leaves the box: the first hit is focused.
    fn find(&mut self, word: &str) {
        self.pty.keys(b"/");
        self.pty.keys(word.as_bytes());
        self.pty.keys(b"\r");
    }

    pub fn toggle(&mut self, word: &str) {
        self.find(word);
        self.pty.keys(b" ");
        self.pty.escape();
    }

    pub fn trash(&mut self, word: &str) {
        self.find(word);
        self.pty.keys(b"d");
        self.pty.escape();
    }

    /// The date picker's "Tomorrow" (its second quick choice).
    pub fn tomorrow(&mut self, word: &str) {
        self.find(word);
        self.pty.keys(b"s");
        self.pty.keys(b"2");
        self.pty.escape();
    }
}
