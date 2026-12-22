//! Offline/online flapping (PLAN §6 T3, §9 M4): devices edit while their
//! network goes off and on, refuses connections, delays requests and cuts
//! responses after the server handled them. Nothing is lost or duplicated,
//! the pending count settles to 0, and nobody hammers the server.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use iwilldo_core::view_model::SyncState;
use iwilldo_domain::SpaceId;
use iwilldo_runtime::Timers;
use iwilldo_testkit::{
    Device, TestEnv,
    proxy::{Faults, Proxy},
};

/// The server's tasks of `space` by title: how many tasks have it, and
/// whether they are done / trashed (of the first).
fn server_tasks(env: &TestEnv, space: SpaceId) -> BTreeMap<String, (usize, bool, bool)> {
    let mut out: BTreeMap<String, (usize, bool, bool)> = BTreeMap::new();
    for task in env.server_replica(space).materialize().tasks.into_values() {
        let entry = out.entry(task.title.clone()).or_insert((
            0,
            task.state == iwilldo_domain::TaskState::Done,
            task.trashed_at.is_some(),
        ));
        entry.0 += 1;
    }
    out
}

/// One of four network conditions, by `step`.
fn weather(net: &Proxy, step: usize) -> &'static str {
    match step % 4 {
        0 => {
            net.set_faults(Faults::none());
            net.set_online(false);
            "offline"
        }
        1 => {
            net.set_online(true);
            net.set_faults(Faults {
                refuse: 0.3,
                delay: Duration::from_millis(40),
                cut_response: 0.5,
            });
            "flaky"
        }
        2 => {
            net.set_online(true);
            net.set_faults(Faults::none());
            "online"
        }
        _ => {
            net.set_online(true);
            net.set_faults(Faults {
                refuse: 0.0,
                delay: Duration::ZERO,
                cut_response: 1.0,
            });
            "every response cut"
        }
    }
}

/// Two devices of one user edit through 16 rounds of changing weather,
/// each round syncing and firing whatever timers the core armed (debounce,
/// retry backoff, periodic sync). Then the weather clears: they converge,
/// every task exists once on the server with its last state, both show 0
/// pending, and the number of sync requests stayed in proportion to the
/// rounds.
#[test]
fn edits_through_a_flapping_network_arrive_once() {
    const ROUNDS: usize = 16;
    let env = TestEnv::start();
    let laptop = env.device("alice", "laptop");
    let phone = env.device("alice", "phone");
    let space: SpaceId = laptop.space_id().parse().unwrap();
    // title → (done, trashed)
    let mut expected: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    let mut cuts = 0;
    for round in 0..ROUNDS {
        for (i, device) in [&laptop, &phone].into_iter().enumerate() {
            let w = weather(device.network(), round + i);
            let me = &device.name;
            let title = format!("{me} {round}");
            device.capture(&title);
            expected.insert(title.clone(), (false, false));
            // Edits of its own earlier tasks (they show on this device
            // whatever the network did), unless trashed meanwhile.
            let live = |expected: &BTreeMap<String, (bool, bool)>, title: &str| {
                expected.get(title).is_some_and(|(_, trashed)| !trashed)
            };
            if round >= 1 && round % 3 == 1 {
                let earlier = format!("{me} {}", round - 1);
                if live(&expected, &earlier) {
                    device.toggle_done(&earlier);
                    expected.get_mut(&earlier).unwrap().0 = true;
                }
            }
            if round >= 2 && round % 4 == 2 {
                let earlier = format!("{me} {}", round - 2);
                if live(&expected, &earlier) {
                    let renamed = format!("{earlier} renamed");
                    device.rename(&earlier, &renamed);
                    let state = expected.remove(&earlier).unwrap();
                    expected.insert(renamed, state);
                }
            }
            if round % 5 == 3 {
                device.schedule_today(&title);
            }
            if round % 7 == 5 {
                device.trash(&title);
                expected.get_mut(&title).unwrap().1 = true;
            }
            device.sync();
            device.fire_timers();
            let vm = device.view();
            eprintln!(
                "round {round} {me}: {w}: {:?} {:?}, pending {}",
                vm.sync.state, vm.sync.label, vm.sync.pending
            );
        }
    }
    for device in [&laptop, &phone] {
        cuts += device.network().stats().cut();
        device.network().set_faults(Faults::none());
        device.network().set_online(true);
    }
    assert!(
        cuts > 0,
        "some responses were cut after the server handled them"
    );
    env.converge(&[&laptop, &phone]);

    let on_server = server_tasks(&env, space);
    let inbox_and_more: Vec<_> = on_server
        .iter()
        .filter(|(title, _)| !expected.contains_key(*title))
        .collect();
    assert!(
        inbox_and_more.is_empty(),
        "unexpected tasks: {inbox_and_more:?}"
    );
    for (title, (done, trashed)) in &expected {
        let Some((count, on_done, on_trashed)) = on_server.get(title) else {
            panic!("{title:?} was lost");
        };
        assert_eq!(*count, 1, "{title:?} exists {count} times");
        assert_eq!((on_done, on_trashed), (done, trashed), "{title:?}");
    }
    for device in [&laptop, &phone] {
        let vm = device.view();
        assert_eq!(vm.sync.pending, 0);
        assert_eq!(vm.sync.state, SyncState::Idle);
        let stats = device.network().stats();
        eprintln!(
            "{}: {} connections ({} refused), {} responses cut, requests {:?}",
            device.name,
            stats.connections(),
            stats.refused(),
            stats.cut(),
            stats.requests()
        );
        // Each round asks for one sync and fires its timers (at most two
        // more rounds), the other device's pushes send hints (a round each
        // at most), and convergence syncs a few times (about 3 per round in
        // practice): 8 per round is well above that; a retry storm is hundreds.
        assert!(
            stats.syncs() <= 8 * ROUNDS,
            "{}: {} sync requests in {ROUNDS} rounds",
            device.name,
            stats.syncs()
        );
    }
}

