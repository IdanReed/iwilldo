//! JavaScript string semantics the fork's outlines rely on (`String.trim`,
//! `/\s+/`, `toISOString`), so titles print the same on both servers.

use iwilldo_domain::{DAY_MS, LocalDate, Weekday};

/// ECMAScript `WhiteSpace` + `LineTerminator` (what `trim()` and `\s` match).
pub fn js_is_space(c: char) -> bool {
    matches!(
        c,
        '\u{0009}'
            | '\u{000A}'
            | '\u{000B}'
            | '\u{000C}'
            | '\u{000D}'
            | '\u{0020}'
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// `String.prototype.trim`.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(js_is_space)
}

/// The fork's `oneLine`: `text.replace(/\s+/g, " ").trim()`.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if js_is_space(c) {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    out
}

/// `Mon` … `Sun` (`toLocaleDateString("en-US", {weekday: "short"})`).
pub fn weekday_short(date: LocalDate) -> &'static str {
    match date.weekday() {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    }
}

/// `new Date(ms).toISOString()`: `YYYY-MM-DDTHH:mm:ss.sssZ` (years
/// 0000–9999; others are clamped, which no stored time reaches).
pub fn iso_datetime(ms: i64) -> String {
    let days = ms.div_euclid(DAY_MS);
    let in_day = ms.rem_euclid(DAY_MS);
    let date = LocalDate::from_days_since_epoch(days as i32).unwrap_or(if days < 0 {
        LocalDate::MIN
    } else {
        LocalDate::MAX
    });
    let (h, m, s, milli) = (
        in_day / 3_600_000,
        in_day / 60_000 % 60,
        in_day / 1000 % 60,
        in_day % 1000,
    );
    format!("{date}T{h:02}:{m:02}:{s:02}.{milli:03}Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_like_javascript() {
        assert_eq!(js_trim("\u{FEFF} a b\u{3000}\n"), "a b");
        // NEL is not JS whitespace (Rust's `trim` would strip it).
        assert_eq!(js_trim("\u{0085}a"), "\u{0085}a");
        assert_eq!(one_line("  a \n\t b  c\u{00A0} "), "a b c");
        assert_eq!(one_line(""), "");
    }

    #[test]
    fn formats_dates() {
        let d = LocalDate::from_ymd(2026, 12, 20).unwrap();
        assert_eq!(weekday_short(d), "Sun");
        assert_eq!(iso_datetime(1_797_789_029_372), "2026-12-20T17:50:29.372Z");
        assert_eq!(iso_datetime(0), "1970-01-01T00:00:00.000Z");
    }
}
