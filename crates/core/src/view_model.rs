//! View models (ADR 0003 §View models). Everything is pre-formatted: labels,
//! dates, counts, colours (preset keys or `#rrggbb`), enabled flags. Shells
//! lay them out (TUI/GUI: sources | plan | detail panes, docs/layout.md; mobile: Plan and
//! Sources destinations, the plan as one list with sticky day headers) and
//! never decide what to show. Shell-visible types use only structs, enums,
//! `Vec`, `Option`, strings, integers and booleans.
//!
//! Every screen's view model is snapshot-tested with insta and exported to
//! `fixtures/viewmodels/<screen>__<case>.json`; the shells' screenshot tests
//! render those fixtures (PLAN §6, fixture contract).

use facet::Facet;
use serde::{Deserialize, Serialize};

use crate::event::{
    CaptureWhen, CommandId, Flow, ListRef, MobileTab, PaletteName, PlanMode, RowRef, Source,
    SplitDirection, ThemeChoice,
};

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ViewModel {
    pub phase: Phase,
    pub theme: ThemeVm,
    /// Who is signed in, without opening Settings (`sync` has the state).
    pub account: AccountSummaryVm,
    /// The first screen's text (`Phase::Welcome` only).
    pub welcome: Option<WelcomeVm>,
    /// The current space and the others the user can switch to.
    pub space: Option<SpaceVm>,
    pub sources: SourcesVm,
    pub plan: PlanVm,
    /// The detail pane (`v`), or the mobile detail screen.
    pub detail: Option<DetailVm>,
    /// The open editor, if any: the shell shows a text field (one line or
    /// multi-line) seeded with `text` and answers `EditEvent::Submit`.
    pub editing: Option<EditingVm>,
    pub dialog: Option<DialogVm>,
    /// A named new task looking for its section (docs/layout.md §Quick
    /// add): the panes stay live and one list or entry is the `target`.
    pub placing: Option<PlacingVm>,
    /// A full-screen view over the panes (search, trash, settings, help).
    pub overlay: Option<OverlayVm>,
    pub layout: LayoutVm,
    pub selection: SelectionVm,
    pub sync: SyncVm,
    /// A transient message, with an undo button after destructive actions
    /// and moves (PLAN §5: "an undo snackbar follows every destructive
    /// action or move").
    pub toast: Option<ToastVm>,
    /// The Today widget's content (also sent with `Widgets::Update`).
    pub widget: TodayWidgetVm,
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum Phase {
    /// The replica is loading.
    Loading,
    /// Loaded, no account and no local data: the welcome / sign-in screen.
    Welcome,
    Ready,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AccountSummaryVm {
    /// The user's name, email and colour, as `SettingsVm::account`.
    pub account: AccountVm,
    pub server_url: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WelcomeVm {
    pub title: String,
    pub message: String,
    /// The button (`SettingsEvent::SignIn`).
    pub sign_in: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ThemeVm {
    pub choice: ThemeChoice,
    /// The effective theme (`System` resolved with the platform's setting).
    pub dark: bool,
    pub name: PaletteName,
    pub palette: PaletteVm,
}

/// A theme's colours, `#rrggbb`.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PaletteVm {
    /// The bars around the panes.
    pub window: String,
    /// The panes, each its own shade.
    pub tree: String,
    pub lists: String,
    pub plan: String,
    pub detail: String,
    /// Dialogs, menus and popups.
    pub popup: String,
    /// A task's block, on any pane.
    pub card: String,
    pub card_hover: String,
    pub card_selected: String,
    pub border: String,
    pub text: String,
    pub muted: String,
    /// The focus ring, the current choice, the main button, today.
    pub accent: String,
    pub on_accent: String,
    pub danger: String,
    /// "Must do" and "nice to do".
    pub must: String,
    pub nice: String,
}

/// The task being placed by quick add: `ListVm::target` and
/// `SourceEntryVm::target` mark where. The arrows, Enter, `t` and Escape are
/// ordinary commands; a click on a row or a tree entry is an ordinary click,
/// and one on a list's header, its empty space or a day is
/// `NavEvent::PlaceIn`.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PlacingVm {
    pub title: String,
    /// Where Enter puts it: "Home › Week". Empty on a folder, which Enter
    /// opens or closes.
    pub destination: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SpaceVm {
    pub id: String,
    pub name: String,
    /// More than one member: assignee chips and Yours/All are shown.
    pub shared: bool,
    pub yours_only: bool,
    pub others: Vec<SpaceChoiceVm>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SpaceChoiceVm {
    pub id: String,
    pub name: String,
}

// ───────────────────────────── rows and lists ─────────────────────────────

/// One task, template, occurrence, checklist item or placeholder row.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct RowVm {
    pub row: RowRef,
    /// Markdown inline title (shells render light inline styling).
    pub title: String,
    pub kind: RowKind,
    pub done: bool,
    pub nature: NatureVm,
    pub assignee: Option<ChipVm>,
    /// Where it lives, shown where the list isn't its section ("Home ›
    /// Week"), with the project's colour and icon.
    pub home: Option<ChipVm>,
    /// Its day, shown where the list isn't a day ("Today", "Mon 21",
    /// "overdue 3d").
    pub day: Option<String>,
    pub stashed: bool,
    pub recurring: bool,
    pub has_description: bool,
    /// "2/5", if it has a checklist.
    pub checklist: Option<String>,
    pub focused: bool,
    pub selected: bool,
    /// Marked by a pending cut.
    pub cut: bool,
    /// Rows the user may drag (not placeholders or upcoming occurrences).
    pub draggable: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum RowKind {
    Task,
    Template,
    Upcoming,
    ChecklistItem,
    Placeholder,
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum NatureVm {
    Red,
    Green,
    Unknown,
}

/// A small coloured label: an assignee (member colour, initials) or a home.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChipVm {
    pub label: String,
    /// One or two characters for compact display (initials or an emoji).
    pub short: String,
    pub color: Option<String>,
}

/// One ordered list: a section, a day, the stash, the overdue group.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ListVm {
    pub list: ListRef,
    pub title: String,
    /// "3 left", "Mon 21 Dec", …
    pub subtitle: String,
    /// Todo rows in order, then a placeholder row when empty.
    pub rows: Vec<RowVm>,
    /// Done rows (most recently toggled first), shown under a fold.
    pub done: Vec<RowVm>,
    pub done_folded: bool,
    /// Whether a drop on this list's header is accepted for the current
    /// drag source kinds (shells still send every drop; the core decides).
    pub accepts_drops: bool,
    /// Where the task being placed would go.
    pub target: bool,
}

// ───────────────────────────── panes ─────────────────────────────

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SourcesVm {
    /// Inbox, Stash, then the project tree (depth-first).
    pub entries: Vec<SourceEntryVm>,
    pub selected: Source,
    /// The selected source's content: Inbox/Stash = one list; a project =
    /// one list per section.
    pub lists: Vec<ListVm>,
    /// The stash, open beside the selected source (`ToggleStash`); `None`
    /// while the stash itself is selected.
    pub stash: Option<ListVm>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SourceEntryVm {
    pub row: RowRef,
    pub source: Option<Source>,
    pub title: String,
    pub icon: String,
    pub color: Option<String>,
    pub depth: u32,
    pub is_folder: bool,
    pub expanded: bool,
    pub has_children: bool,
    /// Todo count ("" when zero).
    pub count: String,
    /// Overdue count for projects ("" when zero).
    pub overdue: String,
    pub selected: bool,
    pub focused: bool,
    /// Whether the entry can be dragged (tree reorders): false for the
    /// Stash and the Inbox.
    pub draggable: bool,
    /// The placing cursor is on this entry.
    pub target: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PlanVm {
    pub mode: PlanMode,
    /// "Today, Sun 20 Dec", "14 – 27 Dec 2026", or "December 2026".
    pub title: String,
    /// Unfinished tasks of earlier days, above today (today mode only;
    /// `None` when there are none).
    pub overdue: Option<ListVm>,
    /// "3 overdue" in every mode ("" when none), for the header's roll
    /// button.
    pub overdue_label: String,
    /// In date order: 1 day, 7, 14, or a month's whole weeks (28–42). Weeks
    /// start on Monday, so `days.chunks(7)` are the weeks.
    pub days: Vec<DayVm>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DayVm {
    pub date: String,
    /// "Mon 21"; mobile headers use `long_label` ("Monday, 21 December").
    pub label: String,
    pub long_label: String,
    pub is_today: bool,
    pub is_past: bool,
    /// False for the days of the neighbouring months in month mode.
    pub in_period: bool,
    pub list: ListVm,
    /// Upcoming recurring occurrences (greyed, read-only).
    pub upcoming: Vec<RowVm>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DetailVm {
    pub row: RowRef,
    pub kind: RowKind,
    pub title: String,
    /// Markdown.
    pub description: String,
    pub done: bool,
    pub nature: NatureVm,
    pub assignee: Option<ChipVm>,
    /// "Home › Week".
    pub home: String,
    pub day: Option<String>,
    pub stashed: bool,
    /// "every week on Monday" (templates and instances).
    pub recurrence: Option<String>,
    pub checklist: ListVm,
    /// "Created by Idan via Claude · 3 Dec".
    pub created: String,
    /// The detail's own action buttons (mobile and GUI), with enabled flags.
    pub actions: Vec<ActionVm>,
}

/// A command offered as a button or menu item.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ActionVm {
    pub command: CommandId,
    pub label: String,
    /// The default key, for menus and help ("s", "Ctrl-j").
    pub hint: String,
    pub enabled: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct EditingVm {
    pub kind: EditKind,
    /// The row being edited, or where a new one will be created.
    pub row: RowRef,
    pub text: String,
    pub multiline: bool,
    pub placeholder: String,
    /// The last submit's validation error ("Title can't be empty").
    pub error: Option<String>,
    /// A new task's editor opened above its row (`O`, `NewAbove`), so a
    /// shell editing inline puts the field before the row, not after it.
    pub above: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum EditKind {
    Title,
    Description,
    NewTask,
    ChecklistItem,
    NewChecklistItem,
    TreeTitle,
    NewSection,
    NewFolder,
    NewProject,
    /// The quick-add line (PLAN §5 syntax), with `DialogVm::Capture`'s
    /// preview of what it will create.
    Capture,
}

// ───────────────────────────── dialogs and overlays ─────────────────────────────

// Unboxed for the same reason as `OverlayVm`.
#[allow(clippy::large_enum_variant)]
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum DialogVm {
    /// The schedule date picker: answer with `DialogEvent::Date`.
    Date {
        title: String,
        selected: Option<String>,
        today: String,
        /// Shortcuts shown as buttons (Today, Tomorrow, Next Monday …).
        quick: Vec<DateChoiceVm>,
        /// A typed date the core couldn't read ("Not a date: 2026-13-01");
        /// the picker stays open.
        error: Option<String>,
        /// `selected` to show: "Wed 16 Dec" ("" without one).
        selected_label: String,
    },
    /// A list to choose from (project picker, action menu, assignee list,
    /// space switcher, the mobile schedule sheet): `Choose`, `Filter`.
    Choose {
        title: String,
        filter: Option<String>,
        choices: Vec<ChoiceVm>,
        highlighted: u32,
    },
    /// The repeat-rule editor: answer with `DialogEvent::Rule`.
    Rule {
        title: String,
        rule: crate::event::RuleSpec,
        /// The current rule in words, or the validation error.
        text: String,
        error: Option<String>,
    },
    /// Project title, icon, colour and default assignee.
    Project {
        form: crate::event::ProjectForm,
        colors: Vec<String>,
        members: Vec<ChoiceVm>,
        /// "Edit “Home”", "New project".
        title: String,
        /// The default assignee's name when there is none: "Anyone".
        unassigned: String,
    },
    Confirm {
        title: String,
        message: String,
        confirm: String,
        destructive: bool,
    },
    /// Quick add, with `EditingVm` of kind `Capture` for the name.
    Capture {
        /// What will be created, a line each.
        preview: Vec<String>,
        /// The capture sheet (docs/layout.md §Quick add): on phones and in
        /// a `capture_only` process, once the replica is loaded. `None`
        /// where the task is placed in the panes next.
        sheet: Option<CaptureSheetVm>,
    },
}

/// Quick add on one sheet: the name (`EditingVm`), when and where. Every
/// choice is live, so `EditEvent::Submit` with the name adds the task from
/// any field.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CaptureSheetVm {
    pub title: String,
    /// The heading of `when`.
    pub when_label: String,
    /// In order; the checked ones are what the task gets.
    pub when: Vec<CaptureWhenVm>,
    /// The date picker, while "Another day…" is open.
    pub picker: Option<CapturePickerVm>,
    /// The heading of `places`.
    pub where_label: String,
    /// The chosen place: "Inbox", "Home › Week".
    pub place: String,
    /// The text in the "where" field, and its placeholder.
    pub filter: String,
    pub filter_placeholder: String,
    /// The places that match `filter`, in order, at most one checked.
    pub places: Vec<CapturePlaceVm>,
    /// "No matches." when nothing matches `filter`, else "".
    pub empty: String,
    /// What else the typed name says: its nature, and tokens that didn't
    /// read.
    pub notes: Vec<String>,
    /// The add button.
    pub add: String,
    /// Whether there is a name to add (submitting without one shows
    /// `EditingVm::error`).
    pub can_add: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CaptureWhenVm {
    /// "No day", "Today", "Tomorrow", "Another day…" (or the day chosen
    /// there, "Thu 24 Dec"), "Stash".
    pub label: String,
    pub checked: bool,
    /// Sent back as `DialogEvent::CaptureWhen`.
    pub when: CaptureWhen,
}

/// As `DialogVm::Date`, answered with `CaptureWhen::Day`.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CapturePickerVm {
    pub selected: Option<String>,
    pub today: String,
    pub quick: Vec<DateChoiceVm>,
    /// A date the core couldn't read; the picker stays open.
    pub error: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CapturePlaceVm {
    /// Sent back as `DialogEvent::CaptureWhere`.
    pub section: String,
    /// "Inbox", "Home › Week".
    pub label: String,
    /// The project's.
    pub icon: String,
    pub color: Option<String>,
    pub checked: bool,
    /// The heading above this entry, on the first one of a group ("Recent",
    /// "Projects"); else "".
    pub heading: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct DateChoiceVm {
    pub label: String,
    /// `YYYY-MM-DD`, to send back.
    pub date: String,
    /// "Wed 16 Dec".
    pub detail: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ChoiceVm {
    pub label: String,
    /// A secondary line (a project's path, a member's email, a date).
    pub detail: String,
    pub icon: String,
    pub color: Option<String>,
    pub enabled: bool,
    pub checked: bool,
    /// What the entry names, when it is an entity a shell may need to send
    /// back (a member's user id in the assignee list and the project form's
    /// members); "" otherwise.
    pub id: String,
    /// The command an action-menu entry runs, so a shell with its own
    /// keymap can show its own key hint.
    pub command: Option<CommandId>,
    /// The default key hint ("s", "Ctrl-j"), for shells with a keyboard.
    pub hint: String,
}

// Boxing `SettingsVm` would complicate facet's generated Kotlin/Swift for
// no gain: view models are built once per render.
#[allow(clippy::large_enum_variant)]
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum OverlayVm {
    Search {
        query: String,
        results: Vec<RowVm>,
        /// "No matches." / "There may be more matches…".
        note: String,
    },
    Trash {
        rows: Vec<TrashRowVm>,
        note: String,
    },
    Settings(SettingsVm),
    Help {
        groups: Vec<HelpGroupVm>,
    },
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TrashRowVm {
    pub row: RowRef,
    pub title: String,
    pub done: bool,
    /// "Deleted 3 days ago · 27 days left".
    pub subtitle: String,
    pub focused: bool,
    pub selected: bool,
    /// Where it was, and where restoring puts it.
    pub home: Option<ChipVm>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct HelpGroupVm {
    pub title: String,
    /// The shell fills in its actual bindings from its keymap.
    pub commands: Vec<ActionVm>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SettingsVm {
    pub account: AccountVm,
    pub server_url: String,
    /// Debug builds only.
    pub issuer: Option<String>,
    pub space: Option<SpaceSettingsVm>,
    pub tokens: Vec<TokenVm>,
    /// A just-minted token, shown once with a copy button.
    pub new_token: Option<String>,
    pub theme: ThemeChoice,
    /// The colour themes, dark ones first.
    pub palettes: Vec<PaletteChoiceVm>,
    /// Both splits with every plan mode, side by side first.
    pub arrangements: Vec<ArrangementVm>,
    pub about: String,
    /// The last settings request's error.
    pub error: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct PaletteChoiceVm {
    pub name: PaletteName,
    pub label: String,
    pub dark: bool,
    /// The one on screen.
    pub selected: bool,
    pub palette: PaletteVm,
}

/// How one split and plan mode is laid out (docs/layout.md §Arrangements).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ArrangementVm {
    pub split: SplitDirection,
    pub mode: PlanMode,
    /// "Side by side · Week".
    pub label: String,
    pub sources: Flow,
    /// `None` where the plan can't turn (a month is always a calendar).
    pub plan: Option<Flow>,
    pub plan_share: u32,
    /// The one on screen.
    pub current: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum AccountVm {
    SignedOut,
    SigningIn,
    SignedIn {
        name: String,
        email: String,
        color: Option<String>,
    },
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SpaceSettingsVm {
    pub name: String,
    pub is_owner: bool,
    pub members: Vec<MemberVm>,
    pub invites: Vec<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MemberVm {
    pub user: String,
    pub chip: ChipVm,
    pub email: String,
    pub is_owner: bool,
    pub is_you: bool,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TokenVm {
    pub agent: String,
    pub name: String,
    pub created: String,
}

// ───────────────────────────── chrome ─────────────────────────────

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct LayoutVm {
    pub sources_visible: bool,
    pub split: SplitDirection,
    /// The plan's share of the split, in percent: of the width side by side,
    /// of the height stacked. The detail pane is outside the split.
    pub plan_share: u32,
    /// How the source's lists and the plan's days run now.
    pub sources_flow: Flow,
    pub plan_flow: Flow,
    pub sizes: PaneSizesVm,
    pub detail_visible: bool,
    pub zen: bool,
    pub mobile_tab: MobileTab,
    pub select_mode: bool,
}

/// The widths the user dragged, in thousandths of the window; `None` where
/// the shell's own default applies.
#[derive(Facet, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PaneSizesVm {
    pub tree: Option<u32>,
    pub section: Option<u32>,
    pub stash: Option<u32>,
    pub detail: Option<u32>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SelectionVm {
    pub focus: Option<RowRef>,
    /// "3 selected" ("" when none).
    pub label: String,
    pub count: u32,
    /// Bulk actions offered for the selection (mobile select mode toolbar).
    pub actions: Vec<ActionVm>,
    /// "2 cut" / "2 copied" while the clipboard holds rows.
    pub clipboard: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct SyncVm {
    pub state: SyncState,
    /// "Synced 2 min ago", "1 change waiting · last synced 2 min ago",
    /// "Offline · 3 changes waiting", "Sign in to sync".
    pub label: String,
    pub pending: u32,
}

#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum SyncState {
    SignedOut,
    Idle,
    Syncing,
    Offline,
    Error,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ToastVm {
    pub message: String,
    pub undo: bool,
    /// Increments per toast, so shells can tell a new toast from a re-render.
    pub id: u32,
}

/// The Today widget (Android Glance interactive, iOS WidgetKit read-only).
#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TodayWidgetVm {
    /// "Today · Sun 20 Dec".
    pub title: String,
    pub rows: Vec<WidgetRowVm>,
    /// "3 overdue" ("" when none).
    pub overdue: String,
    pub empty: String,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WidgetRowVm {
    pub task: String,
    pub title: String,
    pub done: bool,
    pub nature: NatureVm,
}
