//! The admin commands behind `iwilldo-server <command>` (ADR 0003 §Server,
//! `docs/server.md` §CLI). Each works on the database in a data directory,
//! and prints what it did; `main.rs` parses the arguments.
//!
//! Run them with the server stopped (`docker compose run --rm`), except
//! `agent`, which is safe next to a running server: SQLite serialises the
//! writes, and the server reads agents per request.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use chrono_tz::Tz;
use iwilldo_domain::{AgentId, UserId};
use iwilldo_migrate::{ImportOptions, WbdDump, migrate};
use iwilldo_store::{ServerStore, StoreError};

use crate::{auth, config, server_node};

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    /// Bad arguments or a missing database (exit status 2).
    #[error("{0}")]
    Usage(String),
    #[error("{0}")]
    Failed(String),
}

impl From<StoreError> for CliError {
    fn from(e: StoreError) -> Self {
        CliError::Failed(e.to_string())
    }
}

pub type CliResult = Result<String, CliError>;

/// `text` with every control character escaped (`\u{1b}`, `\n`, `\t`), for
/// names the CLI prints from the database: a stored name can't drive the
/// admin's terminal or break a row of a listing (review S1 #8).
pub fn printable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// Everything the CLI prints, on top of [`printable`] names: control
/// characters other than line breaks and tabs are escaped, so no line of a
/// report (the import report quotes the fork's names) reaches the terminal
/// raw.
pub fn terminal_safe(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() && c != '\n' && c != '\t' {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// Opens an existing database; opening a missing path would create an empty
/// one, so that is refused.
fn open_existing(data_dir: &Path) -> Result<(PathBuf, ServerStore), CliError> {
    let path = config::db_path(data_dir);
    if !path.is_file() {
        return Err(CliError::Usage(format!(
            "no database at {} (set IWILLDO_DATA_DIR or --data-dir)",
            path.display()
        )));
    }
    let store = ServerStore::open(&path)
        .map_err(|e| CliError::Failed(format!("{}: {e}", path.display())))?;
    Ok((path, store))
}

/// `rotate-server-id`: a new identity, so every device re-sends its whole
/// state at its next sync. After restoring the database from a copy.
pub fn rotate_server_id(data_dir: &Path) -> CliResult {
    let (path, mut store) = open_existing(data_dir)?;
    let old = store.server_id()?;
    let new = store.rotate_server_id()?;
    Ok(format!("{}: server id {old} -> {new}\n", path.display()))
}

/// `reset-dataset`: empties every space (users, spaces, members and agents
/// stay) under a new dataset id, and writes every space's inbox again at
/// once (with this server's node), so a device pulling the new dataset gets
/// it; devices discard their replicas and pull again without re-sending.
pub fn reset_dataset(data_dir: &Path, now_ms: i64) -> CliResult {
    let (path, mut store) = open_existing(data_dir)?;
    let old = store.dataset_id()?;
    let new = store.reset_dataset()?;
    let mut clock = iwilldo_sync::HlcClock::new(server_node(&store.server_id()?));
    let spaces = store.space_ids()?;
    for &space in &spaces {
        let hlc = clock.tick(now_ms);
        let changes: Vec<iwilldo_sync::Change> =
            iwilldo_domain::ops::ensure_inbox(&iwilldo_domain::SpaceData::new(space), now_ms)
                .into_iter()
                .map(|w| iwilldo_sync::Change::stamp(w, hlc))
                .collect();
        store.apply_server_changes(space, &changes)?;
    }
    Ok(format!(
        "{}: every space emptied; dataset id {old} -> {new}; {} inboxes written again\n",
        path.display(),
        spaces.len()
    ))
}

/// `import-wbd <db-dir> --archive <dir> [--tz <zone>]`: replaces everything
/// with the fork's data under a new dataset id (PLAN §3). The legacy archive
/// is written first, so nothing is replaced if it can't be; the database is
/// created if missing. Prints the import report.
pub fn import_wbd(
    data_dir: &Path,
    dump_dir: &Path,
    archive_dir: &Path,
    tz: Tz,
    now_ms: i64,
) -> CliResult {
    let dump = WbdDump::open(dump_dir).map_err(|e| CliError::Failed(e.to_string()))?;
    std::fs::create_dir_all(data_dir)
        .map_err(|e| CliError::Failed(format!("{}: {e}", data_dir.display())))?;
    let path = config::db_path(data_dir);
    let mut store = ServerStore::open(&path)
        .map_err(|e| CliError::Failed(format!("{}: {e}", path.display())))?;
    let opts = ImportOptions {
        now_ms,
        node: server_node(&store.server_id()?),
        tz,
    };
    let migration = migrate(&dump, &opts).map_err(|e| CliError::Failed(e.to_string()))?;
    migration.archive.write_to(archive_dir).map_err(|e| {
        CliError::Failed(format!(
            "legacy archive {}: {e}; nothing was imported",
            archive_dir.display()
        ))
    })?;
    let report = store.import_dataset(&migration.data)?;
    let mut out = migration.report.to_markdown();
    let _ = write!(
        out,
        "\nImported into {}: {} users, {} spaces, {} agents, {} changes; new dataset id {}.\n\
         Legacy archive: {} files in {}.\n",
        path.display(),
        report.users,
        report.spaces,
        report.agents,
        report.changes,
        report.dataset_id,
        migration.archive.files.len(),
        archive_dir.display(),
    );
    Ok(out)
}

/// A user by Authentik username (`user_by_username`), or by id when
/// `user` is a UUID.
fn find_user(store: &ServerStore, user: &str) -> Result<UserId, CliError> {
    let found = match user.parse::<UserId>() {
        Ok(id) => store.user(id)?,
        Err(_) => store.user_by_username(user)?,
    };
    found
        .map(|u| u.id)
        .ok_or_else(|| CliError::Failed(format!("no user {user}")))
}

/// `agent create --user <username> <name>`: prints the new agent and its
/// token, which is shown only this once.
pub fn agent_create(data_dir: &Path, user: &str, name: &str, now_ms: i64) -> CliResult {
    let name = name.trim();
    if name.is_empty() {
        return Err(CliError::Usage("the agent's name is empty".into()));
    }
    if name.chars().any(char::is_control) {
        return Err(CliError::Usage(
            "the agent's name contains a control character or a line break".into(),
        ));
    }
    let (_, mut store) = open_existing(data_dir)?;
    let user = find_user(&store, user)?;
    let token = auth::new_agent_token();
    let agent = store.create_agent(user, name, auth::token_hash(&token), now_ms)?;
    Ok(format!(
        "agent {} ({}) for user {user}\ntoken: {token}\n(shown once; the server keeps only its SHA-256)\n",
        agent.id,
        printable(&agent.name)
    ))
}

/// `agent list --user <username>`: id, name, creation time and state.
pub fn agent_list(data_dir: &Path, user: &str) -> CliResult {
    let (_, store) = open_existing(data_dir)?;
    let user = find_user(&store, user)?;
    let mut out = String::new();
    for a in store.agents_of(user)? {
        let _ = writeln!(
            out,
            "{}\t{}\t{}\t{}",
            a.id,
            printable(&a.name),
            a.created_at,
            if a.revoked { "revoked" } else { "live" }
        );
    }
    Ok(out)
}

/// `agent revoke <agent-id>`: its tokens stop working at once.
pub fn agent_revoke(data_dir: &Path, agent: AgentId) -> CliResult {
    let (_, mut store) = open_existing(data_dir)?;
    store.revoke_agent(agent)?;
    Ok(format!("agent {agent} revoked\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_is_escaped() {
        assert_eq!(printable("a\u{1b}[2J\nb\tc"), "a\\u{1b}[2J\\nb\\tc");
        assert_eq!(printable("Ålice 🌱"), "Ålice 🌱");
        assert_eq!(
            terminal_safe("a\u{1b}b\nc\td\re\u{9b}"),
            "a\\u{1b}b\nc\td\\re\\u{9b}"
        );
    }
}
