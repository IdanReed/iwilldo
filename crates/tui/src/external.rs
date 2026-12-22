//! Descriptions in `$EDITOR` (PLAN §1 "Rich text": the TUI opens `$EDITOR`
//! for long descriptions). The text goes to a temporary `.md` file, the
//! editor runs on the terminal, and what it saved comes back.

use std::{io::Write, process::Command};

/// The editor command: `[defaults] editor`, else `$VISUAL`, else `$EDITOR`,
/// else `vi`.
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
        .unwrap_or_else(|| "vi".to_owned())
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
    let path = file.path().to_path_buf();
    let status = Command::new("sh")
        .arg("-c")
        .arg(format!("{command} \"$1\""))
        .arg("iwilldo-editor")
        .arg(&path)
        .status()
        .map_err(|e| format!("can't run the editor ({command}): {e}"))?;
    if !status.success() {
        return Ok(Outcome::Unchanged);
    }
    let saved = std::fs::read_to_string(&path)
        .map_err(|e| format!("can't read the description back: {e}"))?;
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

    #[test]
    fn the_configured_editor_comes_first() {
        assert_eq!(editor_command(Some("nvim -u NONE")), "nvim -u NONE");
    }
}
