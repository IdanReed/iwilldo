//! Markdown to the plain text the fork indexes
//! (`apps/slices/src/common/richText.ts`: `markdownToRichTextNodes`, then
//! `richTextMarkdownToPlainText`): Markdown syntax and link URLs are not
//! searchable. Parsed with `markdown` (markdown-rs, the Rust port of the
//! micromark parser the fork uses) with the fork's extensions: GFM
//! strikethrough (double tilde only) and autolink literals; link definitions
//! stay text; titles parse inline syntax only.

use markdown::mdast::Node;
use markdown::{Constructs, ParseOptions};

/// `wbd-attachment:<id>` images (cut feature) read as their alt text.
const ATTACHMENT_URL_PREFIX: &str = "wbd-attachment:";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Title,
    Content,
}

fn options(kind: Kind) -> ParseOptions {
    let block = kind == Kind::Content;
    ParseOptions {
        constructs: Constructs {
            gfm_strikethrough: true,
            gfm_autolink_literal: true,
            definition: false,
            // Titles are a single inline line: block syntax stays literal.
            block_quote: block,
            code_fenced: block,
            code_indented: block,
            heading_atx: block,
            html_flow: block,
            list_item: block,
            heading_setext: block,
            thematic_break: block,
            ..Constructs::default()
        },
        gfm_strikethrough_single_tilde: false,
        ..ParseOptions::default()
    }
}

/// A piece of plain text: inline text, or a separator between blocks or for
/// a hard break.
enum Piece {
    Text(String),
    Separator,
}

fn phrasing(nodes: &[Node], kind: Kind, out: &mut Vec<Piece>) {
    for node in nodes {
        match node {
            Node::Text(t) => push_text(&t.value, kind, out),
            Node::Html(h) => push_text(&h.value, kind, out),
            Node::InlineCode(c) => out.push(Piece::Text(c.value.clone())),
            Node::Break(_) => match kind {
                Kind::Title => out.push(Piece::Text(" ".into())),
                Kind::Content => out.push(Piece::Separator),
            },
            Node::Strong(n) => phrasing(&n.children, kind, out),
            Node::Emphasis(n) => phrasing(&n.children, kind, out),
            Node::Delete(n) => phrasing(&n.children, kind, out),
            Node::Link(n) => phrasing(&n.children, kind, out),
            Node::Image(image) => {
                let attachment = image
                    .url
                    .strip_prefix(ATTACHMENT_URL_PREFIX)
                    .is_some_and(|id| !id.is_empty());
                if attachment {
                    if !image.alt.is_empty() {
                        out.push(Piece::Text(image.alt.clone()));
                    }
                } else {
                    let text = if image.alt.is_empty() {
                        &image.url
                    } else {
                        &image.alt
                    };
                    if !text.is_empty() {
                        out.push(Piece::Text(text.clone()));
                    }
                }
            }
            Node::InlineMath(m) => out.push(Piece::Text(m.value.clone())),
            _ => {}
        }
    }
}

fn push_text(value: &str, kind: Kind, out: &mut Vec<Piece>) {
    if value.is_empty() {
        return;
    }
    match kind {
        Kind::Title => out.push(Piece::Text(value.replace('\n', " "))),
        Kind::Content => out.push(Piece::Text(value.to_owned())),
    }
}

/// Block nodes, each preceded by a separator unless it is its parent's
/// first block (the fork's `visit`).
fn blocks(nodes: &[Node], out: &mut Vec<Piece>) {
    let mut first = true;
    for node in nodes {
        let mut piece = Vec::new();
        let is_block = match node {
            Node::Paragraph(p) => {
                phrasing(&p.children, Kind::Content, &mut piece);
                true
            }
            Node::Heading(h) => {
                phrasing(&h.children, Kind::Content, &mut piece);
                true
            }
            Node::List(list) => {
                blocks(&list.children, &mut piece);
                true
            }
            Node::ListItem(item) => {
                blocks(&item.children, &mut piece);
                true
            }
            Node::Blockquote(quote) => {
                blocks(&quote.children, &mut piece);
                true
            }
            Node::Code(code) => {
                if !code.value.is_empty() {
                    piece.push(Piece::Text(code.value.clone()));
                }
                true
            }
            Node::Html(html) => {
                if !html.value.is_empty() {
                    piece.push(Piece::Text(html.value.clone()));
                }
                true
            }
            Node::ThematicBreak(_) => true,
            _ => false,
        };
        if !is_block {
            continue;
        }
        if !first {
            out.push(Piece::Separator);
        }
        first = false;
        out.extend(piece);
    }
}

