//! T1's half of T4: every stored case in `fixtures/wbd-diff/` (the
//! regression corpus and each minimised failure) replayed against IWillDo
//! alone, in process; its answers must equal the fork's recorded ones after
//! normalisation. No Docker.

use std::path::Path;

use iwilldo_wbd_diff::exec::Ours;
use iwilldo_wbd_diff::{fixtures, replay};

#[tokio::test]
async fn stored_cases_replay_against_iwilldo() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/wbd-diff");
    let cases = fixtures(&dir);
    assert!(!cases.is_empty(), "no cases in {}", dir.display());
    let ours = Ours::start().await;
    let mut failures = Vec::new();
    let mut steps = 0;
    for (name, fixture) in &cases {
        steps += fixture.script.steps.len();
        if let Some(report) = replay(&ours, fixture).await {
            failures.push(format!("{name}:\n{report}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} stored cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
    println!(
        "{} stored cases ({steps} steps) replayed identically",
        cases.len()
    );
}
