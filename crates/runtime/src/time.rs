//! The core's `Time` effect: `Now` (the wall clock and the local zone's
//! current offset) and `After` (single-shot timers the core never cancels).
//!
//! The [`Clock`] is the system's, or a [`ManualClock`] that tests set and
//! advance (testkit devices share one, so their HLCs stay within the
//! server's drift bound). Timers are real ([`Timers::Real`], a timer thread)
//! or held until the test fires them ([`Timers::Manual`]).

use std::{
    sync::{
        Arc,
        atomic::{AtomicI64, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use chrono::{Local, Offset, TimeZone};

/// Where "now" comes from.
#[derive(Clone, Debug, Default)]
pub enum Clock {
    /// The system clock, in the local zone (`TZ`, else `/etc/localtime`).
    #[default]
    System,
    Manual(ManualClock),
    /// The system clock moved by this many ms (a device whose clock is
    /// set wrong; tests).
    Offset(i64),
}

impl Clock {
    /// `(epoch_ms, utc_offset_ms)`: what `Time::Now` answers.
    pub fn now(&self) -> (i64, i64) {
        match self {
            Clock::System => {
                let ms = system_ms();
                (ms, local_offset_ms(ms))
            }
            Clock::Manual(m) => {
                let ms = m.now_ms();
                (ms, m.offset_at(ms))
            }
            Clock::Offset(by) => {
                let ms = system_ms().saturating_add(*by);
                (ms, local_offset_ms(ms))
            }
        }
    }
}

/// The UTC offset (ms, east positive) a zone has at an instant (Unix ms),
/// e.g. from chrono-tz.
pub type Zone = Arc<dyn Fn(i64) -> i64 + Send + Sync>;

/// A clock tests set and advance, with a fixed UTC offset or a zone's (so
/// it crosses DST transitions as a real device does).
#[derive(Clone)]
pub struct ManualClock {
    ms: Arc<AtomicI64>,
    offset_ms: Arc<AtomicI64>,
    /// When set, every reading's offset is the zone's at that instant.
    zone: Option<Zone>,
}

impl std::fmt::Debug for ManualClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ms = self.now_ms();
        f.debug_struct("ManualClock")
            .field("ms", &ms)
            .field("offset_ms", &self.offset_at(ms))
            .field("zoned", &self.zone.is_some())
            .finish()
    }
}

impl ManualClock {
    pub fn new(epoch_ms: i64, utc_offset_ms: i64) -> ManualClock {
        ManualClock {
            ms: Arc::new(AtomicI64::new(epoch_ms)),
            offset_ms: Arc::new(AtomicI64::new(utc_offset_ms)),
            zone: None,
        }
    }

    /// At `epoch_ms` in a zone: each reading carries the offset `zone`
    /// gives for its instant, so moving the clock across a DST transition
    /// changes the offset as the system clock's would.
    pub fn in_zone(epoch_ms: i64, zone: Zone) -> ManualClock {
        ManualClock {
            ms: Arc::new(AtomicI64::new(epoch_ms)),
            offset_ms: Arc::new(AtomicI64::new(0)),
            zone: Some(zone),
        }
    }

    /// At the system time, in UTC.
    pub fn at_system_time() -> ManualClock {
        ManualClock::new(system_ms(), 0)
    }

    pub fn now_ms(&self) -> i64 {
        self.ms.load(Ordering::SeqCst)
    }

    /// The UTC offset now.
    pub fn offset_ms(&self) -> i64 {
        self.offset_at(self.now_ms())
    }

    /// The UTC offset at `epoch_ms`: the zone's, or the fixed one.
    pub fn offset_at(&self, epoch_ms: i64) -> i64 {
        match &self.zone {
            Some(zone) => zone(epoch_ms),
            None => self.offset_ms.load(Ordering::SeqCst),
        }
    }

    pub fn set(&self, epoch_ms: i64) {
        self.ms.store(epoch_ms, Ordering::SeqCst);
    }

    /// The fixed offset (ignored by a zoned clock).
    pub fn set_offset(&self, utc_offset_ms: i64) {
        self.offset_ms.store(utc_offset_ms, Ordering::SeqCst);
    }

    pub fn advance(&self, by: Duration) {
        self.ms.fetch_add(
            i64::try_from(by.as_millis()).unwrap_or(i64::MAX),
            Ordering::SeqCst,
        );
    }
}

/// Unix ms now.
pub fn system_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The local zone's offset from UTC at `epoch_ms`, in ms (east positive).
pub fn local_offset_ms(epoch_ms: i64) -> i64 {
    Local
        .timestamp_millis_opt(epoch_ms)
        .single()
        .map_or(0, |t| i64::from(t.offset().fix().local_minus_utc()) * 1000)
}

/// How `Time::After` timers fire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Timers {
    /// After the requested time, on a timer thread.
    #[default]
    Real,
    /// Never on their own: held until the runtime is told to fire them
    /// (`Runtime::fire_timers`), for tests that drive time.
    Manual,
}

