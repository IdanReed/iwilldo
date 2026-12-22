//! The plan's period (docs/layout.md §Plan): the days each mode shows, and
//! what stepping and changing the mode do to them.
//!
//! A period is stored as `Option<LocalDate>`: its Monday in week and 2-week
//! mode, the first of the month in month mode. `None` is the period holding
//! today and follows it past midnight; today mode has no other.

use iwilldo_domain::LocalDate;

use crate::event::PlanMode;

fn first_of_month(date: LocalDate) -> LocalDate {
    date.add_days(1 - date.ymd().2 as i32)
}

fn next_month(first: LocalDate) -> LocalDate {
    // 31 days on is always in the next month.
    first_of_month(first.add_days(31))
}

/// The day a week counts by: it is in the month its Thursday is in.
fn thursday(monday: LocalDate) -> LocalDate {
    monday.add_days(3)
}

/// The start of the period holding `date`.
fn start(mode: PlanMode, date: LocalDate) -> LocalDate {
    match mode {
        PlanMode::Today => date,
        PlanMode::Week | PlanMode::TwoWeeks => date.monday(),
        PlanMode::Month => first_of_month(date),
    }
}

/// The period holding `date` as it is stored.
pub(crate) fn holding(mode: PlanMode, date: LocalDate, today: LocalDate) -> Option<LocalDate> {
    let at = start(mode, date);
    (mode != PlanMode::Today && at != start(mode, today)).then_some(at)
}

/// The days shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub from: LocalDate,
    pub days: u32,
    /// Month mode: the first of the month. Its days are the period; the
    /// grid's other days belong to its neighbours.
    pub month: Option<LocalDate>,
}

impl Shown {
    pub fn in_period(&self, date: LocalDate) -> bool {
        self.month.is_none_or(|first| first_of_month(date) == first)
    }
}

pub(crate) fn shown(mode: PlanMode, period: Option<LocalDate>, today: LocalDate) -> Shown {
    let at = period.map_or(today, |p| if mode == PlanMode::Today { today } else { p });
    let from = start(mode, at);
    match mode {
        PlanMode::Today => Shown {
            from,
            days: 1,
            month: None,
        },
        PlanMode::Week => Shown {
            from,
            days: 7,
            month: None,
        },
        PlanMode::TwoWeeks => Shown {
            from,
            days: 14,
            month: None,
        },
        PlanMode::Month => {
            // Whole weeks, from the one holding the 1st to the one holding
            // the last day.
            let last_week = next_month(from).add_days(-1).monday();
            Shown {
                from: from.monday(),
                days: from.monday().days_until(last_week) as u32 + 7,
                month: Some(from),
            }
        }
    }
}

/// The previous (`-1`) or next (`1`) period: a week in week and 2-week mode,
/// a month in month mode, nothing in today mode.
pub(crate) fn step(
    mode: PlanMode,
    period: Option<LocalDate>,
    by: i32,
    today: LocalDate,
) -> Option<LocalDate> {
    let at = start(mode, period.unwrap_or(today));
    let to = match mode {
        PlanMode::Today => return None,
        PlanMode::Week | PlanMode::TwoWeeks => at.add_days(7 * by),
        PlanMode::Month if by > 0 => next_month(at),
        PlanMode::Month => at.add_days(-1),
    };
    holding(mode, to, today)
}

/// The period `to` shows after `from` showed `period`: a month is the one
/// the shown week's Thursday is in; out of a month, the week of today when
/// the month holds it, else the month's first week (the first whose Thursday
/// is in it, so going back shows the same month).
pub(crate) fn change(
    from: PlanMode,
    to: PlanMode,
    period: Option<LocalDate>,
    today: LocalDate,
) -> Option<LocalDate> {
    let shown_at = match from {
        PlanMode::Today => today,
        _ => start(from, period.unwrap_or(today)),
    };
    let date = match (from, to) {
        (PlanMode::Today, _) | (_, PlanMode::Today) => today,
        (PlanMode::Month, PlanMode::Month) => shown_at,
        (PlanMode::Month, _) if first_of_month(today) == shown_at => today,
        (PlanMode::Month, _) => {
            let monday = shown_at.monday();
            if first_of_month(thursday(monday)) == shown_at {
                monday
            } else {
                monday.add_days(7)
            }
        }
        (_, PlanMode::Month) => thursday(shown_at),
        _ => shown_at,
    };
    holding(to, date, today)
}