/// Whether `text` holds nothing the Markdown parser could act on, so that it
/// is its own plain text: one line of letters, digits, inner spaces and
/// punctuation that starts no construct. Most titles are, and parsing them
/// is most of the cost of indexing a space.
fn is_plain(text: &str) -> bool {
    !text.starts_with([' ', '-'])
        && !text.ends_with(' ')
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | ',' | '\'' | '?' | '%'))
}

/// The plain text of a title (`kind == Title`, blocks joined by a space) or
/// a description (blocks joined by a newline).
pub(crate) fn plain_text(markdown: &str, kind: Kind) -> String {
    if is_plain(markdown) {
        return markdown.to_owned();
    }
    parsed_text(markdown, kind)
}

fn parsed_text(markdown: &str, kind: Kind) -> String {
    let Ok(root) = markdown::to_mdast(markdown, &options(kind)) else {
        return markdown.to_owned();
    };
    let children = root.children().map(Vec::as_slice).unwrap_or_default();
    let mut pieces = Vec::new();
    match kind {
        Kind::Title => {
            let mut first = true;
            for node in children {
                if let Node::Paragraph(p) = node {
                    if !first {
                        pieces.push(Piece::Text(" ".into()));
                    }
                    first = false;
                    phrasing(&p.children, Kind::Title, &mut pieces);
                }
            }
        }
        Kind::Content => blocks(children, &mut pieces),
    }
    let separator = match kind {
        Kind::Title => " ",
        Kind::Content => "\n",
    };
    pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Separator => separator.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(2000))]

        /// The shortcut gives what the parser would.
        #[test]
        fn plain_lines_are_their_own_text(
            text in "(www|http|1|a|é|東|ß|[-,'?% ]|[a-z0-9]{1,3}){0,12}",
        ) {
            for kind in [Kind::Title, Kind::Content] {
                proptest::prop_assert_eq!(plain_text(&text, kind), parsed_text(&text, kind));
            }
        }
    }

    // richText.test.ts:177 "renders plain text without markdown syntax".
    #[test]
    fn renders_plain_text_without_markdown_syntax() {
        assert_eq!(
            plain_text("Buy **oat** `milk`", Kind::Title),
            "Buy oat milk"
        );
        assert_eq!(
            plain_text("Fix ![shot.png](wbd-attachment:a1)", Kind::Title),
            "Fix shot.png"
        );
    }

    #[test]
    fn drops_urls_and_syntax_but_keeps_text() {
        assert_eq!(
            plain_text("From the *corner* [shop](https://x.dev)", Kind::Content),
            "From the corner shop"
        );
        assert_eq!(
            plain_text("# Plan\n\n1. eggs\n2. ~~milk~~\n\n> quote", Kind::Content),
            "Plan\neggs\nmilk\nquote"
        );
        assert_eq!(
            plain_text("```rust\nfn main() {}\n```", Kind::Content),
            "fn main() {}"
        );
        assert_eq!(plain_text("a &amp; b \\* c", Kind::Content), "a & b * c");
        assert_eq!(
            plain_text("![](https://x.dev/a.png)", Kind::Content),
            "https://x.dev/a.png"
        );
        // Titles keep block syntax literal.
        assert_eq!(
            plain_text("# not a heading", Kind::Title),
            "# not a heading"
        );
        assert_eq!(plain_text("1. one", Kind::Title), "1. one");
        // Link definitions are not parsed.
        assert_eq!(
            plain_text("[a]: https://x.dev", Kind::Content),
            "[a]: https://x.dev"
        );
        assert_eq!(plain_text("~one~ ~~two~~", Kind::Title), "~one~ two");
        assert_eq!(plain_text("", Kind::Content), "");
    }
}
