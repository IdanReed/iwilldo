//! Events (ADR 0003 §Events): what shells report. Shells report gestures
//! and commands; the core decides what they mean (PLAN §2). Every id and
//! date crossing the FFI is a string (ids hyphenated lowercase UUIDs, dates
//! `YYYY-MM-DD`), so facet's Kotlin and Swift generators handle the types.
//!
//! Text the user types stays in the shell until it is submitted
//! ([`EditEvent::Submit`]); search and dialog filters are the exceptions,
//! sent on every keystroke.

use facet::Facet;
use serde::{Deserialize, Serialize};

// ───────────────────────────── row identity ─────────────────────────────

/// Which list shows a row. A task can appear in several lists at once (its
/// section, its day, the stash); the list decides what gestures mean
/// (`RemoveFromList` on a day row unschedules; on a section row it trashes).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum ListRef {
    Section {
        id: String,
    },
    Day {
        date: String,
    },
    Stash,
    /// The plan's overdue group (today mode).
    Overdue,
    Search,
    Trash,
    /// The sources pane's project tree.
    Tree,
    /// A task's or template's checklist in the detail pane (`parent` = its id).
    Checklist {
        parent: String,
    },
}

/// What a row is.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum ItemRef {
    Task {
        id: String,
    },
    Template {
        id: String,
    },
    /// A recurring occurrence not generated yet (greyed, read-only).
    Upcoming {
        template: String,
        date: String,
    },
    ChecklistItem {
        id: String,
    },
    Folder {
        id: String,
    },
    Project {
        id: String,
    },
    /// An empty list's slot (focus and drop target), or the end of a list.
    Placeholder,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct RowRef {
    pub list: ListRef,
    pub item: ItemRef,
}

/// Where a drag ended: on a row (`Top` = before it, `Bottom` = after it) or
/// on a list's header/container (`Top` = prepend, `Bottom` = append).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum DropAt {
    Row {
        row: RowRef,
        edge: Edge,
    },
    List {
        list: ListRef,
        edge: Edge,
    },
    /// A project in the sources tree (its first section).
    Project {
        id: String,
        edge: Edge,
    },
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum Edge {
    Top,
    Bottom,
}

/// Pointer modifiers: `range` = Shift-click, `toggle` = Ctrl/Cmd-click.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub range: bool,
    pub toggle: bool,
}

/// The left side's selection (PLAN §5 Layout). Today is a plan mode, not a
/// source.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum Source {
    Inbox,
    Stash,
    Project { id: String },
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum PlanMode {
    /// The overdue group, then today.
    Today,
    /// One column of seven days, Monday at the top.
    Week,
    /// Two such columns side by side, this week then the next.
    TwoWeeks,
    /// A calendar: seven weekday columns, one row per week.
    Month,
}

/// How the left side and the plan share the window.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum SplitDirection {
    /// The sources on the left, the plan on the right.
    SideBySide,
    /// The sources above, the plan below.
    Stacked,
}

/// Which way lists run inside a side of the split (docs/layout.md
/// §Arrangements).
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum Flow {
    /// One under the other.
    Down,
    /// One beside the other.
    Across,
}

/// The panes with a width of their own (docs/layout.md §Pane sizes).
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum PaneId {
    Tree,
    /// Every section column of the selected source.
    Section,
    Stash,
    Detail,
}

// ───────────────────────────── the command set ─────────────────────────────

