//! The fork's tokenizer and query parser (`apps/slices/src/space/search.ts`
//! :43-207), identical for documents and queries.
//!
//! JavaScript compares strings by UTF-16 code unit, and the fork's index
//! (both HyperDB drivers) orders tokens that way, so [`Token`] does too.

use std::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

const MAX_TOKEN_LENGTH: usize = 64;

const UNSEGMENTED_CLASS: &str = r"\p{scx=Han}\p{scx=Hiragana}\p{scx=Katakana}\p{scx=Hangul}\p{scx=Thai}\p{scx=Lao}\p{scx=Khmer}\p{scx=Myanmar}";

static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{M}\p{N}]+").unwrap());
static WORD_CHAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{L}\p{M}\p{N}]$").unwrap());
// Scripts written without spaces between words are indexed as character
// pairs, so any substring of them can be found without a dictionary.
static UNSEGMENTED_RUN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("[{UNSEGMENTED_CLASS}]+")).unwrap());
static UNSEGMENTED_CHAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!("^[{UNSEGMENTED_CLASS}]$")).unwrap());
// Only Latin and Greek accents are folded: stripping marks elsewhere would
// merge distinct letters, such as Cyrillic й into и or Japanese が into か.
static LATIN_GREEK_MARKS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([\p{Script=Latin}\p{Script=Greek}])\p{Mn}+").unwrap());
static STARTS_WITH_MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{M}").unwrap());

fn is_char(re: &Regex, c: char) -> bool {
    let mut buf = [0u8; 4];
    re.is_match(c.encode_utf8(&mut buf))
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// A token, ordered as JavaScript orders strings (by UTF-16 code unit).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Token(pub String);

impl Ord for Token {
    fn cmp(&self, other: &Self) -> Ordering {
        let (a, b) = (self.0.as_bytes(), other.0.as_bytes());
        match a.iter().zip(b).find(|(x, y)| x != y) {
            None => a.len().cmp(&b.len()),
            // UTF-8 bytes order as UTF-16 does, but for a character beyond
            // the BMP (first byte from F0) against one from U+E000 (first
            // byte EE or EF).
            Some((x, y)) if *x >= 0xee && *y >= 0xee => {
                self.0.encode_utf16().cmp(other.0.encode_utf16())
            }
            Some((x, y)) => x.cmp(y),
        }
    }
}

impl PartialOrd for Token {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// Katakana and hiragana spell the same sounds, so both are indexed as hiragana.
fn fold_kana(c: char) -> char {
    match c {
        '\u{30a1}'..='\u{30f6}' | '\u{30fd}' | '\u{30fe}' => {
            char::from_u32(c as u32 - 0x60).expect("hiragana")
        }
        _ => c,
    }
}

/// `normalizeText`: NFKC, lowercase, katakana → hiragana.
pub(crate) fn normalize(text: &str) -> String {
    text.nfkc()
        .collect::<String>()
        .to_lowercase()
        .chars()
        .map(fold_kana)
        .collect()
}

/// `textParts`: words of letters, marks and numbers, split into runs of
/// unsegmented scripts and the rest.
fn text_parts(text: &str) -> Vec<(String, bool)> {
    let normalized = normalize(text);
    let mut parts = Vec::new();
    for word in WORD.find_iter(&normalized) {
        let word = word.as_str();
        let mut at = 0;
        for run in UNSEGMENTED_RUN.find_iter(word) {
            if run.start() > at {
                parts.push((word[at..run.start()].to_owned(), false));
            }
            parts.push((run.as_str().to_owned(), true));
            at = run.end();
        }
        if at < word.len() {
            parts.push((word[at..].to_owned(), false));
        }
    }
    parts
}

/// `foldWord`: Latin and Greek accents stripped, `ё` → `е`, at most 64 code
/// points.
pub(crate) fn fold_word(word: &str) -> String {
    let decomposed: String = word.nfd().collect();
    let stripped = LATIN_GREEK_MARKS.replace_all(&decomposed, "$1");
    let composed: String = stripped.nfc().collect();
    composed
        .replace('ё', "е")
        .chars()
        .take(MAX_TOKEN_LENGTH)
        .collect()
}

fn character_pairs(run: &[char]) -> Vec<String> {
    run.windows(2).map(|w| w.iter().collect()).collect()
}

/// `searchTokensOf`, as the token sequence (with repeats, in text order).
pub(crate) fn tokens(text: &str) -> Vec<String> {
    if !text.is_ascii() {
        return unicode_tokens(text);
    }
    // ASCII has nothing to normalize or fold, and no unsegmented scripts.
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word[..word.len().min(MAX_TOKEN_LENGTH)].to_ascii_lowercase())
        .collect()
}

fn unicode_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for (part, unsegmented) in text_parts(text) {
        if !unsegmented {
            tokens.push(fold_word(&part));
            continue;
        }
        let chars: Vec<char> = part.chars().collect();
        tokens.extend(character_pairs(&chars));
        // The last character starts no pair, so a one-character query still
        // finds it.
        tokens.push(chars.last().expect("non-empty run").to_string());
    }
    tokens
}

