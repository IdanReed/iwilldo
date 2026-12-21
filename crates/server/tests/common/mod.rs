//! In-process server + in-process dev-oidc + reqwest, with a manual clock,
//! and test devices on a real `DeviceStore` (like Idid's server tests).
#![allow(dead_code)]

use std::path::PathBuf;
use std::time::Duration;

use iwilldo_dev_oidc::{Alg, TokenSpec};
use iwilldo_domain::ops::{Ctx, NewTask};
use iwilldo_domain::{
    Creator, DomainResult, Id, IdSource, SpaceData, SpaceId, SpaceInfo, UserId, Write, ops,
};
use iwilldo_server::{Caller, Config, ManualClock, Running, ServerOptions};
use iwilldo_store::{DeviceStore, ServerStore};
use iwilldo_sync::{
    API_VERSION, Change, HlcClock, SpaceReplica, SpaceSyncRequest, SyncRequest, SyncResponse,
};
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde_json::Value;

pub struct Env {
    pub oidc: iwilldo_dev_oidc::Running,
    pub server: Running,
    pub http: reqwest::Client,
    pub clock: ManualClock,
    pub dir: tempfile::TempDir,
}

pub async fn env() -> Env {
    env_with(Alg::RS256, |_| {}).await
}

/// The HTTP surface the tests run against: the whole router once MCP and
/// REST are in, B2's routes before.
pub fn surface() -> fn(iwilldo_server::SharedState) -> axum::Router {
    iwilldo_server::api_router
}

pub fn config(oidc: &iwilldo_dev_oidc::Running, data_dir: &std::path::Path) -> Config {
    let issuer = oidc.url().to_owned();
    let audience = oidc.issuer.audience().to_owned();
    let data = data_dir.to_string_lossy().into_owned();
    Config::from_lookup(|k| match k {
        "IWILLDO_OIDC_ISSUER" => Some(issuer.clone()),
        "IWILLDO_OIDC_AUDIENCE" => Some(audience.clone()),
        "IWILLDO_LISTEN" => Some("127.0.0.1:0".into()),
        "IWILLDO_DATA_DIR" => Some(data.clone()),
        "IWILLDO_JWKS_REFRESH_COOLDOWN_SECS" => Some("0".into()),
        _ => None,
    })
    .unwrap()
}

