//! Multi-device scenarios (PLAN §9 M2 gate, the B4 brief): devices running
//! the real core on the desktop runtime sync with the real server through
//! dev-oidc sign-ins. Every scenario ends converged: each device's replica
//! equals the server's, with nothing left to send, and each core shows the
//! server's tasks.

use iwilldo_core::{CommandId, event::Source};
use iwilldo_testkit::TestEnv;

/// Access tokens shorter-lived than the core's refresh margin: every round
/// refreshes first, through the runtime's HTTP and the issuer's rotating
/// refresh tokens, one refresh at a time, and the refreshed session is
/// stored.
#[test]
fn short_lived_tokens_are_refreshed_and_sync_goes_on() {
    let env = TestEnv::start();
    env.oidc.issuer.set_access_token_ttl(30);
    let laptop = env.device("alice", "laptop");
    let desktop = env.device("alice", "desktop");
    for i in 0..3 {
        let before = laptop.session().expect("signed in");
        laptop.capture(&format!("task {i}"));
        env.converge(&[&laptop, &desktop]);
        let after = laptop.session().expect("still signed in");
        assert_ne!(after.access_token, before.access_token, "refreshed");
        assert_ne!(after.refresh_token, before.refresh_token, "rotated");
        assert!(after.expires_at >= before.expires_at);
    }
    assert_eq!(env.oidc.issuer.refresh_reuse_detected(), 0);
    assert!(desktop.all_titles().contains("task 2"));
}

/// The M2 gate: two clients and the server converge. Two users share a
/// space (an invite by username), each also on a second device; every one
/// of them edits.
#[test]
fn two_clients_and_the_server_converge() {
    let env = TestEnv::start();
    let alice = env.device("alice", "laptop");
    let bob = env.device("bob", "phone");
    // Alice shares her space with Bob.
    alice.invite("bob");
    bob.sync();
    let shared = alice.space_id();
    bob.wait_until("a member of Alice's space", |vm| {
        vm.space
            .as_ref()
            .is_some_and(|s| s.others.iter().any(|o| o.id == shared))
    });
    bob.switch_space(&shared);
    assert_eq!(bob.space_id(), shared, "the shared space");

    alice.capture("Buy milk");
    alice.capture("Call the plumber @today !r");
    bob.capture("Fix the bike");
    env.converge(&[&alice, &bob]);
    assert!(alice.all_titles().contains("Fix the bike"));
    assert!(bob.all_titles().contains("Buy milk"));

    // Edits on both sides, including two on the same task.
    alice.toggle_done("Buy milk");
    bob.rename("Call the plumber", "Call the plumber about the sink");
    bob.schedule_today("Fix the bike");
    alice.trash("Fix the bike");
    env.converge(&[&alice, &bob]);
    assert!(bob.is_done("Buy milk"));
    assert!(
        alice
            .all_titles()
            .contains("Call the plumber about the sink")
    );
    assert!(
        !bob.all_titles().contains("Fix the bike"),
        "trashed everywhere"
    );

    // A second device of Alice's pulls everything.
    let tablet = env.device("alice", "tablet");
    tablet.switch_space(&shared);
    env.converge(&[&alice, &bob, &tablet]);
    assert!(tablet.is_done("Buy milk"));
}

#[test]
fn offline_edits_on_both_then_sync() {
    let env = TestEnv::start();
    let laptop = env.device("alice", "laptop");
    let desktop = env.device("alice", "desktop");
    laptop.capture("Walk the dog");
    env.converge(&[&laptop, &desktop]);

    laptop.set_online(false);
    desktop.set_online(false);
    for i in 0..5 {
        laptop.capture(&format!("laptop offline {i}"));
        desktop.capture(&format!("desktop offline {i}"));
    }
    laptop.rename("Walk the dog", "Walk the dog twice");
    desktop.toggle_done("Walk the dog");
    laptop.sync();
    assert!(
        laptop.snapshot().outbox_len > 0,
        "offline edits wait in the outbox"
    );
    // An app restart while offline loses nothing.
    let laptop = laptop.restart();
    assert!(laptop.all_titles().contains("laptop offline 4"));

    laptop.set_online(true);
    desktop.set_online(true);
    env.converge(&[&laptop, &desktop]);
    for d in [&laptop, &desktop] {
        let titles = d.all_titles();
        for i in 0..5 {
            assert!(titles.contains(&format!("laptop offline {i}")));
            assert!(titles.contains(&format!("desktop offline {i}")));
        }
        assert!(
            d.is_done("Walk the dog twice"),
            "both edits of one task kept"
        );
    }
}