const FIRST_HANGUL_SYLLABLE: u32 = 0xac00;
const LAST_HANGUL_SYLLABLE: u32 = 0xd7a3;
// NFKC turns a typed initial such as ㅁ into its conjoining form,
// U+1100-1112, which follows the order syllables are numbered in.
const FIRST_HANGUL_INITIAL: u32 = 0x1100;
const LAST_HANGUL_INITIAL: u32 = 0x1112;

/// A Korean IME shows a half-typed syllable as a bare initial (ㅁ) or a
/// syllable without its final (마); either can still become any syllable in
/// this inclusive range, such as 맛.
fn open_hangul_range(c: char) -> Option<(char, char)> {
    let code = c as u32;
    if (FIRST_HANGUL_INITIAL..=LAST_HANGUL_INITIAL).contains(&code) {
        let first = FIRST_HANGUL_SYLLABLE + (code - FIRST_HANGUL_INITIAL) * 21 * 28;
        return Some((char::from_u32(first)?, char::from_u32(first + 587)?));
    }
    if (FIRST_HANGUL_SYLLABLE..=LAST_HANGUL_SYLLABLE).contains(&code)
        && (code - FIRST_HANGUL_SYLLABLE).is_multiple_of(28)
    {
        return Some((c, char::from_u32(code + 27)?));
    }
    None
}

/// A query run of an unsegmented script whose last character may be open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QueryRun {
    pub chars: Vec<char>,
    pub open: Option<(char, char)>,
}

impl QueryRun {
    fn char_matches(&self, index: usize, c: char) -> bool {
        c == self.chars[index]
            || (index == self.chars.len() - 1
                && self.open.is_some_and(|(lo, hi)| lo <= c && c <= hi))
    }

    /// `runOccursIn`.
    pub(crate) fn occurs_in(&self, chars: &[char]) -> bool {
        chars.len() >= self.chars.len()
            && (0..=chars.len() - self.chars.len())
                .any(|at| (0..self.chars.len()).all(|i| self.char_matches(i, chars[at + i])))
    }
}

pub(crate) enum QueryPart {
    Word(String),
    Run(QueryRun),
}

/// `queryParts`: only a character at the very end can still be
/// mid-composition.
fn query_parts(query: &str) -> Vec<QueryPart> {
    let parts = text_parts(query);
    let ends_in_word = query.chars().last().is_some_and(|c| is_char(&WORD_CHAR, c));
    let count = parts.len();
    parts
        .into_iter()
        .enumerate()
        .map(|(index, (text, unsegmented))| {
            if !unsegmented {
                return QueryPart::Word(fold_word(&text));
            }
            let chars: Vec<char> = text.chars().collect();
            let open = (ends_in_word && index == count - 1)
                .then(|| open_hangul_range(*chars.last().expect("non-empty run")))
                .flatten();
            QueryPart::Run(QueryRun { chars, open })
        })
        .collect()
}

/// A query term, matched by any token inside one of its inclusive ranges
/// (bounds compared as [`Token`]s; `end` carries the fork's U+FFFF).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Term {
    pub text: String,
    pub ranges: Vec<(Token, Token)>,
}

impl Term {
    fn new(text: String, open: Option<(char, char)>) -> Term {
        let chars: Vec<char> = text.chars().collect();
        let head: String = chars[..chars.len() - 1].iter().collect();
        let last = chars[chars.len() - 1];
        let prefix_end = |prefix: String| Token(prefix + "\u{ffff}");
        let mut ranges = Vec::new();
        if open.map(|(lo, _)| lo) != Some(last) {
            ranges.push((Token(text.clone()), prefix_end(text.clone())));
        }
        if let Some((lo, hi)) = open {
            ranges.push((
                Token(format!("{head}{lo}")),
                prefix_end(format!("{head}{hi}")),
            ));
        }
        Term { text, ranges }
    }

