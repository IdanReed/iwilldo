use iwilldo_domain::{DAY_MS, LocalDate};
use serde::{Deserialize, Serialize};

/// The wall clock of every [`Hlc::generated`] stamp for a date up to
/// 1970-01-03 (review M1 #10).
const GENERATED_FLOOR_MS: i64 = 1;

/// Hybrid logical clock timestamp. Ordered by `(wall_ms, counter, node)`, so
/// timestamps from different nodes never tie.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct Hlc {
    pub wall_ms: i64,
    pub counter: u32,
    pub node: u64,
}

impl Hlc {
    /// Older than every real timestamp: the stamp of a register never written.
    pub const ZERO: Hlc = Hlc {
        wall_ms: 0,
        counter: 0,
        node: 0,
    };

    /// The deterministic stamp of a recurring instance generated for `date`
    /// (ADR 0002, deviation rec-2): node 0, counter 0, two days before the
    /// date's UTC midnight, so it is older than any real edit of that
    /// instance in any time zone, and every replica stamps the same value.
    ///
    /// Never [`Hlc::ZERO`] and never negative (validation wants a positive
    /// wall clock): dates up to 1970-01-03 clamp to `wall_ms = 1`, still
    /// older than any real stamp (a real stamp has a node).
    pub fn generated(date: LocalDate) -> Hlc {
        Hlc {
            wall_ms: (date.utc_midnight_ms() - 2 * DAY_MS).max(GENERATED_FLOOR_MS),
            counter: 0,
            node: 0,
        }
    }

    /// Whether this is a [`Hlc::generated`] stamp: node 0, counter 0, and a
    /// positive day boundary or the near-epoch clamp.
    pub fn is_generated(self) -> bool {
        self.node == 0
            && self.counter == 0
            && (self.wall_ms == GENERATED_FLOOR_MS
                || (self.wall_ms > 0 && self.wall_ms.rem_euclid(DAY_MS) == 0))
    }
}

/// Per-node HLC generator. Wall time is passed in (the core gets it from the
/// shell's Time effect), which keeps it deterministic under test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HlcClock {
    last: Hlc,
}

impl HlcClock {
    pub fn new(node: u64) -> Self {
        HlcClock {
            last: Hlc {
                wall_ms: 0,
                counter: 0,
                node,
            },
        }
    }

    /// Resume from a persisted last timestamp.
    pub fn restore(last: Hlc) -> Self {
        HlcClock { last }
    }

    pub fn last(&self) -> Hlc {
        self.last
    }

    pub fn node(&self) -> u64 {
        self.last.node
    }

    /// Timestamp for a local write. Strictly greater than every timestamp this
    /// clock has issued or observed.
    pub fn tick(&mut self, now_ms: i64) -> Hlc {
        let wall = self.last.wall_ms.max(now_ms);
        let counter = if wall == self.last.wall_ms {
            self.last.counter.saturating_add(1)
        } else {
            0
        };
        self.last = Self::carry(wall, counter, self.last.node);
        self.last
    }

    /// `(wall, counter)` with an exhausted counter carried into the wall
    /// clock, as the fork does: validation rejects `counter == u32::MAX`, so
    /// a peer's stamp near the limit (up to a day ahead) must not leave this
    /// node unable to stamp anything valid until real time passes it.
    fn carry(wall_ms: i64, counter: u32, node: u64) -> Hlc {
        if counter == u32::MAX {
            Hlc {
                wall_ms: wall_ms.saturating_add(1),
                counter: 0,
                node,
            }
        } else {
            Hlc {
                wall_ms,
                counter,
                node,
            }
        }
    }

    /// Merge a timestamp received from another replica.
    pub fn observe(&mut self, remote: Hlc, now_ms: i64) {
        let wall = self.last.wall_ms.max(remote.wall_ms).max(now_ms);
        let counter = match (wall == self.last.wall_ms, wall == remote.wall_ms) {
            (true, true) => self.last.counter.max(remote.counter).saturating_add(1),
            (true, false) => self.last.counter.saturating_add(1),
            (false, true) => remote.counter.saturating_add(1),
            (false, false) => 0,
        };
        self.last = Self::carry(wall, counter, self.last.node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_is_monotonic_under_clock_skew() {
        let mut c = HlcClock::new(1);
        let a = c.tick(1000);
        let b = c.tick(900);
        let d = c.tick(1000);
        assert!(a < b && b < d);
        assert_eq!(
            c.tick(2000),
            Hlc {
                wall_ms: 2000,
                counter: 0,
                node: 1
            }
        );
    }

    #[test]
    fn observe_moves_past_remote() {
        let mut c = HlcClock::new(1);
        c.tick(1000);
        let remote = Hlc {
            wall_ms: 5000,
            counter: 7,
            node: 2,
        };
        c.observe(remote, 1000);
        assert!(c.tick(1000) > remote);
    }

    #[test]
    fn an_exhausted_counter_carries_into_the_wall_clock() {
        let mut c = HlcClock::new(1);
        let remote = Hlc {
            wall_ms: 5000,
            counter: u32::MAX - 1,
            node: 2,
        };
        c.observe(remote, 1000);
        assert_eq!((c.last().wall_ms, c.last().counter), (5001, 0));
        assert!(c.last() > remote);
        let next = c.tick(1000);
        assert_eq!((next.wall_ms, next.counter), (5001, 1));
        // Even a peer stamp at the limit never yields an invalid counter.
        c.observe(
            Hlc {
                wall_ms: 9000,
                counter: u32::MAX,
                node: 2,
            },
            1000,
        );
        assert!(c.last().counter < u32::MAX);
        assert!(c.tick(1000).counter < u32::MAX);
    }

    #[test]
    fn nodes_break_ties() {
        let a = Hlc {
            wall_ms: 1,
            counter: 0,
            node: 1,
        };
        let b = Hlc {
            wall_ms: 1,
            counter: 0,
            node: 2,
        };
        assert!(a < b);
        assert!(Hlc::ZERO < a);
    }
}
