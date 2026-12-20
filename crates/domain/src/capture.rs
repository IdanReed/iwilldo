//! Quick capture (PLAN §5, new in IWillDo): one line, parsed the same in
//! every shell, `iwilldo add`, the widgets and the share targets:
//!
//! `title @today|@tomorrow|@mon..@sun|@YYYY-MM-DD #project[/section] !r|!g +stash`
//!
//! - Tokens may appear anywhere; everything else, in order and with single
//!   spaces, is the title. A token that doesn't parse stays in the title and
//!   adds a warning.
//! - `@mon`…`@sun`: the next such day after today (today itself is `@today`).
//! - `#project` matches a project title case-insensitively, exact match
//!   first, then a unique prefix; `/section` likewise within it; quotes
//!   allow spaces (`#"Home stuff"/Week`). No section: the project's first.
//! - `!r` red (must), `!g` green (nice); `+stash` stashes.
//! - No `#`: the inbox. An empty title is an error.

use crate::date::LocalDate;
use crate::error::DomainResult;
use crate::ids::Id;
use crate::model::Nature;
use crate::ops::NewTask;
use crate::space::SpaceData;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capture {
    pub title: String,
    pub date: Option<LocalDate>,
    /// The resolved section (`None` = inbox).
    pub section: Option<Id>,
    pub nature: Option<Nature>,
    pub stash: bool,
    /// Human-readable notes about tokens that didn't parse or match.
    pub warnings: Vec<String>,
}

pub fn parse_capture(input: &str, today: LocalDate, space: &SpaceData) -> DomainResult<Capture> {
    let _ = (input, today, space);
    todo!("A-domain")
}

impl Capture {
    /// The task to create: appended to its section, day and stash.
    pub fn into_new_task(self) -> NewTask {
        let _ = self;
        todo!("A-domain")
    }
}