    pub(crate) fn matches(&self, token: &Token) -> bool {
        self.ranges
            .iter()
            .any(|(from, to)| from <= token && token <= to)
    }

    /// The term's length as JavaScript counts it (UTF-16 units).
    pub(crate) fn js_length(&self) -> usize {
        utf16_len(&self.text)
    }
}

/// `parseSearchQuery`: every term must prefix a token of the item. Pairs can
/// match apart from each other, so runs longer than a pair are also checked
/// against the item's text.
pub(crate) fn parse_query(query: &str) -> (Vec<Term>, Vec<QueryRun>) {
    let mut terms: Vec<Term> = Vec::new();
    let mut add = |term: Term| {
        if !terms.iter().any(|t| t.ranges == term.ranges) {
            terms.push(term);
        }
    };
    let mut phrases = Vec::new();
    for part in query_parts(query) {
        match part {
            QueryPart::Word(word) => add(Term::new(word, None)),
            QueryPart::Run(run) => {
                let pairs = character_pairs(&run.chars);
                if pairs.is_empty() {
                    add(Term::new(run.chars[0].to_string(), run.open));
                }
                let last = pairs.len().saturating_sub(1);
                for (index, pair) in pairs.iter().enumerate() {
                    add(Term::new(
                        pair.clone(),
                        if index == last { run.open } else { None },
                    ));
                }
                if pairs.len() > 1 {
                    phrases.push(run);
                }
            }
        }
    }
    (terms, phrases)
}

/// `normalizedWord`.
fn normalized_word(chars: &[char]) -> String {
    fold_word(&normalize(&chars.iter().collect::<String>()))
}

