//! Settings (ADR 0003 §Behaviour "Settings"): the account, the server and
//! issuer (debug builds), the current space (rename, members, invites,
//! delete — owner only), spaces (switch, create), the profile, agent
//! tokens (a new one is shown once), the theme, the desktop's arrangements
//! and a manual sync. Each management action is one call to the API in `crates/sync/src/api.rs`;
//! errors land in `SettingsVm::error`. Sign-out, deleting a space and
//! removing a member ask for confirmation first.

use crux_core::Command;
use iwilldo_domain::{AgentId, Id, Role, SpaceId, UserId};
use iwilldo_sync::MAX_TITLE_LEN;
use iwilldo_sync::api::{Agent, Invite};

use super::api::{self, ApiCall};
use super::cmd;
use super::prefs::keys;
use super::{account, format, sync, vm};
use crate::event::{PlanMode, SettingsEvent, ThemeChoice};
use crate::palette;
use crate::ui::state as ui;
use crate::view_model::{
    AccountVm, ArrangementVm, DialogVm, MemberVm, PaletteChoiceVm, SettingsVm, SpaceSettingsVm,
    TokenVm,
};
use crate::{Cmd, Model};

/// The project colour presets (`docs/fork/data-model.md`), also used for
/// member colours.
pub const COLOR_PRESETS: [&str; 8] = [
    "red", "orange", "yellow", "green", "teal", "blue", "purple", "pink",
];

#[derive(Debug, Default)]
pub(crate) struct SettingsState {
    pub error: Option<String>,
    /// A just-minted agent token (shown once).
    pub new_token: Option<String>,
    pub agents: Vec<Agent>,
    /// The invites of one space, as last fetched.
    pub invites: Option<(SpaceId, Vec<Invite>)>,
    pub confirm: Option<Confirm>,
    /// Management calls in flight.
    pub pending: usize,
    /// Spaces this user deleted (their drop needs no second toast).
    pub deleted: std::collections::BTreeSet<SpaceId>,
}

impl SettingsState {
    pub fn signed_out(&mut self) {
        *self = SettingsState::default();
    }
}

/// An action waiting for confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Confirm {
    SignOut,
    DeleteSpace(SpaceId),
    RemoveMember(SpaceId, UserId),
    RevokeToken(AgentId),
}

fn color_valid(color: &str) -> bool {
    COLOR_PRESETS.contains(&color)
        || (color.len() == 7
            && color.starts_with('#')
            && color[1..].chars().all(|c| c.is_ascii_hexdigit()))
}

/// A name for a space, a token or a profile: trimmed, one line, not empty,
/// at most 1 KiB.
fn name(text: &str, what: &str) -> Result<String, String> {
    let name = text.trim();
    if name.is_empty() {
        return Err(format!("{what} can't be empty"));
    }
    if name.len() > MAX_TITLE_LEN || name.contains('\n') {
        return Err(format!("{what} is too long"));
    }
    Ok(name.to_owned())
}

fn is_owner(model: &Model, space: SpaceId) -> bool {
    let Some(me) = super::me(model) else {
        return false;
    };
    model
        .data
        .replica
        .memberships
        .iter()
        .find(|m| m.id == space)
        .is_some_and(|m| {
            m.members
                .iter()
                .any(|member| member.user == me && member.role == Role::Owner)
        })
}

fn fail(model: &mut Model, message: impl Into<String>) -> Cmd {
    model.data.settings.error = Some(message.into());
    Command::done()
}

const OWNER_ONLY: &str = "Only the space's owner can do that";

