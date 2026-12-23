//! Settings and the management API (ADR 0003 §Behaviour "Settings"):
//! every `SettingsEvent`, errors in `SettingsVm::error`, confirmations, and
//! the token shown once.

use iwilldo_core::data::{self, keys, testing::*};
use iwilldo_core::effects::{AuthOperation, AuthResult};
use iwilldo_core::event::{
    AppEvent, CommandId, Event, Flow, NavEvent, PaletteName, PaneId, PlanMode, PlatformKind,
    SettingsEvent, SplitDirection, ThemeChoice,
};
use iwilldo_core::view_model::{AccountVm, ArrangementVm, DialogVm, PaneSizesVm, Phase, SyncState};
use iwilldo_domain::SpaceId;

fn shared() -> SpaceId {
    fixture_id(0x5_0002)
}

/// A signed-in owner of a shared space, synced.
fn owner() -> (Shell, FakeServer) {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(shared(), "Home", &[me_id(), partner_id()]);
    let mut shell = Shell::new().with_shared_space("Home").signed_in().start();
    shell.serve(&mut server);
    (shell, server)
}

fn settings(shell: &mut Shell, event: SettingsEvent) {
    shell.send(Event::Settings(event));
}

fn error(shell: &Shell) -> Option<String> {
    data::settings_vm(&shell.model).error
}

#[test]
fn signing_in_shows_progress_then_the_account() {
    let mut shell = Shell::new().start();
    assert_eq!(
        data::settings_vm(&shell.model).account,
        AccountVm::SignedOut
    );
    shell.park_auth = true;
    shell.sign_in_result = AuthResult::Session {
        session: session(shell.now_ms + 3_600_000),
    };
    settings(&mut shell, SettingsEvent::SignIn);
    assert_eq!(
        data::settings_vm(&shell.model).account,
        AccountVm::SigningIn
    );
    let AuthOperation::SignIn {
        issuer,
        client_id,
        redirect_uri,
        scopes,
    } = shell.auth_log.last().unwrap().clone()
    else {
        panic!("a sign-in")
    };
    assert_eq!(issuer, ISSUER);
    assert_eq!(client_id, "iwilldo");
    assert_eq!(redirect_uri, "", "the desktop picks its loopback");
    assert!(scopes.contains(&"offline_access".to_owned()));
    // A second tap while signing in does nothing.
    settings(&mut shell, SettingsEvent::SignIn);
    assert_eq!(
        shell
            .auth_log
            .iter()
            .filter(|a| matches!(a, AuthOperation::SignIn { .. }))
            .count(),
        1
    );
    shell.resolve_auth();
    let mut server = FakeServer::new(shell.now_ms);
    shell.serve(&mut server);
    assert_eq!(
        data::settings_vm(&shell.model).account,
        AccountVm::SignedIn {
            name: "Idan".to_owned(),
            email: "idan@example.com".to_owned(),
            color: Some("blue".to_owned()),
        }
    );
}

#[test]
fn mobile_sign_in_uses_the_custom_scheme() {
    let mut shell = Shell::new().with_kind(PlatformKind::Ios).start();
    settings(&mut shell, SettingsEvent::SignIn);
    let Some(AuthOperation::SignIn { redirect_uri, .. }) = shell.auth_log.last() else {
        panic!("a sign-in")
    };
    assert_eq!(redirect_uri, "com.idanreed.iwilldo:/oauth2redirect");
}

#[test]
fn a_cancelled_or_failed_sign_in_stays_signed_out() {
    let mut shell = Shell::new().start();
    settings(&mut shell, SettingsEvent::SignIn);
    assert_eq!(
        data::settings_vm(&shell.model).account,
        AccountVm::SignedOut
    );
    assert_eq!(error(&shell), None);
    shell.sign_in_result = AuthResult::Error {
        message: "the browser closed".to_owned(),
    };
    settings(&mut shell, SettingsEvent::SignIn);
    assert_eq!(
        error(&shell).as_deref(),
        Some("Couldn't sign in: the browser closed")
    );
    assert_eq!(data::phase(&shell.model), Phase::Welcome);
}

