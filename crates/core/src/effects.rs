//! Effects (ADR 0003 §Effects; the Idid ADR 0005 pattern).
//!
//! `Store` is handled in Rust: by `iwilldo-ffi`'s `EffectRouter` (a store
//! worker over `iwilldo_store::DeviceStore`) on mobile and by
//! `iwilldo-runtime` on the desktop, so its payloads are plain Rust types.
//! `Http`, `Time`, `Auth`, `Platform` and `Widgets` go to the shell (mobile)
//! or the runtime (desktop); their operations derive `Facet` and serde, and
//! `iwilldo-ffi` re-exports them in the FFI-level effect.
//!
//! Task discipline (Crux #577): every command task awaits one request and
//! then sends one event; multi-step flows are chains of internal events.

use std::collections::BTreeMap;

use crux_core::{capability::Operation, macros::effect, render::RenderOperation};
use crux_http::protocol::HttpRequest;
use facet::Facet;
use iwilldo_domain::{AgentProfile, MemberProfile, SpaceId, SpaceInfo};
use iwilldo_sync::{Change, Hlc, SpaceReplica, SyncRequest, SyncResponse};
use serde::{Deserialize, Serialize};

use crate::view_model::TodayWidgetVm;

#[effect]
#[derive(Debug)]
pub enum Effect {
    Render(RenderOperation),
    Store(StoreOperation),
    Http(HttpRequest),
    Time(TimeOperation),
    Auth(AuthOperation),
    Platform(PlatformOperation),
    Widgets(WidgetsOperation),
}

// ───────────────────────────── Store (Rust) ─────────────────────────────

/// A request to the device replica (`iwilldo_store::DeviceStore`).
#[derive(Clone, Debug, PartialEq)]
pub enum StoreOperation {
    /// `DeviceStore::load`.
    Load,
    /// `DeviceStore::apply_local`.
    ApplyLocal {
        space: SpaceId,
        changes: Vec<Change>,
        last_hlc: Hlc,
    },
    /// `DeviceStore::outbox`.
    Outbox { limit: usize },
    /// `DeviceStore::sync_request`: the next round's request built from the
    /// replica file (current cursors, ids, the oldest `limit` outbox
    /// entries), so processes sharing one replica never send stale cursors.
    /// Answers `StoreResult::Request`; ack the returned id after
    /// `ApplyResponse`.
    SyncRequest { limit: usize },
    /// `DeviceStore::ack`.
    Ack { up_to: i64 },
    /// `DeviceStore::apply_response` (the handler supplies the export dir).
    ApplyResponse {
        response: Box<SyncResponse>,
        last_hlc: Hlc,
    },
    /// `DeviceStore::changes_since`: the desktop's shared replica, and on
    /// every platform the outbox's item count after the core's own writes
    /// and acks.
    ChangesSince { local_seq: u64 },
    /// `DeviceStore::set_pref`.
    SetPref { key: String, value: String },
    /// `DeviceStore::reset`, then a fresh `Load`.
    Reset,
    /// `DeviceStore::restamp(server_now_ms)`, then a fresh `Load`: the
    /// server refused this device's stamps as more than a day ahead of its
    /// clock (`clock_drift`), so what the fast clock wrote is re-stamped
    /// from the server's time. Answers `Loaded` (review M1 #2).
    Restamp { server_now_ms: i64 },
}

/// `iwilldo_store::DeviceSnapshot` in core types.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub node: u64,
    pub last_hlc: Hlc,
    pub server_id: String,
    pub dataset_id: String,
    /// Per space: its cursor and replica.
    pub spaces: BTreeMap<SpaceId, (u64, SpaceReplica)>,
    pub memberships: Vec<SpaceInfo>,
    pub profiles: Vec<MemberProfile>,
    pub agents: Vec<AgentProfile>,
    pub outbox_len: usize,
    /// `DeviceSnapshot::outbox_items`: entities the outbox holds changes
    /// for (the pending count).
    pub outbox_items: usize,
    pub local_seq: u64,
    pub prefs: BTreeMap<String, String>,
}

/// `iwilldo_store::ResponseOutcome` in core types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResponseOutcome {
    pub server_changed: bool,
    pub dataset_changed: bool,
    pub requeued: usize,
    /// Where the unsynced changes were exported, and how many.
    pub exported: Option<(String, usize)>,
    pub dropped: Vec<SpaceId>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StoreResult {
    Loaded(Box<Snapshot>),
    /// `(outbox id, space, change)`.
    Outbox(Vec<(i64, SpaceId, Change)>),
    /// The request, and the last outbox id it carries (to `Ack` after the
    /// response), if any.
    Request(Box<SyncRequest>, Option<i64>),
    Responded(ResponseOutcome),
    /// `(new local_seq, changes, reload, outbox items)`: the last is
    /// `LocalFeed::outbox_items`, the outbox as every process left it.
    Feed(u64, Vec<(SpaceId, Change)>, bool, usize),
    /// `apply_local`'s new `local_seq`.
    Applied(u64),
    Done,
    Error(String),
}

impl Operation for StoreOperation {
    type Output = StoreResult;
}

// ───────────────────────────── Time (shell) ─────────────────────────────

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum TimeOperation {
    /// The wall clock and the local zone's current offset.
    Now,
    /// Answer after `millis` (single-await timers; stale ones are ignored
    /// by generation counters, never cancelled).
    After { millis: u64 },
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum TimeResult {
    Now { epoch_ms: i64, utc_offset_ms: i64 },
    Elapsed,
}

impl Operation for TimeOperation {
    type Output = TimeResult;
}

// ───────────────────────────── Auth (shell) ─────────────────────────────

/// OIDC Authorization Code + PKCE (PLAN §4): the shell runs the browser
/// flow (custom scheme on mobile, a loopback redirect on the desktop) and
/// keeps the session in secure storage.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum AuthOperation {
    /// The stored session, if any.
    Load,
    SignIn {
        issuer: String,
        client_id: String,
        /// Empty on the desktop: the runtime picks its loopback port.
        redirect_uri: String,
        scopes: Vec<String>,
    },
    /// Persist a refreshed session.
    Store {
        session: AuthSession,
    },
    SignOut,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AuthSession {
    pub issuer: String,
    pub client_id: String,
    pub token_endpoint: String,
    pub access_token: String,
    pub refresh_token: String,
    /// Unix ms.
    pub expires_at: i64,
    pub subject: String,
    pub username: String,
    pub email: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum AuthResult {
    Session { session: AuthSession },
    None,
    Done,
    Cancelled,
    Error { message: String },
}

impl Operation for AuthOperation {
    type Output = AuthResult;
}

// ───────────────────────────── Platform (shell) ─────────────────────────────

/// Fire-and-forget requests to the shell.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum PlatformOperation {
    OpenUrl {
        url: String,
    },
    /// Put text on the system clipboard (copy writes the rows' titles too).
    CopyText {
        text: String,
    },
    Haptic,
    /// Open (or re-open with a fresh token) `GET <url>` as server-sent
    /// events with this bearer, and send `AppEvent::ServerHint` per event.
    /// Mobile shells listen only in the foreground.
    ListenEvents {
        url: String,
        bearer: String,
    },
    StopEvents,
    /// The quick-add popup finished: the shell may close.
    CloseWindow,
}

impl Operation for PlatformOperation {
    type Output = ();
}

// ───────────────────────────── Widgets (shell) ─────────────────────────────

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum WidgetsOperation {
    Update { today: TodayWidgetVm },
}

impl Operation for WidgetsOperation {
    type Output = ();
}
