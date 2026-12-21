//! T4's migration round trip (PLAN §6): the fork's database after a run →
//! `iwilldo-migrate` → a fresh `ServerStore` (`import_dataset`, what
//! `iwilldo-server import-wbd` does) → our server; each case's closing
//! reads (its whole space) asked again, with the fork's own agent tokens
//! (imported hashed), must answer as the fork did.
//!
//! Imported rows keep the fork's ids, so both sides normalise with the
//! fork run's names.

use std::collections::BTreeMap;
use std::path::Path;

use iwilldo_domain::LocalDate;
use serde::{Deserialize, Serialize};

use crate::compare;
use crate::exec::{Ours, Run};
use crate::script::{FORMAT, Outcome, Script, Step, World};

/// One case's closing reads on the fork, recorded during the run.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recorded {
    pub case: u64,
    pub today: LocalDate,
    pub world: World,
    pub names: BTreeMap<String, String>,
    pub reads: Vec<Step>,
    /// The fork's raw answers to `reads`.
    pub fork: Vec<Outcome>,
}

pub fn record(script: &Script, world: &World, run: &Run, today: LocalDate) -> Recorded {
    let from = script.sweep_from.min(script.steps.len());
    Recorded {
        case: script.case,
        today,
        world: world.clone(),
        names: run.names.clone(),
        reads: script.steps[from..].to_vec(),
        fork: run.outcomes[from..].to_vec(),
    }
}

/// How the round trip went.
pub struct Summary {
    pub cases: usize,
    pub reads: usize,
    /// Recorded on another day than today (relative dates would shift).
    pub skipped: usize,
    pub failures: Vec<String>,
}

/// Imports the dump into a fresh server and asks every case's reads again.
pub async fn check(dump: &Path, recorded: &[Recorded]) -> Summary {
    let ours = Ours::start_imported(dump).await;
    let today = crate::today();
    let mut summary = Summary {
        cases: 0,
        reads: 0,
        skipped: 0,
        failures: Vec::new(),
    };
    for case in recorded {
        if case.today != today {
            summary.skipped += 1;
            continue;
        }
        summary.cases += 1;
        summary.reads += case.reads.len();
        let script = Script {
            format: FORMAT.to_owned(),
            seed: 0,
            case: case.case,
            second_space: false,
            steps: case.reads.clone(),
            sweep_from: 0,
        };
        // The reads name what the run captured: the fork's ids, which the
        // import kept.
        let mut world = case.world.clone();
        for (raw, name) in &case.names {
            if let Some(var) = name.strip_prefix('<').and_then(|n| n.strip_suffix('>')) {
                world
                    .vars
                    .entry(var.to_owned())
                    .or_insert_with(|| raw.clone());
            }
        }
        let ours_run = crate::exec::run(&ours.server, &world, &script, today).await;
        let fork_run = Run {
            outcomes: case.fork.clone(),
            names: case.names.clone(),
        };
        let ours_run = Run {
            outcomes: ours_run.outcomes,
            names: case.names.clone(),
        };
        let expected = compare::normalised(&fork_run, &case.world, today, true);
        let actual = compare::normalised(&ours_run, &case.world, today, false);
        if compare::first_diff(&expected, &actual).is_some() {
            summary.failures.push(format!(
                "case {} after import:\n{}",
                case.case,
                compare::report(&script, &expected, &actual, 3)
            ));
        }
    }
    ours.stop().await;
    summary
}
