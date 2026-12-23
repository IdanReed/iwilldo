//! Text on a grid of cells: display widths, cutting styled spans to fit,
//! and the light Markdown styling titles and descriptions get (PLAN §1
//! "Rich text": Markdown as plain text, rendered on display).

use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Columns `s` takes.
pub fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Columns a line of spans takes.
pub fn spans_width(spans: &[Span]) -> usize {
    spans.iter().map(|s| width(&s.content)).sum()
}

/// `s` cut to `max` columns, ending in "…" when cut.
pub fn truncate(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > max - 1 {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// Styled spans cut to `max` columns (the last one ending in "…").
pub fn fit(spans: Vec<Span<'static>>, max: usize) -> Vec<Span<'static>> {
    if spans_width(&spans) <= max {
        return spans;
    }
    let mut out = Vec::new();
    let mut used = 0;
    for span in spans {
        let w = width(&span.content);
        if used + w < max {
            used += w;
            out.push(span);
            continue;
        }
        let room = max - used;
        if room > 0 {
            out.push(Span::styled(truncate(&span.content, room), span.style));
        }
        break;
    }
    out
}

/// Removes trailing spaces from the end of `spans` (a wrapped line keeps
/// the space after its last word).
pub fn trim_end(spans: &mut Vec<Span<'static>>) {
    while let Some(last) = spans.last_mut() {
        let trimmed = last.content.trim_end();
        if trimmed.is_empty() {
            spans.pop();
            continue;
        }
        if trimmed.len() != last.content.len() {
            last.content = trimmed.to_owned().into();
        }
        break;
    }
}

/// Spaces to pad `spans` out to `width` columns.
pub fn pad(spans: &mut Vec<Span<'static>>, width: usize, style: Style) {
    let used = spans_width(spans);
    if used < width {
        spans.push(Span::styled(" ".repeat(width - used), style));
    }
}

/// `left`, then `right` flush with column `width`: the left side is cut
/// first, so the right side (counts, chips) stays readable.
pub fn left_right(
    left: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    width: usize,
    fill: Style,
) -> Line<'static> {
    let right_w = spans_width(&right);
    if right_w + 1 >= width {
        return Line::from(fit(left, width));
    }
    let mut spans = fit(left, width - right_w - 1);
    pad(&mut spans, width - right_w, fill);
    spans.extend(right);
    Line::from(spans)
}

/// Light inline Markdown: `**bold**`, `*italic*`/`_italic_`, `` `code` ``,
/// `~~strike~~` and `[text](url)` (the text, underlined). Markers that
/// don't close stay as typed.
pub fn inline(text: &str, base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let flush = |plain: &mut String, spans: &mut Vec<Span<'static>>| {
        if !plain.is_empty() {
            spans.push(Span::styled(std::mem::take(plain), base));
        }
    };
    while i < chars.len() {
        let rest = &chars[i..];
        let marked = [
            ("**", Modifier::BOLD),
            ("~~", Modifier::CROSSED_OUT),
            ("`", Modifier::REVERSED),
            ("*", Modifier::ITALIC),
            ("_", Modifier::ITALIC),
        ]
        .into_iter()
        .find_map(|(marker, modifier)| {
            let m: Vec<char> = marker.chars().collect();
            if !rest.starts_with(&m) {
                return None;
            }
            // `_` only at a word start (snake_case stays as is).
            if marker == "_" && i > 0 && chars[i - 1].is_alphanumeric() {
                return None;
            }
            let body = &rest[m.len()..];
            let end = (1..body.len()).find(|&j| body[j..].starts_with(&m))?;
            if body[0].is_whitespace() {
                return None;
            }
            Some((m.len(), end, modifier))
        });
        if let Some((len, end, modifier)) = marked {
            flush(&mut plain, &mut spans);
            let inner: String = rest[len..len + end].iter().collect();
            let style = if modifier == Modifier::REVERSED {
                base.add_modifier(Modifier::DIM)
            } else {
                base.add_modifier(modifier)
            };
            spans.push(Span::styled(inner, style));
            i += len + end + len;
            continue;
        }
        if rest[0] == '['
            && let Some(close) = rest.iter().position(|&c| c == ']')
            && rest.get(close + 1) == Some(&'(')
            && let Some(paren) = rest[close + 1..].iter().position(|&c| c == ')')
        {
            flush(&mut plain, &mut spans);
            let label: String = rest[1..close].iter().collect();
            spans.push(Span::styled(label, base.add_modifier(Modifier::UNDERLINED)));
            i += close + 1 + paren + 1;
            continue;
        }
        plain.push(rest[0]);
        i += 1;
    }
    flush(&mut plain, &mut spans);
    spans
}

/// A Markdown description as lines: headings bold, list bullets, quotes and
/// code blocks muted, inline styling within; then wrapped to `width`.
pub fn markdown(text: &str, width: usize, muted: Style, accent: Style) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut in_code = false;
    for raw in text.lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.extend(wrap(vec![Span::styled(raw.to_owned(), muted)], width, ""));
            continue;
        }
        let indent = &raw[..raw.len() - trimmed.len()];
        if let Some(heading) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("# "))
        {
            lines.extend(wrap(
                inline(heading, accent.add_modifier(Modifier::BOLD)),
                width,
                "",
            ));
            continue;
        }
        if let Some(quote) = trimmed.strip_prefix('>') {
            let mut spans = vec![Span::styled("│ ", muted)];
            spans.extend(inline(quote.trim_start(), muted));
            lines.extend(wrap(spans, width, "  "));
            continue;
        }
        let bullet = ["- [ ] ", "- [x] ", "* [ ] ", "* [x] ", "- ", "* ", "+ "]
            .into_iter()
            .find(|b| trimmed.starts_with(b));
        if let Some(b) = bullet {
            let mark = match b {
                "- [ ] " | "* [ ] " => "☐ ",
                "- [x] " | "* [x] " => "☑ ",
                _ => "• ",
            };
            let mut spans = vec![Span::raw(format!("{indent}{mark}"))];
            spans.extend(inline(&trimmed[b.len()..], Style::new()));
            let hang = " ".repeat(width_of_prefix(indent) + 2);
            lines.extend(wrap(spans, width, &hang));
            continue;
        }
        if trimmed.is_empty() {
            lines.push(Line::from(""));
            continue;
        }
        let mut spans = vec![Span::raw(indent.to_owned())];
        spans.extend(inline(trimmed, Style::new()));
        lines.extend(wrap(spans, width, ""));
    }
    lines
}