/// Everything a key binding or menu item can trigger (ADR 0003 §Commands).
/// Commands act on the focused row or the selection, in the current view.
/// `iwilldo-config` maps keys to these by their serde name; the core's
/// [`CommandId::default_keys`] is the default keymap (the fork's keys, plus
/// PLAN §5's new ones).
#[derive(
    Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum CommandId {
    // focus and selection
    FocusDown,
    FocusUp,
    FocusLeft,
    FocusRight,
    ExtendDown,
    ExtendUp,
    ToggleSelect,
    /// The fork's Esc chain: clear the selection → cancel a pending cut →
    /// close the open pane/dialog → clear focus.
    Escape,
    /// Enter: edit a task/template title, select a project source, collapse
    /// or expand a folder, open a search hit.
    Open,
    // moves (Ctrl-hjkl)
    MoveDown,
    MoveUp,
    MoveLeft,
    MoveRight,
    // create and edit
    NewBelow,
    NewAbove,
    EditTitle,
    EditDescription,
    AddChecklistItem,
    QuickAdd,
    // state
    ToggleDone,
    NatureRed,
    NatureGreen,
    NatureUnknown,
    // planning
    PickDate,
    ScheduleToday,
    Unschedule,
    Stash,
    MoveToProject,
    ConvertToTemplate,
    Assign,
    RollOverdue,
    // removal
    /// The fork's `d`: trash from a section, unschedule from a day, unstash
    /// from the stash, delete a template/checklist item/folder/project,
    /// purge from the trash.
    RemoveFromList,
    /// The fork's `Ctrl-Backspace`: trash the task whatever the row.
    Trash,
    RestoreFromTrash,
    // clipboard and history
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    // views
    Search,
    ActionMenu,
    Help,
    ToggleStash,
    ToggleDetail,
    ToggleSources,
    ToggleZen,
    /// Today → week → 2 weeks → month → today.
    TogglePlanMode,
    PlanToday,
    PlanWeek,
    PlanTwoWeeks,
    PlanMonth,
    /// Side by side ⇄ stacked.
    ToggleSplit,
    GrowPlan,
    ShrinkPlan,
    /// The mode's default share again.
    ResetSplit,
    /// Turn the selected source's lists: under each other or side by side,
    /// for the current split and plan mode.
    RotateSources,
    /// Turn the plan's days likewise.
    RotatePlan,
    PrevWeek,
    NextWeek,
    ThisWeek,
    ToggleYours,
    OpenTrash,
    OpenSettings,
    Sync,
    /// Fold or unfold the focused section's done tasks (what
    /// `PointerEvent::ToggleExpanded` with the section's id does).
    ToggleDoneFold,
}

