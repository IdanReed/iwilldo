//! B2's HTTP routes (`crates/sync/src/api.rs` has the table): health, sync,
//! the event stream and the management API. Every route but health takes
//! the user's OIDC bearer; errors are `{"code","message"}`
//! (`docs/server.md` §Errors). MCP and the REST subset are B3's, mounted
//! next to these by [`crate::router`].

use std::collections::VecDeque;
use std::convert::Infallible;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use futures_util::Stream;
use iwilldo_domain::{AgentId, MemberProfile, Role, SpaceId, SpaceInfo, UserId};
use iwilldo_store::{PastEnd, ServerStore, SyncError, UserRecord};
use iwilldo_sync::api::{
    Agent, AgentBody, Invite, InviteBody, Me, NewAgent, ProfileBody, SpaceNameBody,
};
use iwilldo_sync::{API_VERSION, EventHint, MAX_TITLE_LEN, SyncRequest};
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;

use crate::space::{self, require_member};
use crate::{
    Accept, ApiFailure, AppState, Caller, SharedState, auth, authenticate_user, bearer_token,
};

/// Longest Authentik username (Django's `username` field).
const MAX_USERNAME_LEN: usize = 150;

/// B2's routes over `state` (no body limit; [`crate::router`] adds it).
pub(crate) fn routes(state: SharedState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/v1/sync", post(sync))
        .route("/api/v1/events", get(events))
        .route("/api/v1/me", get(me))
        .route("/api/v1/me/profile", put(set_profile))
        .route("/api/v1/spaces", post(create_space))
        .route(
            "/api/v1/spaces/{space}",
            patch(rename_space).delete(delete_space),
        )
        .route(
            "/api/v1/spaces/{space}/invites",
            get(list_invites).post(invite),
        )
        .route(
            "/api/v1/spaces/{space}/invites/{username}",
            delete(cancel_invite),
        )
        .route(
            "/api/v1/spaces/{space}/members/{user}",
            delete(remove_member),
        )
        .route("/api/v1/agents", get(list_agents).post(create_agent))
        .route("/api/v1/agents/{agent}", delete(revoke_agent))
        .fallback(not_found)
        .with_state(state)
}

// ─────────────────────────────── plumbing ───────────────────────────────

/// An [`ApiFailure`] as a response: `{"code","message"}` with its status;
/// a 401 also carries `WWW-Authenticate`.
pub struct Fail(pub ApiFailure);

impl From<ApiFailure> for Fail {
    fn from(f: ApiFailure) -> Self {
        Fail(f)
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        let status =
            StatusCode::from_u16(self.0.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut resp = (
            status,
            Json(json!({ "code": self.0.code, "message": self.0.message })),
        )
            .into_response();
        if status == StatusCode::UNAUTHORIZED {
            resp.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                HeaderValue::from_static(r#"Bearer realm="iwilldo", error="invalid_token""#),
            );
        }
        resp
    }
}

type Answer<T> = Result<T, Fail>;

/// The caller of a user-only route, authenticated from the bearer *before*
/// the body is read.
pub struct UserCaller(pub UserId);

impl FromRequestParts<SharedState> for UserCaller {
    type Rejection = Fail;

    async fn from_request_parts(parts: &mut Parts, state: &SharedState) -> Answer<Self> {
        match crate::authenticate(state, &parts.headers, Accept::UserOnly).await? {
            Caller::User { user } => Ok(UserCaller(user)),
            Caller::Agent { .. } => Err(ApiFailure::unauthorized("not a user token").into()),
        }
    }
}

/// The request body as JSON (400 `invalid_body`, 413 `payload_too_large`).
fn json_body<T: DeserializeOwned>(body: Result<Bytes, BytesRejection>) -> Answer<T> {
    let bytes = body_bytes(body)?;
    serde_json::from_slice(&bytes)
        .map_err(|e| ApiFailure::bad_request("invalid_body", e.to_string()).into())
}

fn body_bytes(body: Result<Bytes, BytesRejection>) -> Answer<Bytes> {
    body.map_err(|r| {
        if r.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiFailure::new(413, "payload_too_large", r.body_text()).into()
        } else {
            ApiFailure::bad_request("invalid_body", r.body_text()).into()
        }
    })
}

/// A UUID path segment (400 `bad_request` otherwise).
fn id(segment: &str, what: &str) -> Answer<iwilldo_domain::Id> {
    segment
        .parse()
        .map_err(|_| ApiFailure::bad_request("bad_request", format!("not a {what} id")).into())
}

