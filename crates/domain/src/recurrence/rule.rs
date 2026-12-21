//! RRULE strings as the fork's `rrule@2.8.1` reads them (`parsestring.js`),
//! expanded with the `rrule` crate over "abstract UTC days": the rule's
//! DTSTART is the template's start date at 00:00 UTC, so every occurrence of
//! a daily-or-coarser rule is a UTC midnight whose calendar date is the
//! local occurrence date (`docs/fork/recurrence.md` §3).

use chrono::{Datelike, TimeZone};
use rrule::{Frequency, NWeekday, RRule, RRuleSet, Tz, Unvalidated};

use crate::date::{LocalDate, Weekday};

/// rrule.js's frequencies, coarsest first (its enum order: YEARLY = 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Freq {
    Yearly,
    Monthly,
    Weekly,
    Daily,
    Hourly,
    Minutely,
    Secondly,
}

impl Freq {
    fn parse(value: &str) -> Option<Freq> {
        Some(match value.to_ascii_uppercase().as_str() {
            "YEARLY" => Freq::Yearly,
            "MONTHLY" => Freq::Monthly,
            "WEEKLY" => Freq::Weekly,
            "DAILY" => Freq::Daily,
            "HOURLY" => Freq::Hourly,
            "MINUTELY" => Freq::Minutely,
            "SECONDLY" => Freq::Secondly,
            _ => return None,
        })
    }
}

/// An option key, named as rrule.js names it in `origOptions`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Freq,
    Wkst,
    Count,
    Interval,
    BySetPos,
    ByMonth,
    ByMonthDay,
    ByYearDay,
    ByWeekNo,
    ByHour,
    ByMinute,
    BySecond,
    ByWeekday,
    Until,
    Dtstart,
}

/// One `BYDAY` entry: an optional ordinal (`-1FR`, `+2MO`) and the day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ByDay {
    pub n: Option<i64>,
    pub day: Weekday,
}

/// The parts of a rule string, before any frequency or range checks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Parts {
    pub freq: Option<Freq>,
    pub interval: Option<i64>,
    pub count: Option<i64>,
    /// The `UNTIL` value's calendar date (inclusive; deviation `rec-3`).
    pub until: Option<LocalDate>,
    pub wkst: Option<Weekday>,
    pub by_set_pos: Option<Vec<i64>>,
    pub by_month: Option<Vec<i64>>,
    pub by_month_day: Option<Vec<i64>>,
    pub by_year_day: Option<Vec<i64>>,
    pub by_week_no: Option<Vec<i64>>,
    pub by_weekday: Option<Vec<ByDay>>,
    pub by_hour: Option<Vec<i64>>,
    pub by_minute: Option<Vec<i64>>,
    pub by_second: Option<Vec<i64>>,
    /// Keys in first-seen order (rrule.js's `origOptions` order).
    pub order: Vec<Key>,
}

impl Parts {
    fn seen(&mut self, key: Key) {
        if !self.order.contains(&key) {
            self.order.push(key);
        }
    }
}

fn weekday(code: &str) -> Option<Weekday> {
    Some(match code.to_ascii_uppercase().as_str() {
        "MO" => Weekday::Monday,
        "TU" => Weekday::Tuesday,
        "WE" => Weekday::Wednesday,
        "TH" => Weekday::Thursday,
        "FR" => Weekday::Friday,
        "SA" => Weekday::Saturday,
        "SU" => Weekday::Sunday,
        _ => return None,
    })
}

/// `^[+-]?\d+$` numbers, comma separated (`parseNumber`).
fn numbers(value: &str) -> Option<Vec<i64>> {
    value
        .split(',')
        .map(|v| {
            let digits = v.strip_prefix(['+', '-']).unwrap_or(v);
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            v.parse::<i64>().ok()
        })
        .collect()
}

/// `parseWeekday`: `MO` or `[+-]?\d{1,2}MO`.
fn weekdays(value: &str) -> Option<Vec<ByDay>> {
    value
        .split(',')
        .map(|v| {
            if v.len() < 2 || !v.is_char_boundary(v.len() - 2) {
                return None;
            }
            let (n, code) = v.split_at(v.len() - 2);
            let day = weekday(code)?;
            if n.is_empty() {
                return Some(ByDay { n: None, day });
            }
            let digits = n.strip_prefix(['+', '-']).unwrap_or(n);
            if !(1..=2).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(ByDay {
                n: Some(n.parse().ok()?),
                day,
            })
        })
        .collect()
}

