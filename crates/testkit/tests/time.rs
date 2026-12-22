//! Midnight and DST across devices and the real server (M4 H1): every
//! device's clock and the server's run on one manual world clock in a real
//! zone (chrono-tz), the server's `IWILLDO_TZ` is that zone, and timers
//! fire when the world clock reaches them. Today moves at local midnight,
//! the new day's recurring instances exist once (each device and the server
//! generate them; they converge to one entity per date), the overdue group
//! and the widget follow, and a device that slept over midnight catches up.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::{Offset, TimeZone};
use chrono_tz::Tz;
use iwilldo_core::event::{ListRef, Source};
use iwilldo_domain::{Id, LocalDate, SpaceId};
use iwilldo_runtime::{Clock, ManualClock, Options, Timers};
use iwilldo_testkit::{Device, TestEnv, daily, weekly};

/// One clock for the devices and the server.
struct World {
    tz: Tz,
    device: ManualClock,
    server: iwilldo_server::ManualClock,
}

impl World {
    /// At a local wall time in `tz`.
    fn at(tz: Tz, y: i32, m: u32, d: u32, h: u32, min: u32) -> World {
        let ms = World::local(tz, y, m, d, h, min);
        let zone: iwilldo_runtime::time::Zone = Arc::new(move |ms| {
            let utc = chrono::DateTime::from_timestamp_millis(ms).unwrap_or_default();
            i64::from(
                tz.offset_from_utc_datetime(&utc.naive_utc())
                    .fix()
                    .local_minus_utc(),
            ) * 1000
        });
        World {
            tz,
            device: ManualClock::in_zone(ms, zone),
            server: iwilldo_server::ManualClock::new(ms),
        }
    }

    /// The instant of a local wall time (the earlier one if repeated).
    fn local(tz: Tz, y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        tz.with_ymd_and_hms(y, m, d, h, min, 0)
            .earliest()
            .expect("a wall time that exists")
            .timestamp_millis()
    }

    fn set_local(&self, y: i32, m: u32, d: u32, h: u32, min: u32) {
        self.set(World::local(self.tz, y, m, d, h, min));
    }

    fn set(&self, ms: i64) {
        self.device.set(ms);
        self.server.set(ms);
    }

    /// The environment: the server on the world clock, in this zone.
    fn env(&self) -> TestEnv {
        let tz = self.tz;
        TestEnv::start_at(self.server.clock(), move |c| c.tz = tz)
    }

    fn on_world_clock(&self) -> impl Fn(&mut Options) + Send + Sync + 'static {
        let clock = self.device.clone();
        move |o: &mut Options| o.clock = Clock::Manual(clock.clone())
    }

    /// Moves the world clock to a local wall time and lets every device's
    /// timers that fell due fire.
    fn run_to(&self, devices: &[&Device], y: i32, m: u32, d: u32, h: u32, min: u32) {
        self.set_local(y, m, d, h, min);
        for device in devices {
            device.fire_due_timers();
        }
    }
}

fn date(y: i32, m: u32, d: u32) -> LocalDate {
    LocalDate::from_ymd(y, m, d).unwrap()
}

/// The device's Today (the plan's today column).
fn today(device: &Device) -> String {
    device
        .view()
        .plan
        .days
        .iter()
        .find(|d| d.is_today)
        .map(|d| d.date.clone())
        .unwrap_or_default()
}

/// Instance dates per template title, from a space's materialised data
/// (repeats kept: a duplicate shows twice).
fn instances(data: &iwilldo_domain::SpaceData) -> BTreeMap<String, Vec<LocalDate>> {
    let titles: BTreeMap<Id, String> = data
        .templates
        .iter()
        .map(|(id, t)| (*id, t.title.clone()))
        .collect();
    let mut out: BTreeMap<String, Vec<LocalDate>> = BTreeMap::new();
    for task in data.tasks.values() {
        if let Some(link) = task.template
            && task.trashed_at.is_none()
        {
            let title = titles.get(&link.template).cloned().unwrap_or_default();
            out.entry(title).or_default().push(link.date);
        }
    }
    for dates in out.values_mut() {
        dates.sort();
    }
    out
}