#[test]
fn sign_out_asks_first_then_wipes_the_replica_and_keeps_preferences() {
    let (mut shell, _server) = owner();
    settings(
        &mut shell,
        SettingsEvent::SetTheme {
            theme: ThemeChoice::Dark,
        },
    );
    shell.create_task("Unsynced");
    settings(&mut shell, SettingsEvent::SignOut);
    let Some(DialogVm::Confirm {
        title,
        message,
        confirm,
        destructive,
    }) = data::confirm_dialog(&shell.model)
    else {
        panic!("a confirmation")
    };
    assert_eq!(title, "Sign out?");
    // One task waits (F2: items, not registers).
    assert!(message.contains("1 change hasn't synced yet"), "{message}");
    assert_eq!(confirm, "Sign out");
    assert!(destructive);
    // Cancel: nothing happens.
    let command = data::answer_confirm(&mut shell.model, false);
    shell.run(command);
    assert!(data::confirm_dialog(&shell.model).is_none());
    assert_eq!(data::phase(&shell.model), Phase::Ready);
    // Confirm.
    settings(&mut shell, SettingsEvent::SignOut);
    let command = data::answer_confirm(&mut shell.model, true);
    shell.run(command);
    assert_eq!(data::phase(&shell.model), Phase::Welcome);
    assert!(shell.store.spaces.is_empty());
    assert!(shell.store.outbox.is_empty());
    assert!(shell.stored_session.is_none());
    assert_eq!(
        data::settings_vm(&shell.model).account,
        AccountVm::SignedOut
    );
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::SignedOut);
    assert_eq!(data::theme_vm(&shell.model).choice, ThemeChoice::Dark);
    assert_eq!(shell.undo_depth(), (0, 0));
}

#[test]
fn the_server_can_change_only_in_debug_builds() {
    let mut shell = Shell::new().start();
    settings(
        &mut shell,
        SettingsEvent::SetServer {
            url: "http://localhost:8080".into(),
            issuer: "http://localhost:9000/".into(),
        },
    );
    assert_eq!(
        error(&shell).as_deref(),
        Some("Only debug builds can change the server")
    );
    assert_eq!(data::settings_vm(&shell.model).issuer, None);

    let mut shell = Shell::new();
    shell.platform.debug = true;
    let mut shell = shell.start();
    settings(
        &mut shell,
        SettingsEvent::SetServer {
            url: "ftp://nope".into(),
            issuer: "http://localhost:9000/".into(),
        },
    );
    assert_eq!(
        error(&shell).as_deref(),
        Some("Server: Use an http:// or https:// address")
    );
    settings(
        &mut shell,
        SettingsEvent::SetServer {
            url: "http://localhost:8080/".into(),
            issuer: "http://localhost:9000/".into(),
        },
    );
    assert_eq!(error(&shell), None);
    let vm = data::settings_vm(&shell.model);
    assert_eq!(vm.server_url, "http://localhost:8080");
    assert_eq!(vm.issuer.as_deref(), Some("http://localhost:9000/"));
    settings(&mut shell, SettingsEvent::SignIn);
    let Some(AuthOperation::SignIn { issuer, .. }) = shell.auth_log.last() else {
        panic!("a sign-in")
    };
    assert_eq!(issuer, "http://localhost:9000/");
}

#[test]
fn switching_spaces() {
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .with_shared_space("Home")
        .start();
    let first = shell.space_id();
    let vm = data::space_vm(&shell.model).unwrap();
    assert_eq!(vm.others.len(), 1);
    let other = vm.others[0].id.clone();
    settings(
        &mut shell,
        SettingsEvent::SwitchSpace {
            space: other.clone(),
        },
    );
    assert_ne!(shell.space_id(), first);
    assert_eq!(shell.space_id().to_string(), other);
    assert_eq!(shell.store.prefs[keys::SPACE], other);
    settings(
        &mut shell,
        SettingsEvent::SwitchSpace {
            space: "not-a-space".into(),
        },
    );
    assert_eq!(error(&shell).as_deref(), Some("That space isn't available"));
}

