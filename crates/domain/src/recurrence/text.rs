//! `rule_text`: a port of rrule.js's English `toText` (`nlp/totext.js`), so
//! the shells describe a rule the way the fork's detail panes did.

use super::rule::{ByDay, Freq, Key, Parts};
use crate::date::Weekday;

const MONTHS: [&str; 12] = [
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

fn day_name(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Monday",
        Weekday::Tuesday => "Tuesday",
        Weekday::Wednesday => "Wednesday",
        Weekday::Thursday => "Thursday",
        Weekday::Friday => "Friday",
        Weekday::Saturday => "Saturday",
        Weekday::Sunday => "Sunday",
    }
}

fn plural(n: i64) -> bool {
    n % 100 != 1
}

fn nth(n: i64) -> String {
    if n == -1 {
        return "last".into();
    }
    let npos = n.abs();
    let suffix = match npos {
        1 | 21 | 31 => "st",
        2 | 22 => "nd",
        3 | 23 => "rd",
        _ => "th",
    };
    if n < 0 {
        format!("{npos}{suffix} last")
    } else {
        format!("{npos}{suffix}")
    }
}

fn weekday_text(day: &ByDay) -> String {
    match day.n {
        Some(n) if n != 0 => format!("{} {}", nth(n), day_name(day.day)),
        _ => day_name(day.day).into(),
    }
}

fn month_text(m: i64) -> String {
    usize::try_from(m - 1)
        .ok()
        .and_then(|i| MONTHS.get(i))
        .map_or_else(|| m.to_string(), |s| (*s).into())
}

/// rrule.js's `list`: `a, b and c` with a final delimiter, else `a, b, c`.
fn list(items: Vec<String>, last: Option<&str>) -> String {
    match last {
        None => items.join(", "),
        Some(last) => {
            let mut out = String::new();
            let n = items.len();
            for (i, item) in items.into_iter().enumerate() {
                if i != 0 {
                    if i == n - 1 {
                        out.push_str(&format!(" {last} "));
                    } else {
                        out.push_str(", ");
                    }
                }
                out.push_str(&item);
            }
            out
        }
    }
}

struct ByWeekday {
    all_weeks: Vec<ByDay>,
    some_weeks: Vec<ByDay>,
    is_weekdays: bool,
    is_every_day: bool,
}

struct ToText<'a> {
    parts: &'a Parts,
    interval: i64,
    by_month_day: Option<Vec<i64>>,
    by_weekday: Option<ByWeekday>,
    text: Vec<String>,
}

