//! Search (ADR 0002 §Search; `docs/fork/trash-search-undo.md` §2): the
//! fork's tokenizer, AND-of-prefixes matching, phrases for unsegmented
//! scripts and BM25F ranking (k1 1.2, b 0.75, title weight 3), over live
//! (untrashed) tasks' titles and descriptions only. Ported with the fork's
//! test table, the Korean open-syllable ranges included (no deviation). The
//! index is derived per replica and never synced.
//!
//! Titles and descriptions are indexed as the plain text of their Markdown
//! (syntax and link URLs are not searchable), as in the fork. The index
//! keeps the fork's token order (JavaScript's UTF-16 string order) so that
//! its candidate cap (the first 500 token rows of the longest term) picks the
//! same candidates. Equal ranks, which the fork left in database order, are
//! broken by id.

mod plain;
mod tokenize;

use std::collections::{BTreeMap, BTreeSet};

use crate::ids::Id;
use crate::model::{Task, TaskState};
use crate::space::SpaceData;

use plain::{Kind, plain_text};
use tokenize::{Term, Token};

/// The fork's `candidateLimit`: token rows of the longest term scanned.
const CANDIDATE_LIMIT: usize = 500;
// BM25F: k1 saturates repeated words, b scales length normalization, and a
// word in a title counts as much as several in a description.
const K1: f64 = 1.2;
const B: f64 = 0.75;
const TITLE_WEIGHT: f64 = 3.0;

/// The fork's `searchTokensOf`: NFKC, lowercase, katakana → hiragana; words
/// of letters/marks/numbers; Latin/Greek marks stripped, `ё` → `е`, at most
/// 64 code points; CJK/Thai/… runs as overlapping pairs plus the last char.
///
/// Every token in text order, repeats included (the fork counts them).
pub fn tokens(text: &str) -> Vec<String> {
    tokenize::tokens(text)
}

/// The fork's `searchHighlights`, for shells that mark matches in titles:
/// `text` split into runs that match the query (`true`) or don't.
pub fn highlights(text: &str, query: &str) -> Vec<(String, bool)> {
    tokenize::highlights(text, query)
}

/// One indexed task: its tokens with their title and description counts, in
/// token order, and its lengths in tokens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Doc {
    tokens: Vec<(Token, u32, u32)>,
    title_length: u64,
    content_length: u64,
}

impl Doc {
    fn of(task: &Task) -> Doc {
        let mut counts: BTreeMap<Token, (u32, u32)> = BTreeMap::new();
        let title = tokenize::tokens(&plain_text(&task.title, Kind::Title));
        let content = if task.description.is_empty() {
            Vec::new()
        } else {
            tokenize::tokens(&plain_text(&task.description, Kind::Content))
        };
        for token in &title {
            counts.entry(Token(token.clone())).or_default().0 += 1;
        }
        for token in &content {
            counts.entry(Token(token.clone())).or_default().1 += 1;
        }
        Doc {
            tokens: counts.into_iter().map(|(t, (a, b))| (t, a, b)).collect(),
            title_length: title.len() as u64,
            content_length: content.len() as u64,
        }
    }
}

/// An index over one space's tasks. Rebuild or update it as the space
/// changes; the fork's candidate cap (500 token rows for the longest term)
/// is kept so results and order match it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchIndex {
    /// token → task → (title count, description count), as the fork's
    /// `byToken` index orders them.
    postings: BTreeMap<Token, BTreeMap<Id, (u32, u32)>>,
    docs: BTreeMap<Id, Doc>,
    /// The fork's `search_stats`: indexed tasks and their total lengths.
    title_length: u64,
    content_length: u64,
}

/// A row of the fork's `search_tokens` table.
#[derive(Clone, Copy)]
struct Row<'a> {
    token: &'a Token,
    doc: Id,
    title_count: u32,
    content_count: u32,
}

/// Rows grouped by doc in first-seen order (`rowsByDoc`).
type ByDoc<'a> = Vec<(Id, Vec<Row<'a>>)>;