pub async fn env_with(alg: Alg, tweak: impl FnOnce(&mut Config)) -> Env {
    let oidc = iwilldo_dev_oidc::spawn(alg).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(&oidc, dir.path());
    tweak(&mut config);
    let clock = ManualClock::at_system_time();
    let store = ServerStore::open(&config.db_path()).unwrap();
    let server = iwilldo_server::start_with(
        config,
        store,
        ServerOptions {
            clock: clock.clock(),
            router: surface(),
        },
    )
    .await
    .unwrap();
    Env {
        oidc,
        server,
        http: reqwest::Client::new(),
        clock,
        dir,
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

pub fn now_secs() -> i64 {
    now_ms() / 1000
}

/// A signed-in user: their bearer and id.
#[derive(Clone, Debug)]
pub struct User {
    pub token: String,
    pub id: UserId,
    pub username: String,
}

impl User {
    pub fn caller(&self) -> Caller {
        Caller::User { user: self.id }
    }
}

impl Env {
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.server.base_url())
    }

    pub fn state(&self) -> &iwilldo_server::AppState {
        &self.server.state
    }

    /// An access token for `username` (`sub-<username>`, `<username>@example.com`).
    pub fn token(&self, username: &str) -> String {
        self.oidc.issuer.mint(
            &TokenSpec::new(format!("sub-{username}"))
                .username(username)
                .email(format!("{username}@example.com")),
        )
    }

    /// Signs `username` in (`GET /api/v1/me` upserts them).
    pub async fn user(&self, username: &str) -> User {
        let token = self.token(username);
        let me: iwilldo_sync::api::Me = self.get_ok(&token, "/api/v1/me").await;
        User {
            token,
            id: me.profile.user,
            username: username.to_owned(),
        }
    }

    pub async fn request(
        &self,
        method: reqwest::Method,
        token: Option<&str>,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = self.http.request(method, self.url(path));
        if let Some(token) = token {
            req = req.bearer_auth(token);
        }
        if let Some(body) = body {
            req = req
                .header("content-type", "application/json")
                .body(body.to_string());
        }
        let resp = req.send().await.unwrap();
        let status = resp.status();
        let text = resp.text().await.unwrap();
        let json = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        (status, json)
    }

    pub async fn get(&self, token: &str, path: &str) -> (StatusCode, Value) {
        self.request(reqwest::Method::GET, Some(token), path, None)
            .await
    }

    pub async fn get_ok<T: DeserializeOwned>(&self, token: &str, path: &str) -> T {
        let (status, body) = self.get(token, path).await;
        assert_eq!(status, StatusCode::OK, "GET {path}: {body}");
        serde_json::from_value(body).unwrap()
    }

    pub async fn post(&self, token: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.request(reqwest::Method::POST, Some(token), path, Some(body))
            .await
    }

    pub async fn put(&self, token: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.request(reqwest::Method::PUT, Some(token), path, Some(body))
            .await
    }

    pub async fn patch(&self, token: &str, path: &str, body: Value) -> (StatusCode, Value) {
        self.request(reqwest::Method::PATCH, Some(token), path, Some(body))
            .await
    }

    pub async fn delete(&self, token: &str, path: &str) -> (StatusCode, Value) {
        self.request(reqwest::Method::DELETE, Some(token), path, None)
            .await
    }

    /// `POST /api/v1/spaces` as `user`.
    pub async fn create_space(&self, user: &User, name: &str) -> SpaceInfo {
        let (status, body) = self
            .post(
                &user.token,
                "/api/v1/spaces",
                serde_json::json!({ "name": name }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        serde_json::from_value(body).unwrap()
    }

    /// `owner` invites `member` to `space`, and `member` signs in (binding it).
    pub async fn share(&self, owner: &User, space: SpaceId, member: &str) -> User {
        let (status, body) = self
            .post(
                &owner.token,
                &format!("/api/v1/spaces/{space}/invites"),
                serde_json::json!({ "username": member }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        self.user(member).await
    }

    pub async fn sync_raw(&self, token: &str, body: &Value) -> (StatusCode, Value) {
        self.post(token, "/api/v1/sync", body.clone()).await
    }

    pub async fn sync_ok(&self, token: &str, req: &SyncRequest) -> SyncResponse {
        let (status, body) = self
            .sync_raw(token, &serde_json::to_value(req).unwrap())
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        serde_json::from_value(body).unwrap()
    }

    /// Asserts a 401 on `GET /api/v1/me` whose message mentions `why`.
    pub async fn assert_rejected(&self, token: &str, why: &str) {
        let resp = self
            .http
            .get(self.url("/api/v1/me"))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        assert!(resp.headers().contains_key("www-authenticate"));
        let body: Value = resp.json().await.unwrap();
        assert_eq!(body["code"], "unauthorized");
        let msg = body["message"].as_str().unwrap();
        assert!(msg.contains(why), "expected {why:?} in {msg:?}");
    }

    /// The space's data as the server holds it (no upkeep).
    pub fn server_data(&self, space: SpaceId) -> SpaceData {
        self.state()
            .store()
            .space_replica(space)
            .unwrap()
            .materialize()
    }

    /// The server's register of `(id, key)`.
    pub fn server_register(
        &self,
        space: SpaceId,
        id: Id,
        key: iwilldo_domain::FieldKey,
    ) -> Option<iwilldo_sync::Register> {
        self.state()
            .store()
            .space_replica(space)
            .unwrap()
            .get(id, key)
            .cloned()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.dir.path().to_owned()
    }
}

/// A request for spaces with cursors and changes.
pub fn sync_request(spaces: Vec<(SpaceId, u64, Vec<Change>)>) -> SyncRequest {
    SyncRequest {
        api_version: API_VERSION,
        node: 7,
        server_id: String::new(),
        dataset_id: String::new(),
        spaces: spaces
            .into_iter()
            .map(|(space, cursor, changes)| SpaceSyncRequest {
                space,
                cursor,
                changes,
            })
            .collect(),
    }
}

/// Counter-based ids (tests).
pub struct TestIds(pub u64);

impl IdSource for TestIds {
    fn next_id(&mut self) -> Id {
        self.0 += 1;
        let mut bytes = [0u8; 10];
        bytes[2..].copy_from_slice(&self.0.to_be_bytes());
        Id::v7(now_ms() as u64, bytes)
    }
}

/// A test device: a real `DeviceStore`, edits through the domain, sync over
/// HTTP.
pub struct Device {
    pub store: DeviceStore,
    pub export: tempfile::TempDir,
    pub ids: TestIds,
    pub user: User,
}

impl Device {
    pub fn new(user: &User, seed: u64) -> Device {
        Device {
            store: DeviceStore::open_in_memory().unwrap(),
            export: tempfile::tempdir().unwrap(),
            ids: TestIds(seed << 32),
            user: user.clone(),
        }
    }

    pub fn data(&self, space: SpaceId) -> SpaceData {
        let snap = self.store.load().unwrap();
        snap.spaces
            .get(&space)
            .map(|s| s.replica.materialize())
            .unwrap_or_else(|| SpaceData::new(space))
    }

    pub fn replica(&self, space: SpaceId) -> Option<SpaceReplica> {
        self.store
            .load()
            .unwrap()
            .spaces
            .get(&space)
            .map(|s| s.replica.clone())
    }

    /// A local edit through a domain operation, stamped with one tick.
    pub fn edit(
        &mut self,
        space: SpaceId,
        op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<Vec<Write>>,
    ) -> Vec<Change> {
        self.edit_at(space, now_ms(), op)
    }

    /// [`Device::edit`] with the device's clock at `now` (Unix ms).
    pub fn edit_at(
        &mut self,
        space: SpaceId,
        now: i64,
        op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<Vec<Write>>,
    ) -> Vec<Change> {
        let snap = self.store.load().unwrap();
        let data = self.data(space);
        let mut ctx = Ctx {
            now_ms: now,
            today: iwilldo_server::local_date(now, chrono_tz::Tz::UTC),
            actor: Creator {
                user: Some(self.user.id),
                agent: None,
            },
            ids: &mut self.ids,
        };
        let writes = op(&data, &mut ctx).unwrap();
        let mut clock = HlcClock::restore(snap.last_hlc);
        if snap.last_hlc.node == 0 {
            clock = HlcClock::new(snap.node);
        }
        let hlc = clock.tick(now);
        let changes: Vec<Change> = writes.into_iter().map(|w| Change::stamp(w, hlc)).collect();
        self.store.apply_local(space, &changes, hlc).unwrap();
        changes
    }

    /// Adds a task to the space's inbox; its id.
    pub fn add_task(&mut self, space: SpaceId, title: &str) -> Id {
        let mut id = Id::NIL;
        self.edit(space, |data, ctx| {
            let created = ops::create_task(
                data,
                ctx,
                NewTask {
                    title: title.to_owned(),
                    ..NewTask::default()
                },
            )?;
            id = created.id;
            Ok(created.writes)
        });
        id
    }

    /// The device's next request: its outbox and cursors.
    pub fn request(&self) -> (SyncRequest, Option<i64>) {
        let snap = self.store.load().unwrap();
        let outbox = self.store.outbox(usize::MAX).unwrap();
        let up_to = outbox.last().map(|e| e.id);
        let mut spaces: Vec<SpaceSyncRequest> = snap
            .spaces
            .iter()
            .map(|(space, s)| SpaceSyncRequest {
                space: *space,
                cursor: s.cursor,
                changes: Vec::new(),
            })
            .collect();
        for entry in outbox {
            match spaces.iter_mut().find(|s| s.space == entry.space) {
                Some(s) => s.changes.push(entry.change),
                None => spaces.push(SpaceSyncRequest {
                    space: entry.space,
                    cursor: 0,
                    changes: vec![entry.change],
                }),
            }
        }
        (
            SyncRequest {
                api_version: API_VERSION,
                node: snap.node,
                server_id: snap.server_id,
                dataset_id: snap.dataset_id,
                spaces,
            },
            up_to,
        )
    }

    /// One round trip: push the outbox, apply the response, ack.
    pub async fn sync(&mut self, env: &Env) -> (SyncResponse, iwilldo_store::ResponseOutcome) {
        let (req, up_to) = self.request();
        let resp = env.sync_ok(&self.user.token, &req).await;
        let last = self.store.load().unwrap().last_hlc;
        let outcome = self
            .store
            .apply_response(&resp, last, self.export.path())
            .unwrap();
        if let Some(up_to) = up_to {
            self.store.ack(up_to).unwrap();
        }
        (resp, outcome)
    }
}

/// The SSE stream of `GET /api/v1/events`, read hint by hint.
pub struct Events {
    resp: reqwest::Response,
    buf: String,
}

impl Events {
    pub async fn open(env: &Env, token: &str) -> Events {
        let resp = env
            .http
            .get(env.url("/api/v1/events"))
            .bearer_auth(token)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()["content-type"], "text/event-stream");
        Events {
            resp,
            buf: String::new(),
        }
    }

    /// The next hint within `timeout`; `None` on timeout; panics if the
    /// stream ended.
    pub async fn next_within(&mut self, timeout: Duration) -> Option<iwilldo_sync::EventHint> {
        match tokio::time::timeout(timeout, self.next()).await {
            Ok(Some(hint)) => Some(hint),
            Ok(None) => panic!("the event stream ended"),
            Err(_) => None,
        }
    }

    /// The next hint, or `None` when the stream ends.
    pub async fn next(&mut self) -> Option<iwilldo_sync::EventHint> {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let event: String = self.buf.drain(..end + 2).collect();
                let data: String = event
                    .lines()
                    .filter_map(|l| l.strip_prefix("data:"))
                    .map(str::trim)
                    .collect();
                if data.is_empty() {
                    continue; // a keep-alive comment
                }
                return Some(serde_json::from_str(&data).unwrap());
            }
            match self.resp.chunk().await.unwrap() {
                Some(bytes) => self.buf.push_str(std::str::from_utf8(&bytes).unwrap()),
                None => return None,
            }
        }
    }

    /// Hints until `pred` holds (within `timeout` each).
    pub async fn until(
        &mut self,
        timeout: Duration,
        pred: impl Fn(&iwilldo_sync::EventHint) -> bool,
    ) -> iwilldo_sync::EventHint {
        loop {
            let hint = self
                .next_within(timeout)
                .await
                .expect("an expected hint didn't come");
            if pred(&hint) {
                return hint;
            }
        }
    }
}

/// A seam write as `caller`: one domain operation's writes.
pub async fn write(
    env: &Env,
    caller: &Caller,
    space: SpaceId,
    op: impl FnOnce(&SpaceData, &mut Ctx) -> DomainResult<Vec<Write>> + Send + 'static,
) -> Result<(), iwilldo_server::ApiFailure> {
    iwilldo_server::write_space(env.state(), caller, space, move |data, ctx| {
        Ok(((), op(data, ctx)?))
    })
    .await
}

/// A seam write creating a task in the inbox; its id.
pub async fn add_task(env: &Env, caller: &Caller, space: SpaceId, title: &str) -> Id {
    let title = title.to_owned();
    iwilldo_server::write_space(env.state(), caller, space, move |data, ctx| {
        let created = ops::create_task(
            data,
            ctx,
            NewTask {
                title,
                ..NewTask::default()
            },
        )?;
        Ok((created.id, created.writes))
    })
    .await
    .unwrap()
}