impl ToText<'_> {
    fn add(&mut self, s: impl Into<String>) -> &mut Self {
        self.text.push(s.into());
        self
    }

    fn by_month(&mut self) {
        let months = self.parts.by_month.clone().unwrap_or_default();
        let text = list(months.into_iter().map(month_text).collect(), Some("and"));
        self.add(text);
    }

    fn by_month_day(&mut self) {
        let days: Vec<String> = self
            .by_month_day
            .iter()
            .flatten()
            .map(|&d| nth(d))
            .collect();
        let all_weeks = self.by_weekday.as_ref().map(|w| w.all_weeks.clone());
        match all_weeks {
            Some(all) if !all.is_empty() => {
                let weekdays = list(all.iter().map(weekday_text).collect(), Some("or"));
                self.add("on")
                    .add(weekdays)
                    .add("the")
                    .add(list(days, Some("or")));
            }
            _ => {
                self.add("on the").add(list(days, Some("and")));
            }
        }
    }

    fn by_weekday(&mut self) {
        let Some(w) = self.by_weekday.as_ref() else {
            return;
        };
        let all = (!w.all_weeks.is_empty() && !w.is_weekdays)
            .then(|| list(w.all_weeks.iter().map(weekday_text).collect(), None));
        let has_all = !w.all_weeks.is_empty();
        let some = (!w.some_weeks.is_empty())
            .then(|| list(w.some_weeks.iter().map(weekday_text).collect(), Some("and")));
        if let Some(all) = all {
            self.add("on").add(all);
        }
        if let Some(some) = some {
            if has_all {
                self.add("and");
            }
            self.add("on the").add(some);
        }
    }

    fn by_hour(&mut self) {
        let hours = self.parts.by_hour.clone().unwrap_or_default();
        let text = list(hours.iter().map(i64::to_string).collect(), Some("and"));
        self.add("at").add(text);
    }

    fn is_weekdays(&self) -> bool {
        self.by_weekday.as_ref().is_some_and(|w| w.is_weekdays)
    }

    fn daily(&mut self) {
        if self.interval != 1 {
            self.add(self.interval.to_string());
        }
        let p = plural(self.interval);
        if self.is_weekdays() {
            self.add(if p { "weekdays" } else { "weekday" });
        } else {
            self.add(if p { "days" } else { "day" });
        }
        if self.parts.by_month.is_some() {
            self.add("in");
            self.by_month();
        }
        if self.by_month_day.is_some() {
            self.by_month_day();
        } else if self.by_weekday.is_some() {
            self.by_weekday();
        } else if self.parts.by_hour.is_some() {
            self.by_hour();
        }
    }

    fn weekly(&mut self) {
        let p = plural(self.interval);
        if self.interval != 1 {
            self.add(self.interval.to_string())
                .add(if p { "weeks" } else { "week" });
        }
        if self.is_weekdays() {
            if self.interval == 1 {
                self.add(if p { "weekdays" } else { "weekday" });
            } else {
                self.add("on").add("weekdays");
            }
        } else if self.by_weekday.as_ref().is_some_and(|w| w.is_every_day) {
            self.add(if p { "days" } else { "day" });
        } else {
            if self.interval == 1 {
                self.add("week");
            }
            if self.parts.by_month.is_some() {
                self.add("in");
                self.by_month();
            }
            if self.by_month_day.is_some() {
                self.by_month_day();
            } else if self.by_weekday.is_some() {
                self.by_weekday();
            }
            if self.parts.by_hour.is_some() {
                self.by_hour();
            }
        }
    }

    fn monthly(&mut self) {
        let p = plural(self.interval);
        if self.parts.by_month.is_some() {
            if self.interval != 1 {
                self.add(self.interval.to_string()).add("months");
                if p {
                    self.add("in");
                }
            }
            self.by_month();
        } else {
            if self.interval != 1 {
                self.add(self.interval.to_string());
            }
            self.add(if p { "months" } else { "month" });
        }
        if self.by_month_day.is_some() {
            self.by_month_day();
        } else if self.is_weekdays() {
            self.add("on").add("weekdays");
        } else if self.by_weekday.is_some() {
            self.by_weekday();
        }
    }

    fn yearly(&mut self) {
        let p = plural(self.interval);
        if self.parts.by_month.is_some() {
            if self.interval != 1 {
                self.add(self.interval.to_string()).add("years");
            }
            self.by_month();
        } else {
            if self.interval != 1 {
                self.add(self.interval.to_string());
            }
            self.add(if p { "years" } else { "year" });
        }
        if self.by_month_day.is_some() {
            self.by_month_day();
        } else if self.by_weekday.is_some() {
            self.by_weekday();
        }
        if let Some(days) = self.parts.by_year_day.clone() {
            let text = list(days.into_iter().map(nth).collect(), Some("and"));
            self.add("on the").add(text).add("day");
        }
        if let Some(weeks) = self.parts.by_week_no.clone() {
            let p = plural(weeks.len() as i64);
            let text = list(weeks.iter().map(i64::to_string).collect(), Some("and"));
            self.add("in")
                .add(if p { "weeks" } else { "week" })
                .add(text);
        }
    }

    fn hourly(&mut self, one: &str, many: &str) {
        if self.interval != 1 {
            self.add(self.interval.to_string());
        }
        self.add(if plural(self.interval) { many } else { one });
    }
}

