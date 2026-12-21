//! Ranking parity with the fork's own `searchSpace`: `search_fork/
//! ranking.json` holds a 900-task pseudo-random corpus (Markdown, every
//! script the tokenizer handles, done tasks) and the fork's complete ranking
//! for each query, produced by running the fork's code
//! (`search_fork/generate.ts`). Several queries hit the 500-row candidate
//! cap, so this also checks the cap picks the same candidates. MCP `search`
//! output is diffed against the fork by T4; this keeps it honest in T1.

#[path = "recurrence_support/mod.rs"]
mod support;

use iwilldo_domain::search::SearchIndex;
use iwilldo_domain::{Id, TaskState};
use serde::Deserialize;
use support::*;

#[derive(Deserialize)]
struct ForkTask {
    id: Id,
    title: String,
    content: String,
    state: String,
    #[serde(rename = "createdAt")]
    created_at: i64,
}

#[derive(Deserialize)]
struct Query {
    query: String,
    ranking: Vec<usize>,
}

#[derive(Deserialize)]
struct Golden {
    tasks: Vec<ForkTask>,
    queries: Vec<Query>,
}

#[test]
fn ranks_like_the_forks_search() {
    let golden: Golden = serde_json::from_str(include_str!("search_fork/ranking.json")).unwrap();
    let (mut space, section) = space_with_section(None);
    for fork in &golden.tasks {
        let mut t = task("", section);
        t.id = fork.id;
        t.title = fork.title.clone();
        t.description = fork.content.clone();
        t.state = match fork.state.as_str() {
            "done" => TaskState::Done,
            _ => TaskState::Todo,
        };
        t.created_at = fork.created_at;
        insert_task(&mut space, t);
    }
    let index = SearchIndex::build(&space);
    let position: std::collections::BTreeMap<Id, usize> = golden
        .tasks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id, i))
        .collect();

    let mut failures = Vec::new();
    for q in &golden.queries {
        let ours: Vec<usize> = index
            .search(&space, &q.query, 1000)
            .iter()
            .map(|id| position[id])
            .collect();
        if ours != q.ranking {
            let first = ours
                .iter()
                .zip(&q.ranking)
                .position(|(a, b)| a != b)
                .unwrap_or(ours.len().min(q.ranking.len()));
            failures.push(format!(
                "{:?}: {} results vs the fork's {}, first difference at {first}",
                q.query,
                ours.len(),
                q.ranking.len()
            ));
            continue;
        }
        // The fork sorts the candidates, then slices to the limit.
        for limit in [1, 5, 20, 50] {
            let top: Vec<usize> = index
                .search(&space, &q.query, limit)
                .iter()
                .map(|id| position[id])
                .collect();
            let expected = &q.ranking[..q.ranking.len().min(limit)];
            if top != expected {
                failures.push(format!("{:?} limit {limit}", q.query));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(golden.queries.iter().any(|q| q.ranking.len() > 300));
}
