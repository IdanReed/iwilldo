//! Port of the fork's `apps/slices/src/space/search.test.ts` (the tokenizer
//! table verbatim, matching, ranking, the index following edits, and
//! highlights). The query-parser case (`:227`) is a unit test of the private
//! parser in `src/search/tokenize.rs`. The fork indexes on every write; here
//! the index is built from, and updated with, `SpaceData` directly. Tasks get
//! increasing `created_at`s in creation order, as the fork's `Date.now()`.

#[path = "recurrence_support/mod.rs"]
mod support;

use std::collections::BTreeMap;

use iwilldo_domain::search::{SearchIndex, highlights, tokens};
use iwilldo_domain::{Id, SpaceData, TaskState};
use support::*;

/// A space whose tasks live in one section, with the fork test's `search`
/// helper.
struct Db {
    space: SpaceData,
    section: Id,
    index: SearchIndex,
    names: BTreeMap<Id, String>,
    clock: i64,
}

impl Db {
    fn new() -> Db {
        let (space, section) = space_with_section(None);
        let index = SearchIndex::build(&space);
        Db {
            space,
            section,
            index,
            names: BTreeMap::new(),
            clock: 1_700_000_000_000,
        }
    }

    fn add_task(&mut self, name: &str, title: &str, content: &str) -> Id {
        let mut t = task(name, self.section);
        t.title = title.into();
        t.description = content.into();
        self.clock += 1;
        t.created_at = self.clock;
        let id = insert_task(&mut self.space, t);
        self.names.insert(id, name.into());
        self.index.update(&self.space, &[id]);
        id
    }

    fn edit(&mut self, name: &str, edit: impl FnOnce(&mut iwilldo_domain::Task)) {
        let id = id(name);
        edit(self.space.tasks.get_mut(&id).unwrap());
        self.index.update(&self.space, &[id]);
    }

    fn search_limit(&self, query: &str, limit: usize) -> Vec<String> {
        self.index
            .search(&self.space, query, limit)
            .iter()
            .map(|id| self.names[id].clone())
            .collect()
    }

