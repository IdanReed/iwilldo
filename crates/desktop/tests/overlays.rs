//! The overlays: search (`/` and the search box), the trash (list,
//! restore, purge), help (`?`, with this keymap's keys) and Settings (the
//! loopback sign-in, the account, profile, space, members and invites,
//! spaces, agent tokens shown once with Copy, theme, sync).

mod support;

use gpui::TestAppContext;
use iwilldo_core::{
    CommandId, Event,
    effects::AuthResult,
    event::{NavEvent, PlanMode, SettingsEvent, ThemeChoice},
    view_model::{AccountVm, DialogVm, OverlayVm},
};
use iwilldo_desktop::{LineMode, Pane};
use support::{fixture::FixtureView, seed::date, *};

fn set_settings_field(h: &mut Harness, name: &str, text: &str) {
    let input = h
        .view
        .read_with(&h.cx, |v, _| v.settings_input(name))
        .unwrap_or_else(|| panic!("no Settings field {name}"));
    let text = text.to_owned();
    input.update_in(&mut h.cx, |state, window, cx| {
        state.set_value(text, window, cx);
    });
    h.settle();
}

fn settings(h: &Harness) -> iwilldo_core::view_model::SettingsVm {
    match h.vm().overlay {
        Some(OverlayVm::Settings(s)) => s,
        other => panic!("Settings isn't open: {other:?}"),
    }
}

#[gpui::test]
fn search_types_in_the_box_and_goes_to_a_hit(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.click_button("search");
    assert!(matches!(h.vm().overlay, Some(OverlayVm::Search { .. })));
    assert_eq!(
        h.view.read_with(&h.cx, |v, _| v.line().clone()),
        LineMode::Search
    );
    // Each keystroke is a query; the hits are painted, the first focused.
    h.type_text("plu");
    assert!(
        h.events()
            .contains(&debug(Event::Nav(NavEvent::SearchQuery {
                query: "plu".into()
            })))
    );
    assert!(h.has_row(Pane::Overlay, "Call the plumber"));
    h.type_text("zz");
    let Some(OverlayVm::Search { note, results, .. }) = h.vm().overlay else {
        panic!("search");
    };
    assert!(results.is_empty());
    assert_eq!(note, "No matches.");
    // Enter goes to the focused hit: the overlay closes on the task.
    h.keys("backspace backspace backspace backspace backspace");
    h.type_text("paint");
    assert!(h.has_row(Pane::Overlay, "Paint the fence"));
    h.keys("enter");
    assert!(h.vm().overlay.is_none());
    assert_eq!(focused(&h.vm()).as_deref(), Some("Paint the fence"));
    // `/` from the keymap, Down through the hits, Tab to the results, then
    // a command on the focused hit.
    h.keys("/");
    h.type_text("p");
    let first = focused(&h.vm());
    h.keys("down");
    let Some(OverlayVm::Search { results, .. }) = h.vm().overlay else {
        panic!("search");
    };
    assert!(results.len() > 1);
    assert_eq!(results.iter().position(|r| r.focused), Some(1), "{first:?}");
    h.keys("tab");
    h.keys("t");
    let hit = results[1].title.clone();
    assert!(day(&h.vm(), &date(0)).contains(&hit), "{hit}");
}

#[gpui::test]
fn the_trash_restores_and_purges(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.keys("g t");
    assert!(matches!(h.vm().overlay, Some(OverlayVm::Trash { .. })));
    assert!(h.has_row(Pane::Overlay, "Old idea"));
    h.click_button("trash:restore:Old idea");
    let Some(OverlayVm::Trash { rows, note }) = h.vm().overlay else {
        panic!("still the trash");
    };
    assert!(rows.is_empty(), "{rows:?}");
    assert!(!note.is_empty());
    h.keys("escape");
    h.click_row(Pane::Sources, "Home");
    assert!(source_titles(&h.vm(), "Month").contains(&"Old idea".to_owned()));
    // Trash a task, then delete it forever (after a confirmation).
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("ctrl-backspace");
    h.click_button("trash");
    assert!(h.has_row(Pane::Overlay, "Call the plumber"));
    h.click_button("trash:purge:Call the plumber");
    assert!(matches!(h.vm().dialog, Some(DialogVm::Confirm { .. })));
    h.keys("enter");
    let Some(OverlayVm::Trash { rows, .. }) = h.vm().overlay else {
        panic!("still the trash");
    };
    assert!(rows.is_empty());
    assert!(!h.has_row(Pane::Overlay, "Call the plumber"));
}

