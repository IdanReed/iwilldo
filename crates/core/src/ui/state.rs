//! B1b's state (ADR 0003 §Model: navigation, focus, selection, select mode,
//! editing, dialog, clipboard, overlays) and the device preferences it owns
//! the meaning of (persisted by `data` with `Store::SetPref`).

use std::collections::BTreeSet;

use iwilldo_domain::ops::{Position, TreePlacement};
use iwilldo_domain::{ChecklistParent, Id, LocalDate};

use crate::event::{MobileTab, PlanMode, RowRef, Source};
use crate::view_model::EditKind;

use super::host::Host;

/// What isn't persisted: focus, selection, the open editor, dialog and
/// overlay, the clipboard, the plan's week.
#[derive(Default, Debug)]
pub struct Ui {
    pub(crate) focus: Option<Focus>,
    /// Explicitly selected rows (Shift/Ctrl-click, `J`/`K`, `Ctrl-Space`,
    /// mobile select mode). Commands act on the selection, else the focus.
    pub(crate) selection: Vec<RowRef>,
    pub(crate) anchor: Option<RowRef>,
    pub(crate) select_mode: bool,
    pub(crate) editing: Option<Editing>,
    pub(crate) dialog: Option<Dialog>,
    pub(crate) overlay: Option<Overlay>,
    pub(crate) clipboard: Option<Clipboard>,
    /// The task, template or occurrence the detail pane shows: the last one
    /// focused, opened or activated.
    pub(crate) detail: Option<RowRef>,
    /// The Monday the 2-week plan starts on; `None` follows this week.
    pub(crate) plan_from: Option<LocalDate>,
    /// Where `ToggleStash` returns to.
    pub(crate) previous_source: Option<Source>,
    /// The main focus and selection while an overlay owns them.
    pub(crate) saved: Option<(Option<Focus>, Vec<RowRef>)>,
}

/// The focused row and the pane it is in (the Today source's day list and
/// the plan's today column show the same rows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Focus {
    pub row: RowRef,
    pub pane: Pane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Pane {
    Sources,
    Plan,
    Detail,
    Overlay,
}

/// The open editor.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Editing {
    pub kind: EditKind,
    pub row: RowRef,
    pub text: String,
    pub error: Option<String>,
    pub target: EditTarget,
    /// Where the focus goes back to on cancel.
    pub pane: Pane,
}

/// What a submitted editor writes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EditTarget {
    TaskTitle(Id),
    TemplateTitle(Id),
    TaskDescription(Id),
    TemplateDescription(Id),
    NewTask(NewTaskAt),
    ChecklistText(Id),
    NewChecklistItem {
        parent: ChecklistParent,
        position: Position,
    },
    ProjectTitle(Id),
    FolderTitle(Id),
    SectionTitle(Id),
    NewSection {
        project: Id,
        position: Position,
    },
    NewProject(TreePlacement),
    NewFolder(TreePlacement),
    Capture,
}

/// Where a new task goes, and which list shows it afterwards.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NewTaskAt {
    /// `None`: the inbox.
    pub section: Option<Id>,
    pub position: Position,
    pub day: Option<(LocalDate, Position)>,
    pub stash: Option<Position>,
    /// The list the new row is focused in.
    pub list: crate::event::ListRef,
}

/// The open dialog.
#[derive(Clone, Debug)]
pub(crate) enum Dialog {
    /// The date picker for `rows` (`sheet`: the mobile schedule sheet's
    /// "Pick date…", which drops instead of scheduling).
    Date {
        rows: Vec<RowRef>,
        sheet: bool,
        /// The last typed date the core couldn't read.
        error: Option<String>,
    },
    /// The project picker (move tasks and templates).
    Projects {
        rows: Vec<RowRef>,
        filter: String,
        highlighted: u32,
    },
    /// "Move to…" for tree nodes: the top level, folders and projects.
    TreeParent {
        node: Id,
        filter: String,
        highlighted: u32,
    },
    /// The action menu (`a`) for `rows`.
    Actions {
        rows: Vec<RowRef>,
        highlighted: u32,
    },
    Assignee {
        rows: Vec<RowRef>,
        highlighted: u32,
    },
    /// The mobile schedule sheet for one row.
    Sheet {
        row: RowRef,
        highlighted: u32,
    },
    /// The repeat-rule editor: convert a task, or edit a template's rule.
    Rule {
        target: RuleTarget,
        rule: crate::event::RuleSpec,
        error: Option<String>,
    },
    /// The project form (`None`: a new project at `placement`).
    Project {
        project: Option<Id>,
        placement: Option<TreePlacement>,
        form: crate::event::ProjectForm,
    },
    Confirm(ConfirmRequest),
    /// The quick-add preview (with `Editing { kind: Capture }`).
    Capture {
        text: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleTarget {
    Task(Id),
    Template(Id),
}

/// One of ui's confirmations (data's settings confirmations are
/// `data::confirm_dialog`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ConfirmRequest {
    pub title: String,
    pub message: String,
    pub confirm: String,
    pub destructive: bool,
    pub action: ConfirmAction,
}

/// What a confirmed dialog does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ConfirmAction {
    /// Delete trashed tasks forever.
    Purge(Vec<Id>),
    DeleteProject(Id),
    DeleteFolder(Id),
    DeleteSection(Id),
}