    fn search(&self, query: &str) -> Vec<String> {
        self.search_limit(query, 50)
    }
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

// search.test.ts:202 "search tokens › tokenizes %j".
#[test]
fn tokenizes() {
    let table: &[(&str, &[&str])] = &[
        ("Buy MILK, then milk", &["buy", "milk", "then"]),
        ("Café naïve Ἀθῆναι", &["cafe", "naive", "αθηναι"]),
        ("Ёлка и мой дом", &["елка", "и", "мой", "дом"]),
        ("ｶﾀｶﾅ", &["かた", "たか", "かな", "な"]),
        ("カタカナ", &["かた", "たか", "かな", "な"]),
        (
            "東京都に行く",
            &["東京", "京都", "都に", "に行", "行く", "く"],
        ),
        ("2024年 plan", &["2024", "年", "plan"]),
        ("がか", &["がか", "か"]),
        ("학교에서", &["학교", "교에", "에서", "서"]),
        ("北京烤鸭", &["北京", "京烤", "烤鸭", "鸭"]),
        ("นมสด", &["นม", "มส", "สด", "ด"]),
        ("𠮷野家", &["𠮷野", "野家", "家"]),
        ("ｶﾞｷﾞ ＡＢＣ１２", &["がぎ", "ぎ", "abc12"]),
    ];
    for (text, expected) in table {
        let mut got = tokens(text);
        got.sort();
        got.dedup();
        let mut expected: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
        expected.sort();
        assert_eq!(got, expected, "{text:?}");
    }
}

// search.test.ts:220 "search tokens › counts repeated tokens".
#[test]
fn counts_repeated_tokens() {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for token in tokens("Milk, MILK and milk") {
        *counts.entry(token).or_default() += 1;
    }
    assert_eq!(
        counts,
        BTreeMap::from([("and".into(), 1), ("milk".into(), 3)])
    );
}

// search.test.ts:384 "search index › follows task edits, conversions, trash
// and restore". Adapted: notes are cut (PLAN §0), so the conversion is the
// task → template one, which deletes the task; templates aren't indexed.
#[test]
fn follows_task_edits_conversions_trash_and_restore() {
    let mut db = Db::new();
    db.add_task(
        "task",
        "Buy milk",
        "From the *corner* [shop](https://x.dev)",
    );
    assert_eq!(db.search("corn"), ["task"]);
    assert_eq!(db.search("https"), Vec::<String>::new());

    db.edit("task", |t| t.title = "Buy bread".into());
    assert_eq!(db.search("milk"), Vec::<String>::new());
    assert_eq!(db.search("bre"), ["task"]);

    // Task → template: the task is deleted (tombstoned).
    let task = id("task");
    db.space.tasks.remove(&task);
    db.space.tombstones.insert(task);
    db.index.update(&db.space, &[task]);
    assert_eq!(db.search("bread"), Vec::<String>::new());
    assert_eq!(db.search("buy"), Vec::<String>::new());
    assert_eq!(db.index, SearchIndex::build(&db.space));

    db.add_task("other", "Read book", "");
    db.edit("other", |t| t.trashed_at = Some(1));
    assert_eq!(db.search("book"), Vec::<String>::new());
    db.edit("other", |t| t.trashed_at = None);
    assert_eq!(db.search("book"), ["other"]);
}

// search.test.ts:445 "search index › keeps counts, lengths and totals equal
// to a rebuild". Adapted: no notes or mindmaps (cut), so b is converted to a
// template instead of a note and nothing else is indexed.
#[test]
fn keeps_counts_lengths_and_totals_equal_to_a_rebuild() {
    let mut db = Db::new();
    db.add_task("a", "Milk and milk", "Buy *milk* today");
    db.add_task("b", "Bread", "東京都に行く");
    db.add_task("c", "Eggs", "");
    db.edit("a", |t| t.description = "No milk".into());
    let b = id("b");
    db.space.tasks.remove(&b);
    db.space.tombstones.insert(b);
    db.index.update(&db.space, &[b]);
    db.edit("c", |t| t.trashed_at = Some(1));

    assert_eq!(db.index, SearchIndex::build(&db.space));
    assert_eq!(db.search("milk"), ["a"]);
    assert_eq!(db.search("today"), Vec::<String>::new());
    assert_eq!(db.search("東京"), Vec::<String>::new());
    assert_eq!(db.search("eggs"), Vec::<String>::new());
}

// search.test.ts:505 "search index › keeps totals exact when a change is
// indexed twice".
#[test]
fn keeps_totals_exact_when_a_change_is_indexed_twice() {
    let mut db = Db::new();
    let task = db.add_task("task", "Buy milk", "From the corner shop");
    let before = db.index.clone();
    db.index.update(&db.space, &[task]);
    db.index.update(&db.space, &[task, task]);
    assert_eq!(db.index, before);
}

// search.test.ts:524 "searchSpace › requires every word as a prefix and ranks
// title matches first".
#[test]
fn requires_every_word_as_a_prefix_and_ranks_title_matches_first() {
    let mut db = Db::new();
    db.add_task("content", "Shopping", "Buy groceries today");
    db.add_task("title", "Groceries list", "for today");
    db.add_task("partial", "Groceries", "");
    assert_eq!(db.search("groc tod"), ["title", "content"]);
    assert_eq!(db.search("roceries"), Vec::<String>::new());
}

// search.test.ts:533 "searchSpace › ranks %s".
#[test]
fn ranks() {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "exact words before longer ones",
            "car",
            &["Car", "Cardigan"],
        ),
        (
            "shorter titles first",
            "wash",
            &["Car wash", "Car wash and wax and polish"],
        ),
        (
            "repeated words first",
            "milk",
            &["Milk, more milk", "Milk and eggs"],
        ),
        (
            "the rarer word weighs more",
            "alpha beta",
            &["Alpha alpha beta", "Alpha beta beta"],
        ),
    ];
    for (name, query, titles) in cases {
        let mut db = Db::new();
        for i in 0..5 {
            db.add_task(&format!("filler-{i}"), "Beta filler", "");
        }
        // Created in reverse, so newest-first alone would give the wrong order.
        for title in titles.iter().rev() {
            db.add_task(title, title, "");
        }
        assert_eq!(db.search(query), *titles, "{name}");
    }
}

// search.test.ts:554 "searchSpace › ranks todo tasks before done ones, then
// newest first".
#[test]
fn ranks_todo_tasks_before_done_ones_then_newest_first() {
    let mut db = Db::new();
    db.add_task("done", "Report", "");
    db.edit("done", |t| t.state = TaskState::Done);
    db.add_task("weaker", "Reporting tool for the quarterly review", "");
    db.add_task("older", "Report", "");
    db.add_task("newer", "Report", "");
    db.edit("older", |t| t.created_at = 1);
    assert_eq!(db.search("report"), ["newer", "older", "weaker", "done"]);
    assert_eq!(db.search_limit("report", 1), ["newer"]);
}