#[gpui::test]
fn help_lists_the_keymap(cx: &mut TestAppContext) {
    let loaded = iwilldo_config::parse("[keymap]\nx = \"toggle_done\"\n");
    let mut h = Harness::open(
        cx,
        Open {
            config: loaded.config,
            ..Open::default()
        },
    );
    h.click_button("help");
    let Some(OverlayVm::Help { groups }) = h.vm().overlay else {
        panic!("help");
    };
    assert_eq!(groups.len(), 8);
    // The help draws this keymap's keys (x as well as space).
    let keys = h
        .view
        .read_with(&h.cx, |v, _| v.config_keys(CommandId::ToggleDone));
    assert!(
        keys.contains(&"x".to_owned()) && keys.contains(&"space".to_owned()),
        "{keys:?}"
    );
    h.keys("?");
    assert!(h.vm().overlay.is_none());
}

#[gpui::test]
fn settings_signs_in_through_the_loopback_flow(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    h.keys("g s");
    assert_eq!(settings(&h).account, AccountVm::SignedOut);
    h.click_button("settings:sign-in");
    assert!(
        h.events()
            .contains(&debug(Event::Settings(SettingsEvent::SignIn)))
    );
    assert_eq!(settings(&h).account, AccountVm::SigningIn);
    // The runtime's loopback flow answers (held here); the core is signed in
    // and starts syncing.
    let session = iwilldo_core::testing::session(seed_now() + 3_600_000);
    h.core
        .core
        .borrow_mut()
        .answer_sign_in(AuthResult::Session { session });
    h.settle();
    assert!(matches!(settings(&h).account, AccountVm::SignedIn { .. }));
    assert!(h.has_button("settings:sign-out"));
    let requests = h.core.core.borrow().pending_http();
    assert!(!requests.is_empty(), "a sync or a profile request");
    // Sign out asks first.
    h.click_button("settings:sign-out");
    assert!(matches!(h.vm().dialog, Some(DialogVm::Confirm { .. })));
    h.keys("escape");
    assert!(matches!(settings(&h).account, AccountVm::SignedIn { .. }));
}

fn seed_now() -> i64 {
    support::seed::noon_today()
}

#[gpui::test]
fn settings_fields_send_their_events(cx: &mut TestAppContext) {
    let mut h = Harness::shared(cx);
    h.keys("g s");
    // Signed out, Settings has the account, the space and the theme; the
    // profile, spaces and tokens come with a session.
    assert!(!h.has_button("settings:create-token"));
    h.click_button("settings:sign-in");
    let session = iwilldo_core::testing::session(seed_now() + 3_600_000);
    h.core
        .core
        .borrow_mut()
        .answer_sign_in(AuthResult::Session { session });
    h.settle();
    let space = settings(&h).space.expect("the space");
    assert!(space.is_owner);
    assert_eq!(space.members.len(), 2);
    h.take_events();
    // Typing in a field fires no command (Settings is outside the panes'
    // keys): "j" stays text.
    let field = h.input("settings:invite");
    h.click(field.center());
    h.type_text("jojo");
    assert!(h.events().is_empty());
    h.click_button("settings:invite");
    set_settings_field(&mut h, "space_name", "Our home");
    h.click_button("settings:rename-space");
    set_settings_field(&mut h, "token_name", "Claude Code");
    h.click_button("settings:create-token");
    set_settings_field(&mut h, "new_space", "Work");
    h.click_button("settings:create-space");
    h.click_button("settings:color:teal");
    set_settings_field(&mut h, "profile_name", "Idan R");
    h.click_button("settings:save-profile");
    h.click_button("settings:theme:light");
    h.click_button("settings:sync-now");
    let events = h.events();
    for expected in [
        Event::Settings(SettingsEvent::Invite {
            username: "jojo".into(),
        }),
        Event::Settings(SettingsEvent::RenameSpace {
            name: "Our home".into(),
        }),
        Event::Settings(SettingsEvent::CreateToken {
            name: "Claude Code".into(),
        }),
        Event::Settings(SettingsEvent::CreateSpace {
            name: "Work".into(),
        }),
        Event::Settings(SettingsEvent::SetProfile {
            name: "Idan R".into(),
            color: "teal".into(),
        }),
        Event::Settings(SettingsEvent::SetTheme {
            theme: ThemeChoice::Light,
        }),
        Event::Settings(SettingsEvent::SyncNow),
    ] {
        let expected = debug(expected);
        assert!(events.contains(&expected), "{expected} in {events:#?}");
    }
    // Removing a member asks first (a confirmation over Settings).
    h.click_button("settings:remove:Noa");
    assert_eq!(
        h.events(),
        [debug(Event::Settings(SettingsEvent::RemoveMember {
            user: iwilldo_core::testing::partner_id().to_string(),
        }))]
    );
    assert!(matches!(h.vm().dialog, Some(DialogVm::Confirm { .. })));
    h.keys("escape");
    assert!(h.vm().dialog.is_none());
    // Escape in a field closes Settings.
    let field = h.input("settings:token_name");
    h.click(field.center());
    h.keys("escape");
    assert!(h.vm().overlay.is_none());
}

