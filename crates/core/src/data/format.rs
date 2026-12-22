//! Labels the data half formats (English, day-month order as PLAN §5's
//! examples: "Sun 20 Dec", "3 Dec 2026").

use iwilldo_domain::{DAY_MS, LocalDate, Weekday};

pub(crate) fn weekday_short(day: Weekday) -> &'static str {
    match day {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}

pub(crate) fn month_short(month: u32) -> &'static str {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    MONTHS[(month.clamp(1, 12) - 1) as usize]
}

/// An HTTP `Date` header (RFC 9110 IMF-fixdate, "Sun, 06 Nov 1994
/// 08:49:37 GMT") as Unix ms.
pub(crate) fn parse_http_date(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    let [_, day, month, year, time, "GMT"] = parts.as_slice() else {
        return None;
    };
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.iter().position(|m| m == month)? as u32 + 1;
    let date = LocalDate::from_ymd(year.parse().ok()?, month, day.parse().ok()?)?;
    let hms: Vec<i64> = time
        .split(':')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let [h, m, sec] = hms.as_slice() else {
        return None;
    };
    Some(date.utc_midnight_ms() + ((h * 60 + m) * 60 + sec) * 1000)
}

/// "3 hours", "1 hour".
pub(crate) fn hours(n: i64) -> String {
    if n == 1 {
        "1 hour".to_owned()
    } else {
        format!("{n} hours")
    }
}

/// "Sun 20 Dec".
pub(crate) fn short_date(date: LocalDate) -> String {
    let (_, m, d) = date.ymd();
    format!("{} {d} {}", weekday_short(date.weekday()), month_short(m))
}

/// The local date of a Unix-ms instant.
pub(crate) fn local_date(ms: i64, offset_ms: i64) -> LocalDate {
    LocalDate::from_utc_ms(ms + offset_ms).unwrap_or(LocalDate::MIN)
}

/// "3 Dec 2026".
pub(crate) fn day_month_year(ms: i64, offset_ms: i64) -> String {
    let (y, m, d) = local_date(ms, offset_ms).ymd();
    format!("{d} {} {y}", month_short(m))
}

/// "just now", "2 min ago", "3 h ago", "on 3 Dec".
pub(crate) fn ago(now_ms: i64, then_ms: i64, offset_ms: i64) -> String {
    let elapsed = (now_ms - then_ms).max(0);
    if elapsed < 60_000 {
        "just now".to_owned()
    } else if elapsed < 3_600_000 {
        format!("{} min ago", elapsed / 60_000)
    } else if elapsed < DAY_MS {
        format!("{} h ago", elapsed / 3_600_000)
    } else {
        let (_, m, d) = local_date(then_ms, offset_ms).ymd();
        format!("on {d} {}", month_short(m))
    }
}

/// One or two initials for a chip ("Idan Reed" → "IR", "idan" → "I").
pub(crate) fn initials(name: &str) -> String {
    let mut words = name.split_whitespace().filter_map(|w| w.chars().next());
    let first = words.next();
    let second = words.next();
    first
        .into_iter()
        .chain(second)
        .flat_map(char::to_uppercase)
        .collect()
}

/// "1 change" / "3 changes".
pub(crate) fn changes(n: usize) -> String {
    if n == 1 {
        "1 change".to_owned()
    } else {
        format!("{n} changes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        let d = LocalDate::from_ymd(2026, 12, 20).unwrap();
        assert_eq!(short_date(d), "Sun 20 Dec");
        assert_eq!(day_month_year(d.utc_midnight_ms() + 1, 0), "20 Dec 2026");
        assert_eq!(initials("Idan Reed"), "IR");
        assert_eq!(initials("idan"), "I");
        assert_eq!(initials(""), "");
        assert_eq!(ago(120_000, 0, 0), "2 min ago");
        assert_eq!(ago(10, 0, 0), "just now");
        assert_eq!(ago(2 * 3_600_000, 0, 0), "2 h ago");
        assert_eq!(changes(1), "1 change");
    }
}
