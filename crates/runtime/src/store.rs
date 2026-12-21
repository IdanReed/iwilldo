//! The core's `Store` effect on [`iwilldo_store::DeviceStore`] (ADR 0003
//! §Effects): one connection per process, owned by the store worker, which
//! runs operations in the order the core issued them.
//!
//! The replica is shared by every process of a profile (PLAN §1). Every
//! write by any process bumps the store's `local_seq`, so
//! [`StoreHandler::foreign_commit`] (asked by the [`crate::watch`]er) tells
//! the core about writes it hasn't seen; the core then reads
//! `Store::ChangesSince` from its own `local_seq`, which it advances only
//! from feeds, so no write can be skipped. Our own writes come back too,
//! and merging them again is a no-op.

use std::path::{Path, PathBuf};

use iwilldo_core::effects::{ResponseOutcome, Snapshot, StoreOperation, StoreResult};
use iwilldo_store::{DeviceSnapshot, DeviceStore};

/// Performs `Store` requests against the profile's replica.
pub struct StoreHandler {
    store: Result<DeviceStore, String>,
    /// Where `ApplyResponse` exports unsynced changes on a dataset change.
    files_dir: PathBuf,
    /// `local_seq` at the last [`StoreHandler::foreign_commit`].
    seen_seq: u64,
}

impl StoreHandler {
    /// Opens (creating it and its directory if needed) the replica at
    /// `replica`. A replica that can't be opened answers every request with
    /// `StoreResult::Error`: the core then runs in memory and says so.
    pub fn open(replica: &Path, files_dir: &Path) -> StoreHandler {
        let store = open(replica);
        let seen_seq = store
            .as_ref()
            .ok()
            .and_then(|s| s.local_seq().ok())
            .unwrap_or(0);
        StoreHandler {
            store,
            files_dir: files_dir.to_path_buf(),
            seen_seq,
        }
    }

    /// An in-memory replica (tests).
    pub fn in_memory(files_dir: &Path) -> StoreHandler {
        StoreHandler {
            store: DeviceStore::open_in_memory().map_err(|e| e.to_string()),
            files_dir: files_dir.to_path_buf(),
            seen_seq: 0,
        }
    }

    /// Why the replica couldn't be opened, if it couldn't.
    pub fn error(&self) -> Option<&str> {
        self.store.as_ref().err().map(String::as_str)
    }

    /// Performs one request.
    pub fn execute(&mut self, operation: &StoreOperation) -> StoreResult {
        let store = match &mut self.store {
            Ok(store) => store,
            Err(e) => return StoreResult::Error(format!("the replica can't be opened: {e}")),
        };
        let result = match operation {
            StoreOperation::Load => store.load().map(loaded),
            StoreOperation::ApplyLocal {
                space,
                changes,
                last_hlc,
            } => store
                .apply_local(*space, changes, *last_hlc)
                .map(StoreResult::Applied),
            StoreOperation::Outbox { limit } => store.outbox(*limit).map(|entries| {
                StoreResult::Outbox(
                    entries
                        .into_iter()
                        .map(|e| (e.id, e.space, e.change))
                        .collect(),
                )
            }),
            StoreOperation::SyncRequest { limit } => store
                .sync_request(*limit)
                .map(|(request, last)| StoreResult::Request(Box::new(request), last)),
            StoreOperation::Ack { up_to } => store.ack(*up_to).map(|()| StoreResult::Done),
            StoreOperation::ApplyResponse { response, last_hlc } => {
                if let Err(e) = std::fs::create_dir_all(&self.files_dir) {
                    return StoreResult::Error(format!(
                        "can't create {}: {e}",
                        self.files_dir.display()
                    ));
                }
                store
                    .apply_response(response, *last_hlc, &self.files_dir)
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
            // Re-stamp, then a fresh load (the core installs it).
            StoreOperation::Restamp { server_now_ms } => store
                .restamp(*server_now_ms)
                .and_then(|_| store.load())
                .map(loaded),
            StoreOperation::ChangesSince { local_seq } => {
                store.changes_since(*local_seq).map(|feed| {
                    StoreResult::Feed(feed.local_seq, feed.changes, feed.reload, feed.outbox_items)
                })
            }
            StoreOperation::SetPref { key, value } => {
                store.set_pref(key, value).map(|()| StoreResult::Done)
            }
            StoreOperation::Reset => store.reset().and_then(|()| store.load()).map(loaded),
        };
        result.unwrap_or_else(|e| StoreResult::Error(e.to_string()))
    }

    /// True if the replica's `local_seq` moved since the last call: some
    /// process (possibly this one) wrote it.
    pub fn foreign_commit(&mut self) -> bool {
        let Ok(store) = &self.store else {
            return false;
        };
        match store.local_seq() {
            Ok(seq) if seq != self.seen_seq => {
                self.seen_seq = seq;
                true
            }
            _ => false,
        }
    }
}

fn open(replica: &Path) -> Result<DeviceStore, String> {
    if let Some(dir) = replica.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    DeviceStore::open(replica).map_err(|e| format!("{}: {e}", replica.display()))
}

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