#[test]
fn creating_a_space_switches_to_it_once_synced() {
    let (mut shell, mut server) = owner();
    settings(&mut shell, SettingsEvent::CreateSpace { name: "  ".into() });
    assert_eq!(error(&shell).as_deref(), Some("The name can't be empty"));
    settings(
        &mut shell,
        SettingsEvent::CreateSpace {
            name: " Work ".into(),
        },
    );
    shell.serve(&mut server);
    assert_eq!(error(&shell), None);
    assert_eq!(shell.toast().as_deref(), Some("Created “Work”"));
    assert_eq!(shell.space().name, "Work");
    assert!(shell.space().inbox().is_some());
    assert_eq!(server.spaces.len(), 2);
}

#[test]
fn the_owner_renames_invites_and_removes_members() {
    let (mut shell, mut server) = owner();
    settings(
        &mut shell,
        SettingsEvent::RenameSpace {
            name: "Our home".into(),
        },
    );
    shell.serve(&mut server);
    assert_eq!(data::space_vm(&shell.model).unwrap().name, "Our home");

    settings(
        &mut shell,
        SettingsEvent::Invite {
            username: "@dana".into(),
        },
    );
    shell.serve(&mut server);
    assert_eq!(shell.toast().as_deref(), Some("Invited dana"));
    let space = data::settings_vm(&shell.model).space.unwrap();
    assert!(space.is_owner);
    assert_eq!(space.invites, vec!["dana".to_owned()]);
    settings(
        &mut shell,
        SettingsEvent::CancelInvite {
            username: "dana".into(),
        },
    );
    shell.serve(&mut server);
    assert!(
        data::settings_vm(&shell.model)
            .space
            .unwrap()
            .invites
            .is_empty()
    );
    assert!(server.invites.is_empty());

    let members = data::settings_vm(&shell.model).space.unwrap().members;
    assert_eq!(members.len(), 2);
    assert!(members[0].is_you && members[0].is_owner);
    assert_eq!(members[1].chip.label, "Noa");
    assert_eq!(members[1].chip.short, "N");
    assert_eq!(members[1].email, "noa@example.com");

    settings(
        &mut shell,
        SettingsEvent::RemoveMember {
            user: me_id().to_string(),
        },
    );
    assert_eq!(error(&shell).as_deref(), Some("The owner can't be removed"));
    settings(
        &mut shell,
        SettingsEvent::RemoveMember {
            user: partner_id().to_string(),
        },
    );
    let Some(DialogVm::Confirm { title, .. }) = data::confirm_dialog(&shell.model) else {
        panic!("a confirmation")
    };
    assert_eq!(title, "Remove Noa from “Our home”?");
    let command = data::answer_confirm(&mut shell.model, true);
    shell.run(command);
    shell.serve(&mut server);
    assert_eq!(
        data::settings_vm(&shell.model).space.unwrap().members.len(),
        1
    );
    assert!(!data::space_vm(&shell.model).unwrap().shared);
}

#[test]
fn a_member_who_isnt_the_owner_is_refused_locally() {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(shared(), "Theirs", &[partner_id(), me_id()]);
    let mut shell = Shell::new()
        .with_space(shared(), "Theirs", &[partner_profile(), me_profile()])
        .signed_in()
        .start();
    shell.serve(&mut server);
    for event in [
        SettingsEvent::RenameSpace {
            name: "Mine".into(),
        },
        SettingsEvent::DeleteSpace,
        SettingsEvent::Invite {
            username: "x".into(),
        },
        SettingsEvent::RemoveMember {
            user: partner_id().to_string(),
        },
    ] {
        settings(&mut shell, event);
        assert_eq!(
            error(&shell).as_deref(),
            Some("Only the space's owner can do that")
        );
        shell.model.data_clear_error_for_tests();
    }
    assert!(data::confirm_dialog(&shell.model).is_none());
    assert!(!data::settings_vm(&shell.model).space.unwrap().is_owner);
}

#[test]
fn deleting_a_space_asks_then_drops_it() {
    let (mut shell, mut server) = owner();
    settings(&mut shell, SettingsEvent::DeleteSpace);
    let Some(DialogVm::Confirm { title, confirm, .. }) = data::confirm_dialog(&shell.model) else {
        panic!("a confirmation")
    };
    assert_eq!(title, "Delete “Home”?");
    assert_eq!(confirm, "Delete space");
    let command = data::answer_confirm(&mut shell.model, true);
    shell.run(command);
    shell.serve(&mut server);
    assert!(!server.spaces.contains_key(&shared()));
    assert!(!shell.store.spaces.contains_key(&shared()));
    assert_eq!(shell.toast().as_deref(), Some("Deleted “Home”"));
    // A user left without spaces gets a new one, as after the first sync.
    assert_eq!(server.spaces.len(), 1);
    assert_eq!(shell.space().name, "Personal");
}