pub(crate) fn update(event: SettingsEvent, model: &mut Model) -> Cmd {
    match event {
        SettingsEvent::SignIn => account::sign_in(model),
        SettingsEvent::SignOut => {
            if model.data.account.session.is_none() && model.data.replica.is_empty() {
                return Command::done();
            }
            model.data.settings.confirm = Some(Confirm::SignOut);
            Command::done()
        }
        SettingsEvent::SetServer { url, issuer } => set_server(model, &url, &issuer),
        SettingsEvent::SwitchSpace { space } => {
            match space.parse::<Id>() {
                Ok(id)
                    if model.data.replica.spaces.contains_key(&id)
                        || model.data.replica.memberships.iter().any(|m| m.id == id) =>
                {
                    model.data.prefs.set(keys::SPACE, id.to_string());
                    model.data.settings.error = None;
                    model.data.settings.invites = None;
                    vm::touch(model);
                }
                _ => {
                    model.data.settings.error = Some("That space isn't available".to_owned());
                }
            }
            Command::done()
        }
        SettingsEvent::CreateSpace { name: text } => match name(&text, "The name") {
            Ok(name) => api::call(model, ApiCall::CreateSpace { name, first: false }),
            Err(e) => fail(model, e),
        },
        SettingsEvent::RenameSpace { name: text } => {
            let Some(space) = super::space_id(model) else {
                return fail(model, super::strings::NO_SPACE);
            };
            if !is_owner(model, space) {
                return fail(model, OWNER_ONLY);
            }
            match name(&text, "The name") {
                Ok(name) => api::call(model, ApiCall::RenameSpace { space, name }),
                Err(e) => fail(model, e),
            }
        }
        SettingsEvent::DeleteSpace => {
            let Some(space) = super::space_id(model) else {
                return fail(model, super::strings::NO_SPACE);
            };
            if !is_owner(model, space) {
                return fail(model, OWNER_ONLY);
            }
            model.data.settings.confirm = Some(Confirm::DeleteSpace(space));
            Command::done()
        }
        SettingsEvent::Invite { username } => {
            let Some(space) = super::space_id(model) else {
                return fail(model, super::strings::NO_SPACE);
            };
            if !is_owner(model, space) {
                return fail(model, OWNER_ONLY);
            }
            let username = username.trim().trim_start_matches('@').to_owned();
            if username.is_empty() || username.contains(char::is_whitespace) {
                return fail(model, "Enter the person's username");
            }
            api::call(model, ApiCall::Invite { space, username })
        }
        SettingsEvent::CancelInvite { username } => {
            let Some(space) = super::space_id(model) else {
                return fail(model, super::strings::NO_SPACE);
            };
            if !is_owner(model, space) {
                return fail(model, OWNER_ONLY);
            }
            api::call(model, ApiCall::CancelInvite { space, username })
        }
        SettingsEvent::RemoveMember { user } => {
            let Some(space) = super::space_id(model) else {
                return fail(model, super::strings::NO_SPACE);
            };
            if !is_owner(model, space) {
                return fail(model, OWNER_ONLY);
            }
            let Ok(user) = user.parse::<UserId>() else {
                return fail(model, "Unknown member");
            };
            if Some(user) == super::me(model) {
                return fail(model, "The owner can't be removed");
            }
            model.data.settings.confirm = Some(Confirm::RemoveMember(space, user));
            Command::done()
        }
        SettingsEvent::SetProfile { name: text, color } => {
            let name = match name(&text, "Your name") {
                Ok(n) => n,
                Err(e) => return fail(model, e),
            };
            let color = color.trim();
            let color = if color.is_empty() {
                None
            } else if color_valid(color) {
                Some(color.to_owned())
            } else {
                return fail(model, "Pick a colour from the list or #rrggbb");
            };
            api::call(model, ApiCall::SetProfile { name, color })
        }
        SettingsEvent::CreateToken { name: text } => match name(&text, "The token's name") {
            Ok(name) => api::call(model, ApiCall::CreateAgent { name }),
            Err(e) => fail(model, e),
        },
        SettingsEvent::RevokeToken { agent } => match agent.parse::<AgentId>() {
            Ok(agent) => {
                model.data.settings.confirm = Some(Confirm::RevokeToken(agent));
                Command::done()
            }
            Err(_) => fail(model, "Unknown token"),
        },
        SettingsEvent::DismissToken => {
            model.data.settings.new_token = None;
            Command::done()
        }
        SettingsEvent::CopyToken => match &model.data.settings.new_token {
            Some(token) => {
                model.data.toasts.show("Token copied".to_owned(), false);
                super::cmd::platform(crate::effects::PlatformOperation::CopyText {
                    text: token.clone(),
                })
            }
            None => Command::done(),
        },
        SettingsEvent::SetPalette { name } => {
            // It becomes its side's theme, and that side is shown.
            let (side, choice) = if palette::is_dark(name) {
                (keys::PALETTE_DARK, ThemeChoice::Dark)
            } else {
                (keys::PALETTE_LIGHT, ThemeChoice::Light)
            };
            model
                .data
                .prefs
                .set(side, palette::pref_name(name).to_owned());
            set_theme(model, choice);
            Command::done()
        }
        SettingsEvent::SetArrangement {
            split,
            mode,
            sources,
            plan,
            plan_share,
        } => {
            ui::set_arrangement(model, (split, mode), sources, plan, plan_share);
            Command::done()
        }
        SettingsEvent::ResetArrangements => {
            ui::reset_arrangements(model);
            Command::done()
        }
        SettingsEvent::SetTheme { theme } => {
            set_theme(model, theme);
            Command::done()
        }
        SettingsEvent::SyncNow => {
            if model.data.account.session.is_none() {
                return fail(model, "Sign in to sync");
            }
            sync::trigger(model)
        }
    }
}

