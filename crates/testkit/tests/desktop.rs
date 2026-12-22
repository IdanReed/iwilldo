//! Two desktop processes on one replica (PLAN §1 "Desktop replica", M4):
//! the GUI and the TUI both open, with real timers and the replica
//! watcher, plus `iwilldo add` from a hotkey, against the real server.
//! Edits from each show in the other within a second; the session's
//! refresh is shared (no rotated token is ever presented, nobody is signed
//! out); one sync request at a time; everything converges.

use std::time::{Duration, Instant};

use iwilldo_core::{CommandId, ViewModel, view_model::SyncState};
use iwilldo_runtime::{Options, Timers};
use iwilldo_testkit::{Device, TestEnv};

const BOUND: Duration = Duration::from_secs(1);

/// How long until `device`'s view satisfies `done` (polling every 5 ms),
/// up to `limit`.
fn seen_within(
    device: &Device,
    limit: Duration,
    done: impl Fn(&ViewModel) -> bool,
) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() <= limit {
        if done(&device.view()) {
            return Some(start.elapsed());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

fn shows(title: &str) -> impl Fn(&ViewModel) -> bool + '_ {
    move |vm: &ViewModel| {
        vm.sources
            .lists
            .iter()
            .chain(vm.plan.days.iter().map(|d| &d.list))
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .any(|r| r.title == title)
    }
}

fn done(title: &str) -> impl Fn(&ViewModel) -> bool + '_ {
    move |vm: &ViewModel| {
        vm.sources
            .lists
            .iter()
            .chain(vm.plan.days.iter().map(|d| &d.list))
            .flat_map(|l| l.rows.iter().chain(&l.done))
            .any(|r| r.title == title && r.done)
    }
}

fn real_timers(o: &mut Options) {
    o.timers = Timers::Real;
}

#[test]
fn the_gui_the_tui_and_iwilldo_add_share_one_replica() {
    let env = TestEnv::start();
    // Access tokens shorter than the refresh margin: every request of
    // either process refreshes first, through the shared session.
    env.oidc.issuer.set_access_token_ttl(30);
    let gui = env.device_with("alice", "desktop", real_timers);
    let tui = gui.second_process("desktop tui");
    let phone = env.device("alice", "phone");
    let mut worst = Duration::ZERO;
    let mut note = |what: &str, took: Option<Duration>| {
        let took = took.unwrap_or_else(|| panic!("{what}: not seen within {BOUND:?}"));
        eprintln!("{what}: {took:?}");
        worst = worst.max(took);
    };

    for round in 0..3 {
        let title = format!("gui {round}");
        gui.capture(&title);
        note(
            &format!("GUI capture → TUI ({round})"),
            seen_within(&tui, BOUND, shows(&title)),
        );

        let title = format!("tui {round}");
        tui.capture(&title);
        note(
            &format!("TUI capture → GUI ({round})"),
            seen_within(&gui, BOUND, shows(&title)),
        );

        let title = format!("hotkey {round}");
        gui.capture_process(&format!("{title} @today"));
        note(
            &format!("iwilldo add → GUI ({round})"),
            seen_within(&gui, BOUND, shows(&title)),
        );
        note(
            &format!("iwilldo add → TUI ({round})"),
            seen_within(&tui, BOUND, shows(&title)),
        );

        let title = format!("gui {round}");
        tui.command_on(&title, CommandId::ToggleDone);
        note(
            &format!("TUI toggle → GUI ({round})"),
            seen_within(&gui, BOUND, done(&title)),
        );

        let title = format!("tui {round}");
        gui.rename(&title, &format!("{title} renamed"));
        let renamed = format!("{title} renamed");
        note(
            &format!("GUI rename → TUI ({round})"),
            seen_within(&tui, BOUND, shows(&renamed)),
        );

        // Both sync now and then (their 2 s debounces, the hints of each
        // other's pushes): the phone sees everything.
        tui.sync();
        gui.sync();
    }
    eprintln!("worst: {worst:?}");

    // Let the debounced rounds run, then converge with the phone.
    std::thread::sleep(Duration::from_secs(3));
    env.converge(&[&gui, &phone]);
    for i in 0..3 {
        assert!(phone.is_done(&format!("gui {i}")));
        assert!(phone.all_titles().contains(&format!("tui {i} renamed")));
        assert!(phone.all_titles().contains(&format!("hotkey {i}")));
    }
    for process in [&gui, &tui] {
        let vm = process.view();
        assert_ne!(vm.sync.state, SyncState::SignedOut, "{}", process.name);
        assert_eq!(vm.sync.pending, 0, "{}", process.name);
    }
    assert_eq!(
        env.oidc.issuer.refresh_reuse_detected(),
        0,
        "a rotated refresh token was presented"
    );
    assert_eq!(
        env.oidc.issuer.active_refresh_tokens(),
        2,
        "the desktop's and the phone's"
    );
    let stats = gui.network().stats();
    eprintln!(
        "desktop network: {} sync requests, at most {} at once, requests {:?}",
        stats.syncs(),
        stats.max_syncs_in_flight(),
        stats.requests()
    );
    assert!(stats.syncs() >= 6);
    assert_eq!(stats.max_syncs_in_flight(), 1, "one sync at a time");
}
