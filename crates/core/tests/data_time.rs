//! Midnight and DST (M4 H1) through the fake shell, with its timers fired
//! when the wall clock reaches them and every clock reading carrying the
//! zone's offset at that instant, as a device's shell does: spring-forward
//! and fall-back nights in America/Chicago and Europe/London, a device in
//! the background (no minute tick) and one on the screen. Today moves at
//! local midnight, never early or late; recurring instances land on the
//! right local dates, once each; the widget's title and the plan's weeks
//! follow.

use iwilldo_core::Event;
use iwilldo_core::data::{self, testing::*};
use iwilldo_core::effects::{TimeResult, WidgetsOperation};
use iwilldo_core::event::AppEvent;
use iwilldo_domain::{Id, LocalDate, ops};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 3_600_000;

/// A zone: its UTC offset at an instant.
type Zone = fn(i64) -> i64;

fn utc(y: i32, m: u32, d: u32, h: i64) -> i64 {
    LocalDate::from_ymd(y, m, d).unwrap().utc_midnight_ms() + h * HOUR
}

/// America/Chicago in 2027: CDT from 14 March 08:00 UTC (02:00 CST) to 7
/// November 07:00 UTC (02:00 CDT).
fn chicago(ms: i64) -> i64 {
    if (utc(2027, 3, 14, 8)..utc(2027, 11, 7, 7)).contains(&ms) {
        -5 * HOUR
    } else {
        -6 * HOUR
    }
}

/// Europe/London in 2027: BST from 28 March 01:00 UTC to 31 October 01:00
/// UTC.
fn london(ms: i64) -> i64 {
    if (utc(2027, 3, 28, 1)..utc(2027, 10, 31, 1)).contains(&ms) {
        HOUR
    } else {
        0
    }
}

/// The instant of a local wall time in `zone` (not one skipped or
/// repeated by a transition).
fn local(zone: Zone, y: i32, m: u32, d: u32, h: i64, min: i64) -> i64 {
    let wall = utc(y, m, d, h) + min * MINUTE;
    let guess = wall - zone(wall);
    wall - zone(guess)
}

fn date(y: i32, m: u32, d: u32) -> LocalDate {
    LocalDate::from_ymd(y, m, d).unwrap()
}

/// The fake shell with a wall clock: timers fire when the clock reaches
/// them (armed at the reading they were asked at), in order, and every
/// `Time::Now` answers that moment with the zone's offset.
struct Device {
    shell: Shell,
    zone: Zone,
    /// `(due at, request)`.
    armed: Vec<(
        i64,
        crux_core::Request<iwilldo_core::effects::TimeOperation>,
    )>,
}

impl Device {
    /// A signed-out device with a local space at `start` in `zone`.
    fn at(zone: Zone, start: i64) -> Device {
        let mut shell = Shell::new().with_local_space("Personal");
        shell.now_ms = start;
        shell.utc_offset_ms = zone(start);
        let mut device = Device {
            shell: shell.start(),
            zone,
            armed: Vec::new(),
        };
        device.absorb();
        device
    }

    /// Takes the timers armed since the last look (at the current time).
    fn absorb(&mut self) {
        let now = self.shell.now_ms;
        for (millis, request) in std::mem::take(&mut self.shell.timers) {
            self.armed.push((now + millis as i64, request));
        }
    }

    fn set_clock(&mut self, ms: i64) {
        self.shell.now_ms = ms;
        self.shell.utc_offset_ms = (self.zone)(ms);
    }

    /// Lets the wall clock run to `until`, firing each timer at its time.
    fn run_until(&mut self, until: i64) {
        loop {
            self.absorb();
            let next = self
                .armed
                .iter()
                .enumerate()
                .filter(|(_, (due, _))| *due <= until)
                .min_by_key(|(_, (due, _))| *due)
                .map(|(i, _)| i);
            let Some(i) = next else { break };
            let (due, mut request) = self.armed.remove(i);
            self.set_clock(due.max(self.shell.now_ms));
            request
                .resolve(TimeResult::Elapsed)
                .expect("timer resolves");
            self.shell.settle();
        }
        self.set_clock(until);
    }

    fn send(&mut self, event: Event) {
        self.shell.send(event);
        self.absorb();
    }

    fn today(&self) -> LocalDate {
        data::today(&self.shell.model)
    }

    fn widget_title(&self) -> String {
        let WidgetsOperation::Update { today } = self.shell.widgets_log.last().unwrap();
        today.title.clone()
    }

    /// A template made from a new task with `rule`, starting today.
    fn template(&mut self, title: &str, rule: &str) -> Id {
        let task = self.shell.create_task(title);
        let id = self
            .shell
            .commit(None, |d, c| {
                ops::convert_to_template(d, c, task, rule).map(|c| (c.id, c.writes))
            })
            .unwrap();
        self.absorb();
        id
    }

    /// The dates of `template`'s instances (sorted, repeats kept).
    fn instances(&self, template: Id) -> Vec<LocalDate> {
        let mut dates: Vec<LocalDate> = self
            .shell
            .space()
            .tasks
            .values()
            .filter_map(|t| {
                t.template
                    .filter(|l| l.template == template)
                    .map(|l| l.date)
            })
            .collect();
        dates.sort();
        dates
    }
}

/// The night after the spring-forward day, a device off the screen (no
/// minute tick, signed out so no periodic sync reads the clock either):
/// Today moves at local midnight, not an hour later.
fn spring_forward(zone: Zone, day: LocalDate) {
    let (y, m, d) = day.ymd();
    let mut device = Device::at(zone, local(zone, y, m, d, 0, 0) + 1_000);
    device.send(Event::App(AppEvent::Background));
    let after = day.add_days(1);
    let (ay, am, ad) = after.ymd();
    device.run_until(local(zone, ay, am, ad, 0, 0) - 30_000);
    assert_eq!(device.today(), day, "30 s before midnight");
    device.run_until(local(zone, ay, am, ad, 0, 0) + 30_000);
    assert_eq!(device.today(), after, "30 s after local midnight");
    assert!(
        device.widget_title().starts_with("Today · "),
        "{}",
        device.widget_title()
    );
}