/// `ToText.isFullyConvertible` (including its early `return true` on the
/// first of `dtstart`, `tzid`, `wkst`, `freq`).
fn fully_convertible(parts: &Parts, freq: Freq) -> bool {
    if parts.until.is_some() && parts.count.is_some_and(|c| c != 0) {
        return false;
    }
    let implemented = |key: Key| {
        matches!(
            key,
            Key::Count
                | Key::Until
                | Key::Interval
                | Key::ByWeekday
                | Key::ByMonthDay
                | Key::ByMonth
        ) || (freq == Freq::Daily && key == Key::ByHour)
            || (freq == Freq::Yearly && matches!(key, Key::ByWeekNo | Key::ByYearDay))
    };
    for &key in &parts.order {
        if matches!(key, Key::Dtstart | Key::Wkst | Key::Freq) {
            return true;
        }
        if !implemented(key) {
            return false;
        }
    }
    true
}

pub(crate) fn to_text(parts: &Parts) -> String {
    let Some(freq) = parts.freq else {
        return String::new();
    };
    if freq == Freq::Secondly {
        return "RRule error: Unable to fully convert this rrule to text".into();
    }
    let by_month_day = parts.by_month_day.as_ref().and_then(|days| {
        let mut pos: Vec<i64> = days.iter().copied().filter(|&d| d > 0).collect();
        let mut neg: Vec<i64> = days.iter().copied().filter(|&d| d < 0).collect();
        pos.sort_unstable();
        neg.sort_unstable_by(|a, b| b.cmp(a));
        pos.extend(neg);
        (!pos.is_empty()).then_some(pos)
    });
    let by_weekday = parts.by_weekday.as_ref().map(|days| {
        let has = |day: Weekday| days.iter().any(|d| d.day == day);
        let weekdays = [
            Weekday::Monday,
            Weekday::Tuesday,
            Weekday::Wednesday,
            Weekday::Thursday,
            Weekday::Friday,
        ]
        .into_iter()
        .all(has);
        let weekend = has(Weekday::Saturday) || has(Weekday::Sunday);
        let mut all_weeks: Vec<ByDay> = days
            .iter()
            .copied()
            .filter(|d| d.n.is_none_or(|n| n == 0))
            .collect();
        let mut some_weeks: Vec<ByDay> = days
            .iter()
            .copied()
            .filter(|d| d.n.is_some_and(|n| n != 0))
            .collect();
        all_weeks.sort_by_key(|d| d.day.index());
        some_weeks.sort_by_key(|d| d.day.index());
        ByWeekday {
            all_weeks,
            some_weeks,
            is_weekdays: weekdays && !weekend,
            is_every_day: weekdays && has(Weekday::Saturday) && has(Weekday::Sunday),
        }
    });
    let mut t = ToText {
        parts,
        interval: parts.interval.unwrap_or(1),
        by_month_day,
        by_weekday,
        text: vec!["every".into()],
    };
    match freq {
        Freq::Yearly => t.yearly(),
        Freq::Monthly => t.monthly(),
        Freq::Weekly => t.weekly(),
        Freq::Daily => t.daily(),
        Freq::Hourly => t.hourly("hour", "hours"),
        Freq::Minutely => t.hourly("minute", "minutes"),
        Freq::Secondly => {}
    }
    if let Some(until) = parts.until {
        let (y, m, d) = until.ymd();
        t.add("until")
            .add(format!("{} {d}, {y}", MONTHS[m as usize - 1]));
    } else if let Some(count) = parts.count.filter(|&c| c != 0) {
        t.add("for")
            .add(count.to_string())
            .add(if plural(count) { "times" } else { "time" });
    }
    if !fully_convertible(parts, freq) {
        t.add("(~ approximate)");
    }
    t.text.join(" ")
}