// search.test.ts:566 "searchSpace › finds substrings of CJK text but not
// pairs found apart".
#[test]
fn finds_substrings_of_cjk_text_but_not_pairs_found_apart() {
    let mut db = Db::new();
    db.add_task("tokyo", "東京都に行く", "");
    db.add_task("apart", "東京と京都", "");
    assert_eq!(sorted(db.search("京")), ["apart", "tokyo"]);
    assert_eq!(db.search("東京都"), ["tokyo"]);
    assert_eq!(db.search("都に行"), ["tokyo"]);
}

// search.test.ts:575 "searchSpace › searches %s text".
#[test]
fn searches_text_in_every_script() {
    let cases: &[(&str, &str, &[&str], &[&str])] = &[
        (
            "Chinese",
            "北京烤鸭食谱",
            &["烤鸭", "鸭食谱", "北"],
            &["京鸭", "烤面"],
        ),
        (
            "Japanese kana",
            "ありがとうございます",
            &["がとう", "ござ"],
            &["ありご"],
        ),
        (
            "half-width kana",
            "ｶﾞｲﾄﾞﾌﾞｯｸ",
            &["ガイド", "ｶﾞｲﾄﾞ", "ブック"],
            &["カイド"],
        ),
        (
            "Korean",
            "서울 맛집 목록",
            &["맛집", "목", "서울 목록"],
            &["울맛"],
        ),
        ("Thai", "ซื้อนมสด", &["นมสด", "ซื้อ"], &["นมซื้อ"]),
        (
            "mixed scripts",
            "iPhone用ケース",
            &["ケース", "iph 用"],
            &["phone"],
        ),
        (
            "katakana",
            "カタカナ メモ",
            &["かたかな", "カタ", "ｶﾀｶﾅ"],
            &["かだ"],
        ),
        ("hiragana", "ひらがな", &["ヒラガナ", "がな"], &["ひらか"]),
        // Queries ending mid-syllable, as a Korean IME shows them while typing.
        (
            "Korean being typed",
            "서울 맛집",
            &["ㅁ", "마", "서우", "서울 마"],
            &["마 ", "머"],
        ),
        (
            "Korean being typed as one run",
            "서울맛집",
            &["서울마", "서울맛지"],
            &["서울마 "],
        ),
        ("Korean jamo", "ㅋㅋㅋ", &["ㅋ", "ㅋㅋ"], &["카"]),
    ];
    for (script, title, found, missed) in cases {
        let mut db = Db::new();
        db.add_task("task", title, "");
        for query in *found {
            assert_eq!(db.search(query), ["task"], "{script}: {query:?}");
        }
        for query in *missed {
            assert_eq!(
                db.search(query),
                Vec::<String>::new(),
                "{script}: {query:?}"
            );
        }
    }
}

// search.test.ts:608 "searchHighlights › marks %j for %j".
#[test]
fn marks_highlights() {
    let table: &[(&str, &str, &str)] = &[
        ("Groceries list", "groc", "[Groc]eries list"),
        ("Groceries", "g groc", "[Groc]eries"),
        ("Café au lait", "cafe LAIT", "[Café] au [lait]"),
        ("Café", "caf", "[Caf]é"),
        ("Cafe\u{301}s", "cafe", "[Cafe\u{301}]s"),
        ("Ёлка", "ел", "[Ёл]ка"),
        ("カタカナ", "かた", "[カタ]カナ"),
        ("ひらがな", "ヒラ", "[ひら]がな"),
        ("서울 맛집", "마", "서울 [맛]집"),
        ("서울맛집", "서울마", "[서울맛]집"),
        ("서울 맛집", "ㅁ", "서울 [맛]집"),
        ("東京都に行く", "京都", "東[京都]に行く"),
        ("iPhone用ケース", "ケース iph", "[iPh]one用[ケース]"),
        ("北京烤鸭食谱", "烤鸭", "北京[烤鸭]食谱"),
        ("서울 맛집", "맛", "서울 [맛]집"),
        ("ซื้อนมสด", "ซื", "[ซื้]อนมสด"),
        ("ｶﾞｲﾄﾞ", "ガイ", "[ｶﾞｲ]ﾄﾞ"),
        ("𠮷野家", "𠮷野", "[𠮷野]家"),
        ("ＡＢＣ１２３", "abc", "[ＡＢＣ]１２３"),
        ("Buy milk", "", "Buy milk"),
        ("Buy milk", "roc", "Buy milk"),
    ];
    for (text, query, expected) in table {
        let marked: String = highlights(text, query)
            .into_iter()
            .map(|(segment, matched)| {
                if matched {
                    format!("[{segment}]")
                } else {
                    segment
                }
            })
            .collect();
        assert_eq!(&marked, expected, "{text:?} for {query:?}");
    }
}