fn width_of_prefix(s: &str) -> usize {
    width(s)
}

/// Word-wraps styled spans to `width` columns; continuation lines start
/// with `hang`.
pub fn wrap(spans: Vec<Span<'static>>, width: usize, hang: &str) -> Vec<Line<'static>> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut line: Vec<Span<'static>> = Vec::new();
    let mut used = 0;
    // Split spans into words (keeping their styles and trailing spaces).
    for span in spans {
        let style = span.style;
        let mut word = String::new();
        for c in span.content.chars() {
            word.push(c);
            if c == ' ' {
                place(&mut lines, &mut line, &mut used, &word, style, width, hang);
                word.clear();
            }
        }
        if !word.is_empty() {
            place(&mut lines, &mut line, &mut used, &word, style, width, hang);
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(Line::from(line));
    }
    lines
}

fn place(
    lines: &mut Vec<Line<'static>>,
    line: &mut Vec<Span<'static>>,
    used: &mut usize,
    word: &str,
    style: Style,
    width: usize,
    hang: &str,
) {
    let hang_w = self::width(hang).min(width.saturating_sub(1));
    let new_line =
        |lines: &mut Vec<Line<'static>>, line: &mut Vec<Span<'static>>, used: &mut usize| {
            lines.push(Line::from(std::mem::take(line)));
            *used = 0;
            if hang_w > 0 {
                line.push(Span::raw(" ".repeat(hang_w)));
                *used = hang_w;
            }
        };
    if *used > 0 && *used + width_trimmed(word) > width {
        new_line(lines, line, used);
    }
    // A word longer than the room left is cut into pieces.
    let mut rest = word.to_owned();
    while width_trimmed(&rest) > width.saturating_sub(*used) {
        let room = width.saturating_sub(*used).max(1);
        let mut head = String::new();
        let mut taken = 0;
        for c in rest.chars() {
            let cw = c.width().unwrap_or(0);
            if taken + cw > room {
                break;
            }
            head.push(c);
            taken += cw;
        }
        if head.is_empty() {
            break;
        }
        rest = rest[head.len()..].to_owned();
        line.push(Span::styled(head, style));
        if rest.trim().is_empty() {
            *used += taken;
            return;
        }
        new_line(lines, line, used);
    }
    *used += self::width(&rest);
    line.push(Span::styled(rest, style));
}

fn width_trimmed(word: &str) -> usize {
    width(word.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(spans: &[Span]) -> String {
        spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn truncation_counts_columns() {
        assert_eq!(truncate("Call the plumber", 8), "Call th…");
        assert_eq!(truncate("short", 8), "short");
        assert_eq!(truncate("🏠 Home", 4), "🏠 …");
        assert_eq!(width("🏠"), 2);
        let spans = fit(vec![Span::raw("abc"), Span::raw("defgh")], 6);
        assert_eq!(text(&spans), "abcde…");
        let line = left_right(
            vec![Span::raw("Today")],
            vec![Span::raw("2")],
            10,
            Style::new(),
        );
        assert_eq!(text(&line.spans), "Today    2");
        let line = left_right(
            vec![Span::raw("A long project name")],
            vec![Span::raw("12")],
            10,
            Style::new(),
        );
        assert_eq!(text(&line.spans), "A long… 12");
    }

    #[test]
    fn inline_markdown_styles_and_keeps_unclosed_markers() {
        let spans = inline(
            "Buy **milk** and `eggs` from [shop](https://x)",
            Style::new(),
        );
        assert_eq!(text(&spans), "Buy milk and eggs from shop");
        assert!(spans[1].style.add_modifier.contains(Modifier::BOLD));
        assert!(
            spans
                .iter()
                .any(|s| s.content == "shop" && s.style.add_modifier.contains(Modifier::UNDERLINED))
        );
        assert_eq!(text(&inline("2 * 3 = 6", Style::new())), "2 * 3 = 6");
        assert_eq!(
            text(&inline("snake_case_name", Style::new())),
            "snake_case_name"
        );
        assert_eq!(text(&inline("**open", Style::new())), "**open");
    }

    #[test]
    fn markdown_blocks_and_wrapping() {
        let lines = markdown(
            "# Plan\n- first item that is long\n- [x] done\n> quoted\n```\ncode\n```",
            12,
            Style::new(),
            Style::new(),
        );
        let shown: Vec<String> = lines.iter().map(|l| text(&l.spans)).collect();
        assert_eq!(
            shown,
            [
                "Plan",
                "• first item ",
                "  that is ",
                "  long",
                "☑ done",
                "│ quoted",
                "code"
            ]
        );
        let wrapped = wrap(vec![Span::raw("supercalifragilistic")], 8, "");
        assert_eq!(wrapped.len(), 3);
    }
}
