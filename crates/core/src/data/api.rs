//! The management API (`crates/sync/src/api.rs`): one `Http` request per
//! call with the user's bearer, refreshed first if it expires within a
//! minute, and once after a 401. Errors land in `SettingsVm::error`.

use crux_core::Command;
use crux_http::http::Method;
use iwilldo_domain::{AgentId, MemberProfile, SpaceId, SpaceInfo, UserId};
use iwilldo_sync::api::{
    Agent, AgentBody, Invite, InviteBody, Me, NewAgent, ProfileBody, SpaceNameBody,
};

use super::DataInternal;
use super::account::{self, Waiter};
use super::cmd::{self, Http, HttpOutcome};
use super::prefs::keys;
use super::sync::{self, Problem};
use crate::{Cmd, Model};

/// A 401 for a freshly refreshed token.
const SERVER_REFUSED: &str = "The server refused the session; try again later";

#[derive(Clone, Debug, PartialEq)]
pub enum ApiCall {
    Me,
    SetProfile {
        name: String,
        color: Option<String>,
    },
    /// `first`: the automatic "Personal" space after the first sync.
    CreateSpace {
        name: String,
        first: bool,
    },
    RenameSpace {
        space: SpaceId,
        name: String,
    },
    DeleteSpace {
        space: SpaceId,
    },
    Invites {
        space: SpaceId,
    },
    Invite {
        space: SpaceId,
        username: String,
    },
    CancelInvite {
        space: SpaceId,
        username: String,
    },
    RemoveMember {
        space: SpaceId,
        user: UserId,
    },
    Agents,
    CreateAgent {
        name: String,
    },
    RevokeAgent {
        agent: AgentId,
    },
}

/// A call in flight: the account it was made for, and whether a 401
/// already led to a refresh.
#[derive(Clone, Debug, PartialEq)]
pub struct ApiTag {
    pub epoch: u64,
    pub call: ApiCall,
    pub retried: bool,
}

/// Starts a call (signed in only).
pub(crate) fn call(model: &mut Model, call: ApiCall) -> Cmd {
    if model.data.account.session.is_none() {
        if !matches!(
            call,
            ApiCall::Me | ApiCall::Agents | ApiCall::Invites { .. }
        ) {
            model.data.settings.error = Some("Sign in first".to_owned());
        }
        return Command::done();
    }
    // Capture-only processes never touch the network (see `sync::trigger`).
    if !model.data.life.ready || model.data.life.capture_only() {
        return Command::done();
    }
    model.data.settings.pending += 1;
    let tag = ApiTag {
        epoch: model.data.account.epoch,
        call,
        retried: false,
    };
    account::with_token(model, Waiter::Api(tag))
}

fn segment(s: &str) -> String {
    // Usernames are Authentik usernames; keep path segments unambiguous.
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-._~@".contains(c) {
                c.to_string()
            } else {
                c.to_string().bytes().map(|b| format!("%{b:02X}")).collect()
            }
        })
        .collect()
}

/// The request for a call: method, path, JSON body.
fn route(call: &ApiCall) -> (Method, String, Option<serde_json::Value>) {
    let json = |v: serde_json::Result<serde_json::Value>| v.ok();
    match call {
        ApiCall::Me => (Method::GET, "/api/v1/me".to_owned(), None),
        ApiCall::SetProfile { name, color } => (
            Method::PUT,
            "/api/v1/me/profile".to_owned(),
            json(serde_json::to_value(ProfileBody {
                name: name.clone(),
                color: color.clone(),
            })),
        ),
        ApiCall::CreateSpace { name, .. } => (
            Method::POST,
            "/api/v1/spaces".to_owned(),
            json(serde_json::to_value(SpaceNameBody { name: name.clone() })),
        ),
        ApiCall::RenameSpace { space, name } => (
            Method::PATCH,
            format!("/api/v1/spaces/{space}"),
            json(serde_json::to_value(SpaceNameBody { name: name.clone() })),
        ),
        ApiCall::DeleteSpace { space } => (Method::DELETE, format!("/api/v1/spaces/{space}"), None),
        ApiCall::Invites { space } => {
            (Method::GET, format!("/api/v1/spaces/{space}/invites"), None)
        }
        ApiCall::Invite { space, username } => (
            Method::POST,
            format!("/api/v1/spaces/{space}/invites"),
            json(serde_json::to_value(InviteBody {
                username: username.clone(),
            })),
        ),
        ApiCall::CancelInvite { space, username } => (
            Method::DELETE,
            format!("/api/v1/spaces/{space}/invites/{}", segment(username)),
            None,
        ),
        ApiCall::RemoveMember { space, user } => (
            Method::DELETE,
            format!("/api/v1/spaces/{space}/members/{user}"),
            None,
        ),
        ApiCall::Agents => (Method::GET, "/api/v1/agents".to_owned(), None),
        ApiCall::CreateAgent { name } => (
            Method::POST,
            "/api/v1/agents".to_owned(),
            json(serde_json::to_value(AgentBody { name: name.clone() })),
        ),
        ApiCall::RevokeAgent { agent } => (Method::DELETE, format!("/api/v1/agents/{agent}"), None),
    }
}