#[gpui::test]
fn debug_builds_set_the_server_and_issuer(cx: &mut TestAppContext) {
    let mut h = Harness::open(
        cx,
        Open {
            debug: true,
            ..Open::default()
        },
    );
    h.keys("g s");
    assert!(settings(&h).issuer.is_some());
    set_settings_field(&mut h, "server", "http://127.0.0.1:8080");
    set_settings_field(&mut h, "issuer", "http://127.0.0.1:9090");
    h.click_button("settings:apply-server");
    assert!(
        h.events()
            .contains(&debug(Event::Settings(SettingsEvent::SetServer {
                url: "http://127.0.0.1:8080".into(),
                issuer: "http://127.0.0.1:9090".into(),
            })))
    );
    assert_eq!(settings(&h).server_url, "http://127.0.0.1:8080");
}

/// The review's D12: the profile colour is a preset swatch (the current one
/// ringed, the field empty) or a custom `#rrggbb` typed in the field.
#[gpui::test]
fn the_profile_colour_is_a_swatch_or_a_hex(cx: &mut TestAppContext) {
    let vm = support::fixture::load("overlay__settings");
    let Some(OverlayVm::Settings(settings)) = &vm.overlay else {
        panic!("the settings fixture");
    };
    assert!(matches!(
        &settings.account,
        AccountVm::SignedIn { color: Some(c), .. } if c == "blue"
    ));
    let mut f = FixtureView::open(cx, vm);
    let field = f
        .view
        .read_with(&f.cx, |v, _| v.settings_input("profile_color"))
        .expect("the colour field");
    let text = |f: &mut FixtureView| field.read_with(&f.cx, |s, _| s.value().to_string());
    assert_eq!(text(&mut f), "", "a preset isn't typed in the field");
    let save = |f: &mut FixtureView| {
        f.click_button("settings:save-profile");
        f.events()
    };
    let profile = |color: &str| {
        debug(Event::Settings(SettingsEvent::SetProfile {
            name: "Idan".into(),
            color: color.into(),
        }))
    };
    // The current preset is kept.
    assert_eq!(save(&mut f), [profile("blue")]);
    // Another swatch.
    f.click_button("settings:color:teal");
    assert_eq!(save(&mut f), [profile("teal")]);
    // A typed colour wins over the swatch.
    field.update_in(&mut f.cx, |s, window, cx| {
        s.set_value("#123456", window, cx)
    });
    f.settle();
    assert_eq!(save(&mut f), [profile("#123456")]);
    // A swatch clears the field.
    f.click_button("settings:color:pink");
    assert_eq!(text(&mut f), "");
    assert_eq!(save(&mut f), [profile("pink")]);
}