/// `untilStringToDate`: `YYYYMMDD` with an optional `THHMMSS[Z]`; only the
/// date counts.
fn until_date(value: &str) -> Option<LocalDate> {
    let b = value.as_bytes();
    let date_ok = b.len() >= 8 && b[..8].iter().all(u8::is_ascii_digit);
    let rest = value.get(8..)?;
    let time_ok = rest.is_empty()
        || (rest.len() >= 7
            && rest.starts_with('T')
            && rest.as_bytes()[1..7].iter().all(u8::is_ascii_digit)
            && (rest.len() == 7 || &rest[7..] == "Z"));
    if !date_ok || !time_ok {
        return None;
    }
    let num = |r: std::ops::Range<usize>| value[r].parse::<u32>().ok();
    LocalDate::from_ymd(num(0..4)? as i32, num(4..6)?, num(6..8)?)
}

fn parse_rule_line(line: &str, parts: &mut Parts) -> Option<()> {
    let upper = line.to_ascii_uppercase();
    let body = if upper.starts_with("RRULE:") || upper.starts_with("EXRULE:") {
        &line[line.find(':')? + 1..]
    } else {
        line
    };
    for attr in body.split(';') {
        if attr.is_empty() {
            continue;
        }
        let (key, value) = attr.split_once('=').unwrap_or((attr, ""));
        match key.to_ascii_uppercase().as_str() {
            "FREQ" => {
                parts.freq = Some(Freq::parse(value)?);
                parts.seen(Key::Freq);
            }
            "WKST" => {
                parts.wkst = Some(weekday(value)?);
                parts.seen(Key::Wkst);
            }
            "COUNT" => {
                let n = numbers(value)?;
                parts.count = Some(*n.first().filter(|_| n.len() == 1)?);
                parts.seen(Key::Count);
            }
            "INTERVAL" => {
                let n = numbers(value)?;
                parts.interval = Some(*n.first().filter(|_| n.len() == 1)?);
                parts.seen(Key::Interval);
            }
            "BYSETPOS" => {
                parts.by_set_pos = Some(numbers(value)?);
                parts.seen(Key::BySetPos);
            }
            "BYMONTH" => {
                parts.by_month = Some(numbers(value)?);
                parts.seen(Key::ByMonth);
            }
            "BYMONTHDAY" => {
                parts.by_month_day = Some(numbers(value)?);
                parts.seen(Key::ByMonthDay);
            }
            "BYYEARDAY" => {
                parts.by_year_day = Some(numbers(value)?);
                parts.seen(Key::ByYearDay);
            }
            "BYWEEKNO" => {
                parts.by_week_no = Some(numbers(value)?);
                parts.seen(Key::ByWeekNo);
            }
            "BYHOUR" => {
                parts.by_hour = Some(numbers(value)?);
                parts.seen(Key::ByHour);
            }
            "BYMINUTE" => {
                parts.by_minute = Some(numbers(value)?);
                parts.seen(Key::ByMinute);
            }
            "BYSECOND" => {
                parts.by_second = Some(numbers(value)?);
                parts.seen(Key::BySecond);
            }
            "BYDAY" | "BYWEEKDAY" => {
                parts.by_weekday = Some(weekdays(value)?);
                parts.seen(Key::ByWeekday);
            }
            "UNTIL" => {
                parts.until = Some(until_date(value)?);
                parts.seen(Key::Until);
            }
            // DTSTART is ignored: the template's start date replaces it.
            "DTSTART" | "TZID" => parts.seen(Key::Dtstart),
            _ => return None,
        }
    }
    Some(())
}

/// `RRule.parseString`: lines of `RRULE:`/`EXRULE:` parts, bare parts or
/// `DTSTART`; any other property is an error. One rule line at most.
pub(crate) fn parse(rule: &str) -> Option<Parts> {
    let mut parts = Parts::default();
    let mut rule_lines = 0;
    for line in rule.split('\n') {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let header: String = line
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .collect::<String>()
            .to_ascii_uppercase();
        let has_header =
            !header.is_empty() && matches!(line[header.len()..].chars().next(), Some(':' | ';'));
        match has_header.then_some(header.as_str()) {
            Some("DTSTART") => parts.seen(Key::Dtstart),
            Some("RRULE" | "EXRULE") | None => {
                rule_lines += 1;
                if rule_lines > 1 {
                    return None;
                }
                parse_rule_line(line, &mut parts)?;
            }
            Some(_) => return None,
        }
    }
    parts.freq?;
    Some(parts)
}