#[test]
fn chicago_spring_forward_moves_today_at_midnight_in_the_background() {
    spring_forward(chicago, date(2027, 3, 14));
}

#[test]
fn london_spring_forward_moves_today_at_midnight_in_the_background() {
    spring_forward(london, date(2027, 3, 28));
}

/// The 25-hour day: the midnight timer armed with the summer offset comes
/// an hour early. Today must not move then.
fn fall_back(zone: Zone, day: LocalDate) {
    let (y, m, d) = day.ymd();
    let mut device = Device::at(zone, local(zone, y, m, d, 0, 0) + 1_000);
    device.send(Event::App(AppEvent::Background));
    let after = day.add_days(1);
    let (ay, am, ad) = after.ymd();
    for minutes_before in [90, 59, 30, 1] {
        device.run_until(local(zone, ay, am, ad, 0, 0) - minutes_before * MINUTE);
        assert_eq!(device.today(), day, "{minutes_before} min before midnight");
    }
    device.run_until(local(zone, ay, am, ad, 0, 0) + 30_000);
    assert_eq!(device.today(), after);
}

#[test]
fn chicago_fall_back_never_moves_today_early() {
    fall_back(chicago, date(2027, 11, 7));
}

#[test]
fn london_fall_back_never_moves_today_early() {
    fall_back(london, date(2027, 10, 31));
}

/// A week around each transition, in the background and on the screen:
/// a daily and a weekly (Sundays) template's instances land on each local
/// date once; at every local noon Today, the widget title and the plan's
/// two weeks (Monday to Sunday twice, consecutive dates) agree.
fn week_around(zone: Zone, first: LocalDate, foreground: bool) {
    let (y, m, d) = first.ymd();
    let mut device = Device::at(zone, local(zone, y, m, d, 9, 0));
    if !foreground {
        device.send(Event::App(AppEvent::Background));
    }
    let daily = device.template("Water the plants", "FREQ=DAILY");
    let sundays = device.template("Call home", "FREQ=WEEKLY;BYDAY=SU");
    for offset in 0..7 {
        let day = first.add_days(offset);
        let (y, m, d) = day.ymd();
        device.run_until(local(zone, y, m, d, 12, 0));
        assert_eq!(device.today(), day);
        let expected: Vec<LocalDate> = (0..=offset).map(|i| first.add_days(i)).collect();
        assert_eq!(device.instances(daily), expected, "daily, at noon on {day}");
        let expected_sundays: Vec<LocalDate> = expected
            .iter()
            .copied()
            .filter(|d| d.weekday() == iwilldo_domain::Weekday::Sunday)
            .collect();
        assert_eq!(
            device.instances(sundays),
            expected_sundays,
            "Sundays, on {day}"
        );
        let vm = device.shell.view();
        let dates: Vec<LocalDate> = vm
            .plan
            .days
            .iter()
            .map(|d| d.date.parse().unwrap())
            .collect();
        assert_eq!(dates.len(), 14, "{dates:?}");
        assert_eq!(dates[0], day.monday());
        for pair in dates.windows(2) {
            assert_eq!(pair[1], pair[0].add_days(1), "{dates:?}");
        }
        let today_column: Vec<_> = vm.plan.days.iter().filter(|d| d.is_today).collect();
        assert_eq!(today_column.len(), 1);
        assert_eq!(today_column[0].date, day.to_string());
        let title = device.widget_title();
        assert!(title.starts_with("Today · "), "{title}");
        assert!(title.contains(&format!(" {} ", d)), "{title} on {day}");
    }
}

#[test]
fn chicago_spring_week_in_the_background() {
    week_around(chicago, date(2027, 3, 11), false);
}

#[test]
fn chicago_spring_week_on_the_screen() {
    week_around(chicago, date(2027, 3, 11), true);
}

#[test]
fn chicago_fall_week_in_the_background() {
    week_around(chicago, date(2027, 11, 4), false);
}

#[test]
fn london_spring_week_in_the_background() {
    week_around(london, date(2027, 3, 25), false);
}

#[test]
fn london_fall_week_on_the_screen() {
    week_around(london, date(2027, 10, 28), true);
}

/// The overdue group follows midnight: a task scheduled today is overdue
/// once the day changes.
#[test]
fn midnight_moves_todays_unfinished_task_into_the_overdue_group() {
    use iwilldo_core::event::ListRef;
    use iwilldo_core::event::{NavEvent, Source};
    let day = date(2027, 3, 13);
    let mut device = Device::at(chicago, local(chicago, 2027, 3, 13, 23, 0));
    device.send(Event::App(AppEvent::Background));
    device.send(Event::Capture {
        text: "Finish the report @today".into(),
    });
    device.send(Event::Nav(NavEvent::SelectSource {
        source: Source::Today,
    }));
    let overdue = |device: &Device| -> Vec<String> {
        device
            .shell
            .view()
            .sources
            .lists
            .iter()
            .filter(|l| l.list == ListRef::Overdue)
            .flat_map(|l| l.rows.iter().map(|r| r.title.clone()))
            .collect()
    };
    assert!(overdue(&device).is_empty());
    device.run_until(local(chicago, 2027, 3, 14, 0, 1));
    assert_eq!(device.today(), day.add_days(1));
    assert_eq!(overdue(&device), ["Finish the report"]);
}