/// Sends a call with the current token.
pub(crate) fn send(tag: ApiTag, model: &mut Model) -> Cmd {
    if tag.epoch != model.data.account.epoch {
        return done(model);
    }
    let Some(session) = &model.data.account.session else {
        return done(model);
    };
    let (method, path, body) = route(&tag.call);
    let url = format!("{}{path}", model.data.prefs.server_url());
    let parsed = match crux_http::Url::parse(&url) {
        Ok(u) if cmd::scheme_allowed(&u, model.data.life.debug()) => u,
        _ => return error(model, "The server address isn't valid".to_owned()),
    };
    let Some(bearer) = cmd::bearer(&session.access_token) else {
        return error(model, "Invalid access token".to_owned());
    };
    let mut builder = Http::request(method, parsed).header("Authorization", &bearer);
    if let Some(body) = body {
        builder = match builder.body_json(&body) {
            Ok(b) => b,
            Err(e) => return error(model, e.to_string()),
        };
    }
    builder
        .build()
        .then_send(move |r| cmd::event(DataInternal::Api(Box::new(tag), Box::new(r.into()))))
}

fn done(model: &mut Model) -> Cmd {
    model.data.settings.pending = model.data.settings.pending.saturating_sub(1);
    Command::done()
}

fn error(model: &mut Model, message: String) -> Cmd {
    model.data.settings.error = Some(message);
    done(model)
}

/// The refresh for a waiting call failed.
pub(crate) fn failed(tag: ApiTag, problem: &Problem, model: &mut Model) -> Cmd {
    if tag.epoch != model.data.account.epoch {
        return done(model);
    }
    let message = match problem {
        Problem::Offline => "You're offline".to_owned(),
        Problem::Failed(m) => m.clone(),
        Problem::ServerRefused => SERVER_REFUSED.to_owned(),
        Problem::Rejected | Problem::SessionExpired => "Sign in again".to_owned(),
    };
    error(model, message)
}

pub(crate) fn on_answer(tag: ApiTag, outcome: HttpOutcome<Vec<u8>>, model: &mut Model) -> Cmd {
    if tag.epoch != model.data.account.epoch {
        return done(model);
    }
    match outcome {
        HttpOutcome::Ok(body) => {
            let _ = done(model);
            match answered(&tag.call, &body, model) {
                Ok(cmd) => {
                    if !matches!(
                        tag.call,
                        ApiCall::Me | ApiCall::Agents | ApiCall::Invites { .. }
                    ) {
                        model.data.settings.error = None;
                    }
                    cmd
                }
                Err(message) => {
                    model.data.settings.error = Some(message);
                    Command::done()
                }
            }
        }
        HttpOutcome::Status { code: 401, .. } => {
            if tag.retried {
                // A token the identity provider just refreshed: the server
                // refuses the session, which stays (see `sync`).
                error(model, SERVER_REFUSED.to_owned())
            } else {
                account::refresh_for(
                    model,
                    Waiter::Api(ApiTag {
                        retried: true,
                        ..tag
                    }),
                )
            }
        }
        HttpOutcome::Status { code, body } => error(model, cmd::error_message(code, &body)),
        HttpOutcome::Transport(_) => error(model, "You're offline".to_owned()),
        HttpOutcome::Invalid(m) => error(model, format!("Unexpected answer from the server: {m}")),
    }
}

