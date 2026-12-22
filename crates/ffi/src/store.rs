//! The Rust-side handler for `iwilldo_core::Effect::Store` (ADR 0003
//! §Effects): every operation is the matching `iwilldo_store::DeviceStore`
//! call, one to one. It runs on the store worker, which owns the connection
//! and serves requests in the order the core issued them.

use std::path::{Path, PathBuf};

use iwilldo_core::effects::{ResponseOutcome, Snapshot, StoreOperation, StoreResult};
use iwilldo_store::{DeviceSnapshot, DeviceStore};

/// The device replica, or why it couldn't be opened. An unusable database
/// answers every operation with `StoreResult::Error`; the core then runs in
/// memory only and says so.
pub struct Store {
    db: Result<DeviceStore, String>,
    /// Where `ApplyResponse` exports the unsynced outbox when the server's
    /// dataset changed (the shell's files directory).
    files_dir: PathBuf,
}

impl Store {
    /// Opens (creating it and its parent directories if needed) the replica
    /// at `path`; `files_dir` is where exports go.
    pub fn open(path: &Path, files_dir: &Path) -> Self {
        let db = (|| {
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            DeviceStore::open(path).map_err(|e| e.to_string())
        })()
        .map_err(|e| format!("open {}: {e}", path.display()));
        Store {
            db,
            files_dir: files_dir.to_path_buf(),
        }
    }

    /// Performs one operation.
    pub fn execute(&mut self, operation: &StoreOperation) -> StoreResult {
        let db = match &mut self.db {
            Ok(db) => db,
            Err(message) => return StoreResult::Error(message.clone()),
        };
        let result = match operation {
            StoreOperation::Load => db.load().map(loaded),
            StoreOperation::ApplyLocal {
                space,
                changes,
                last_hlc,
            } => db
                .apply_local(*space, changes, *last_hlc)
                .map(StoreResult::Applied),
            StoreOperation::Outbox { limit } => db.outbox(*limit).map(|entries| {
                StoreResult::Outbox(
                    entries
                        .into_iter()
                        .map(|e| (e.id, e.space, e.change))
                        .collect(),
                )
            }),
            StoreOperation::SyncRequest { limit } => db
                .sync_request(*limit)
                .map(|(request, last)| StoreResult::Request(Box::new(request), last)),
            StoreOperation::Ack { up_to } => db.ack(*up_to).map(|()| StoreResult::Done),
            StoreOperation::ApplyResponse { response, last_hlc } => {
                if let Err(e) = std::fs::create_dir_all(&self.files_dir) {
                    return StoreResult::Error(format!("create {}: {e}", self.files_dir.display()));
                }
                db.apply_response(response, *last_hlc, &self.files_dir)
                    .map(|o| {
                        StoreResult::Responded(ResponseOutcome {
                            server_changed: o.server_changed,
                            dataset_changed: o.dataset_changed,
                            requeued: o.requeued,
                            exported: o
                                .exported
                                .map(|(path, n)| (path.to_string_lossy().into_owned(), n)),
                            dropped: o.dropped,
                        })
                    })
            }
            StoreOperation::ChangesSince { local_seq } => {
                db.changes_since(*local_seq).map(|feed| {
                    StoreResult::Feed(feed.local_seq, feed.changes, feed.reload, feed.outbox_items)
                })
            }
            StoreOperation::SetPref { key, value } => {
                db.set_pref(key, value).map(|()| StoreResult::Done)
            }
            // Reset, then a fresh load (the core installs it).
            StoreOperation::Reset => db.reset().and_then(|()| db.load()).map(loaded),
            // Re-stamp from the server's time, then a fresh load (F2,
            // review M1 #2).
            StoreOperation::Restamp { server_now_ms } => db
                .restamp(*server_now_ms)
                .and_then(|_| db.load())
                .map(loaded),
        };
        result.unwrap_or_else(|e| StoreResult::Error(e.to_string()))
    }
}

/// `DeviceSnapshot` in the core's types.
fn loaded(s: DeviceSnapshot) -> StoreResult {
    StoreResult::Loaded(Box::new(Snapshot {
        node: s.node,
        last_hlc: s.last_hlc,
        server_id: s.server_id,
        dataset_id: s.dataset_id,
        spaces: s
            .spaces
            .into_iter()
            .map(|(id, space)| (id, (space.cursor, space.replica)))
            .collect(),
        memberships: s.memberships,
        profiles: s.profiles,
        agents: s.agents,
        outbox_len: s.outbox_len,
        outbox_items: s.outbox_items,
        local_seq: s.local_seq,
        prefs: s.prefs,
    }))
}

#[cfg(test)]
mod tests;
