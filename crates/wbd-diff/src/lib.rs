//! T4 (`nix run .#wbd-diff -- --cases N [--seed S]`, PLAN §6): the old Ido
//! server (the pinned fork image, `tools/old-ido`) and IWillDo get the same
//! generated op scripts through MCP and the REST subset; their answers are
//! normalised ([`normalise`]) and diffed ([`compare`]); a failing case is
//! minimised ([`minimise`]) and written to `fixtures/wbd-diff/`, which T1
//! replays against IWillDo alone ([`replay`]), so T1 needs no Docker.
//!
//! Each case runs in a fresh world on each server (two users with agents,
//! a shared space, sometimes a second space), so cases are independent and
//! one container serves a whole run.

pub mod compare;
pub mod exec;
pub mod generate;
pub mod normalise;
pub mod roundtrip;
pub mod script;

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use iwilldo_domain::LocalDate;

use exec::{Ours, Server};
use script::{Fixture, Outcome, Script};

/// Today in UTC (both servers run in UTC for T4).
pub fn today() -> LocalDate {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    LocalDate::from_utc_ms(ms).expect("a date in range")
}

/// Numbers each world, so every case's accounts are new on the fork.
static WORLDS: AtomicU64 = AtomicU64::new(0);

fn next_world() -> u64 {
    WORLDS.fetch_add(1, Ordering::Relaxed)
}

/// Both servers' normalised answers to one script.
pub struct CaseResult {
    pub fork: Vec<Outcome>,
    pub ours: Vec<Outcome>,
    /// The fork's raw run and world (for the migration round trip).
    pub fork_run: exec::Run,
    pub fork_world: script::World,
    pub day: LocalDate,
}

impl CaseResult {
    pub fn first_diff(&self) -> Option<usize> {
        compare::first_diff(&self.fork, &self.ours)
    }
}

/// Runs one script on both servers (fresh worlds), again if the day
/// changed meanwhile.
pub async fn run_case(fork: &Server, ours: &Ours, nonce: &str, script: &Script) -> CaseResult {
    loop {
        let day = today();
        let fork_world = exec::provision_fork(fork, nonce, next_world(), script.second_space).await;
        let our_world = ours.provision(nonce, next_world(), script.second_space);
        let fork_run = exec::run(fork, &fork_world, script, day).await;
        let our_run = exec::run(&ours.server, &our_world, script, day).await;
        if today() != day {
            continue;
        }
        return CaseResult {
            fork: compare::normalised(&fork_run, &fork_world, day, true),
            ours: compare::normalised(&our_run, &our_world, day, false),
            fork_run,
            fork_world,
            day,
        };
    }
}

/// ddmin over the steps after the first (which learns the inbox ids): the
/// smallest script found that still differs. `budget` caps the reruns.
pub async fn minimise(
    fork: &Server,
    ours: &Ours,
    nonce: &str,
    script: &Script,
    budget: usize,
) -> Script {
    let mut best = script.clone();
    let mut attempts = 0usize;
    let mut chunk = (best.steps.len().saturating_sub(1)).div_ceil(2).max(1);
    loop {
        let mut removed_any = false;
        let mut start = 1;
        while start < best.steps.len() && attempts < budget {
            let end = (start + chunk).min(best.steps.len());
            let mut candidate = best.clone();
            candidate.steps.drain(start..end);
            candidate.sweep_from = match candidate.sweep_from {
                s if end <= s => s - (end - start),
                s if start < s => start,
                s => s,
            };
            attempts += 1;
            if run_case(fork, ours, nonce, &candidate)
                .await
                .first_diff()
                .is_some()
            {
                best = candidate;
                removed_any = true;
            } else {
                start = end;
            }
        }
        if attempts >= budget || (!removed_any && chunk == 1) {
            return best;
        }
        if !removed_any {
            chunk = chunk.div_ceil(2);
        }
    }
}

/// Replays a stored case against IWillDo alone: `None` when it matches,
/// else the diff report.
pub async fn replay(ours: &Ours, fixture: &Fixture) -> Option<String> {
    let day = today();
    let world = ours.provision("replay", next_world(), fixture.script.second_space);
    let run = exec::run(&ours.server, &world, &fixture.script, day).await;
    let actual = compare::normalised(&run, &world, day, false);
    compare::first_diff(&fixture.expected, &actual)
        .map(|_| compare::report(&fixture.script, &fixture.expected, &actual, 5))
}

/// The stored cases in `dir`, by file name.
pub fn fixtures(dir: &Path) -> Vec<(String, Fixture)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("a readable fixture");
            let fixture: Fixture =
                serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, fixture)
        })
        .collect()
}