#[gpui::test]
fn a_new_token_is_shown_once_with_copy(cx: &mut TestAppContext) {
    let mut vm = support::fixture::load("overlay__settings");
    let Some(OverlayVm::Settings(settings)) = vm.overlay.as_mut() else {
        panic!("the settings fixture");
    };
    settings.new_token = Some("iwd_0123456789abcdef".into());
    settings.tokens = vec![iwilldo_core::view_model::TokenVm {
        agent: "agent-1".into(),
        name: "Claude Code".into(),
        created: "Created today".into(),
    }];
    let mut f = FixtureView::open(cx, vm);
    f.click_button("settings:copy-token");
    assert_eq!(f.clipboard().as_deref(), Some("iwd_0123456789abcdef"));
    f.click_button("settings:dismiss-token");
    f.click_button("settings:revoke:Claude Code");
    assert_eq!(
        f.events(),
        [
            debug(Event::Settings(SettingsEvent::DismissToken)),
            debug(Event::Settings(SettingsEvent::RevokeToken {
                agent: "agent-1".into()
            })),
        ]
    );
}

/// Answers what the signed-in core asked: one agent token, revoked by a
/// DELETE; the rest is offline. Returns the revocations.
fn serve_agents(h: &mut Harness) -> Vec<String> {
    use iwilldo_core::testing::{fixture_id, json_response, status_response, transport_error};
    let mut revoked = Vec::new();
    for _ in 0..20 {
        let requests = h.core.core.borrow().pending_http();
        let Some(request) = requests.into_iter().next() else {
            break;
        };
        let answer = if !request.url.contains("/api/v1/agents") {
            transport_error()
        } else if request.method == "DELETE" {
            revoked.push(request.url);
            status_response(204)
        } else {
            json_response(
                200,
                &vec![iwilldo_sync::api::Agent {
                    id: fixture_id(0xa9e7),
                    name: "Claude Code".into(),
                    created_at: seed_now(),
                }],
            )
        };
        h.core.core.borrow_mut().answer_http(answer);
        h.settle();
    }
    revoked
}

#[gpui::test]
fn revoking_a_token_asks_first(cx: &mut TestAppContext) {
    let mut h = Harness::shared(cx);
    h.keys("g s");
    h.click_button("settings:sign-in");
    let session = iwilldo_core::testing::session(seed_now() + 3_600_000);
    h.core
        .core
        .borrow_mut()
        .answer_sign_in(AuthResult::Session { session });
    h.settle();
    serve_agents(&mut h);
    // The tokens load when Settings opens.
    h.keys("escape");
    h.keys("g s");
    serve_agents(&mut h);
    assert_eq!(settings(&h).tokens.len(), 1);
    h.click_button("settings:revoke:Claude Code");
    let Some(DialogVm::Confirm { title, .. }) = h.vm().dialog else {
        panic!("a confirmation");
    };
    assert!(title.contains("Claude Code"), "{title}");
    h.click_button("dialog:cancel");
    assert_eq!(h.vm().dialog, None);
    assert_eq!(serve_agents(&mut h), Vec::<String>::new());
    assert_eq!(settings(&h).tokens.len(), 1);
    h.click_button("settings:revoke:Claude Code");
    h.click_button("dialog:ok");
    assert_eq!(serve_agents(&mut h).len(), 1);
    assert!(settings(&h).tokens.is_empty());
    assert!(matches!(h.vm().overlay, Some(OverlayVm::Settings(_))));
}

#[gpui::test]
fn the_status_bar_shows_sync_and_the_offline_queue(cx: &mut TestAppContext) {
    let mut h = Harness::local(cx);
    assert!(!h.vm().sync.label.is_empty());
    // An edit while signed out waits in the queue.
    h.click_row(Pane::Plan, "Call the plumber");
    h.keys("space");
    assert!(h.vm().sync.pending > 0, "{:?}", h.vm().sync);
    assert_eq!(
        h.view_vm().sync,
        h.vm().sync,
        "the view shows the core's status"
    );
}