impl CommandId {
    /// Every command, in help order.
    pub const ALL: &'static [CommandId] = &[
        CommandId::FocusDown,
        CommandId::FocusUp,
        CommandId::FocusLeft,
        CommandId::FocusRight,
        CommandId::ExtendDown,
        CommandId::ExtendUp,
        CommandId::ToggleSelect,
        CommandId::Escape,
        CommandId::Open,
        CommandId::MoveDown,
        CommandId::MoveUp,
        CommandId::MoveLeft,
        CommandId::MoveRight,
        CommandId::NewBelow,
        CommandId::NewAbove,
        CommandId::EditTitle,
        CommandId::EditDescription,
        CommandId::AddChecklistItem,
        CommandId::QuickAdd,
        CommandId::ToggleDone,
        CommandId::NatureRed,
        CommandId::NatureGreen,
        CommandId::NatureUnknown,
        CommandId::PickDate,
        CommandId::ScheduleToday,
        CommandId::Unschedule,
        CommandId::Stash,
        CommandId::MoveToProject,
        CommandId::ConvertToTemplate,
        CommandId::Assign,
        CommandId::RollOverdue,
        CommandId::RemoveFromList,
        CommandId::Trash,
        CommandId::RestoreFromTrash,
        CommandId::Copy,
        CommandId::Cut,
        CommandId::Paste,
        CommandId::Undo,
        CommandId::Redo,
        CommandId::Search,
        CommandId::ActionMenu,
        CommandId::Help,
        CommandId::ToggleStash,
        CommandId::ToggleDetail,
        CommandId::ToggleSources,
        CommandId::ToggleZen,
        CommandId::TogglePlanMode,
        CommandId::PlanToday,
        CommandId::PlanWeek,
        CommandId::PlanTwoWeeks,
        CommandId::PlanMonth,
        CommandId::ToggleSplit,
        CommandId::GrowPlan,
        CommandId::ShrinkPlan,
        CommandId::ResetSplit,
        CommandId::RotateSources,
        CommandId::RotatePlan,
        CommandId::PrevWeek,
        CommandId::NextWeek,
        CommandId::ThisWeek,
        CommandId::ToggleYours,
        CommandId::OpenTrash,
        CommandId::OpenSettings,
        CommandId::Sync,
        CommandId::ToggleDoneFold,
    ];

    /// The default keymap (keys in `iwilldo-config` syntax: `ctrl-`,
    /// `shift-`, `alt-` prefixes; named keys `enter`, `escape`, `space`,
    /// `backspace`, `up`, `down`, `left`, `right`, `tab`). Uppercase
    /// letters mean Shift. The GUI also binds `ctrl-z`/`ctrl-shift-z`.
    pub fn default_keys(self) -> &'static [&'static str] {
        use CommandId::*;
        match self {
            FocusDown => &["j", "down"],
            FocusUp => &["k", "up"],
            FocusLeft => &["h", "left"],
            FocusRight => &["l", "right"],
            ExtendDown => &["J", "shift-down"],
            ExtendUp => &["K", "shift-up"],
            ToggleSelect => &["ctrl-space"],
            Escape => &["escape"],
            Open => &["enter"],
            MoveDown => &["ctrl-j", "ctrl-down"],
            MoveUp => &["ctrl-k", "ctrl-up"],
            MoveLeft => &["ctrl-h", "ctrl-left"],
            MoveRight => &["ctrl-l", "ctrl-right"],
            NewBelow => &["o"],
            NewAbove => &["O"],
            EditTitle => &["i"],
            EditDescription => &["e"],
            AddChecklistItem => &["c"],
            QuickAdd => &["ctrl-a"],
            ToggleDone => &["space"],
            NatureRed => &["1"],
            NatureGreen => &["2"],
            NatureUnknown => &["3"],
            PickDate => &["s"],
            ScheduleToday => &["t"],
            Unschedule => &["r"],
            Stash => &["S"],
            MoveToProject => &["m"],
            ConvertToTemplate => &["T"],
            Assign => &["@"],
            RollOverdue => &["R"],
            RemoveFromList => &["d", "x", "backspace"],
            Trash => &["ctrl-backspace"],
            RestoreFromTrash => &["U"],
            Copy => &["ctrl-c", "y"],
            Cut => &["ctrl-x"],
            Paste => &["ctrl-v", "p"],
            Undo => &["u", "ctrl-z"],
            Redo => &["ctrl-r", "ctrl-shift-z"],
            Search => &["/"],
            ActionMenu => &["a"],
            Help => &["?"],
            ToggleStash => &["\\"],
            ToggleDetail => &["v"],
            ToggleSources => &["P"],
            ToggleZen => &["z"],
            TogglePlanMode => &["w"],
            PlanToday => &["g d"],
            PlanWeek => &["g w"],
            PlanTwoWeeks => &["g 2"],
            PlanMonth => &["g m"],
            ToggleSplit => &["|"],
            GrowPlan => &["<"],
            ShrinkPlan => &[">"],
            ResetSplit => &["="],
            RotateSources => &["g l"],
            RotatePlan => &["g p"],
            PrevWeek => &["["],
            NextWeek => &["]"],
            ThisWeek => &["."],
            ToggleYours => &["Y"],
            OpenTrash => &["g t"],
            OpenSettings => &["g s"],
            Sync => &["ctrl-s"],
            ToggleDoneFold => &["D"],
        }
    }
}

// ───────────────────────────── events ─────────────────────────────

/// What the shell knows about its platform, sent once with `Start`.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PlatformInfo {
    pub kind: PlatformKind,
    /// A random per-process id (desktop processes share one replica, so each
    /// needs its own HLC node for ids it mints).
    pub process_node: u64,
    /// Where the shell can write files the core asks for (the unsynced
    /// export on a dataset change).
    pub files_dir: String,
    pub system_dark: bool,
    /// The app version, for Settings → About.
    pub app_version: String,
    /// Debug builds accept a server URL and OIDC issuer override (PLAN §4).
    pub debug: bool,
    /// The quick-add popup (`iwilldo-desktop --quick-add`, `iwilldo add`, a
    /// share target): no plan or sources, just capture.
    pub capture_only: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum PlatformKind {
    Tui,
    Desktop,
    Android,
    Ios,
}

#[derive(Facet, Serialize, Deserialize, Debug)]
#[repr(C)]
pub enum Event {
    App(AppEvent),
    Command {
        command: CommandId,
    },
    Pointer(PointerEvent),
    Edit(EditEvent),
    Nav(NavEvent),
    Dialog(DialogEvent),
    Settings(SettingsEvent),
    /// Quick capture (PLAN §5 syntax): create from one line.
    Capture {
        text: String,
    },
    Widget(WidgetEvent),

