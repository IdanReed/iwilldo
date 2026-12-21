//! Text bounds, shared by the operations, the sync validation
//! (`iwilldo_sync::validate`, which re-exports the constants) and the
//! importer, so what an operation writes always passes `validate_shape`
//! (ADR 0002 §Sync "Validation"; review M1 #5).

/// Titles, names, checklist text, icons: at most this many bytes, one line.
pub const MAX_TITLE_LEN: usize = 1024;

/// Descriptions and RRULEs: at most this many bytes.
pub const MAX_TEXT_LEN: usize = 16 * 1024;

/// One line: each `\r\n`, `\n` or `\r` becomes a space, as the importer
/// joins titles (deviation mig-5).
pub fn one_line(text: &str) -> String {
    if text.contains(['\n', '\r']) {
        text.replace("\r\n", " ").replace(['\n', '\r'], " ")
    } else {
        text.to_owned()
    }
}

/// `Invalid("<what> is too long (max <max> bytes)")` past `max` bytes.
pub(crate) fn check_len(text: &str, max: usize, what: &str) -> crate::DomainResult<()> {
    if text.len() > max {
        Err(crate::DomainError::invalid(format!(
            "{what} is too long (max {max} bytes)"
        )))
    } else {
        Ok(())
    }
}