fn real_timers(o: &mut iwilldo_runtime::Options) {
    o.timers = Timers::Real;
}

/// Waits (real time) until `done` holds for the device's view, up to
/// `limit`; returns how long it took.
fn within(
    device: &Device,
    limit: Duration,
    done: impl Fn(&iwilldo_core::ViewModel) -> bool,
) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done(&device.view()) {
            return Some(start.elapsed());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// With real timers: a device that keeps editing while offline tries the
/// server a handful of times, not in a loop (the 2 s debounce, the 30 s
/// backoff, the event stream's 1 s → 60 s reconnection); and once the
/// network is back, its edits go out without waiting for the backoff: the
/// event stream reconnects, and the first hint after a failed round
/// starts one at once.
#[test]
fn an_offline_device_backs_off_and_catches_up_when_the_network_returns() {
    let env = TestEnv::start();
    let laptop = env.device_with("alice", "laptop", real_timers);
    let other = env.device("alice", "other");
    let net = laptop.network();
    let before = net.stats().connections();
    net.set_online(false);
    // Ten seconds offline, editing every half second for the first six.
    let start = Instant::now();
    let mut n = 0;
    while start.elapsed() < Duration::from_secs(6) {
        laptop.capture(&format!("offline {n}"));
        n += 1;
        std::thread::sleep(Duration::from_millis(500));
    }
    std::thread::sleep(Duration::from_secs(4));
    let attempts = net.stats().connections() - before;
    let vm = laptop.view();
    eprintln!(
        "{n} edits, 10 s offline: {attempts} connection attempts, sync {:?}",
        vm.sync
    );
    assert_eq!(vm.sync.state, SyncState::Offline, "{:?}", vm.sync);
    assert_eq!(vm.sync.pending, n, "{:?}", vm.sync);
    // The stream's reconnections (1 + 2 + 4 s …: about 4) and one or two
    // sync attempts (the debounce after the last edit, maybe one before).
    assert!(
        attempts <= 8,
        "{attempts} connection attempts in 10 s offline"
    );

    net.set_online(true);
    let took = within(&laptop, Duration::from_secs(20), |vm| {
        vm.sync.pending == 0 && vm.sync.state == SyncState::Idle
    });
    eprintln!("back online: pending 0 after {took:?}");
    let took = took.unwrap_or_else(|| {
        panic!(
            "still {:?} 20 s after the network came back (the retry backoff is 30 s)",
            laptop.view().sync
        )
    });
    // The stream had backed off to 8 s at most; then one round.
    assert!(took <= Duration::from_secs(12), "{took:?}");
    env.converge(&[&laptop, &other]);
    assert!(other.all_titles().contains(&format!("offline {}", n - 1)));
}