fn device_instances(device: &Device) -> BTreeMap<String, Vec<LocalDate>> {
    let space: SpaceId = device.space_id().parse().unwrap();
    let snapshot = device.snapshot();
    instances(&snapshot.spaces[&space].replica.materialize())
}

fn overdue(device: &Device) -> Vec<String> {
    device
        .view()
        .sources
        .lists
        .iter()
        .filter(|l| l.list == ListRef::Overdue)
        .flat_map(|l| l.rows.iter().map(|r| r.title.clone()))
        .collect()
}

/// A Saturday evening to the Monday after spring-forward in Chicago: a
/// laptop on the screen, a phone in the background, the server generating
/// for MCP/REST reads in `IWILLDO_TZ`. Each midnight moves Today on both;
/// the instances of a daily and a Sunday template land on the local dates,
/// one entity each everywhere; the server's day is Chicago's, not UTC's.
#[test]
fn chicago_spring_forward_on_two_devices_and_the_server() {
    let world = World::at(chrono_tz::America::Chicago, 2027, 3, 13, 20, 0);
    let env = world.env();
    let laptop = env.device_with("alice", "laptop", world.on_world_clock());
    let phone = env.device_with("alice", "phone", world.on_world_clock());
    let space: SpaceId = laptop.space_id().parse().unwrap();
    phone.background();
    laptop.capture("Water the plants");
    laptop.make_template("Water the plants", daily(1));
    laptop.capture("Call home");
    laptop.make_template("Call home", weekly(&[6]));
    laptop.capture("Finish the report @today");
    env.converge(&[&laptop, &phone]);
    assert_eq!(today(&laptop), "2027-03-13");
    assert_eq!(
        device_instances(&laptop)["Water the plants"],
        [date(2027, 3, 13)]
    );

    // Sunday, 00:00:30 CST.
    world.run_to(&[&laptop, &phone], 2027, 3, 14, 0, 0);
    world.set(world.device.now_ms() + 30_000);
    for d in [&laptop, &phone] {
        d.fire_due_timers();
        assert_eq!(today(d), "2027-03-14", "{}", d.name);
        assert_eq!(d.view().widget.title, "Today · Sun 14 Mar", "{}", d.name);
    }
    laptop.select(Source::Today);
    // Yesterday's unfinished task and yesterday's instance (the fork's
    // overdue: todo before today).
    let mut late = overdue(&laptop);
    late.sort();
    assert_eq!(late, ["Finish the report", "Water the plants"]);
    laptop.select(Source::Inbox);

    // 23:30 CDT on Sunday is 04:30 UTC on Monday: the server's day is
    // still Sunday, so an MCP/REST read generates nothing for Monday.
    world.run_to(&[&laptop, &phone], 2027, 3, 14, 23, 30);
    let server_day = env.read_space_as("alice", space);
    assert_eq!(
        instances(&server_day)["Water the plants"],
        [date(2027, 3, 13), date(2027, 3, 14)],
        "the server generates in IWILLDO_TZ"
    );
    for d in [&laptop, &phone] {
        assert_eq!(today(d), "2027-03-14", "{} at 23:30 CDT", d.name);
    }

    // Monday, 00:00:30 CDT: everyone (the server through a read) generates
    // Monday's instance; it exists once.
    world.run_to(&[&laptop, &phone], 2027, 3, 15, 0, 0);
    world.set(world.device.now_ms() + 30_000);
    for d in [&laptop, &phone] {
        d.fire_due_timers();
        assert_eq!(today(d), "2027-03-15", "{}", d.name);
        assert_eq!(d.view().widget.title, "Today · Mon 15 Mar", "{}", d.name);
    }
    let _ = env.read_space_as("alice", space);
    env.converge(&[&laptop, &phone]);
    let expected_daily = vec![date(2027, 3, 13), date(2027, 3, 14), date(2027, 3, 15)];
    let on_server = instances(&env.server_replica(space).materialize());
    assert_eq!(on_server["Water the plants"], expected_daily);
    assert_eq!(on_server["Call home"], [date(2027, 3, 14)]);
    for d in [&laptop, &phone] {
        assert_eq!(device_instances(d), on_server, "{}", d.name);
    }
    // The plan's weeks: Monday 15 to Sunday 28, consecutive.
    let dates: Vec<String> = laptop
        .view()
        .plan
        .days
        .iter()
        .map(|d| d.date.clone())
        .collect();
    let expected: Vec<String> = (0..14)
        .map(|i| date(2027, 3, 15).add_days(i).to_string())
        .collect();
    assert_eq!(dates, expected);
}