#[test]
fn the_profile_is_validated_and_saved() {
    let (mut shell, mut server) = owner();
    settings(
        &mut shell,
        SettingsEvent::SetProfile {
            name: "Idan R".into(),
            color: "chartreuse".into(),
        },
    );
    assert_eq!(
        error(&shell).as_deref(),
        Some("Pick a colour from the list or #rrggbb")
    );
    settings(
        &mut shell,
        SettingsEvent::SetProfile {
            name: "Idan R".into(),
            color: "#12ab34".into(),
        },
    );
    shell.serve(&mut server);
    assert_eq!(error(&shell), None);
    assert_eq!(shell.toast().as_deref(), Some("Profile saved"));
    let chip = data::member_chip(&shell.model, me_id());
    assert_eq!(chip.label, "Idan R");
    assert_eq!(chip.short, "IR");
    assert_eq!(chip.color.as_deref(), Some("#12ab34"));
}

#[test]
fn a_new_token_is_shown_once() {
    let (mut shell, mut server) = owner();
    let command = data::refresh_settings(&mut shell.model);
    shell.run(command);
    shell.serve(&mut server);
    assert!(data::settings_vm(&shell.model).tokens.is_empty());
    settings(
        &mut shell,
        SettingsEvent::CreateToken {
            name: "Claude Code".into(),
        },
    );
    shell.serve(&mut server);
    let vm = data::settings_vm(&shell.model);
    assert_eq!(vm.new_token.as_deref(), Some("iwd_secret_1"));
    assert_eq!(vm.tokens.len(), 1);
    assert_eq!(vm.tokens[0].name, "Claude Code");
    assert_eq!(vm.tokens[0].created, "Created 20 Dec 2026");
    settings(&mut shell, SettingsEvent::DismissToken);
    assert_eq!(data::settings_vm(&shell.model).new_token, None);
    let agent = vm.tokens[0].agent.clone();
    settings(&mut shell, SettingsEvent::RevokeToken { agent });
    let Some(DialogVm::Confirm { title, .. }) = data::confirm_dialog(&shell.model) else {
        panic!("a confirmation")
    };
    assert_eq!(title, "Revoke “Claude Code”?");
    shell.serve(&mut server);
    assert_eq!(server.agents.len(), 1, "only once confirmed");
    let command = data::answer_confirm(&mut shell.model, true);
    shell.run(command);
    shell.serve(&mut server);
    assert!(data::settings_vm(&shell.model).tokens.is_empty());
    assert!(server.agents.is_empty());
}

#[test]
fn server_errors_and_offline_land_in_the_settings_error() {
    let (mut shell, mut server) = owner();
    // Someone else became the owner on the server meanwhile.
    server.spaces.get_mut(&shared()).unwrap().info.members[0].role = iwilldo_domain::Role::Member;
    settings(
        &mut shell,
        SettingsEvent::RenameSpace {
            name: "Ours".into(),
        },
    );
    shell.serve(&mut server);
    assert_eq!(
        error(&shell).as_deref(),
        Some("Only the owner can rename the space")
    );
    settings(&mut shell, SettingsEvent::CreateToken { name: "x".into() });
    shell.resolve_http(|_| transport_error());
    assert_eq!(error(&shell).as_deref(), Some("You're offline"));
}

#[test]
fn a_manual_sync_needs_an_account() {
    let mut shell = Shell::new().with_local_space("Personal").start();
    settings(&mut shell, SettingsEvent::SyncNow);
    assert_eq!(error(&shell).as_deref(), Some("Sign in to sync"));
    assert!(shell.http_log.is_empty());
}

#[test]
fn settings_events_before_the_load_wait_for_it() {
    let mut shell = Shell::new().with_local_space("Personal");
    shell.park_store = true;
    let platform = shell.platform.clone();
    shell.send(Event::App(iwilldo_core::event::AppEvent::Start {
        platform,
    }));
    settings(
        &mut shell,
        SettingsEvent::SwitchSpace {
            space: fixture_id(0x5_0001).to_string(),
        },
    );
    shell.resolve_store();
    assert_eq!(error(&shell), None);
    assert_eq!(
        shell.store.prefs[keys::SPACE],
        fixture_id(0x5_0001).to_string()
    );
}

