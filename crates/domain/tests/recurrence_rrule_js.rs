//! Expansion parity with the fork's rrule@2.8.1: `recurrence_rrule_js/
//! cases.json` holds what rrule.js expands for each rule, start and range
//! the way the fork expands daily-or-coarser rules (regenerate with
//! `recurrence_rrule_js/generate.cjs`). T4 diffs generation against the fork,
//! so every rule IWillDo accepts must expand to the same dates.

use iwilldo_domain::recurrence::occurrences;
use iwilldo_domain::{Assignee, Creator, Home, Id, LocalDate, Nature, Template};
use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    rule: String,
    start: LocalDate,
    from: LocalDate,
    to: LocalDate,
    dates: Vec<LocalDate>,
}

fn template(rule: &str, start: LocalDate) -> Template {
    Template {
        id: Id::NIL,
        title: "t".into(),
        description: String::new(),
        rule: rule.into(),
        start,
        home: Home {
            section: Id::NIL,
            key: "a0".into(),
        },
        nature: Nature::Unknown,
        assignee: Assignee::Unset,
        checkpoint: start,
        created_at: 0,
        created_by: Creator::default(),
    }
}

#[test]
fn expands_like_rrule_js() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("recurrence_rrule_js/cases.json")).unwrap();
    assert!(cases.len() > 1000, "{}", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let got = occurrences(&template(&case.rule, case.start), case.from, case.to)
            .unwrap_or_else(|e| panic!("{:?}: {e}", case.rule));
        if got != case.dates {
            failures.push(format!(
                "{:?} start {} in {}..={}:\n  rrule.js {:?}\n  ours     {:?}",
                case.rule, case.start, case.from, case.to, case.dates, got
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[derive(Deserialize)]
struct Text {
    rule: String,
    text: String,
}

/// `rule_text` is rrule.js's `toText()` (the fork's `taskTemplateRuleText`),
/// including rules IWillDo rejects, which it still describes.
#[test]
fn describes_rules_like_rrule_js() {
    let texts: Vec<Text> =
        serde_json::from_str(include_str!("recurrence_rrule_js/texts.json")).unwrap();
    assert!(texts.len() > 60, "{}", texts.len());
    let failures: Vec<String> = texts
        .iter()
        .filter_map(|t| {
            let ours = iwilldo_domain::recurrence::rule_text(&t.rule);
            (ours != t.text)
                .then(|| format!("{:?}: rrule.js {:?}, ours {:?}", t.rule, t.text, ours))
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