/// Trimmed, non-empty, at most `max` bytes, one line without control
/// characters: names reach other members' screens, Claude's MCP text and the
/// admin's terminal (review S1 #8).
fn text(value: &str, what: &str, max: usize) -> Answer<String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(ApiFailure::bad_request("bad_request", format!("{what} is empty")).into());
    }
    if value.len() > max {
        return Err(ApiFailure::bad_request(
            "bad_request",
            format!("{what} is longer than {max} bytes"),
        )
        .into());
    }
    if value.chars().any(char::is_control) {
        return Err(ApiFailure::bad_request(
            "bad_request",
            format!("{what} contains a control character or a line break"),
        )
        .into());
    }
    Ok(value.to_owned())
}

const COLOR_PRESETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

/// A project colour preset key or `#rrggbb`, as the domain accepts.
fn valid_color(color: &str) -> bool {
    COLOR_PRESETS.contains(&color)
        || (color.len() == 7
            && color.starts_with('#')
            && color[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The caller must own `space`.
fn require_owner(store: &ServerStore, space: SpaceId, user: UserId) -> Result<(), ApiFailure> {
    match require_member(store, space, user)? {
        Role::Owner => Ok(()),
        Role::Member => Err(ApiFailure::forbidden("only the space's owner can do this")),
    }
}

async fn not_found() -> Response {
    // The fork's catch-all for unknown `/api/*` paths.
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Not found" }))).into_response()
}

// ─────────────────────────────── health ───────────────────────────────

/// `{"ok":true}` (unauthenticated, like the fork) while the database
/// answers; 503 `{"ok":false}` otherwise.
async fn health(State(state): State<SharedState>) -> Response {
    match state
        .blocking(|inner| Ok(inner.store().health_check()?))
        .await
    {
        Ok(_) => Json(json!({ "ok": true })).into_response(),
        Err(e) => {
            tracing::error!(error = %e.message, "health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "ok": false })),
            )
                .into_response()
        }
    }
}

// ─────────────────────────────── sync ───────────────────────────────

#[derive(serde::Deserialize)]
struct VersionProbe {
    api_version: Option<u32>,
}

/// `POST /api/v1/sync` (ADR 0002 §Sync protocol): one store transaction per
/// request; 400 for any invalid change (nothing applied); `forbidden` for
/// requested spaces the caller isn't in. Every space whose log grew gets an
/// SSE hint.
async fn sync(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    body: Result<Bytes, BytesRejection>,
) -> Answer<Response> {
    let bytes = body_bytes(body)?;
    let bad = |code: &str, msg: String| Fail(ApiFailure::bad_request(code, msg));
    // The version before the shape: a future version may not parse as v1.
    let probe: VersionProbe = serde_json::from_slice(&bytes)
        .map_err(|e| bad("invalid_body", format!("not a JSON object: {e}")))?;
    match probe.api_version {
        Some(API_VERSION) => {}
        Some(v) => {
            return Err(bad(
                "unsupported_api_version",
                format!("api_version {v} is not supported; this server speaks {API_VERSION}"),
            ));
        }
        None => return Err(bad("invalid_body", "missing api_version".into())),
    }
    let req: SyncRequest = serde_json::from_slice(&bytes)
        .map_err(|e| bad("invalid_body", format!("not a sync request: {e}")))?;
    let pushed: Vec<SpaceId> = req
        .spaces
        .iter()
        .filter(|s| !s.changes.is_empty())
        .map(|s| s.space)
        .collect();
    let pushed_count: usize = req.spaces.iter().map(|s| s.changes.len()).sum();
    // A device clock running more than a day fast: say so, with the
    // server's time, so the device re-stamps and sends again (review M1 #2).
    let (now_ms, _) = state.inner.now();
    if req
        .spaces
        .iter()
        .flat_map(|s| &s.changes)
        .any(|c| c.drifted(now_ms))
    {
        tracing::info!(%user, "sync refused: the device's clock is ahead");
        let body = iwilldo_sync::api::ClockDrift {
            code: iwilldo_sync::api::CLOCK_DRIFT.to_owned(),
            message: format!(
                "changes are stamped more than a day ahead of the server's clock ({now_ms} ms)"
            ),
            server_time: now_ms,
        };
        return Ok((StatusCode::BAD_REQUEST, Json(body)).into_response());
    }
    let outcome = state
        .blocking(move |inner| {
            let (now_ms, _) = inner.now();
            let outcome = inner
                .store()
                .sync_outcome(user, &req, now_ms)
                .map_err(|e| match e {
                    SyncError::Invalid(e) => {
                        ApiFailure::bad_request("invalid_change", e.to_string())
                    }
                    SyncError::ApiVersion(v) => ApiFailure::bad_request(
                        "unsupported_api_version",
                        format!("api_version {v} is not supported"),
                    ),
                    SyncError::Store(e) => e.into(),
                })?;
            Ok(outcome)
        })
        .await
        .inspect_err(|e| tracing::info!(%user, error = %e.message, "sync refused"))?;
    let resp = outcome.response;
    // Every trigger of the "cursor past the end" rule, with its caller: a
    // rotation makes every device of every user re-send (review S1 #2).
    match outcome.past_end {
        Some(PastEnd::Rotated { spaces, previous }) => tracing::warn!(
            %user,
            ?spaces,
            %previous,
            server_id = %resp.server_id,
            "a cursor past its space's log end: the server id rotated; every device will re-send its data"
        ),
        Some(PastEnd::Throttled { spaces, last_ms }) => tracing::warn!(
            %user,
            ?spaces,
            last_rotation_ms = last_ms,
            "a cursor past its space's log end: answered from 0 without rotating (rotated for this less than an hour ago)"
        ),
        None => {}
    }
    for space in resp.spaces.iter().filter(|s| !s.forbidden) {
        if pushed.contains(&space.space) {
            state.notify(space.space, space.cursor);
        }
    }
    tracing::info!(
        %user,
        pushed = pushed_count,
        pulled = resp.spaces.iter().map(|s| s.changes.len()).sum::<usize>(),
        spaces = resp.spaces.len(),
        "sync"
    );
    Ok(Json(resp).into_response())
}

// ─────────────────────────────── events ───────────────────────────────

/// `GET /api/v1/events`: Server-Sent Events, `data: EventHint` (JSON) for
/// each change to a space the caller is a member of at that moment. On
/// connect (and after the listener fell behind) it sends every space's
/// current `seq`; clients sync when a hint's `seq` is past their cursor.
/// The stream ends when the access token expires (plus the leeway) or the
/// server stops; clients reconnect with a fresh token.
async fn events(State(state): State<SharedState>, headers: HeaderMap) -> Answer<Response> {
    let token = bearer_token(&headers)?;
    if !auth::is_jwt(&token) {
        // An agent token (refused here) or garbage: authenticate says which.
        crate::authenticate(&state, &headers, Accept::UserOnly).await?;
        return Err(ApiFailure::unauthorized("not a user token").into());
    }
    let (user, identity) = authenticate_user(&state, &token).await?;
    crate::limits::admit(&state, &Caller::User { user })?;
    // At most `IWILLDO_MAX_EVENT_STREAMS` at once per user (review S1 #4).
    let slot = match state.streams.open(user) {
        Ok(slot) => slot,
        Err(too_many) => return Ok(too_many),
    };
    let leeway = state.config.oidc.leeway;
    let now_s = crate::system_ms() / 1000;
    let left = Duration::from_secs(identity.expires_at.saturating_sub(now_s).max(0) as u64);
    let listener = Listener {
        rx: state.events.subscribe(),
        stop: state.shutdown.subscribe(),
        deadline: tokio::time::Instant::now() + left + leeway,
        user,
        queue: heads(&state, user).await?.into(),
        state: state.clone(),
        _slot: slot,
    };
    let keepalive = state.config.sse_keepalive;
    Ok(Sse::new(stream(listener))
        .keep_alive(KeepAlive::new().interval(keepalive))
        .into_response())
}

struct Listener {
    rx: tokio::sync::broadcast::Receiver<EventHint>,
    stop: tokio::sync::watch::Receiver<bool>,
    deadline: tokio::time::Instant,
    user: UserId,
    queue: VecDeque<EventHint>,
    state: SharedState,
    /// This stream's place among its user's; freed when the stream goes.
    _slot: crate::limits::StreamSlot,
}

/// Each of `user`'s spaces at its current `seq`.
async fn heads(state: &AppState, user: UserId) -> Result<Vec<EventHint>, ApiFailure> {
    state
        .blocking(move |inner| {
            let store = inner.store();
            let mut out = Vec::new();
            for space in store.spaces_of(user)? {
                let (seq, _) = store.log_since(space.id, u64::MAX)?;
                out.push(EventHint {
                    space: space.id,
                    seq,
                });
            }
            Ok(out)
        })
        .await
}

fn stream(listener: Listener) -> impl Stream<Item = Result<Event, Infallible>> + Send {
    futures_util::stream::unfold(listener, |mut l| async move {
        loop {
            if let Some(hint) = l.queue.pop_front() {
                let data = serde_json::to_string(&hint).expect("a hint serialises");
                return Some((Ok(Event::default().data(data)), l));
            }
            let received = tokio::select! {
                () = crate::stopped(&mut l.stop) => return None,
                () = tokio::time::sleep_until(l.deadline) => return None,
                r = l.rx.recv() => r,
            };
            match received {
                Ok(hint) => {
                    let (user, space) = (l.user, hint.space);
                    let member = l
                        .state
                        .blocking(move |inner| Ok(inner.store().role(space, user)?.is_some()))
                        .await;
                    match member {
                        Ok(true) => l.queue.push_back(hint),
                        Ok(false) => {}
                        Err(_) => return None,
                    }
                }
                Err(RecvError::Lagged(_)) => match heads(&l.state, l.user).await {
                    Ok(heads) => l.queue.extend(heads),
                    Err(_) => return None,
                },
                Err(RecvError::Closed) => return None,
            }
        }
    })
}

// ─────────────────────────────── me ───────────────────────────────

fn me_of(user: UserRecord) -> Me {
    Me {
        profile: MemberProfile {
            user: user.id,
            name: user.name,
            email: user.email,
            color: user.color,
        },
        username: user.username,
    }
}

fn load_me(store: &ServerStore, user: UserId) -> Result<Me, ApiFailure> {
    store
        .user(user)?
        .map(me_of)
        .ok_or_else(|| ApiFailure::not_found("user not found"))
}

async fn me(State(state): State<SharedState>, UserCaller(user): UserCaller) -> Answer<Json<Me>> {
    let me = state
        .blocking(move |inner| load_me(&inner.store(), user))
        .await?;
    Ok(Json(me))
}

/// `PUT /api/v1/me/profile`: the name other members see (trimmed,
/// non-empty) and an optional colour (a preset key or `#rrggbb`).
async fn set_profile(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    body: Result<Bytes, BytesRejection>,
) -> Answer<Json<Me>> {
    let body: ProfileBody = json_body(body)?;
    let name = text(&body.name, "name", MAX_TITLE_LEN)?;
    let color = body
        .color
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty());
    if let Some(c) = &color
        && !valid_color(c)
    {
        return Err(ApiFailure::bad_request("bad_request", format!("invalid colour {c:?}")).into());
    }
    let me = state
        .blocking(move |inner| {
            let mut store = inner.store();
            store.set_profile(user, &name, color.as_deref())?;
            load_me(&store, user)
        })
        .await?;
    Ok(Json(me))
}

// ─────────────────────────────── spaces ───────────────────────────────

/// `POST /api/v1/spaces`: a new space owned by the caller, with its inbox.
async fn create_space(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    body: Result<Bytes, BytesRejection>,
) -> Answer<(StatusCode, Json<SpaceInfo>)> {
    let body: SpaceNameBody = json_body(body)?;
    let name = text(&body.name, "name", MAX_TITLE_LEN)?;
    let (info, seq) = state
        .blocking(move |inner| space::create(inner, user, &name))
        .await?;
    if let Some(seq) = seq {
        state.notify(info.id, seq);
    }
    tracing::info!(%user, space = %info.id, "space created");
    Ok((StatusCode::CREATED, Json(info)))
}

async fn rename_space(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    Path(space): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> Answer<Json<SpaceInfo>> {
    let space = id(&space, "space")?;
    let body: SpaceNameBody = json_body(body)?;
    let name = text(&body.name, "name", MAX_TITLE_LEN)?;
    let info = state
        .blocking(move |inner| {
            let mut store = inner.store();
            require_owner(&store, space, user)?;
            store.rename_space(space, &name)?;
            space::info(&store, space, user)
        })
        .await?;
    Ok(Json(info))
}

/// `DELETE /api/v1/spaces/{space}` (owner): the space and its data go;
/// members' devices see it `forbidden` at their next sync.
async fn delete_space(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    Path(space): Path<String>,
) -> Answer<StatusCode> {
    let space = id(&space, "space")?;
    state
        .blocking(move |inner| {
            let mut store = inner.store();
            require_owner(&store, space, user)?;
            store.delete_space(space)?;
            inner.forget(space);
            Ok(())
        })
        .await?;
    tracing::info!(%user, %space, "space deleted");
    Ok(StatusCode::NO_CONTENT)
}

fn invite_of(i: iwilldo_store::InviteRecord) -> Invite {
    Invite {
        space: i.space,
        username: i.username,
        created_at: i.created_at,
    }
}

/// `GET /api/v1/spaces/{space}/invites`: any member.
async fn list_invites(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    Path(space): Path<String>,
) -> Answer<Json<Vec<Invite>>> {
    let space = id(&space, "space")?;
    let invites = state
        .blocking(move |inner| {
            let store = inner.store();
            require_member(&store, space, user)?;
            Ok(store.invites(space)?.into_iter().map(invite_of).collect())
        })
        .await?;
    Ok(Json(invites))
}

/// `POST /api/v1/spaces/{space}/invites` (owner): by Authentik username;
/// it binds at that user's next request. 409 if they're already a member.
async fn invite(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    Path(space): Path<String>,
    body: Result<Bytes, BytesRejection>,
) -> Answer<(StatusCode, Json<Invite>)> {
    let space = id(&space, "space")?;
    let body: InviteBody = json_body(body)?;
    let username = text(&body.username, "username", MAX_USERNAME_LEN)?;
    let invite = state
        .blocking(move |inner| {
            let (now_ms, _) = inner.now();
            let mut store = inner.store();
            require_owner(&store, space, user)?;
            Ok(store.invite(space, &username, user, now_ms)?)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(invite_of(invite))))
}

async fn cancel_invite(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    Path((space, username)): Path<(String, String)>,
) -> Answer<StatusCode> {
    let space = id(&space, "space")?;
    state
        .blocking(move |inner| {
            let mut store = inner.store();
            require_owner(&store, space, user)?;
            Ok(store.cancel_invite(space, &username)?)
        })
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/v1/spaces/{space}/members/{user}` (owner; 409 for the
/// owner). The removed member keeps their profile, so their chips resolve.
async fn remove_member(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    Path((space, member)): Path<(String, String)>,
) -> Answer<StatusCode> {
    let space = id(&space, "space")?;
    let member: UserId = id(&member, "user")?;
    state
        .blocking(move |inner| {
            let mut store = inner.store();
            require_owner(&store, space, user)?;
            Ok(store.remove_member(space, member)?)
        })
        .await?;
    tracing::info!(%user, %space, %member, "member removed");
    Ok(StatusCode::NO_CONTENT)
}

// ─────────────────────────────── agents ───────────────────────────────

fn agent_of(a: &iwilldo_store::AgentRecord) -> Agent {
    Agent {
        id: a.id,
        name: a.name.clone(),
        created_at: a.created_at,
    }
}

/// `GET /api/v1/agents`: the caller's live agents.
async fn list_agents(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
) -> Answer<Json<Vec<Agent>>> {
    let agents = state
        .blocking(move |inner| {
            Ok(inner
                .store()
                .agents_of(user)?
                .iter()
                .filter(|a| !a.revoked)
                .map(agent_of)
                .collect())
        })
        .await?;
    Ok(Json(agents))
}

/// `POST /api/v1/agents`: a new agent and its token, shown once.
async fn create_agent(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    body: Result<Bytes, BytesRejection>,
) -> Answer<(StatusCode, Json<NewAgent>)> {
    let body: AgentBody = json_body(body)?;
    let name = text(&body.name, "name", MAX_TITLE_LEN)?;
    let token = auth::new_agent_token();
    let hash = auth::token_hash(&token);
    let agent = state
        .blocking(move |inner| {
            let (now_ms, _) = inner.now();
            Ok(inner.store().create_agent(user, &name, hash, now_ms)?)
        })
        .await?;
    tracing::info!(%user, agent = %agent.id, "agent created");
    Ok((
        StatusCode::CREATED,
        Json(NewAgent {
            agent: agent_of(&agent),
            token,
        }),
    ))
}

/// `DELETE /api/v1/agents/{agent}`: one of the caller's live agents (404
/// otherwise); its tokens stop working at once.
async fn revoke_agent(
    State(state): State<SharedState>,
    UserCaller(user): UserCaller,
    Path(agent): Path<String>,
) -> Answer<StatusCode> {
    let agent: AgentId = id(&agent, "agent")?;
    state
        .blocking(move |inner| {
            let mut store = inner.store();
            let mine = store
                .agents_of(user)?
                .iter()
                .any(|a| a.id == agent && !a.revoked);
            if !mine {
                return Err(ApiFailure::not_found("agent not found"));
            }
            Ok(store.revoke_agent(agent)?)
        })
        .await?;
    tracing::info!(%user, %agent, "agent revoked");
    Ok(StatusCode::NO_CONTENT)
}