fn set_theme(model: &mut Model, theme: ThemeChoice) {
    let value = match theme {
        ThemeChoice::System => "system",
        ThemeChoice::Light => "light",
        ThemeChoice::Dark => "dark",
    };
    model.data.prefs.set(keys::THEME, value.to_owned());
}

fn set_server(model: &mut Model, url: &str, issuer: &str) -> Cmd {
    if !model.data.life.debug() {
        return fail(model, "Only debug builds can change the server");
    }
    let url = url.trim().trim_end_matches('/');
    let issuer = issuer.trim();
    if let Some(e) = cmd::url_error(url, true) {
        return fail(model, format!("Server: {e}"));
    }
    if let Some(e) = cmd::url_error(issuer, true) {
        return fail(model, format!("Issuer: {e}"));
    }
    model.data.prefs.set(keys::SERVER_URL, url.to_owned());
    model.data.prefs.set(keys::ISSUER, issuer.to_owned());
    model.data.settings.error = None;
    Command::done()
}

/// Loads the agent tokens and the current space's invites.
pub(crate) fn refresh(model: &mut Model) -> Cmd {
    if model.data.account.session.is_none() {
        return Command::done();
    }
    let agents = api::call(model, ApiCall::Agents);
    let invites = match super::space_id(model) {
        Some(space) if is_owner(model, space) => api::call(model, ApiCall::Invites { space }),
        _ => Command::done(),
    };
    agents.and(invites)
}

pub(crate) fn confirm_dialog(model: &Model) -> Option<DialogVm> {
    let confirm = model.data.settings.confirm.as_ref()?;
    Some(match confirm {
        Confirm::SignOut => {
            let pending = model.data.replica.outbox_items;
            let mut message = "This device forgets its copy of your spaces.".to_owned();
            if pending > 0 {
                let verb = if pending == 1 { "hasn't" } else { "haven't" };
                message.push_str(&format!(
                    " {} {verb} synced yet and will be lost.",
                    format::changes(pending)
                ));
            }
            DialogVm::Confirm {
                title: "Sign out?".to_owned(),
                message,
                confirm: "Sign out".to_owned(),
                destructive: true,
            }
        }
        Confirm::DeleteSpace(space) => DialogVm::Confirm {
            title: format!("Delete “{}”?", space_name(model, *space)),
            message: "Every member loses this space with all its projects and tasks. \
                      This can't be undone."
                .to_owned(),
            confirm: "Delete space".to_owned(),
            destructive: true,
        },
        Confirm::RemoveMember(space, user) => DialogVm::Confirm {
            title: format!(
                "Remove {} from “{}”?",
                vm::member_chip(model, *user).label,
                space_name(model, *space)
            ),
            message: "They lose access to this space and its tasks.".to_owned(),
            confirm: "Remove".to_owned(),
            destructive: true,
        },
        Confirm::RevokeToken(agent) => {
            let agents = &model.data.settings.agents;
            let name = agents.iter().find(|a| a.id == *agent).map(|a| &a.name);
            DialogVm::Confirm {
                title: match name {
                    Some(name) => format!("Revoke “{name}”?"),
                    None => "Revoke this token?".to_owned(),
                },
                message: "Whatever uses it loses access at once.".to_owned(),
                confirm: "Revoke".to_owned(),
                destructive: true,
            }
        }
    })
}

/// The colour themes, the one on screen selected.
fn palettes(model: &Model) -> Vec<PaletteChoiceVm> {
    let shown = vm::theme(model).name;
    palette::NAMES
        .into_iter()
        .map(|name| PaletteChoiceVm {
            name,
            label: palette::label(name).to_owned(),
            dark: palette::is_dark(name),
            selected: name == shown,
            palette: palette::palette(name),
        })
        .collect()
}