fn to_weekday(day: Weekday) -> chrono::Weekday {
    match day {
        Weekday::Monday => chrono::Weekday::Mon,
        Weekday::Tuesday => chrono::Weekday::Tue,
        Weekday::Wednesday => chrono::Weekday::Wed,
        Weekday::Thursday => chrono::Weekday::Thu,
        Weekday::Friday => chrono::Weekday::Fri,
        Weekday::Saturday => chrono::Weekday::Sat,
        Weekday::Sunday => chrono::Weekday::Sun,
    }
}

fn convert<T: TryFrom<i64>>(values: &Option<Vec<i64>>) -> Option<Vec<T>> {
    values
        .iter()
        .flatten()
        .map(|&v| T::try_from(v).ok())
        .collect()
}

/// A rule IWillDo can expand: daily or coarser, no times of day.
#[derive(Clone, Debug)]
pub(crate) struct Rule {
    freq: Frequency,
    interval: u16,
    has_count: bool,
    until: Option<LocalDate>,
    rrule: RRule<Unvalidated>,
}

fn midnight(date: LocalDate) -> Option<chrono::DateTime<Tz>> {
    let (y, m, d) = date.ymd();
    Tz::UTC.with_ymd_and_hms(y, m, d, 0, 0, 0).single()
}

impl Rule {
    /// `None` for anything [`crate::recurrence::validate_rule`] rejects.
    pub(crate) fn new(rule: &str) -> Option<Rule> {
        let parts = parse(rule)?;
        let freq = match parts.freq? {
            Freq::Yearly => Frequency::Yearly,
            Freq::Monthly => Frequency::Monthly,
            Freq::Weekly => Frequency::Weekly,
            Freq::Daily => Frequency::Daily,
            // Times are cut (deviation rec-4).
            Freq::Hourly | Freq::Minutely | Freq::Secondly => return None,
        };
        if parts.by_hour.is_some() || parts.by_minute.is_some() || parts.by_second.is_some() {
            return None;
        }
        let interval = match parts.interval {
            None => 1,
            Some(n) => u16::try_from(n).ok().filter(|&n| n >= 1)?,
        };
        let mut rrule = RRule::new(freq).interval(interval);
        if let Some(count) = parts.count {
            rrule = rrule.count(u32::try_from(count).ok()?);
        }
        if let Some(wkst) = parts.wkst {
            rrule = rrule.week_start(to_weekday(wkst));
        }
        if parts.by_set_pos.is_some() {
            rrule = rrule.by_set_pos(convert(&parts.by_set_pos)?);
        }
        if parts.by_month.is_some() {
            let months: Vec<u8> = convert(&parts.by_month)?;
            let months = months
                .into_iter()
                .map(|m| chrono::Month::try_from(m).ok())
                .collect::<Option<Vec<_>>>()?;
            rrule = rrule.by_month(&months);
        }
        if parts.by_month_day.is_some() {
            rrule = rrule.by_month_day(convert(&parts.by_month_day)?);
        }
        if parts.by_year_day.is_some() {
            rrule = rrule.by_year_day(convert(&parts.by_year_day)?);
        }
        if parts.by_week_no.is_some() {
            rrule = rrule.by_week_no(convert(&parts.by_week_no)?);
        }
        if let Some(days) = &parts.by_weekday {
            let days = days
                .iter()
                .map(|d| {
                    Some(match d.n {
                        None => NWeekday::Every(to_weekday(d.day)),
                        Some(n) => NWeekday::Nth(i16::try_from(n).ok()?, to_weekday(d.day)),
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            rrule = rrule.by_weekday(days);
        }
        let rule = Rule {
            freq,
            interval,
            has_count: parts.count.is_some(),
            until: parts.until,
            rrule,
        };
        // The crate's RFC 5545 checks don't depend on DTSTART without UNTIL.
        rule.rrule
            .clone()
            .validate(midnight(LocalDate::from_ymd(2000, 1, 3)?)?)
            .ok()?;
        Some(rule)
    }

    /// Occurrence dates in `from..=to` of the rule started on `start`.
    pub(crate) fn dates(&self, start: LocalDate, from: LocalDate, to: LocalDate) -> Vec<LocalDate> {
        let lo = from.max(start);
        let hi = self.until.map_or(to, |until| to.min(until));
        if lo > hi {
            return Vec::new();
        }
        // Without COUNT, a daily or weekly rule repeats every `period` days
        // from DTSTART, so starting a whole number of periods later yields
        // the same dates from `lo` on and skips iterating the past.
        let period = match self.freq {
            Frequency::Daily => i32::from(self.interval),
            Frequency::Weekly => 7 * i32::from(self.interval),
            _ => 0,
        };
        let start = if period > 0 && !self.has_count && lo > start {
            start.add_days(start.days_until(lo) / period * period)
        } else {
            start
        };
        let (Some(dt_start), Some(until)) = (midnight(start), midnight(hi)) else {
            return Vec::new();
        };
        let Ok(rrule) = self.rrule.clone().until(until).validate(dt_start) else {
            return Vec::new();
        };
        let set = RRuleSet::new(dt_start).limit().rrule(rrule);
        let mut dates = Vec::new();
        for dt in &set {
            let Some(date) = LocalDate::from_ymd(dt.year(), dt.month(), dt.day()) else {
                break;
            };
            if date > hi {
                break;
            }
            if date >= lo {
                dates.push(date);
            }
        }
        dates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> LocalDate {
        s.parse().unwrap()
    }

    #[test]
    fn parses_the_shapes_rrule_js_reads() {
        for ok in [
            "FREQ=DAILY;INTERVAL=1",
            "RRULE:FREQ=DAILY;INTERVAL=1",
            "rrule:freq=weekly;byday=mo,we",
            "DTSTART:20260301T100000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO",
            "RRULE:FREQ=MONTHLY;BYMONTHDAY=5;UNTIL=20261224T220000Z",
            "FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=5;COUNT=5",
            "FREQ=MONTHLY;BYDAY=-1FR",
            "FREQ=DAILY;",
            "  FREQ=DAILY  ",
        ] {
            assert!(Rule::new(ok).is_some(), "{ok}");
        }
        for bad in [
            "",
            "INTERVAL=1",
            "FREQ=FORTNIGHTLY",
            "FREQ=DAILY;FOO=1",
            "FREQ=DAILY;INTERVAL=x",
            "FREQ=DAILY;INTERVAL=0",
            "EXDATE:20260101\nFREQ=DAILY",
            "FREQ=DAILY\nFREQ=WEEKLY",
            "FREQ=WEEKLY;BYDAY=XX",
            "FREQ=DAILY;UNTIL=2026",
            "FREQ=HOURLY",
            "FREQ=MINUTELY;INTERVAL=10",
            "FREQ=DAILY;BYHOUR=9",
            "FREQ=WEEKLY;BYMONTHDAY=5",
        ] {
            assert!(Rule::new(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn until_is_the_date_part() {
        assert_eq!(until_date("20261224T220000Z"), Some(d("2026-12-24")));
        assert_eq!(until_date("20261225"), Some(d("2026-12-25")));
        assert_eq!(until_date("20261225T050000"), Some(d("2026-12-25")));
        assert_eq!(until_date("20261225T0500"), None);
        assert_eq!(until_date("20261325"), None);
    }

    #[test]
    fn shifting_the_start_keeps_the_lattice() {
        for rule in [
            "FREQ=DAILY;INTERVAL=3",
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH",
            "FREQ=WEEKLY;INTERVAL=3;WKST=SU;BYDAY=SU,SA",
            "FREQ=DAILY;BYMONTH=2,3",
        ] {
            let r = Rule::new(rule).unwrap();
            let start = d("2024-01-10");
            let all = r.dates(start, start, d("2026-12-31"));
            let window: Vec<_> = all
                .iter()
                .copied()
                .filter(|&x| x >= d("2026-02-01") && x <= d("2026-03-31"))
                .collect();
            assert_eq!(
                r.dates(start, d("2026-02-01"), d("2026-03-31")),
                window,
                "{rule}"
            );
        }
    }
}