#[cfg(test)]
mod tests {
    use super::*;
    use PlanMode::*;

    fn date(s: &str) -> LocalDate {
        s.parse().unwrap()
    }

    fn some(s: &str) -> Option<LocalDate> {
        Some(date(s))
    }

    #[test]
    fn each_mode_shows_its_days() {
        // a Wednesday
        let today = date("2026-12-16");
        let days = |mode, period| {
            let s = shown(mode, period, today);
            (s.from.to_string(), s.days)
        };
        assert_eq!(days(Today, None), ("2026-12-16".into(), 1));
        assert_eq!(days(Week, None), ("2026-12-14".into(), 7));
        assert_eq!(days(TwoWeeks, None), ("2026-12-14".into(), 14));
        // 1 Dec 2026 is a Tuesday, the 31st a Thursday
        assert_eq!(days(Month, None), ("2026-11-30".into(), 35));
        assert_eq!(days(Week, some("2026-12-21")), ("2026-12-21".into(), 7));
        // 28 days from a Monday, and six rows
        assert_eq!(days(Month, some("2027-02-01")), ("2027-02-01".into(), 28));
        assert_eq!(days(Month, some("2026-08-01")), ("2026-07-27".into(), 42));
    }

    #[test]
    fn a_months_grid_marks_the_neighbours_days() {
        let month = shown(Month, None, date("2026-12-16"));
        assert!(!month.in_period(date("2026-11-30")));
        assert!(month.in_period(date("2026-12-01")));
        assert!(month.in_period(date("2026-12-31")));
        assert!(!month.in_period(date("2027-01-01")));
        let week = shown(Week, None, date("2026-12-31"));
        assert!(week.in_period(date("2027-01-01")));
    }

    #[test]
    fn stepping_moves_a_week_or_a_month() {
        let today = date("2026-12-16");
        assert_eq!(step(Today, None, 1, today), None);
        assert_eq!(step(Week, None, 1, today), some("2026-12-21"));
        assert_eq!(step(TwoWeeks, None, -1, today), some("2026-12-07"));
        assert_eq!(step(Week, some("2026-12-21"), -1, today), None);
        assert_eq!(step(Month, None, 1, today), some("2027-01-01"));
        assert_eq!(
            step(Month, some("2027-01-01"), 1, today),
            some("2027-02-01")
        );
        assert_eq!(step(Month, some("2027-01-01"), -1, today), None);
        assert_eq!(step(Month, None, -1, today), some("2026-11-01"));
    }

    #[test]
    fn a_week_becomes_the_month_of_its_thursday() {
        let today = date("2026-12-16");
        assert_eq!(change(Week, Month, None, today), None);
        // Mon 28 Dec: Thursday is the 31st
        assert_eq!(change(Week, Month, some("2026-12-28"), today), None);
        assert_eq!(
            change(TwoWeeks, Month, some("2027-01-04"), today),
            some("2027-01-01")
        );
        // Mon 30 Nov: Thursday is 3 Dec
        assert_eq!(change(Week, Month, some("2026-11-30"), today), None);
        // Mon 26 Oct: Thursday is the 29th, though Sunday is 1 Nov
        assert_eq!(
            change(Week, Month, some("2026-10-26"), today),
            some("2026-10-01")
        );
    }

    #[test]
    fn a_month_becomes_todays_week_or_its_first() {
        let today = date("2026-12-16");
        assert_eq!(change(Month, Week, None, today), None);
        assert_eq!(
            change(Month, TwoWeeks, some("2027-02-01"), today),
            some("2027-02-01")
        );
        // 1 Nov 2026 is a Sunday: that week is October's
        assert_eq!(
            change(Month, Week, some("2026-11-01"), today),
            some("2026-11-02")
        );
        assert_eq!(
            change(Week, Month, some("2026-11-02"), today),
            some("2026-11-01")
        );
    }

    #[test]
    fn week_modes_keep_the_week_and_today_forgets_it() {
        let today = date("2026-12-16");
        assert_eq!(
            change(Week, TwoWeeks, some("2026-12-21"), today),
            some("2026-12-21")
        );
        assert_eq!(change(Week, Today, some("2026-12-21"), today), None);
        assert_eq!(change(Today, Week, None, today), None);
    }
}