/// A full-screen view over the panes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Overlay {
    Search {
        query: String,
        results: Vec<Id>,
        more: bool,
    },
    Trash,
    Settings,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClipMode {
    Copy,
    Cut,
}

/// Copied or cut rows (in display order).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clipboard {
    pub mode: ClipMode,
    pub rows: Vec<RowRef>,
}

// ───────────────────────────── preferences ─────────────────────────────

/// Pref keys (values are plain strings; ids comma-separated).
pub(crate) mod keys {
    pub const SOURCE: &str = "ui.source";
    pub const PLAN_MODE: &str = "ui.plan_mode";
    pub const SOURCES_PANE: &str = "ui.sources_pane";
    pub const DETAIL_PANE: &str = "ui.detail_pane";
    pub const ZEN: &str = "ui.zen";
    /// Collapsed folders and projects of the tree (new ones start expanded).
    pub const COLLAPSED: &str = "ui.collapsed";
    /// Sections whose done tasks are folded.
    pub const FOLDED: &str = "ui.folded";
    pub const MOBILE_TAB: &str = "ui.mobile_tab";
}

/// The preferences this half reads, with their defaults.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Prefs {
    pub source: Source,
    pub plan_mode: PlanMode,
    pub sources_pane: bool,
    pub detail_pane: bool,
    pub zen: bool,
    pub collapsed: BTreeSet<Id>,
    pub folded: BTreeSet<Id>,
    pub mobile_tab: MobileTab,
}

pub(crate) fn prefs(h: &dyn Host) -> Prefs {
    let flag = |key: &str, default: bool| match h.pref(key).as_deref() {
        Some("1") => true,
        Some("0") => false,
        _ => default,
    };
    Prefs {
        source: h
            .pref(keys::SOURCE)
            .and_then(|s| decode_source(&s))
            .unwrap_or(Source::Inbox),
        plan_mode: match h.pref(keys::PLAN_MODE).as_deref() {
            Some("week") => PlanMode::Week,
            Some("two_weeks") => PlanMode::TwoWeeks,
            Some("month") => PlanMode::Month,
            _ => PlanMode::Today,
        },
        sources_pane: flag(keys::SOURCES_PANE, true),
        detail_pane: flag(keys::DETAIL_PANE, false),
        zen: flag(keys::ZEN, false),
        collapsed: ids(h.pref(keys::COLLAPSED)),
        folded: ids(h.pref(keys::FOLDED)),
        mobile_tab: match h.pref(keys::MOBILE_TAB).as_deref() {
            Some("sources") => MobileTab::Sources,
            _ => MobileTab::Plan,
        },
    }
}

fn ids(value: Option<String>) -> BTreeSet<Id> {
    value
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect()
}

pub(crate) fn encode_ids(ids: &BTreeSet<Id>) -> String {
    ids.iter().map(Id::to_string).collect::<Vec<_>>().join(",")
}

pub(crate) fn set_flag(h: &mut dyn Host, key: &str, on: bool) {
    h.set_pref(key, if on { "1" } else { "0" }.to_owned());
}

pub(crate) fn encode_source(source: &Source) -> String {
    match source {
        Source::Inbox => "inbox".to_owned(),
        Source::Stash => "stash".to_owned(),
        Source::Project { id } => format!("project:{id}"),
    }
}

pub(crate) fn decode_source(value: &str) -> Option<Source> {
    Some(match value {
        "inbox" => Source::Inbox,
        "stash" => Source::Stash,
        other => Source::Project {
            id: other.strip_prefix("project:")?.to_owned(),
        },
    })
}

pub(crate) fn set_source(h: &mut dyn Host, source: &Source) {
    h.set_pref(keys::SOURCE, encode_source(source));
}

pub(crate) fn set_plan_mode(h: &mut dyn Host, mode: PlanMode) {
    let value = match mode {
        PlanMode::TwoWeeks => "two_weeks",
        PlanMode::Today => "today",
        PlanMode::Week => "week",
        PlanMode::Month => "month",
    };
    h.set_pref(keys::PLAN_MODE, value.to_owned());
}

pub(crate) fn set_mobile_tab(h: &mut dyn Host, tab: MobileTab) {
    let value = match tab {
        MobileTab::Plan => "plan",
        MobileTab::Sources => "sources",
    };
    h.set_pref(keys::MOBILE_TAB, value.to_owned());
}