fn decode<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|e| format!("Unexpected answer from the server: {e}"))
}

/// What a successful answer changes.
fn answered(call: &ApiCall, body: &[u8], model: &mut Model) -> Result<Cmd, String> {
    let data = &mut model.data;
    Ok(match call {
        ApiCall::Me => {
            let me: Me = decode(body)?;
            learn_me(model, me);
            Command::done()
        }
        ApiCall::SetProfile { .. } => {
            let me: Me = decode(body)?;
            learn_me(model, me);
            model.data.toasts.show("Profile saved".to_owned(), false);
            sync::trigger(model)
        }
        ApiCall::CreateSpace { first, .. } => {
            let info: SpaceInfo = decode(body)?;
            let name = info.name.clone();
            let id = info.id;
            upsert_membership(model, info);
            model.data.prefs.set(keys::SPACE, id.to_string());
            if !first {
                model.data.toasts.show(format!("Created “{name}”"), false);
            }
            sync::trigger(model)
        }
        ApiCall::RenameSpace { .. } => {
            let info: SpaceInfo = decode(body)?;
            upsert_membership(model, info);
            Command::done()
        }
        ApiCall::DeleteSpace { space } => {
            let name = data
                .replica
                .memberships
                .iter()
                .find(|m| m.id == *space)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            data.toasts.show(format!("Deleted “{name}”"), false);
            data.settings.deleted.insert(*space);
            // The next response marks it forbidden: store and memory drop it.
            sync::trigger(model)
        }
        ApiCall::Invites { space } => {
            let invites: Vec<Invite> = decode(body)?;
            data.settings.invites = Some((*space, invites));
            Command::done()
        }
        ApiCall::Invite { space, .. } => {
            let invite: Invite = decode(body)?;
            let username = invite.username.clone();
            match &mut data.settings.invites {
                Some((s, list)) if s == space => {
                    list.retain(|i| i.username != invite.username);
                    list.push(invite);
                }
                other => *other = Some((*space, vec![invite])),
            }
            data.toasts.show(format!("Invited {username}"), false);
            Command::done()
        }
        ApiCall::CancelInvite { space, username } => {
            if let Some((s, list)) = &mut data.settings.invites
                && s == space
            {
                list.retain(|i| i.username != *username);
            }
            Command::done()
        }
        ApiCall::RemoveMember { space, user } => {
            if let Some(info) = data.replica.memberships.iter_mut().find(|m| m.id == *space) {
                info.members.retain(|m| m.user != *user);
            }
            data.replica.refresh_server_owned();
            sync::trigger(model)
        }
        ApiCall::Agents => {
            let agents: Vec<Agent> = decode(body)?;
            data.settings.agents = agents;
            Command::done()
        }
        ApiCall::CreateAgent { .. } => {
            let new: NewAgent = decode(body)?;
            data.settings.agents.retain(|a| a.id != new.agent.id);
            data.settings.agents.push(new.agent);
            data.settings.new_token = Some(new.token);
            Command::done()
        }
        ApiCall::RevokeAgent { agent } => {
            data.settings.agents.retain(|a| a.id != *agent);
            Command::done()
        }
    })
}

fn learn_me(model: &mut Model, me: Me) {
    let data = &mut model.data;
    data.prefs.set(keys::ME, me.profile.user.to_string());
    data.account.username = Some(me.username);
    upsert_profile(&mut data.replica.profiles, me.profile);
    data.replica.refresh_server_owned();
    data.widget.touch();
}

fn upsert_profile(profiles: &mut Vec<MemberProfile>, profile: MemberProfile) {
    match profiles.iter_mut().find(|p| p.user == profile.user) {
        Some(p) => *p = profile,
        None => profiles.push(profile),
    }
}

fn upsert_membership(model: &mut Model, info: SpaceInfo) {
    let replica = &mut model.data.replica;
    match replica.memberships.iter_mut().find(|m| m.id == info.id) {
        Some(m) => *m = info,
        None => replica.memberships.push(info),
    }
    replica.refresh_server_owned();
    model.data.widget.touch();
}