/// London's fall-back night (a 25-hour Sunday), the server alone awake at
/// midnight: a REST/MCP read generates Monday's instance in `IWILLDO_TZ`;
/// the device, asleep since Saturday, wakes on Monday morning, syncs, and
/// its own generation adds no duplicate; a template edited after the
/// change keeps generating on local dates.
#[test]
fn london_fall_back_with_the_server_generating_alone() {
    let world = World::at(chrono_tz::Europe::London, 2027, 10, 30, 18, 0);
    let env = world.env();
    let laptop = env.device_with("alice", "laptop", world.on_world_clock());
    let space: SpaceId = laptop.space_id().parse().unwrap();
    laptop.capture("Stretch");
    laptop.make_template("Stretch", daily(1));
    env.converge(&[&laptop]);
    // The laptop sleeps from Saturday evening until Monday morning.
    laptop.background();
    laptop.network().set_online(false);
    world.set_local(2027, 11, 1, 0, 5);
    let server_day = env.read_space_as("alice", space);
    assert_eq!(
        instances(&server_day)["Stretch"],
        [date(2027, 10, 30), date(2027, 10, 31), date(2027, 11, 1)],
    );
    world.set_local(2027, 11, 1, 7, 30);
    laptop.network().set_online(true);
    laptop.foreground();
    assert_eq!(today(&laptop), "2027-11-01");
    assert_eq!(laptop.view().widget.title, "Today · Mon 1 Nov");
    env.converge(&[&laptop]);
    let on_server = instances(&env.server_replica(space).materialize());
    assert_eq!(
        on_server["Stretch"],
        [date(2027, 10, 30), date(2027, 10, 31), date(2027, 11, 1)]
    );
    assert_eq!(device_instances(&laptop), on_server);

    // Every other day from now on (a template edit): Wednesday's instance,
    // not Tuesday's.
    laptop.edit_template("Stretch", daily(2));
    world.run_to(&[&laptop], 2027, 11, 2, 9, 0);
    world.run_to(&[&laptop], 2027, 11, 3, 9, 0);
    let _ = env.read_space_as("alice", space);
    env.converge(&[&laptop]);
    let stretch = &instances(&env.server_replica(space).materialize())["Stretch"];
    assert!(stretch.contains(&date(2027, 11, 3)), "{stretch:?}");
    assert!(!stretch.contains(&date(2027, 11, 2)), "{stretch:?}");
    assert_eq!(device_instances(&laptop)["Stretch"], *stretch);
}

/// A desktop process (real timers, signed in, its window unfocused) on a
/// laptop that sleeps from 23:30 to 07:30: within seconds of waking, with
/// no event at all, Today has moved and the new day's instance is there
/// once, synced.
#[test]
fn a_laptop_that_slept_over_midnight_catches_up_on_waking() {
    let world = World::at(chrono_tz::America::Chicago, 2027, 1, 14, 23, 30);
    let env = world.env();
    let clock = world.device.clone();
    let laptop = env.device_with("alice", "laptop", move |o: &mut Options| {
        o.clock = Clock::Manual(clock.clone());
        o.timers = Timers::Real;
    });
    let space: SpaceId = laptop.space_id().parse().unwrap();
    laptop.capture("Stretch");
    laptop.make_template("Stretch", daily(1));
    laptop.background();
    env.converge(&[&laptop]);
    assert_eq!(today(&laptop), "2027-01-14");

    world.set_local(2027, 1, 15, 7, 30);
    let woke = Instant::now();
    while today(&laptop) != "2027-01-15" && woke.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let took = woke.elapsed();
    eprintln!("Today moved {took:?} after waking");
    assert_eq!(today(&laptop), "2027-01-15", "not moved after {took:?}");
    assert!(took <= Duration::from_secs(8), "{took:?}");
    env.converge(&[&laptop]);
    let on_server = instances(&env.server_replica(space).materialize());
    assert_eq!(on_server["Stretch"], [date(2027, 1, 14), date(2027, 1, 15)]);
}