/// How many characters of the word spell the folded prefix, keeping accents
/// with their letters (`prefixLength`).
fn prefix_length(word: &[char], prefix: &str) -> usize {
    let target = utf16_len(prefix);
    let mut length = 0;
    while length < word.len() && utf16_len(&normalized_word(&word[..length])) < target {
        length += 1;
    }
    while length < word.len() && is_char(&STARTS_WITH_MARK, word[length]) {
        length += 1;
    }
    length
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CharKind {
    Unsegmented,
    Word,
    Other,
}

fn kind_of(c: char) -> CharKind {
    if is_char(&UNSEGMENTED_CHAR, c) {
        CharKind::Unsegmented
    } else if is_char(&WORD_CHAR, c) {
        CharKind::Word
    } else {
        CharKind::Other
    }
}

/// `searchHighlights`: the text split into runs that do or do not match the
/// query (the part of a word a query word starts it with, and the query's
/// runs of unsegmented scripts where they occur).
pub(crate) fn highlights(text: &str, query: &str) -> Vec<(String, bool)> {
    let parts = query_parts(query);
    let prefixes: Vec<&str> = parts
        .iter()
        .filter_map(|p| match p {
            QueryPart::Word(w) => Some(w.as_str()),
            QueryPart::Run(_) => None,
        })
        .collect();
    let runs: Vec<&QueryRun> = parts
        .iter()
        .filter_map(|p| match p {
            QueryPart::Run(r) => Some(r),
            QueryPart::Word(_) => None,
        })
        .collect();
    let chars: Vec<char> = text.chars().collect();
    let mut matched = vec![false; chars.len()];

    let mut start = 0;
    while start < chars.len() {
        let kind = kind_of(chars[start]);
        let mut end = start + 1;
        while end < chars.len() && kind_of(chars[end]) == kind {
            end += 1;
        }
        match kind {
            CharKind::Word => {
                let word = &chars[start..end];
                let folded = normalized_word(word);
                // The longest prefix; of equally long ones, the first.
                let mut longest: Option<&str> = None;
                for prefix in prefixes.iter().filter(|p| folded.starts_with(**p)) {
                    if longest.is_none_or(|l| utf16_len(prefix) > utf16_len(l)) {
                        longest = Some(prefix);
                    }
                }
                if let Some(prefix) = longest {
                    let len = prefix_length(word, prefix);
                    matched[start..start + len].fill(true);
                }
            }
            CharKind::Unsegmented => {
                // Marks stay with the character before them, so a match
                // never splits a Thai vowel off and half-width kana compose
                // as they do in the index.
                let mut clusters: Vec<(usize, usize)> = Vec::new();
                for (i, c) in chars.iter().enumerate().take(end).skip(start) {
                    let nfkc: String = c.to_string().nfkc().collect();
                    match clusters.last_mut() {
                        Some(cluster) if STARTS_WITH_MARK.is_match(&nfkc) => cluster.1 = i + 1,
                        _ => clusters.push((i, i + 1)),
                    }
                }
                let normalized: Vec<(char, (usize, usize))> = clusters
                    .iter()
                    .flat_map(|&(from, to)| {
                        normalize(&chars[from..to].iter().collect::<String>())
                            .chars()
                            .map(move |c| (c, (from, to)))
                            .collect::<Vec<_>>()
                    })
                    .collect();
                for run in &runs {
                    let len = run.chars.len();
                    if normalized.len() < len {
                        continue;
                    }
                    for at in 0..=normalized.len() - len {
                        if (0..len).all(|i| run.char_matches(i, normalized[at + i].0)) {
                            let from = normalized[at].1.0;
                            let to = normalized[at + len - 1].1.1;
                            matched[from..to].fill(true);
                        }
                    }
                }
            }
            CharKind::Other => {}
        }
        start = end;
    }

    let mut segments: Vec<(String, bool)> = Vec::new();
    for (c, m) in chars.into_iter().zip(matched) {
        match segments.last_mut() {
            Some((text, last)) if *last == m => text.push(c),
            _ => segments.push((c.to_string(), m)),
        }
    }
    segments
}

#[cfg(test)]
mod tests {
    use super::*;

    proptest::proptest! {
        #[test]
        fn ascii_text_has_the_same_tokens_either_way(text in "[ -~\t\n]{0,90}|[a-zA-Z0-9]{60,70}") {
            proptest::prop_assert_eq!(tokens(&text), unicode_tokens(&text));
        }

        #[test]
        fn tokens_order_by_utf16(
            a in "[ab\u{e9}\u{7ff}\u{800}\u{d7ff}\u{e000}\u{ffff}\u{10000}\u{20bb7}\u{10ffff}]{0,4}",
            b in "[ab\u{e9}\u{7ff}\u{800}\u{d7ff}\u{e000}\u{ffff}\u{10000}\u{20bb7}\u{10ffff}]{0,4}",
        ) {
            let utf16 = a.encode_utf16().cmp(b.encode_utf16());
            proptest::prop_assert_eq!(Token(a).cmp(&Token(b)), utf16);
        }
    }

    // search.test.ts:227 "search tokens › splits query runs of unsegmented
    // scripts into pairs and phrases".
    #[test]
    fn splits_query_runs_of_unsegmented_scripts_into_pairs_and_phrases() {
        let parsed = |query: &str| {
            let (terms, phrases) = parse_query(query);
            (
                terms.into_iter().map(|t| t.text).collect::<Vec<String>>(),
                phrases
                    .into_iter()
                    .map(|p| p.chars.into_iter().collect::<String>())
                    .collect::<Vec<String>>(),
            )
        };
        assert_eq!(
            parsed("東京都 Cafe"),
            (
                vec!["東京".into(), "京都".into(), "cafe".into()],
                vec!["東京都".into()]
            )
        );
        assert_eq!(parsed("東"), (vec!["東".into()], vec![]));
        assert_eq!(parsed(" ,. "), (vec![], vec![]));
    }

    #[test]
    fn orders_tokens_like_javascript() {
        // U+FF5E sorts after U+20BB7 by code point, before it in UTF-16.
        let astral = Token("\u{20bb7}".into());
        let bmp = Token("\u{ff5e}".into());
        assert!(astral < bmp);
        assert!("\u{20bb7}" > "\u{ff5e}");
        let term = Term::new("a".into(), None);
        assert!(term.matches(&Token("a\u{20bb7}".into())));
        assert!(term.matches(&Token("abc".into())));
        assert!(!term.matches(&Token("b".into())));
    }

    #[test]
    fn opens_the_last_hangul_syllable_only_at_the_end_of_the_query() {
        let (terms, _) = parse_query("마");
        assert_eq!(
            terms[0].ranges,
            [(Token("마".into()), Token("맣\u{ffff}".into()))]
        );
        let (terms, _) = parse_query("마 ");
        assert_eq!(
            terms[0].ranges,
            [(Token("마".into()), Token("마\u{ffff}".into()))]
        );
    }
}