/// Test-only: clear the settings error between checks.
trait ClearError {
    fn data_clear_error_for_tests(&mut self);
}

impl ClearError for iwilldo_core::Model {
    fn data_clear_error_for_tests(&mut self) {
        // A successful local action clears it; switching to the current
        // space is one.
        let space = data::space_id(self).unwrap().to_string();
        let _ = data::update(Event::Settings(SettingsEvent::SwitchSpace { space }), self);
    }
}

// ── arrangements and themes (docs/layout.md) ──

const SPLITS: [SplitDirection; 2] = [SplitDirection::SideBySide, SplitDirection::Stacked];
const MODES: [PlanMode; 4] = [
    PlanMode::Today,
    PlanMode::Week,
    PlanMode::TwoWeeks,
    PlanMode::Month,
];

fn arrangements(shell: &Shell) -> Vec<ArrangementVm> {
    data::settings_vm(&shell.model).arrangements
}

fn arrange(
    split: SplitDirection,
    mode: PlanMode,
    sources: Option<Flow>,
    plan: Option<Flow>,
    plan_share: Option<u32>,
) -> SettingsEvent {
    SettingsEvent::SetArrangement {
        split,
        mode,
        sources,
        plan,
        plan_share,
    }
}

#[test]
fn settings_lists_every_arrangement_with_its_defaults() {
    let mut shell = Shell::new().start();
    let all = arrangements(&shell);
    let shown: Vec<_> = all.iter().map(|a| (a.split, a.mode)).collect();
    let expected: Vec<_> = SPLITS
        .iter()
        .flat_map(|&s| MODES.iter().map(move |&m| (s, m)))
        .collect();
    assert_eq!(shown, expected);
    assert!(all.iter().all(|a| a.sources == Flow::Across));
    let (down, across) = (Some(Flow::Down), Some(Flow::Across));
    let plans: Vec<_> = all.iter().map(|a| (a.plan, a.plan_share)).collect();
    assert_eq!(
        plans,
        [
            (down, 30),
            (down, 40),
            (down, 55),
            (None, 65),
            (across, 40),
            (across, 55),
            (across, 55),
            (None, 60),
        ]
    );
    let labels: Vec<_> = all.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(labels[1], "Side by side · Week");
    assert_eq!(labels[6], "Stacked · 2 weeks");
    let current = |shell: &Shell| {
        let all = arrangements(shell);
        let mut current = all.iter().filter(|a| a.current).map(|a| a.label.clone());
        (current.next(), current.next())
    };
    assert_eq!(
        current(&shell),
        (Some("Side by side · Today".to_owned()), None)
    );
    shell.send(Event::Command {
        command: CommandId::ToggleSplit,
    });
    shell.send(Event::Command {
        command: CommandId::PlanMonth,
    });
    assert_eq!(current(&shell), (Some("Stacked · Month".to_owned()), None));
}

#[test]
fn an_arrangement_is_edited_on_its_own_and_the_shown_one_changes_at_once() {
    let mut shell = Shell::new().start();
    let before = arrangements(&shell);
    settings(
        &mut shell,
        arrange(
            SplitDirection::Stacked,
            PlanMode::Week,
            Some(Flow::Down),
            None,
            Some(99),
        ),
    );
    let after = arrangements(&shell);
    for (i, (before, after)) in before.iter().zip(&after).enumerate() {
        if i == 5 {
            assert_eq!(after.sources, Flow::Down);
            assert_eq!(after.plan, before.plan, "left alone");
            assert_eq!(after.plan_share, 85, "clamped");
        } else {
            assert_eq!(before, after);
        }
    }
    // the one on screen
    settings(
        &mut shell,
        arrange(
            SplitDirection::SideBySide,
            PlanMode::Today,
            None,
            Some(Flow::Across),
            Some(50),
        ),
    );
    let layout = shell.view().layout;
    assert_eq!(layout.plan_flow, Flow::Across);
    assert_eq!(layout.sources_flow, Flow::Across);
    assert_eq!(layout.plan_share, 50);
    // a month has no direction to set
    settings(
        &mut shell,
        arrange(
            SplitDirection::SideBySide,
            PlanMode::Month,
            None,
            Some(Flow::Across),
            None,
        ),
    );
    assert_eq!(arrangements(&shell)[3], before[3]);
    assert!(
        !shell
            .store
            .prefs
            .contains_key("ui.plan_flow.side_by_side.month")
    );
}

