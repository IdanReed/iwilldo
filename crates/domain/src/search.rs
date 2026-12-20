//! Search (ADR 0002 §Search; `docs/fork/trash-search-undo.md` §2): the
//! fork's tokenizer, AND-of-prefixes matching, phrases for unsegmented
//! scripts and BM25F ranking (k1 1.2, b 0.75, title weight 3), over live
//! (untrashed) tasks' titles and descriptions only. Ported with the fork's
//! test table; the Korean open-syllable range may be dropped (deviation
//! `search-1` if so). The index is derived per replica and never synced.

use crate::ids::Id;
use crate::space::SpaceData;

/// The fork's `searchTokensOf`: NFKC, lowercase, katakana → hiragana; words
/// of letters/marks/numbers; Latin/Greek marks stripped, `ё` → `е`, at most
/// 64 code points; CJK/Thai/… runs as overlapping pairs plus the last char.
pub fn tokens(text: &str) -> Vec<String> {
    let _ = text;
    todo!("A-domain")
}

/// An index over one space's tasks. Rebuild or update it as the space
/// changes; the fork's candidate cap (500 token rows for the longest term)
/// is kept so results and order match it.
#[derive(Clone, Debug, Default)]
pub struct SearchIndex {
    _private: (),
}

impl SearchIndex {
    pub fn build(space: &SpaceData) -> SearchIndex {
        let _ = space;
        todo!("A-domain")
    }

    /// Re-indexes these tasks (changed, trashed, restored or deleted).
    pub fn update(&mut self, space: &SpaceData, tasks: &[Id]) {
        let _ = (space, tasks);
        todo!("A-domain")
    }

    /// Task ids in rank order: todo before done, then score desc, then
    /// `created_at` desc. Empty for a query with no terms or `limit == 0`.
    pub fn search(&self, space: &SpaceData, query: &str, limit: usize) -> Vec<Id> {
        let _ = (space, query, limit);
        todo!("A-domain")
    }
}
