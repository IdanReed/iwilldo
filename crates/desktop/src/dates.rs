//! Calendar arithmetic for the date dialog's month grid: which days a month
//! shows, Monday first (PLAN §5). Presentation only: the dialog's dates
//! (today, the selection, the quick choices) come from the core, and a
//! picked day is sent back as `DialogEvent::Date`.
//!
//! gpui-component's calendar marks the system clock's today, which would
//! make the screenshot goldens depend on the day they run; this grid marks
//! the core's `today`.

/// A civil date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ymd {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Ymd {
    /// `YYYY-MM-DD`.
    pub fn parse(raw: &str) -> Option<Ymd> {
        let mut parts = raw.trim().splitn(3, '-');
        let year = parts.next()?.parse().ok()?;
        let month = parts.next()?.parse().ok()?;
        let day = parts.next()?.parse().ok()?;
        let ymd = Ymd { year, month, day };
        ((1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&day))
            .then_some(ymd)
    }

    pub fn format(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    fn days(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn from_days(z: i64) -> Ymd {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        Ymd {
            year: i32::try_from(y + i64::from(m <= 2)).unwrap_or(i32::MAX),
            month: u32::try_from(m).unwrap_or(1),
            day: u32::try_from(d).unwrap_or(1),
        }
    }

    /// 0 = Monday … 6 = Sunday.
    pub fn weekday(self) -> u32 {
        // 1970-01-01 was a Thursday (3).
        u32::try_from((self.days() + 3).rem_euclid(7)).unwrap_or(0)
    }

    pub fn add_days(self, n: i64) -> Ymd {
        Ymd::from_days(self.days() + n)
    }
}

pub fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// The month `offset` months after `(year, month)`.
pub fn shift_month(year: i32, month: u32, offset: i32) -> (i32, u32) {
    let index = year * 12 + i32::try_from(month).unwrap_or(1) - 1 + offset;
    (
        index.div_euclid(12),
        u32::try_from(index.rem_euclid(12) + 1).unwrap_or(1),
    )
}

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The weeks a month view shows: Monday first, padded with the neighbouring
/// months' days to whole weeks.
pub fn month_grid(year: i32, month: u32) -> Vec<[Ymd; 7]> {
    let first = Ymd {
        year,
        month,
        day: 1,
    };
    let start = first.add_days(-i64::from(first.weekday()));
    let last = Ymd {
        year,
        month,
        day: days_in_month(year, month),
    };
    let mut weeks = Vec::new();
    let mut monday = start;
    while monday <= last {
        let mut week = [monday; 7];
        for (i, day) in week.iter_mut().enumerate() {
            *day = monday.add_days(i64::try_from(i).unwrap_or(0));
        }
        weeks.push(week);
        monday = monday.add_days(7);
    }
    weeks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats() {
        let d = Ymd::parse("2026-12-16").unwrap();
        assert_eq!((d.year, d.month, d.day), (2026, 12, 16));
        assert_eq!(d.format(), "2026-12-16");
        assert_eq!(Ymd::parse("2026-02-29"), None);
        assert!(Ymd::parse("2028-02-29").is_some());
        assert_eq!(Ymd::parse("2026-13-01"), None);
        assert_eq!(Ymd::parse("tomorrow"), None);
    }

    #[test]
    fn weekdays_and_day_arithmetic() {
        // Wednesday 16 Dec 2026; Monday 1 Jan 2024; Thursday 1 Jan 1970.
        assert_eq!(Ymd::parse("2026-12-16").unwrap().weekday(), 2);
        assert_eq!(Ymd::parse("2024-01-01").unwrap().weekday(), 0);
        assert_eq!(Ymd::parse("1970-01-01").unwrap().weekday(), 3);
        let d = Ymd::parse("2026-12-31").unwrap();
        assert_eq!(d.add_days(1).format(), "2027-01-01");
        assert_eq!(d.add_days(-365).format(), "2025-12-31");
        assert_eq!(Ymd::parse("2028-03-01").unwrap().add_days(-1).day, 29);
    }

    #[test]
    fn month_grids_start_on_monday_and_cover_the_month() {
        // December 2026 starts on a Tuesday and ends on a Thursday.
        let grid = month_grid(2026, 12);
        assert_eq!(grid.len(), 5);
        assert_eq!(grid[0][0].format(), "2026-11-30");
        assert_eq!(grid[0][1].format(), "2026-12-01");
        assert_eq!(grid[4][3].format(), "2026-12-31");
        assert_eq!(grid[4][6].format(), "2027-01-03");
        for week in &grid {
            assert_eq!(week[0].weekday(), 0);
        }
        // February 2027 starts on a Monday: four whole weeks.
        assert_eq!(month_grid(2027, 2).len(), 4);
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
    }
}