fn rows_by_doc(rows: Vec<Row<'_>>) -> ByDoc<'_> {
    let mut by_doc: ByDoc = Vec::new();
    let mut at: BTreeMap<Id, usize> = BTreeMap::new();
    for row in rows {
        match at.get(&row.doc) {
            Some(&i) => by_doc[i].1.push(row),
            None => {
                at.insert(row.doc, by_doc.len());
                by_doc.push((row.doc, vec![row]));
            }
        }
    }
    by_doc
}

fn is_live(task: &Task) -> bool {
    task.trashed_at.is_none()
}

impl SearchIndex {
    pub fn build(space: &SpaceData) -> SearchIndex {
        let mut index = SearchIndex::default();
        for task in space.tasks.values().filter(|t| is_live(t)) {
            index.insert(task);
        }
        index
    }

    fn insert(&mut self, task: &Task) {
        let doc = Doc::of(task);
        for (token, title, content) in &doc.tokens {
            self.postings
                .entry(token.clone())
                .or_default()
                .insert(task.id, (*title, *content));
        }
        self.title_length += doc.title_length;
        self.content_length += doc.content_length;
        self.docs.insert(task.id, doc);
    }

    fn remove(&mut self, id: Id) {
        let Some(doc) = self.docs.remove(&id) else {
            return;
        };
        for (token, _, _) in &doc.tokens {
            if let Some(rows) = self.postings.get_mut(token) {
                rows.remove(&id);
                if rows.is_empty() {
                    self.postings.remove(token);
                }
            }
        }
        self.title_length -= doc.title_length;
        self.content_length -= doc.content_length;
    }

    /// Re-indexes these tasks (changed, trashed, restored or deleted).
    pub fn update(&mut self, space: &SpaceData, tasks: &[Id]) {
        for &id in tasks {
            self.remove(id);
            if let Some(task) = space.tasks.get(&id).filter(|t| is_live(t)) {
                self.insert(task);
            }
        }
    }

    /// Token rows within the term's ranges, in index order (token, then
    /// task), at most `limit` (`scanTerm`).
    fn scan(&self, term: &Term, limit: usize) -> Vec<Row<'_>> {
        let mut tokens: BTreeSet<&Token> = BTreeSet::new();
        for (from, to) in &term.ranges {
            if from <= to {
                tokens.extend(self.postings.range(from..=to).map(|(token, _)| token));
            }
        }
        tokens
            .into_iter()
            .flat_map(|token| {
                self.postings[token]
                    .iter()
                    .map(move |(&doc, &(title_count, content_count))| Row {
                        token,
                        doc,
                        title_count,
                        content_count,
                    })
            })
            .take(limit)
            .collect()
    }

    /// The doc's rows within the term's ranges, in token order.
    fn doc_rows(&self, doc: Id, term: &Term) -> Vec<Row<'_>> {
        self.docs[&doc]
            .tokens
            .iter()
            .filter(|(token, _, _)| term.matches(token))
            .map(|(token, title_count, content_count)| Row {
                token,
                doc,
                title_count: *title_count,
                content_count: *content_count,
            })
            .collect()
    }

    /// Task ids in rank order: todo before done, then score desc, then
    /// `created_at` desc (then id). Empty for a query with no terms or
    /// `limit == 0`.
    pub fn search(&self, space: &SpaceData, query: &str, limit: usize) -> Vec<Id> {
        let (terms, phrases) = tokenize::parse_query(query);
        if terms.is_empty() || limit == 0 {
            return Vec::new();
        }

        // The longest term is likely the rarest, so it picks the candidates.
        let mut terms = terms;
        terms.sort_by_key(|t| std::cmp::Reverse(t.js_length()));
        let first = &terms[0];
        let first_matches = rows_by_doc(self.scan(first, CANDIDATE_LIMIT));
        let mut candidates: Vec<Id> = first_matches.iter().map(|(doc, _)| *doc).collect();
        let mut document_frequency = vec![first_matches.len()];
        let mut matches_by_term = vec![first_matches];

        for term in &terms[1..] {
            if candidates.is_empty() {
                break;
            }
            let rows = candidates
                .iter()
                .flat_map(|&doc| self.doc_rows(doc, term))
                .collect();
            let matches = rows_by_doc(rows);
            candidates.retain(|doc| matches.iter().any(|(d, _)| d == doc));
            matches_by_term.push(matches);
            document_frequency.push(rows_by_doc(self.scan(term, CANDIDATE_LIMIT)).len());
        }
        if candidates.is_empty() {
            return Vec::new();
        }

        let doc_count = (self.docs.len().max(candidates.len())) as f64;
        let average = |total: u64| {
            let average = total as f64 / doc_count;
            if average == 0.0 || average.is_nan() {
                1.0
            } else {
                average
            }
        };
        let average_title = average(self.title_length);
        let average_content = average(self.content_length);

        let score_of = |id: Id| {
            let doc = &self.docs[&id];
            let title_norm = 1.0 - B + (B * doc.title_length as f64) / average_title;
            let content_norm = 1.0 - B + (B * doc.content_length as f64) / average_content;
            let mut score = 0.0;
            for (t, matches) in matches_by_term.iter().enumerate() {
                let term_length = terms[t].text.chars().count() as f64;
                let mut frequency = 0.0;
                let rows = matches.iter().find(|(d, _)| *d == id).map(|(_, rows)| rows);
                for row in rows.into_iter().flatten() {
                    // A longer word only starting with the term counts as part
                    // of a match, so "car" ranks "car" above "cardigan".
                    let prefix_weight = term_length / row.token.0.chars().count() as f64;
                    frequency += prefix_weight
                        * ((TITLE_WEIGHT * row.title_count as f64) / title_norm
                            + row.content_count as f64 / content_norm);
                }
                let df = document_frequency[t] as f64;
                let idf = (1.0 + (doc_count - df + 0.5) / (df + 0.5)).ln();
                score += idf * frequency * (K1 + 1.0) / (K1 + frequency);
            }
            score
        };

        let contains_phrases = |task: &Task| {
            if phrases.is_empty() {
                return true;
            }
            let description = if task.description.is_empty() {
                String::new()
            } else {
                plain_text(&task.description, Kind::Content)
            };
            let text = format!("{}\n{}", plain_text(&task.title, Kind::Title), description);
            let chars: Vec<char> = tokenize::normalize(&text).chars().collect();
            phrases.iter().all(|phrase| phrase.occurs_in(&chars))
        };

        let mut ranked: Vec<(&Task, f64)> = candidates
            .iter()
            .filter_map(|id| space.tasks.get(id))
            .filter(|task| is_live(task) && contains_phrases(task))
            .map(|task| (task, score_of(task.id)))
            .collect();
        ranked.sort_by(|(a, a_score), (b, b_score)| {
            let done = |t: &Task| t.state == TaskState::Done;
            done(a)
                .cmp(&done(b))
                .then(
                    b_score
                        .partial_cmp(a_score)
                        .unwrap_or(std::cmp::Ordering::Equal),
                )
                .then(b.created_at.cmp(&a.created_at))
                .then(a.id.cmp(&b.id))
        });
        ranked.truncate(limit);
        ranked.into_iter().map(|(task, _)| task.id).collect()
    }
}
