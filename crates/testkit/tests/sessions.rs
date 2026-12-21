//! The session every process of a desktop profile shares, and the event
//! stream across token expiry (review M2 #1 and #2), against the real
//! server and dev-oidc's rotating refresh tokens.

use std::time::{Duration, Instant};

use iwilldo_core::view_model::SyncState;
use iwilldo_testkit::{Device, TestEnv};

/// Two processes of one profile (the GUI and the TUI) refresh the session
/// they share, each from its own memory, with access tokens shorter-lived
/// than the refresh margin (so every request refreshes) and refresh tokens
/// rotated on every refresh. Neither ever presents a token the other
/// rotated, and neither is signed out (the reviewer's scenario: one used to
/// be, and the stored session was deleted).
#[test]
fn two_processes_refreshing_one_session_stay_signed_in() {
    let env = TestEnv::start();
    env.oidc.issuer.set_access_token_ttl(30);
    let gui = env.device("alice", "desktop");
    let tui = gui.second_process("desktop tui");
    for i in 0..3 {
        gui.capture(&format!("gui {i}"));
        gui.sync();
        tui.capture(&format!("tui {i}"));
        tui.sync();
    }
    assert_eq!(
        env.oidc.issuer.refresh_reuse_detected(),
        0,
        "a rotated refresh token was presented"
    );
    for process in [&gui, &tui] {
        // Signed in and synced (a hint from the other process's round may
        // have started one here meanwhile).
        process.wait_until("synced and signed in", |vm| {
            vm.sync.state == SyncState::Idle
        });
    }
    let stored = gui.session().expect("the shared session is kept");
    assert_eq!(env.oidc.issuer.active_refresh_tokens(), 1, "one live grant");
    gui.sync();
    tui.sync();
    assert_eq!(env.oidc.issuer.refresh_reuse_detected(), 0);
    assert_ne!(gui.session().unwrap().refresh_token, stored.refresh_token);
    env.converge(&[&gui]);
    assert!(gui.all_titles().contains("tui 2"));
    assert!(tui.all_titles().contains("gui 2"));
}

/// `iwilldo add` from a hotkey loads a session whose access token has long
/// expired: it captures into the shared replica and exits without
/// refreshing (it could rotate the refresh token and exit before storing
/// the new one) or syncing; the running app syncs the capture.
#[test]
fn a_capture_process_never_touches_the_shared_session() {
    let env = TestEnv::start();
    env.oidc.issuer.set_access_token_ttl(1);
    let gui = env.device("alice", "desktop");
    std::thread::sleep(Duration::from_millis(1500));
    let before = gui.session().expect("signed in");
    let grants = env.oidc.issuer.active_refresh_tokens();
    gui.capture_process("From the hotkey");
    assert_eq!(
        gui.session(),
        Some(before),
        "the stored session is untouched"
    );
    assert_eq!(env.oidc.issuer.active_refresh_tokens(), grants);
    assert_eq!(env.oidc.issuer.refresh_reuse_detected(), 0);
    // The running app sees it (the shared replica's feed) and syncs it.
    gui.wait_until("showing the capture", |vm| {
        vm.sources
            .lists
            .iter()
            .any(|l| l.rows.iter().any(|r| r.title == "From the hotkey"))
    });
    env.converge(&[&gui]);
    assert_eq!(env.oidc.issuer.refresh_reuse_detected(), 0);
}

/// Waits up to `secs` for `title` to show on `device` without it syncing
/// by itself: only the event stream can bring it.
fn seen_live(device: &Device, title: &str, secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        device.settle();
        if device.all_titles().contains(title) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// The server ends an event stream when its access token expires. The
/// runtime reports the refused reconnection, the core refreshes and listens
/// again, so edits keep arriving live many token lifetimes later (the
/// reviewer's scenario, with no JWT leeway so it takes seconds).
#[test]
fn live_updates_go_on_after_the_access_token_expires() {
    let env = TestEnv::start_with(|c| c.oidc.leeway = Duration::ZERO);
    env.oidc.issuer.set_access_token_ttl(3);
    let a = env.device("alice", "a");
    let b = env.device("alice", "b");
    b.capture("first");
    b.sync();
    assert!(seen_live(&a, "first", 10), "control: a hint reaches a");
    for round in 0..2 {
        // Several token lifetimes pass with nothing happening on a.
        std::thread::sleep(Duration::from_secs(7));
        let title = format!("later {round}");
        b.capture(&title);
        b.sync();
        assert!(
            seen_live(&a, &title, 15),
            "round {round}: live updates stopped after the token expired: {:?}",
            a.view().sync
        );
    }
    assert_eq!(env.oidc.issuer.refresh_reuse_detected(), 0);
}