/// Every split with every plan mode.
fn arrangements(model: &Model) -> Vec<ArrangementVm> {
    let shown = ui::prefs(model);
    ui::ARRANGEMENTS
        .into_iter()
        .map(|(split, mode)| {
            let a = ui::arrangement(model, split, mode);
            ArrangementVm {
                split,
                mode,
                label: format!(
                    "{} · {}",
                    crate::ui::format::split_label(split),
                    crate::ui::format::plan_mode_label(mode)
                ),
                sources: a.sources,
                plan: (mode != PlanMode::Month).then_some(a.plan),
                plan_share: a.plan_share,
                current: (split, mode) == (shown.split, shown.plan_mode),
            }
        })
        .collect()
}

fn space_name(model: &Model, space: SpaceId) -> String {
    let name = model
        .data
        .replica
        .memberships
        .iter()
        .find(|m| m.id == space)
        .map(|m| m.name.clone())
        .unwrap_or_default();
    vm::space_name(&name)
}

pub(crate) fn answer_confirm(model: &mut Model, confirmed: bool) -> Cmd {
    let Some(confirm) = model.data.settings.confirm.take() else {
        return Command::done();
    };
    if !confirmed {
        return Command::done();
    }
    match confirm {
        Confirm::SignOut => account::sign_out(model),
        Confirm::DeleteSpace(space) => api::call(model, ApiCall::DeleteSpace { space }),
        Confirm::RemoveMember(space, user) => {
            api::call(model, ApiCall::RemoveMember { space, user })
        }
        Confirm::RevokeToken(agent) => api::call(model, ApiCall::RevokeAgent { agent }),
    }
}

/// Who is signed in.
pub(crate) fn account(model: &Model) -> AccountVm {
    let data = &model.data;
    if data.account.signing_in {
        AccountVm::SigningIn
    } else if let Some(session) = &data.account.session {
        let me = super::me(model);
        let chip = me.map(|me| vm::member_chip(model, me));
        let name = vm::my_name(model)
            .filter(|n| n != "Unknown member")
            .or_else(|| data.account.username.clone())
            .unwrap_or_else(|| {
                if session.username.is_empty() {
                    iwilldo_domain::query::default_member_name(&session.email)
                } else {
                    session.username.clone()
                }
            });
        AccountVm::SignedIn {
            name,
            email: session.email.clone(),
            color: chip.and_then(|c| c.color),
        }
    } else {
        AccountVm::SignedOut
    }
}

pub(crate) fn view(model: &Model) -> SettingsVm {
    let data = &model.data;
    let me = super::me(model);
    let space = super::space_id(model).map(|id| {
        let info = data.replica.memberships.iter().find(|m| m.id == id);
        let members = info
            .map(|i| {
                i.members
                    .iter()
                    .map(|m| {
                        let profile = data.replica.profiles.iter().find(|p| p.user == m.user);
                        MemberVm {
                            user: m.user.to_string(),
                            chip: vm::member_chip(model, m.user),
                            email: profile.map(|p| p.email.clone()).unwrap_or_default(),
                            is_owner: m.role == Role::Owner,
                            is_you: Some(m.user) == me,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let invites = match &data.settings.invites {
            Some((space, list)) if *space == id => {
                list.iter().map(|i| i.username.clone()).collect()
            }
            _ => Vec::new(),
        };
        SpaceSettingsVm {
            name: vm::space_name(&info.map(|i| i.name.clone()).unwrap_or_default()),
            is_owner: is_owner(model, id),
            members,
            invites,
        }
    });
    let offset = data.clock.offset_ms();
    let tokens = data
        .settings
        .agents
        .iter()
        .map(|a| TokenVm {
            agent: a.id.to_string(),
            name: a.name.clone(),
            created: format!("Created {}", format::day_month_year(a.created_at, offset)),
        })
        .collect();
    let version = data
        .life
        .platform
        .as_ref()
        .map(|p| p.app_version.clone())
        .unwrap_or_default();
    SettingsVm {
        account: account(model),
        server_url: data.prefs.server_url(),
        issuer: data.life.debug().then(|| data.prefs.issuer()),
        space,
        tokens,
        new_token: data.settings.new_token.clone(),
        theme: vm::theme_choice(model),
        palettes: palettes(model),
        arrangements: arrangements(model),
        about: if version.is_empty() {
            "IWillDo".to_owned()
        } else {
            format!("IWillDo {version}")
        },
        error: data.settings.error.clone(),
    }
}
