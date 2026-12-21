//! Normalising two runs of a script and finding where they differ.

use iwilldo_domain::LocalDate;
use similar::TextDiff;

use crate::exec::Run;
use crate::normalise::{Normaliser, fork_to_iwilldo};
use crate::script::{Outcome, Script, Step, World};

/// The run's answers, normalised; `fork` rewrites the fork's answers to
/// IWillDo's under the deviations first.
pub fn normalised(run: &Run, world: &World, today: LocalDate, fork: bool) -> Vec<Outcome> {
    let emails = ["email.owner", "email.partner"]
        .iter()
        .filter_map(|k| Some((world.vars.get(*k)?.clone(), format!("<{k}>"))))
        .collect();
    let mut n = Normaliser::new(run.names.clone(), emails, today);
    run.outcomes
        .iter()
        .map(|o| {
            let o = if fork { fork_to_iwilldo(o) } else { o.clone() };
            n.outcome(&o)
        })
        .collect()
}

/// The first step whose answers differ (or the shorter length).
pub fn first_diff(expected: &[Outcome], actual: &[Outcome]) -> Option<usize> {
    expected
        .iter()
        .zip(actual)
        .position(|(a, b)| a != b)
        .or_else(|| (expected.len() != actual.len()).then(|| expected.len().min(actual.len())))
}

fn label(step: Option<&Step>) -> String {
    match step {
        Some(Step::Mcp { tool, .. }) => format!("mcp {tool}"),
        Some(Step::Rest { method, path, .. }) => format!("rest {method} {path}"),
        Some(Step::Raw { .. }) => "raw /api/mcp".to_owned(),
        None => "(missing)".to_owned(),
    }
}

fn pretty(outcome: Option<&Outcome>) -> String {
    match outcome {
        Some(Outcome::Tool { is_error, text }) => format!("isError: {is_error}\n{text}\n"),
        Some(other) => serde_json::to_string_pretty(other).unwrap_or_default() + "\n",
        None => "(no answer)\n".to_owned(),
    }
}

/// A unified diff of every differing step (at most `limit`).
pub fn report(script: &Script, expected: &[Outcome], actual: &[Outcome], limit: usize) -> String {
    let mut out = String::new();
    let steps = expected.len().max(actual.len());
    let mut shown = 0;
    for i in 0..steps {
        if expected.get(i) == actual.get(i) {
            continue;
        }
        if shown == limit {
            out.push_str("… more differing steps\n");
            break;
        }
        shown += 1;
        let (a, b) = (pretty(expected.get(i)), pretty(actual.get(i)));
        out.push_str(&format!(
            "--- step {} ({})\n",
            i + 1,
            label(script.steps.get(i))
        ));
        out.push_str(
            &TextDiff::from_lines(&a, &b)
                .unified_diff()
                .context_radius(2)
                .header("fork", "iwilldo")
                .to_string(),
        );
    }
    out
}
