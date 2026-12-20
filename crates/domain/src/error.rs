//! Domain errors. Messages follow the fork's wording where the fork has one
//! (MCP batch errors, REST 404/409 texts; `docs/fork/mcp.md`, `rest.md`),
//! because T4 diffs them. The MCP and REST layers (M2 B3) wrap them in their
//! own envelopes (`Nothing was applied. Entry #N: <message>`, `{code, message}`).

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// REST 404.
    NotFound,
    /// REST 400 / MCP validation.
    Invalid,
    /// REST 409 (placement, completed tasks, inbox, templates).
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DomainError {
    pub kind: ErrorKind,
    pub message: String,
}

impl DomainError {
    pub fn not_found(message: impl Into<String>) -> DomainError {
        DomainError {
            kind: ErrorKind::NotFound,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> DomainError {
        DomainError {
            kind: ErrorKind::Invalid,
            message: message.into(),
        }
    }

    pub fn conflict(message: impl Into<String>) -> DomainError {
        DomainError {
            kind: ErrorKind::Conflict,
            message: message.into(),
        }
    }
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DomainError {}

pub type DomainResult<T> = Result<T, DomainError>;