#[test]
fn a_server_restored_from_backup_gets_everything_back() {
    let mut env = TestEnv::start();
    let laptop = env.device("alice", "laptop");
    let desktop = env.device("alice", "desktop");
    laptop.capture("Before the backup");
    env.converge(&[&laptop, &desktop]);
    let snapshot = env.snapshot_server();
    let before = env.server_id();

    // Work after the backup, synced, then the server dies and is restored.
    laptop.capture("After the backup");
    desktop.capture("Also after");
    env.converge(&[&laptop, &desktop]);
    env.restore_server(&snapshot);
    assert_ne!(env.server_id(), before, "a restored copy rotates its id");

    // The devices re-send what the backup lacks.
    env.converge(&[&laptop, &desktop]);
    for d in [&laptop, &desktop] {
        let titles = d.all_titles();
        assert!(titles.contains("Before the backup"));
        assert!(titles.contains("After the backup"));
        assert!(titles.contains("Also after"));
    }
}

#[test]
fn a_dataset_reset_discards_and_repulls_without_resending() {
    let mut env = TestEnv::start();
    let laptop = env.device("alice", "laptop");
    let desktop = env.device("alice", "desktop");
    laptop.capture("Synced before the reset");
    env.converge(&[&laptop, &desktop]);

    // An edit that never reached the server, then the dataset is replaced.
    laptop.set_online(false);
    laptop.capture("Unsynced on the laptop");
    let old = env.dataset_id();
    let new = env.reset_dataset();
    assert_ne!(old, new);
    laptop.set_online(true);

    env.converge(&[&laptop, &desktop]);
    for d in [&laptop, &desktop] {
        let titles = d.all_titles();
        assert!(!titles.contains("Synced before the reset"), "{titles:?}");
        assert!(
            !titles.contains("Unsynced on the laptop"),
            "not re-sent: {titles:?}"
        );
    }
    // The unsynced edit was exported to a file, not lost.
    let exports = laptop.exports();
    assert_eq!(exports.len(), 1, "{exports:?}");
    let text = std::fs::read_to_string(&exports[0]).unwrap();
    assert!(text.contains("Unsynced on the laptop"), "{text}");
    assert!(desktop.exports().is_empty());
}

#[test]
fn two_processes_on_one_replica() {
    let env = TestEnv::start();
    let gui = env.device("alice", "desktop");
    let tui = gui.second_process("desktop tui");
    let phone = env.device("alice", "phone");

    // A capture in one process shows in the other without a sync.
    tui.capture("From the TUI");
    gui.wait_until("showing the TUI's task", |vm| {
        vm.sources
            .lists
            .iter()
            .flat_map(|l| &l.rows)
            .any(|r| r.title == "From the TUI")
    });
    gui.capture("From the GUI");
    tui.select(Source::Inbox);
    tui.wait_until("showing the GUI's task", |vm| {
        vm.sources
            .lists
            .iter()
            .flat_map(|l| &l.rows)
            .any(|r| r.title == "From the GUI")
    });
    // Both sync (one at a time, through sync.lock); the phone gets both.
    gui.sync();
    tui.sync();
    tui.command_on("From the GUI", CommandId::ToggleDone);
    env.converge(&[&gui, &tui, &phone]);
    assert!(phone.is_done("From the GUI"));
    assert!(phone.all_titles().contains("From the TUI"));
}
