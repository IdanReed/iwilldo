//! Descriptions in `$EDITOR` (PLAN §1 "Rich text": the TUI opens `$EDITOR`
//! for long descriptions). The text goes to a temporary `.md` file, the
//! editor runs on the terminal, and what it saved comes back.

use std::io::Write;

use crate::editor_process;

/// The editor command: `[defaults] editor`, else `$VISUAL`, else `$EDITOR`,
/// else `vi` (`notepad` on Windows).
pub fn editor_command(configured: Option<&str>) -> String {
    configured
        .map(str::to_owned)
        .or_else(|| {
            std::env::var("VISUAL")
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
        .or_else(|| {
            std::env::var("EDITOR")
                .ok()
                .filter(|v| !v.trim().is_empty())
        })
        .unwrap_or_else(|| editor_process::DEFAULT_EDITOR.to_owned())
}

/// What the editor left.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The file changed: the new text (one trailing newline removed).
    Saved(String),
    /// The editor exited without changing it, or with an error status.
    Unchanged,
}

/// Runs `command` (a shell command line; the file is appended) on `text`
/// and returns the result. The caller hands the terminal over first.
///
/// # Errors
/// If the file can't be written or read, or the editor can't be started.
pub fn edit(command: &str, text: &str) -> Result<Outcome, String> {
    let mut file = tempfile::Builder::new()
        .prefix("iwilldo-description-")
        .suffix(".md")
        .tempfile()
        .map_err(|e| format!("can't make a file for the editor: {e}"))?;
    let original = if text.is_empty() || text.ends_with('\n') {
        text.to_owned()
    } else {
        format!("{text}\n")
    };
    file.write_all(original.as_bytes())
        .and_then(|()| file.flush())
        .map_err(|e| format!("can't write the description file: {e}"))?;
    // Closed, not deleted: Windows editors may refuse a file we have open.
    let path = file.into_temp_path();
    let status = editor_process::run(command, &path)
        .map_err(|e| format!("can't run the editor ({command}): {e}"))?;
    if !status.success() {
        return Ok(Outcome::Unchanged);
    }
    let saved = std::fs::read_to_string(&path)
        .map_err(|e| format!("can't read the description back: {e}"))?;
    #[cfg(windows)]
    let saved = saved.replace("\r\n", "\n");
    if saved == original {
        return Ok(Outcome::Unchanged);
    }
    Ok(Outcome::Saved(
        saved.strip_suffix('\n').unwrap_or(&saved).to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_editor_edits_a_file_and_its_changes_come_back() {
        // An "editor" that appends a line.
        let saved = edit("sh -c 'printf \"more\\n\" >> \"$0\"'", "# Plan\nfirst").unwrap();
        assert_eq!(saved, Outcome::Saved("# Plan\nfirst\nmore".into()));
        // One that leaves the file alone, and one that fails.
        assert_eq!(edit("true", "same").unwrap(), Outcome::Unchanged);
        assert_eq!(
            edit("sh -c 'echo x >> \"$0\"; exit 3'", "x").unwrap(),
            Outcome::Unchanged
        );
        // An empty description stays empty unless written to.
        assert_eq!(
            edit("sh -c 'printf hello > \"$0\"'", "").unwrap(),
            Outcome::Saved("hello".into())
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_editor_edits_a_file_and_its_changes_come_back_on_windows() {
        let dir = tempfile::tempdir().unwrap();
        // An "editor" in a folder with a space, given its own argument.
        let script = |name: &str, body: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("@echo off\r\n{body}\r\n")).unwrap();
            format!("\"{}\" /arg", path.display())
        };
        let append = script("my editor.cmd", ">>%2 echo more");
        assert_eq!(
            edit(&append, "# Plan\nfirst").unwrap(),
            Outcome::Saved("# Plan\nfirst\nmore".into())
        );
        let keep = script("keep.cmd", "exit /b 0");
        assert_eq!(edit(&keep, "same").unwrap(), Outcome::Unchanged);
        let fail = script("fail.cmd", ">>%2 echo x\r\nexit /b 3");
        assert_eq!(edit(&fail, "x").unwrap(), Outcome::Unchanged);
    }

    #[test]
    fn the_configured_editor_comes_first() {
        assert_eq!(editor_command(Some("nvim -u NONE")), "nvim -u NONE");
    }
}