    // ── internal: last, so shell-visible variant indices never shift ──
    #[serde(skip)]
    #[facet(skip)]
    Internal(#[facet(opaque)] Box<crate::Internal>),
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum AppEvent {
    Start {
        platform: PlatformInfo,
    },
    /// The app came to the screen (mobile) or the window got focus.
    Foreground,
    Background,
    SystemTheme {
        dark: bool,
    },
    /// The SSE stream named a space that changed (`EventHint`).
    ServerHint {
        space: String,
        seq: u64,
    },
    /// Another desktop process wrote the shared replica.
    ReplicaChanged,
    /// Background sync (WorkManager, BGAppRefresh, a desktop timer).
    BackgroundSync,
    /// The event stream (`Platform::ListenEvents`) was refused (401/403):
    /// its token went stale (the server ends a stream when its token
    /// expires). The core refreshes the token and listens again.
    EventsRefused,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum PointerEvent {
    /// Click or tap: focus (plain), extend (range) or toggle (toggle) the
    /// selection; in mobile select mode a plain tap toggles.
    Click { row: RowRef, modifiers: Modifiers },
    /// Double click, or a tap on a row's body on mobile: open the detail.
    Activate { row: RowRef },
    /// The done checkbox of a row.
    ToggleDone { row: RowRef },
    /// A drag of `rows` (the dragged row, or the selection it belongs to)
    /// ended at `at`: one event per gesture.
    Drop { rows: Vec<RowRef>, at: DropAt },
    /// A swipe on a mobile row: opens the schedule sheet for it.
    Swipe { row: RowRef },
    /// Collapse or expand a folder or a project in the tree.
    ToggleExpanded { id: String },
    /// Run `command` on `row` without moving the focus or touching the
    /// selection (mobile context menus, the detail's buttons).
    Run { row: RowRef, command: CommandId },
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum EditEvent {
    /// Save the open editor's text (`ViewModel::editing`).
    Submit {
        text: String,
    },
    /// Save and open the next editor of the same kind (Enter in a checklist
    /// item, `o` chains on mobile).
    SubmitAndNext {
        text: String,
    },
    Cancel,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum NavEvent {
    SelectSource {
        source: Source,
    },
    SetPlanMode {
        mode: PlanMode,
    },
    /// Side by side or stacked (a shell applying its configured start layout;
    /// `ToggleSplit` switches).
    SetSplit {
        split: SplitDirection,
    },
    /// The divider was dragged: the plan's share of the split in percent
    /// (clamped; kept per mode and direction on this device).
    SetPlanShare {
        percent: u32,
    },
    /// Show the week (or, in month mode, the month) containing `date`.
    ShowWeek {
        date: String,
    },
    OpenSearch,
    /// Every keystroke of the search box.
    SearchQuery {
        query: String,
    },
    OpenTrash,
    OpenSettings,
    /// Open the detail pane for a row (mobile: push the detail screen).
    OpenDetail {
        row: RowRef,
    },
    /// System back / close the top pane, dialog or screen.
    Back,
    /// Mobile select mode (toolbar button).
    SelectMode {
        on: bool,
    },
    /// Mobile destinations (PLAN §5): `Plan` or `Sources`.
    SetMobileTab {
        tab: MobileTab,
    },
    /// A pane's edge was dragged: its width in thousandths of the window's
    /// (clamped; kept on this device). `None` forgets it (a double click).
    SetPaneSize {
        pane: PaneId,
        permille: Option<u32>,
    },
    /// While a new task is being placed (`ViewModel::placing`): put it in
    /// `list` (a click on a list's header or empty space, or on a day). A
    /// tree entry or a row is placed by an ordinary `PointerEvent::Click`.
    PlaceIn {
        list: ListRef,
    },
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum MobileTab {
    Plan,
    Sources,
}

/// Answers to the open dialog (`ViewModel::dialog`).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum DialogEvent {
    /// Pick the choice at `index` of a list dialog (project picker, action
    /// menu, schedule sheet, assignee list, space switcher).
    Choose {
        index: u32,
    },
    /// The list dialog's filter text (every keystroke).
    Filter {
        text: String,
    },
    /// The date picker's answer (`None` = clear the date).
    Date {
        date: Option<String>,
    },
    /// The repeat-rule editor's answer.
    Rule {
        rule: RuleSpec,
    },
    /// The project editor's answer.
    Project {
        form: ProjectForm,
    },
    Confirm,
    Cancel,
    /// The capture sheet's "when" (`CaptureWhenVm::when`, sent back as it
    /// is), or a day from its picker as `Day`.
    CaptureWhen {
        when: CaptureWhen,
    },
    /// The capture sheet's "where" (`CapturePlaceVm::section`).
    CaptureWhere {
        section: String,
    },
    /// The text in the capture sheet's "where" field (every keystroke;
    /// `Filter` is the name).
    CaptureFilter {
        text: String,
    },
    /// An arrow key in the capture sheet: choose the next or the previous
    /// entry of a part.
    CaptureStep {
        part: CapturePart,
        forward: bool,
    },
}

/// When the capture sheet's task is for.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum CaptureWhen {
    NoDay,
    /// `YYYY-MM-DD`.
    Day {
        date: String,
    },
    /// "Another day…": opens the sheet's date picker, or closes it.
    PickDay,
    Stash,
}

/// The parts of the capture sheet the arrow keys choose in.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum CapturePart {
    When,
    Place,
}

/// What the repeat-rule editor produces (the core builds the RRULE).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RuleSpec {
    pub freq: RuleFreq,
    pub interval: u32,
    /// Weekly: 0 = Monday … 6 = Sunday.
    pub weekdays: Vec<u32>,
    /// Monthly: day of month 1..=31; yearly: with `month`.
    pub month_day: Option<u32>,
    pub month: Option<u32>,
    pub end: RuleEnd,
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum RuleFreq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum RuleEnd {
    Never,
    Count { count: u32 },
    Until { date: String },
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ProjectForm {
    pub title: String,
    pub icon: String,
    /// A preset key or `#rrggbb`; empty for none.
    pub color: String,
    /// A member's user id; empty for a shared project.
    pub default_assignee: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum SettingsEvent {
    SignIn,
    SignOut,
    /// Debug builds: the server and the OIDC issuer (PLAN §4).
    SetServer {
        url: String,
        issuer: String,
    },
    SwitchSpace {
        space: String,
    },
    CreateSpace {
        name: String,
    },
    RenameSpace {
        name: String,
    },
    /// Owner only; asks for confirmation.
    DeleteSpace,
    Invite {
        username: String,
    },
    CancelInvite {
        username: String,
    },
    /// Owner only; asks for confirmation.
    RemoveMember {
        user: String,
    },
    SetProfile {
        name: String,
        color: String,
    },
    CreateToken {
        name: String,
    },
    /// Asks for confirmation.
    RevokeToken {
        agent: String,
    },
    /// Hide a just-minted token (it is shown once).
    DismissToken,
    SetTheme {
        theme: ThemeChoice,
    },
    SyncNow,
    /// Put the just-minted token (`SettingsVm.new_token`) on the clipboard
    /// (`Platform::CopyText`).
    CopyToken,
    /// Use a colour theme. It becomes the device's dark or light one, and
    /// `ThemeChoice` follows it; `SetTheme { System }` goes back to
    /// switching between the two.
    SetPalette {
        name: PaletteName,
    },
    /// One split and plan mode's arrangement; `None` leaves a value alone.
    SetArrangement {
        split: SplitDirection,
        mode: PlanMode,
        sources: Option<Flow>,
        plan: Option<Flow>,
        plan_share: Option<u32>,
    },
    /// Every arrangement and pane size back to the defaults.
    ResetArrangements,
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

/// The colour themes, dark ones first (`palette::is_dark`).
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum PaletteName {
    ClaudeDark,
    GruvboxDark,
    VsCodeDark,
    TokyoNight,
    CatppuccinMocha,
    ClaudeLight,
    GruvboxLight,
    GithubLight,
}

/// Actions from a home-screen widget (the Android Glance Today widget).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum WidgetEvent {
    ToggleDone { task: String },
    Refresh,
}