type Callback = Box<dyn FnOnce() + Send>;

/// How often a waiting timer thread also looks at the wall clock.
pub const WALL_CHECK: Duration = Duration::from_secs(5);

/// A timer: due at a monotonic instant or a wall-clock time, whichever
/// comes first.
struct Due {
    at: Instant,
    wall_ms: i64,
    seq: u64,
    callback: Callback,
}

/// A thread running callbacks after their delay. Dropping it stops the
/// thread; pending callbacks are dropped unrun.
///
/// A timer fires when its delay has passed on the monotonic clock *or* on
/// the wall clock ([`Clock`]), checked at least every [`WALL_CHECK`]: the
/// monotonic clock stops while the machine sleeps, so a laptop that slept
/// over midnight would otherwise wait out the midnight timer's remaining
/// time after waking. A wall clock set back doesn't delay anything.
pub struct TimerThread {
    tx: mpsc::Sender<Due>,
    clock: Clock,
    seq: AtomicU64,
}

impl TimerThread {
    /// On the system clock.
    ///
    /// # Panics
    /// If the thread can't be spawned.
    pub fn start() -> TimerThread {
        TimerThread::start_with(Clock::System)
    }

    /// With `clock` as the wall clock.
    ///
    /// # Panics
    /// If the thread can't be spawned.
    pub fn start_with(clock: Clock) -> TimerThread {
        let (tx, rx) = mpsc::channel::<Due>();
        let wall = clock.clone();
        thread::Builder::new()
            .name("iwilldo-timers".into())
            .spawn(move || {
                let mut pending: Vec<Due> = Vec::new();
                loop {
                    let now = Instant::now();
                    let wall_now = wall.now().0;
                    let (mut ready, waiting): (Vec<Due>, Vec<Due>) = pending
                        .into_iter()
                        .partition(|d| d.at <= now || d.wall_ms <= wall_now);
                    pending = waiting;
                    ready.sort_by_key(|d| (d.at, d.seq));
                    for due in ready {
                        (due.callback)();
                    }
                    let wait = pending
                        .iter()
                        .map(|d| d.at.saturating_duration_since(now))
                        .min()
                        .map(|w| w.min(WALL_CHECK));
                    let received = match wait {
                        Some(wait) => rx.recv_timeout(wait),
                        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    };
                    match received {
                        Ok(due) => pending.push(due),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            })
            .expect("spawn the timer thread");
        TimerThread {
            tx,
            clock,
            seq: AtomicU64::new(0),
        }
    }

    /// Runs `callback` after `delay`.
    pub fn after(&self, delay: Duration, callback: impl FnOnce() + Send + 'static) {
        let delay_ms = i64::try_from(delay.as_millis()).unwrap_or(i64::MAX);
        let _ = self.tx.send(Due {
            at: Instant::now() + delay,
            wall_ms: self.clock.now().0.saturating_add(delay_ms),
            seq: self.seq.fetch_add(1, Ordering::SeqCst),
            callback: Box::new(callback),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_clock_is_shared_and_advances() {
        let clock = ManualClock::new(1_000, 3_600_000);
        let shared = Clock::Manual(clock.clone());
        assert_eq!(shared.now(), (1_000, 3_600_000));
        clock.advance(Duration::from_secs(2));
        clock.set_offset(-18_000_000);
        assert_eq!(shared.now(), (3_000, -18_000_000));
    }

    #[test]
    fn system_clock_is_now_with_an_offset_in_whole_minutes() {
        let before = system_ms();
        let (ms, offset) = Clock::System.now();
        assert!(ms >= before && ms - before < 5_000);
        assert_eq!(offset % 60_000, 0, "{offset}");
        assert!(offset.abs() <= 14 * 3_600_000);
    }

    #[test]
    fn timers_fire_in_order_after_their_delay() {
        let timers = TimerThread::start();
        let (tx, rx) = mpsc::channel();
        let start = Instant::now();
        for (label, ms) in [("late", 120), ("early", 30), ("middle", 60)] {
            let tx = tx.clone();
            timers.after(Duration::from_millis(ms), move || {
                let _ = tx.send((label, start.elapsed()));
            });
        }
        let fired: Vec<_> = (0..3)
            .map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert_eq!(
            fired.iter().map(|(l, _)| *l).collect::<Vec<_>>(),
            ["early", "middle", "late"]
        );
        assert!(fired[0].1 >= Duration::from_millis(30));
        assert!(fired[2].1 >= Duration::from_millis(120));
    }
}
