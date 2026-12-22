//! Flapping networks (M4 H1): after a failed round the event stream's next
//! hint (the stream reconnected, so the server is reachable) syncs at once
//! instead of waiting out the backoff, but only once per backoff period, so
//! a link that keeps failing can't turn hints into a request loop.

use iwilldo_core::data::{self, testing::*};
use iwilldo_core::event::{AppEvent, Event};
use iwilldo_core::view_model::SyncState;
use iwilldo_domain::SpaceId;

const SYNC_URL: &str = "https://iwilldo.svc.idanreed.com/api/v1/sync";

fn personal() -> SpaceId {
    fixture_id(0x5_0001)
}

fn setup() -> (Shell, FakeServer) {
    let mut server = FakeServer::new(noon(test_today()));
    server.add_space(personal(), "Personal", &[me_id()]);
    let mut shell = Shell::new()
        .with_local_space("Personal")
        .signed_in()
        .start();
    shell.serve(&mut server);
    (shell, server)
}

fn sync_posts(shell: &Shell) -> usize {
    shell.http_log.iter().filter(|r| r.url == SYNC_URL).count()
}

/// The heads the server sends when a stream (re)connects: nothing new.
fn reconnect_hint(shell: &mut Shell, server: &FakeServer) {
    let seq = server.spaces[&personal()].log.len() as u64;
    shell.send(Event::App(AppEvent::ServerHint {
        space: personal().to_string(),
        seq,
    }));
}

#[test]
fn the_first_hint_after_going_offline_syncs_without_waiting_for_the_backoff() {
    let (mut shell, mut server) = setup();
    shell.create_task("Written offline");
    shell.fire_timers_of(2_000);
    shell.resolve_http(|_| transport_error());
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Offline);
    assert!(
        shell.timer_millis().contains(&30_000),
        "the backoff is armed"
    );
    let posts = sync_posts(&shell);

    // The stream is back: its heads carry nothing new, but they say the
    // server answers again.
    reconnect_hint(&mut shell, &server);
    assert_eq!(sync_posts(&shell), posts + 1, "synced at once");
    shell.serve(&mut server);
    let sync = data::sync_vm(&shell.model);
    assert_eq!(sync.state, SyncState::Idle);
    assert_eq!(sync.pending, 0);

    // Online and synced: heads that aren't news sync nothing.
    reconnect_hint(&mut shell, &server);
    assert_eq!(sync_posts(&shell), posts + 1);
}

#[test]
fn hints_start_at_most_one_early_round_per_backoff_period() {
    let (mut shell, server) = setup();
    shell.create_task("Written on a bad link");
    shell.fire_timers_of(2_000);
    shell.resolve_http(|_| transport_error());
    let posts = sync_posts(&shell);

    // The stream keeps reconnecting (each connection delivers the heads,
    // then dies), and every sync request fails.
    reconnect_hint(&mut shell, &server);
    assert_eq!(sync_posts(&shell), posts + 1);
    shell.resolve_http(|_| transport_error());
    for _ in 0..10 {
        reconnect_hint(&mut shell, &server);
        shell.resolve_http(|_| transport_error());
    }
    assert_eq!(
        sync_posts(&shell),
        posts + 1,
        "no more until the backoff fires"
    );

    // The backoff (doubled: 60 s) fires: one round, and the next hint may
    // try once more.
    assert!(
        shell.timer_millis().contains(&60_000),
        "{:?}",
        shell.timer_millis()
    );
    shell.fire_timers_of(60_000);
    assert_eq!(sync_posts(&shell), posts + 2);
    shell.resolve_http(|_| transport_error());
    reconnect_hint(&mut shell, &server);
    assert_eq!(sync_posts(&shell), posts + 3);
    shell.resolve_http(|_| transport_error());
    reconnect_hint(&mut shell, &server);
    assert_eq!(sync_posts(&shell), posts + 3);
}

#[test]
fn a_rejected_batch_is_not_retried_by_hints() {
    let (mut shell, server) = setup();
    shell.create_task("Refused by the server");
    shell.fire_timers_of(2_000);
    shell.resolve_http(|_| status_response(400));
    assert_eq!(data::sync_vm(&shell.model).state, SyncState::Error);
    let posts = sync_posts(&shell);
    // Re-sending the same batch would fail the same way: only news (or the
    // next edit, foreground, SyncNow) syncs.
    reconnect_hint(&mut shell, &server);
    assert_eq!(sync_posts(&shell), posts);
}
