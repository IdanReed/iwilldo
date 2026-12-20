//! Calendar dates (ADR 0002 §Dates). A task is planned for a day, never a
//! time (PLAN §0), so the domain only knows local calendar dates. "Today" is
//! always passed in: devices take it from the shell's clock and time zone,
//! the server from `IWILLDO_TZ`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub const DAY_MS: i64 = 86_400_000;

/// A proleptic Gregorian date, stored as days since 1970-01-01.
/// Serialised as `"YYYY-MM-DD"`. Valid range [`LocalDate::MIN`]..=[`LocalDate::MAX`]
/// (PLAN §3: dates 1900–2199).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalDate(i32);

/// ISO weekday, Monday first (the plan's weeks start on Monday, PLAN §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];

    /// 0 = Monday … 6 = Sunday.
    pub fn index(self) -> u32 {
        self as u32
    }
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i32 {
    // Howard Hinnant, "chrono-compatible low-level date algorithms".
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u32;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i32 - 719_468
}

fn civil_from_days(z: i32) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i32 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

impl LocalDate {
    /// 1900-01-01.
    pub const MIN: LocalDate = LocalDate(-25_567);
    /// 2199-12-31.
    pub const MAX: LocalDate = LocalDate(84_005);

    /// `None` for an invalid date or one outside `MIN..=MAX`.
    pub fn from_ymd(y: i32, m: u32, d: u32) -> Option<LocalDate> {
        if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
            return None;
        }
        let date = LocalDate(days_from_civil(y, m, d));
        (LocalDate::MIN..=LocalDate::MAX)
            .contains(&date)
            .then_some(date)
    }

    pub fn ymd(self) -> (i32, u32, u32) {
        civil_from_days(self.0)
    }

    pub fn days_since_epoch(self) -> i32 {
        self.0
    }

    /// `None` outside `MIN..=MAX`.
    pub fn from_days_since_epoch(days: i32) -> Option<LocalDate> {
        let date = LocalDate(days);
        (LocalDate::MIN..=LocalDate::MAX)
            .contains(&date)
            .then_some(date)
    }

    /// Saturates at `MIN`/`MAX`.
    pub fn add_days(self, days: i32) -> LocalDate {
        LocalDate(
            self.0
                .saturating_add(days)
                .clamp(LocalDate::MIN.0, LocalDate::MAX.0),
        )
    }

    /// `other - self` in days.
    pub fn days_until(self, other: LocalDate) -> i32 {
        other.0 - self.0
    }

    pub fn weekday(self) -> Weekday {
        // 1970-01-01 was a Thursday (index 3).
        Weekday::ALL[(self.0 + 3).rem_euclid(7) as usize]
    }

    /// The Monday on or before this date.
    pub fn monday(self) -> LocalDate {
        LocalDate(self.0 - self.weekday().index() as i32)
    }

    /// `Date.UTC(y, m-1, d)`: the fork's "abstract UTC day" epoch, used in
    /// recurring instance ids and `templateDate` (`docs/fork/recurrence.md` §3).
    pub fn utc_midnight_ms(self) -> i64 {
        self.0 as i64 * DAY_MS
    }

    /// The UTC calendar date of a Unix millisecond instant (no clamping
    /// check beyond `MIN..=MAX`).
    pub fn from_utc_ms(ms: i64) -> Option<LocalDate> {
        LocalDate::from_days_since_epoch(ms.div_euclid(DAY_MS) as i32)
    }
}

impl fmt::Display for LocalDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (y, m, d) = self.ymd();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

impl fmt::Debug for LocalDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateParseError(pub String);

impl fmt::Display for DateParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid date {:?}, expected YYYY-MM-DD", self.0)
    }
}

impl std::error::Error for DateParseError {}

impl FromStr for LocalDate {
    type Err = DateParseError;
    /// Exactly `YYYY-MM-DD`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || DateParseError(s.to_owned());
        let b = s.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return Err(err());
        }
        let num = |r: std::ops::Range<usize>| -> Result<u32, DateParseError> {
            let part = &s[r];
            if part.bytes().all(|c| c.is_ascii_digit()) {
                part.parse().map_err(|_| err())
            } else {
                Err(err())
            }
        };
        LocalDate::from_ymd(num(0..4)? as i32, num(5..7)?, num(8..10)?).ok_or_else(err)
    }
}

impl Serialize for LocalDate {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for LocalDate {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_bounds() {
        let d = LocalDate::from_ymd(2026, 3, 4).unwrap();
        assert_eq!(d.to_string(), "2026-03-04");
        assert_eq!("2026-03-04".parse::<LocalDate>().unwrap(), d);
        assert_eq!(d.utc_midnight_ms(), 1_772_582_400_000);
        assert_eq!(LocalDate::MIN.to_string(), "1900-01-01");
        assert_eq!(LocalDate::MAX.to_string(), "2199-12-31");
        assert!(LocalDate::from_ymd(1899, 12, 31).is_none());
        assert!(LocalDate::from_ymd(2200, 1, 1).is_none());
        assert!(LocalDate::from_ymd(2026, 2, 29).is_none());
        assert!(LocalDate::from_ymd(2024, 2, 29).is_some());
        for bad in [
            "2026-3-04",
            "2026-03-4",
            "20260304",
            "2026-13-01",
            "+026-03-04",
        ] {
            assert!(bad.parse::<LocalDate>().is_err(), "{bad}");
        }
    }

    #[test]
    fn weekdays_and_mondays() {
        let d = LocalDate::from_ymd(2026, 12, 20).unwrap(); // a Sunday
        assert_eq!(d.weekday(), Weekday::Sunday);
        assert_eq!(d.monday().to_string(), "2026-12-14");
        assert_eq!(d.monday().weekday(), Weekday::Monday);
        assert_eq!(
            LocalDate::from_ymd(1970, 1, 1).unwrap().weekday(),
            Weekday::Thursday
        );
    }

    #[test]
    fn every_day_round_trips() {
        let mut d = LocalDate::MIN;
        while d < LocalDate::MAX {
            let (y, m, dd) = d.ymd();
            assert_eq!(LocalDate::from_ymd(y, m, dd), Some(d));
            d = d.add_days(1);
        }
    }
}
