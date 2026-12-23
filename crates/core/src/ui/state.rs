//! B1b's state (ADR 0003 §Model: navigation, focus, selection, select mode,
//! editing, dialog, clipboard, overlays) and the device preferences it owns
//! the meaning of (persisted by `data` with `Store::SetPref`).

use std::collections::BTreeSet;

use iwilldo_domain::ops::{Position, TreePlacement};
use iwilldo_domain::{ChecklistParent, Id, LocalDate};

use crate::event::{Flow, MobileTab, PaneId, PlanMode, RowRef, Source, SplitDirection};
use crate::view_model::{EditKind, PaneSizesVm};

use super::capture::Picks;
use super::host::Host;
use super::placing::Placing;

/// What isn't persisted: focus, selection, the open editor, dialog and
/// overlay, the clipboard, the plan's period.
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
    /// Quick add's named task, until it has a place.
    pub(crate) placing: Option<Placing>,
    pub(crate) overlay: Option<Overlay>,
    pub(crate) clipboard: Option<Clipboard>,
    /// The task, template or occurrence the detail pane shows: the last one
    /// focused, opened or activated.
    pub(crate) detail: Option<RowRef>,
    /// The plan's period (`period`): a Monday, or the first of a month;
    /// `None` follows today.
    pub(crate) period: Option<LocalDate>,
    /// The main focus and selection while an overlay owns them.
    pub(crate) saved: Option<(Option<Focus>, Vec<RowRef>)>,
}

/// The focused row and the pane it is in.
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
        /// What was chosen by hand on the capture sheet.
        picks: Picks,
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
    pub const SPLIT: &str = "ui.split";
    pub const STASH_PANE: &str = "ui.stash_pane";
    pub const SOURCES_PANE: &str = "ui.sources_pane";
    pub const DETAIL_PANE: &str = "ui.detail_pane";
    pub const ZEN: &str = "ui.zen";
    /// Collapsed folders and projects of the tree (new ones start expanded).
    pub const COLLAPSED: &str = "ui.collapsed";
    /// Sections whose done tasks are folded.
    pub const FOLDED: &str = "ui.folded";
    pub const MOBILE_TAB: &str = "ui.mobile_tab";
    /// Sections quick add put tasks in, the last one first.
    pub const CAPTURE_PLACES: &str = "ui.capture_places";
}

/// The preferences this half reads, with their defaults.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Prefs {
    pub source: Source,
    pub plan_mode: PlanMode,
    pub split: SplitDirection,
    /// How this split and mode are laid out.
    pub arrangement: Arrangement,
    pub sizes: PaneSizesVm,
    /// The stash column beside the selected source.
    pub stash_pane: bool,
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
    let plan_mode = match h.pref(keys::PLAN_MODE).as_deref() {
        Some("week") => PlanMode::Week,
        Some("two_weeks") => PlanMode::TwoWeeks,
        Some("month") => PlanMode::Month,
        Some("today") => PlanMode::Today,
        _ if h.mobile() => PlanMode::TwoWeeks,
        _ => PlanMode::Today,
    };
    let split = match h.pref(keys::SPLIT).as_deref() {
        Some("stacked") => SplitDirection::Stacked,
        _ => SplitDirection::SideBySide,
    };
    Prefs {
        source: h
            .pref(keys::SOURCE)
            .and_then(|s| decode_source(&s))
            .unwrap_or(Source::Inbox),
        plan_mode,
        split,
        arrangement: arrangement(h, split, plan_mode),
        sizes: PaneSizesVm {
            tree: pane_size(h, PaneId::Tree),
            section: pane_size(h, PaneId::Section),
            stash: pane_size(h, PaneId::Stash),
            detail: pane_size(h, PaneId::Detail),
        },
        stash_pane: flag(keys::STASH_PANE, false),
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

fn plan_mode_name(mode: PlanMode) -> &'static str {
    match mode {
        PlanMode::Today => "today",
        PlanMode::Week => "week",
        PlanMode::TwoWeeks => "two_weeks",
        PlanMode::Month => "month",
    }
}

fn split_name(split: SplitDirection) -> &'static str {
    match split {
        SplitDirection::SideBySide => "side_by_side",
        SplitDirection::Stacked => "stacked",
    }
}

pub(crate) fn set_plan_mode(h: &mut dyn Host, mode: PlanMode) {
    h.set_pref(keys::PLAN_MODE, plan_mode_name(mode).to_owned());
}

pub(crate) fn set_split(h: &mut dyn Host, split: SplitDirection) {
    h.set_pref(keys::SPLIT, split_name(split).to_owned());
}

// ── arrangements (docs/layout.md §Arrangements) ──

/// How one split and plan mode is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Arrangement {
    pub sources: Flow,
    /// A month is a calendar: its days never turn, whatever this says.
    pub plan: Flow,
    /// The plan's share of the split, percent.
    pub plan_share: u32,
}

/// Every split with every plan mode, side by side first.
pub(crate) const ARRANGEMENTS: [(SplitDirection, PlanMode); 8] = [
    (SplitDirection::SideBySide, PlanMode::Today),
    (SplitDirection::SideBySide, PlanMode::Week),
    (SplitDirection::SideBySide, PlanMode::TwoWeeks),
    (SplitDirection::SideBySide, PlanMode::Month),
    (SplitDirection::Stacked, PlanMode::Today),
    (SplitDirection::Stacked, PlanMode::Week),
    (SplitDirection::Stacked, PlanMode::TwoWeeks),
    (SplitDirection::Stacked, PlanMode::Month),
];

