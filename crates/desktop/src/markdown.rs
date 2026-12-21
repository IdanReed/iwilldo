//! Light inline styling for titles (`RowVm.title` is "Markdown inline":
//! shells render `**bold**`, `*italic*`, `` `code` `` and `~~strike~~`).
//! Descriptions are whole Markdown documents and use gpui-component's
//! Markdown view instead.

use std::ops::Range;

/// A span style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Bold,
    Italic,
    Code,
    Strike,
}

/// `text` without its markers, and the styled ranges (byte offsets into
/// the returned text). Unclosed markers stay as typed.
pub fn inline(text: &str) -> (String, Vec<(Range<usize>, Span)>) {
    let mut out = String::with_capacity(text.len());
    let mut spans = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let found = [
            ("**", Span::Bold),
            ("__", Span::Bold),
            ("~~", Span::Strike),
            ("`", Span::Code),
            ("*", Span::Italic),
            ("_", Span::Italic),
        ]
        .into_iter()
        .find_map(|(marker, span)| {
            let body = rest.strip_prefix(marker)?;
            let end = body.find(marker)?;
            // `_` and `*` need a non-space right after the opener, and an
            // empty body isn't styling.
            let inner = &body[..end];
            if inner.is_empty() || inner.starts_with(' ') || inner.ends_with(' ') {
                return None;
            }
            // Intra-word underscores (snake_case) aren't emphasis.
            if marker == "_" && out.chars().last().is_some_and(|c| c.is_alphanumeric()) {
                return None;
            }
            Some((marker.len(), inner, span))
        });
        if let Some((len, inner, span)) = found {
            let start = out.len();
            out.push_str(inner);
            spans.push((start..out.len(), span));
            rest = &rest[len + inner.len() + len..];
        } else {
            let c = rest.chars().next().unwrap_or_default();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    (out, spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_inline_markers() {
        let (text, spans) = inline("For **Friday**'s `review` and *more* ~~old~~");
        assert_eq!(text, "For Friday's review and more old");
        assert_eq!(
            spans,
            vec![
                (4..10, Span::Bold),
                (13..19, Span::Code),
                (24..28, Span::Italic),
                (29..32, Span::Strike),
            ]
        );
    }

    #[test]
    fn leaves_plain_and_unclosed_text_alone() {
        assert_eq!(inline("Buy milk").0, "Buy milk");
        assert_eq!(inline("2 * 3 = 6").0, "2 * 3 = 6");
        assert_eq!(inline("a **b").0, "a **b");
        assert_eq!(inline("snake_case_name").0, "snake_case_name");
        assert_eq!(
            inline("café **été**"),
            ("café été".into(), vec![(6..11, Span::Bold)])
        );
    }
}