fn settings_vm(h: &Harness) -> iwilldo_core::view_model::SettingsVm {
    let Some(OverlayVm::Settings(settings)) = h.vm().overlay else {
        panic!("Settings is open");
    };
    settings
}

/// The arrangement of a split and plan mode, by its label.
fn arrangement(h: &Harness, label: &str) -> iwilldo_core::view_model::ArrangementVm {
    let settings = settings_vm(h);
    let mut found = settings.arrangements.into_iter();
    found.find(|a| a.label == label).expect(label)
}

/// Settings' Layout section (docs/layout.md §Arrangements): both directions
/// and the share of every split and mode, whatever is on screen.
#[gpui::test]
fn settings_edits_every_arrangement(cx: &mut TestAppContext) {
    use iwilldo_core::event::Flow;
    let mut h = Harness::plan(cx, PlanMode::Week);
    h.keys("g s");
    let week = "Side by side · Week";
    assert!(arrangement(&h, week).current);
    h.click_button("settings:sources:side_by_side:week:down");
    h.click_button("settings:plan:side_by_side:week:across");
    h.click_button("settings:share:side_by_side:week:more");
    let a = arrangement(&h, week);
    assert_eq!(
        (a.sources, a.plan, a.plan_share),
        (Flow::Down, Some(Flow::Across), 45)
    );
    // Only that one, and it is what the panes show at once.
    let other = arrangement(&h, "Stacked · Week");
    assert_eq!(other.sources, Flow::Across);
    let layout = h.vm().layout;
    assert_eq!(
        (layout.sources_flow, layout.plan_flow, layout.plan_share),
        (Flow::Down, Flow::Across, 45)
    );
    // A month is a calendar: nothing to turn.
    assert!(!h.has_button("settings:plan:stacked:month:down"));
    // Typed: Enter takes it, within the limits; words change nothing.
    for (typed, share) in [("62", 62), ("99", 85), ("wide", 85)] {
        let input = h.input("settings:share:stacked:month");
        h.double_click(input.center());
        h.keys("ctrl-a");
        h.type_text(typed);
        h.keys("enter");
        assert_eq!(arrangement(&h, "Stacked · Month").plan_share, share);
        let shown = h.view.read_with(&h.cx, |v, cx| {
            let input = v.settings_input("share:stacked:month").unwrap();
            input.read(cx).value().to_string()
        });
        assert_eq!(shown, share.to_string());
    }
    h.click_button("settings:reset-layout");
    let a = arrangement(&h, week);
    assert_eq!(
        (a.sources, a.plan, a.plan_share),
        (Flow::Across, Some(Flow::Down), 40)
    );
    assert_eq!(arrangement(&h, "Stacked · Month").plan_share, 60);
}

/// Every theme draws with its own colours as soon as it is picked, and
/// following the system goes between the last dark and light ones.
#[gpui::test]
fn settings_picks_a_theme_by_its_swatch(cx: &mut TestAppContext) {
    use iwilldo_core::palette;
    let mut h = Harness::local(cx);
    h.keys("g s");
    let hex = |raw: &str| iwilldo_desktop::theme::parse_hex(raw).unwrap();
    for name in palette::NAMES {
        let own = palette::palette(name);
        let id = palette::label(name).to_lowercase().replace(' ', "_");
        h.click_button(&format!("settings:palette:{id}"));
        assert_eq!(h.vm().theme.name, name);
        let painted = h.cx.update(|_, cx| {
            let theme = gpui_component::Theme::global(cx);
            (theme.mode.is_dark(), theme.background, theme.primary)
        });
        assert_eq!(
            painted,
            (palette::is_dark(name), hex(&own.window), hex(&own.accent)),
            "{id}"
        );
    }
    // The last ones picked: Catppuccin Mocha and GitHub Light.
    h.click_button("settings:theme:system");
    for (dark, label) in [(true, "Catppuccin Mocha"), (false, "GitHub Light")] {
        h.core
            .core
            .borrow_mut()
            .send(Event::App(iwilldo_core::event::AppEvent::SystemTheme {
                dark,
            }));
        h.settle();
        assert_eq!(palette::label(h.vm().theme.name), label);
    }
}