const PANES: [PaneId; 4] = [PaneId::Tree, PaneId::Section, PaneId::Stash, PaneId::Detail];

const SOURCES_FLOW: &str = "sources_flow";
const PLAN_FLOW: &str = "plan_flow";
const PLAN_SHARE: &str = "plan_share";

/// `ui.<what>.<split>.<mode>`.
fn arrangement_key(what: &str, split: SplitDirection, mode: PlanMode) -> String {
    format!("ui.{what}.{}.{}", split_name(split), plan_mode_name(mode))
}

fn size_key(pane: PaneId) -> &'static str {
    match pane {
        PaneId::Tree => "ui.size.tree",
        PaneId::Section => "ui.size.section",
        PaneId::Stash => "ui.size.stash",
        PaneId::Detail => "ui.size.detail",
    }
}

/// A stored `down` or `across`.
fn flow(h: &dyn Host, key: &str) -> Option<Flow> {
    match h.pref(key)?.as_str() {
        "down" => Some(Flow::Down),
        "across" => Some(Flow::Across),
        _ => None,
    }
}

pub(crate) fn arrangement(h: &dyn Host, split: SplitDirection, mode: PlanMode) -> Arrangement {
    let key = |what| arrangement_key(what, split, mode);
    Arrangement {
        sources: flow(h, &key(SOURCES_FLOW)).unwrap_or(Flow::Across),
        plan: flow(h, &key(PLAN_FLOW)).unwrap_or(match split {
            SplitDirection::SideBySide => Flow::Down,
            SplitDirection::Stacked => Flow::Across,
        }),
        plan_share: h
            .pref(&key(PLAN_SHARE))
            .and_then(|s| s.parse().ok())
            .map_or(default_share(split, mode), clamp_share),
    }
}

/// The plan's share until the divider is moved: narrow for today, wider the
/// more days there are (docs/layout.md §The split).
fn default_share(split: SplitDirection, mode: PlanMode) -> u32 {
    match (split, mode) {
        (SplitDirection::SideBySide, PlanMode::Today) => 30,
        (SplitDirection::SideBySide, PlanMode::Week) => 40,
        (SplitDirection::SideBySide, PlanMode::TwoWeeks) => 55,
        (SplitDirection::SideBySide, PlanMode::Month) => 65,
        (SplitDirection::Stacked, PlanMode::Today) => 40,
        (SplitDirection::Stacked, PlanMode::Week | PlanMode::TwoWeeks) => 55,
        (SplitDirection::Stacked, PlanMode::Month) => 60,
    }
}

fn clamp_share(percent: u32) -> u32 {
    percent.clamp(15, 85)
}

/// Stores what is given of one arrangement. A month's plan has no direction
/// to store.
pub(crate) fn set_arrangement(
    h: &mut dyn Host,
    (split, mode): (SplitDirection, PlanMode),
    sources: Option<Flow>,
    plan: Option<Flow>,
    plan_share: Option<u32>,
) {
    let name = |flow| match flow {
        Flow::Down => "down",
        Flow::Across => "across",
    };
    for (what, value) in [
        (SOURCES_FLOW, sources.map(name).map(str::to_owned)),
        (
            PLAN_FLOW,
            plan.filter(|_| mode != PlanMode::Month)
                .map(name)
                .map(str::to_owned),
        ),
        (PLAN_SHARE, plan_share.map(|p| clamp_share(p).to_string())),
    ] {
        if let Some(value) = value {
            h.set_pref(&arrangement_key(what, split, mode), value);
        }
    }
}

/// Stores the current arrangement's share; `None` forgets it.
pub(crate) fn set_plan_share(h: &mut dyn Host, percent: Option<u32>) {
    let p = prefs(h);
    match percent {
        Some(_) => set_arrangement(h, (p.split, p.plan_mode), None, None, percent),
        None => forget(h, &arrangement_key(PLAN_SHARE, p.split, p.plan_mode)),
    }
}

/// The width the user dragged a pane to, in thousandths of the window.
fn pane_size(h: &dyn Host, pane: PaneId) -> Option<u32> {
    Some(clamp_size(h.pref(size_key(pane))?.parse().ok()?))
}

fn clamp_size(permille: u32) -> u32 {
    permille.clamp(50, 600)
}

pub(crate) fn set_pane_size(h: &mut dyn Host, pane: PaneId, permille: Option<u32>) {
    match permille {
        Some(p) => h.set_pref(size_key(pane), clamp_size(p).to_string()),
        None => forget(h, size_key(pane)),
    }
}

/// Every arrangement and pane size back to the defaults.
pub(crate) fn reset_arrangements(h: &mut dyn Host) {
    for (split, mode) in ARRANGEMENTS {
        for what in [SOURCES_FLOW, PLAN_FLOW, PLAN_SHARE] {
            forget(h, &arrangement_key(what, split, mode));
        }
    }
    for pane in PANES {
        forget(h, size_key(pane));
    }
}

/// Prefs can't be deleted: an empty one reads as the default. One that was
/// never set isn't written.
fn forget(h: &mut dyn Host, key: &str) {
    if h.pref(key).is_some_and(|v| !v.is_empty()) {
        h.set_pref(key, String::new());
    }
}

pub(crate) fn set_mobile_tab(h: &mut dyn Host, tab: MobileTab) {
    let value = match tab {
        MobileTab::Plan => "plan",
        MobileTab::Sources => "sources",
    };
    h.set_pref(keys::MOBILE_TAB, value.to_owned());
}