#[test]
fn arrangements_and_sizes_are_kept_and_reset_together() {
    let mut shell = Shell::new().start();
    let defaults = arrangements(&shell);
    settings(&mut shell, SettingsEvent::ResetArrangements);
    assert!(
        !shell.store.prefs.keys().any(|k| k.starts_with("ui.")),
        "nothing to forget"
    );
    for split in SPLITS {
        for mode in MODES {
            settings(
                &mut shell,
                arrange(split, mode, Some(Flow::Down), Some(Flow::Down), Some(20)),
            );
        }
    }
    shell.send(Event::Nav(NavEvent::SetPaneSize {
        pane: PaneId::Tree,
        permille: Some(200),
    }));
    // they survive a restart
    let mut again = Shell::new();
    again.store = shell.store;
    let mut shell = again.start();
    assert!(arrangements(&shell).iter().all(|a| a.plan_share == 20));
    assert!(arrangements(&shell).iter().all(|a| a.sources == Flow::Down));
    assert_eq!(shell.view().layout.sizes.tree, Some(200));
    settings(&mut shell, SettingsEvent::ResetArrangements);
    assert_eq!(arrangements(&shell), defaults);
    assert_eq!(shell.view().layout.sizes, PaneSizesVm::default());
}

fn shown(shell: &Shell) -> (ThemeChoice, bool, PaletteName) {
    let theme = data::theme_vm(&shell.model);
    assert_eq!(theme.palette, iwilldo_core::palette::palette(theme.name));
    let selected: Vec<_> = data::settings_vm(&shell.model)
        .palettes
        .into_iter()
        .filter(|p| p.selected)
        .map(|p| p.name)
        .collect();
    assert_eq!(selected, [theme.name]);
    (theme.choice, theme.dark, theme.name)
}

#[test]
fn a_picked_theme_becomes_its_sides_and_system_switches_between_them() {
    use PaletteName::*;
    let mut shell = Shell::new().start();
    let names: Vec<_> = data::settings_vm(&shell.model)
        .palettes
        .iter()
        .map(|p| (p.name, p.dark))
        .collect();
    assert_eq!(names.len(), 8);
    assert!(names[..5].iter().all(|p| p.1) && !names[5..].iter().any(|p| p.1));
    assert_eq!(shown(&shell), (ThemeChoice::System, false, ClaudeLight));

    settings(&mut shell, SettingsEvent::SetPalette { name: TokyoNight });
    assert_eq!(shown(&shell), (ThemeChoice::Dark, true, TokyoNight));
    settings(&mut shell, SettingsEvent::SetPalette { name: GithubLight });
    assert_eq!(shown(&shell), (ThemeChoice::Light, false, GithubLight));
    assert_eq!(shell.store.prefs["ui.palette.dark"], "tokyo_night");
    assert_eq!(shell.store.prefs["ui.palette.light"], "github_light");

    settings(
        &mut shell,
        SettingsEvent::SetTheme {
            theme: ThemeChoice::System,
        },
    );
    assert_eq!(shown(&shell), (ThemeChoice::System, false, GithubLight));
    shell.send(Event::App(AppEvent::SystemTheme { dark: true }));
    assert_eq!(shown(&shell), (ThemeChoice::System, true, TokyoNight));
}

#[test]
fn an_unknown_theme_or_one_of_the_other_side_is_the_default() {
    let mut shell = Shell::new();
    shell
        .store
        .prefs
        .insert("ui.palette.light".into(), "tokyo_night".into());
    shell
        .store
        .prefs
        .insert("ui.palette.dark".into(), "solarized".into());
    let mut shell = shell.start();
    assert_eq!(shown(&shell).2, PaletteName::ClaudeLight);
    shell.send(Event::App(AppEvent::SystemTheme { dark: true }));
    assert_eq!(shown(&shell).2, PaletteName::ClaudeDark);
}
