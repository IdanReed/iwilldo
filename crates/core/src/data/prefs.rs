//! Per-device preferences (never synced, PLAN §3): a string map loaded with
//! the replica and persisted key by key with `Store::SetPref` after every
//! update that changed one.

use std::collections::{BTreeMap, BTreeSet};

use crux_core::Command;

use super::DataInternal;
use super::cmd;
use crate::effects::StoreOperation;
use crate::{Cmd, Model};

/// The keys the data half reads. `ui` keeps its own keys under the `ui.`
/// prefix (plan mode, panes, zen, expanded tree nodes, the source …).
pub mod keys {
    /// The current space's id.
    pub const SPACE: &str = "space";
    /// `"true"`: the Yours filter (a shared space shows only the user's
    /// tasks and unassigned ones).
    pub const YOURS_ONLY: &str = "yours_only";
    /// `system` | `light` | `dark`.
    pub const THEME: &str = "theme";
    /// The device's dark and light colour themes (`palette::pref_name`).
    pub const PALETTE_DARK: &str = "ui.palette.dark";
    pub const PALETTE_LIGHT: &str = "ui.palette.light";
    /// The sync server (debug builds may change it).
    pub const SERVER_URL: &str = "server_url";
    /// The OIDC issuer (debug builds may change it).
    pub const ISSUER: &str = "issuer";
    /// The signed-in user's id (from `GET /api/v1/me`), "" when signed out.
    pub const ME: &str = "me";
    /// When the last sync round finished (Unix ms).
    pub const LAST_SYNC: &str = "last_sync_ms";
}

/// The production server and identity provider (PLAN §1 Name, §4).
pub const DEFAULT_SERVER_URL: &str = "https://iwilldo.svc.idanreed.com";
pub const DEFAULT_ISSUER: &str = "https://auth.idanreed.com/application/o/iwilldo/";
pub const CLIENT_ID: &str = "iwilldo";
/// The mobile apps' custom-scheme redirect; desktop shells pick a loopback.
pub const MOBILE_REDIRECT_URI: &str = "com.idanreed.iwilldo:/oauth2redirect";
pub const SCOPES: [&str; 4] = ["openid", "profile", "email", "offline_access"];

#[derive(Debug, Default)]
pub(crate) struct Prefs {
    values: BTreeMap<String, String>,
    /// Keys written since the last persist.
    dirty: BTreeSet<String>,
}

impl Prefs {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// Returns whether the value changed.
    pub fn set(&mut self, key: &str, value: String) -> bool {
        if self.values.get(key) == Some(&value) {
            return false;
        }
        self.values.insert(key.to_owned(), value);
        self.dirty.insert(key.to_owned());
        true
    }

    /// The stored values, overlaid with anything written before they came.
    pub fn install(&mut self, stored: BTreeMap<String, String>) {
        let mut values = stored;
        for key in &self.dirty {
            if let Some(v) = self.values.get(key) {
                values.insert(key.clone(), v.clone());
            }
        }
        self.values = values;
    }

    fn take_dirty(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.dirty)
            .into_iter()
            .filter_map(|k| self.values.get(&k).map(|v| (k, v.clone())))
            .collect()
    }

    pub fn server_url(&self) -> String {
        self.get(keys::SERVER_URL)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_SERVER_URL)
            .trim_end_matches('/')
            .to_owned()
    }

    pub fn issuer(&self) -> String {
        self.get(keys::ISSUER)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_ISSUER)
            .to_owned()
    }
}

/// `Store::SetPref` for every preference written during this update (after
/// the replica loaded: before that there is nowhere to write them, and the
/// load keeps them).
pub(crate) fn persist(model: &mut Model) -> Cmd {
    if !model.data.replica.loaded {
        return Command::done();
    }
    let writes = model.data.prefs.take_dirty();
    Command::all(writes.into_iter().map(|(key, value)| {
        cmd::store(StoreOperation::SetPref { key, value }, DataInternal::Saved)
    }))
}
