# Commands, focus and view models (B1b)

This is the `ui` half's section of `docs/core.md` (the shell authors' guide). It moves there once B1a's guide is on `main`. Code: `crates/core/src/ui.rs` and `crates/core/src/ui/`.

## Rows

Every row a shell draws carries a `RowRef { list, item }`: the list that shows it, and what it is. Shells echo it back unchanged in `PointerEvent`s and `NavEvent::OpenDetail`, so the core knows which appearance of a task was touched. A task can appear in its section, its day, the overdue group, the stash and search results at once, and each list gives a gesture its own meaning (`d` on a day row unschedules; on a section row it trashes).

- **Placeholders** (`item: Placeholder`) end a list that has no todo rows (sections, days, the stash, checklists). They are focus and drop targets, and `o`/`i`/Enter on one adds a task to that list.
- **The sources pane's entries** are `list: Tree` rows: folders are `Folder { id }` and projects are `Project { id }`. The Inbox entry is the inbox project's row. Today and Stash are `Project` rows with fixed ids (`uuidv5(nil, "source/today")` and `uuidv5(nil, "source/stash")`). Use `SourceEntryVm.source` to know which source an entry selects. Never build these ids yourself.
- **Upcoming occurrences** (`Upcoming { template, date }`) are read-only projections of recurring templates. They can be focused (the detail shows the template) but not dragged.

## Commands by row

A command acts on the selection if there is one, else on the focused row. With a selection it applies per row, as the fork does (`docs/fork/ui-commands.md` §5). `o`, `i`/Enter, `e`, `c` and `T` need a single focused row.

| Command | Section row | Day / overdue row | Stash row | Template | Other rows |
|---|---|---|---|---|---|
| `RemoveFromList` (`d`) | trash | unschedule | unstash | delete | checklist item: delete; tree project/folder: delete after a confirmation (the inbox and projects holding templates are refused with a toast); trash: purge after a confirmation |
| `Trash` (`Ctrl-Backspace`) | trash | trash | trash | — | |
| `Stash` (`S`) | stash at the top, keep the day | stash at the top, **unschedule** | — | — | done tasks: nothing |
| `PickDate` / `ScheduleToday` / `Unschedule` | yes | yes | yes, keeps the stash | — | |
| `NewBelow` / `NewAbove` (`o`/`O`) | a task in the section next to it | a task next to it in the original's section, scheduled next to it | the same, stashed next to it | a task next to it | placeholder: a task in that list (a day: inbox + scheduled; the stash: inbox + stashed); tree: a project beside it; Today/Stash entries: a task there; checklist item: an item next to it; never on done rows |
| `Open` (Enter) | edit the title | edit the title | edit the title | edit the title | tree project / Today / Stash: select the source; folder: collapse or expand; search hit: go to it; upcoming: the detail |
| `ConvertToTemplate` (`T`) | the repeat-rule editor (not on recurring instances) | same | same | edit its rule | |
| `MoveToProject` (`m`) | the project picker | same | same | same | tree node: "Move to…" (the top level, folders, projects) |

Focus follows the fork's rules. After `Space` on a single row, the focus moves to the next row in the same list (below, else above) whose state is the row's old state. After anything removes the focused row from its list, the focus moves to the next row below that is still shown, else above.

`Escape` clears things in this order: an open editor or dialog (they are modal), then the selection and select mode, then a pending cut, then an overlay, then the detail pane, then the focus. `NavEvent::Back` (mobile) runs the same order but stops before clearing the focus.

The **clipboard** holds rows. `Copy` and `Cut` send `Platform::CopyText` with the titles, one per line. `Paste` drops onto the focused row (edge `Bottom`): a cut moves its rows, and a copy duplicates them (`drop::paste_copies`). A cut is used up by one paste. Pasted rows become the selection, and the last one is focused.

Undoable labels (the toast text with Undo): moves, schedules, stashes, removals, trash, purge, conversions, paste, roll-overdue and tree moves have one. Text edits, done, nature and assignee changes have none (they are still undoable). A command that would change nothing, such as scheduling a task to the day it is already on, makes no batch and no toast.

## Focus geometry

Columns run left to right:

1. **The sources pane** (when visible and not zen): the entries, then the selected source's lists, stacked.
   - Today: the overdue group (when there is one), then today's list.
   - Inbox: its section.
   - Stash: the stash.
   - A project: one list per section.
2. **The plan.**
   - Two weeks: seven weekday columns, each with week 1's day above week 2's day.
   - Today: one column.
3. **The detail's checklist** (when the detail pane is visible).

An open search or trash overlay is a column of its own and owns focus until it closes. The main focus and selection come back when it does.

Within a list, focus runs over the todo rows (or the placeholder), then upcoming occurrences, then done rows unless they are folded. `FocusDown` at the end of a list continues into the next list of the column. `FocusLeft`/`FocusRight` go to the same index in the adjacent column, clamped:

- plan columns keep their week;
- other moves count the index over the column's lists;
- entering the sources pane from the plan lands in its lists, not its entries.

With nothing focused, the first move focuses the first row of today's plan column. Focus is `(row, pane)`: the Today source's day list and the plan's today column show the same rows, and only the focused pane's copy has `focused: true`. A click on a row shown twice keeps the focused pane, or picks the plan.

**Moves** (`Ctrl-hjkl`) are drops computed on the same geometry. The domain's drop rules decide the result, and focus and the selection follow the moved rows to their new list.

- `MoveDown` drops on the next todo row with edge `Bottom`. Past the last one, it drops into the next stacked list at its top (`DropAt::List`, `Top`). `MoveUp` is the same in the other direction.
- A selection moves as a block past the next unselected row.
- `MoveRight` drops on the row at the same index in the next column with edge `Top`, or appends when the index is past that list's end. `MoveLeft` is the same in the other direction.
- In the plan, `MoveRight` from week 1's Sunday goes to week 2's Monday, and `MoveLeft` from week 2's Monday goes back to week 1's Sunday.
- Checklist items move up and down within their checklist only.
- Tree nodes:
  - `MoveUp`/`MoveDown` reorder them among their siblings.
  - `MoveRight` nests the node into its previous sibling, at the end.
  - `MoveLeft` moves it out, right after its parent.

## Pointer gestures

- `Click`:
  - A plain click focuses the row, clears the selection and sets the range anchor.
  - `range` (Shift-click) selects from the anchor to the row, within one column.
  - `toggle` (Ctrl/Cmd-click) adds or removes the row. The first such click also keeps the previously focused row.
  - In select mode, a plain tap toggles.
  - Clicking a source entry selects its source.
- `Activate`:
  - On a task, template or occurrence, it focuses it and opens the detail pane.
  - On a checklist item, it edits its text.
  - On a placeholder, it adds there.
  - On a folder, it toggles it.
  - On a search hit, it goes to the task.
- `ToggleDone` toggles that one row (a task or a checklist item), not the selection.
- `Drop { rows, at }`: the core sorts `rows` in display order and makes one batch (one undo entry). Send the dragged row, or the whole selection if the dragged row is part of it.
  - `DropAt::Row` on a task row inserts before (`Top`) or after (`Bottom`) it.
  - On a placeholder, it drops into that list.
  - On a source entry, it moves the task to that source: Today schedules it today, Stash stashes it, and a project moves it to the project's first section.
  - `DropAt::List` targets a list's header: `Top` prepends, `Bottom` appends.
  - `DropAt::Project` targets a project in the tree.
  - Rejected drops do nothing.
- Dragging **tree nodes**:
  - `Top` on a tree row puts the node before that row.
  - `Bottom` on a folder (or on an expanded project with children) puts it first inside.
  - `Bottom` on another row puts it after that row.
  - `DropAt::Project` puts it under that project.
  - `DropAt::List { Tree }` puts it at the top level.
- `Swipe` on a task opens the **schedule sheet**: Today, Tomorrow, the rest of this week, Next Monday, Stash, Inbox, Pick date…, Move to project…. Each entry is a drop of the row there, as a drag between panes would be. So a stash row leaves the stash when it goes to a day. Entries the drop rules refuse are disabled.
- `ToggleExpanded { id }` collapses or expands a folder or a project. Given a section's id, it folds that section's done tasks (`ListVm.done_folded`). Both persist.

## Editing

`ViewModel.editing` describes the open editor: `kind`, the `row` it belongs to, the starting `text`, `multiline` (descriptions only), a `placeholder`, and the last submit's `error`. The shell keeps the typed text and answers with:

- `EditEvent::Submit`;
- `SubmitAndNext`, which chains: Enter in a checklist item, `o` on mobile;
- `Cancel`.

| Kind | Opened by | Submit |
|---|---|---|
| `Title` | `i`/Enter on a task or template | empty → `error: "Title can't be empty"`, the editor stays open |
| `NewTask` | `o`/`O`, a placeholder | empty → closes, creates nothing; `SubmitAndNext` opens the next one below the new task |
| `Description` | `e` (opens the detail pane) | any text (trailing whitespace trimmed) |
| `ChecklistItem` / `NewChecklistItem` | `i` on an item / `c`, `o` on an item | an existing item submitted empty is deleted; `SubmitAndNext` adds the next item after it |
| `TreeTitle` | `i` on a project or folder, the menu's "Rename section" | empty → error |
| `NewProject` / `NewFolder` / `NewSection` | `o` on a tree row, the action menus | empty → closes; a new project is selected |
| `Capture` | `QuickAdd` (`Ctrl-a`) | see Quick capture |

While an editor is open, commands are ignored except `Escape`, which cancels it.

## Dialogs

`ViewModel.dialog`:

- `Date`, from `s`. Answer with `DialogEvent::Date`; `None` clears the date. `quick` holds Today, Tomorrow, the rest of this week by name, and Next Monday.
- `Choose` is every list dialog. Answer with `Choose { index }` (disabled entries are ignored); `Filter { text }` is sent on every keystroke where `filter` is `Some`.
  - The project picker: the inbox, then the tree's projects depth-first, minus the project every row already lives in. It filters case-insensitively on "path / title". `ChoiceVm.detail` holds the path.
  - "Move to…" for tree nodes: the top level, then every folder and project except the node and its descendants.
  - The action menu: the fork's list, with enabled flags and key hints in `detail`, plus per-kind extras. Templates get Edit repeat… and Convert to task. Sections in a project get New section below, Rename, Move up/down and Delete. Tree rows get Edit project…, New project / sub-project / folder and Move to…. The trash gets Restore and Delete forever.
  - Assignees: Anyone, then the members. The rows' common assignee is `checked`, and unset shows as Anyone.
  - The schedule sheet.
- While a list dialog is open, `FocusDown`/`FocusUp` move `highlighted` (clamped), `Open` picks and `Escape` closes. In the action menu, any other command closes the menu and runs on its rows (the fork forwards keys).
- `Rule`: the repeat-rule editor. Answer with `DialogEvent::Rule { rule }`. The core builds the RRULE, checks it (the editor's own checks, then `recurrence::validate_rule`) and either keeps the dialog open with `error` (also shown in `text`), or converts the task or updates the template. `text` shows the rule in words.
- `Project`: the project form. Answer with `DialogEvent::Project { form }`. It has no error field, so a refusal (such as an invalid colour) keeps the form open and shows a toast.
- `Confirm`: answer with `Confirm` or `Cancel`. It is used to purge from the trash and to delete projects, folders and sections.
- `Capture`: the quick-add preview, updated from `DialogEvent::Filter { text }` on every keystroke.

## Overlays

- **Search** (`/`): send `NavEvent::SearchQuery` on every keystroke. Results are ranked by the domain (the fork's ranking: todo before done) and capped at 100. When there are more, `note` says "There may be more matches…"; when there are none, "No matches.". The first hit is focused. Commands act on hits as on section rows, and `Open` (Enter) goes to the task in its project.
- **Trash** (`g t`): trashed tasks, newest first, with "Deleted 3 days ago · 27 days left". The commands are `RestoreFromTrash` (`U`), `RemoveFromList` (purge, after a confirmation), focus and selection.
- **Help** (`?`): `CommandId::ALL` in eight groups, with labels and the default keys. Shells replace the hints with their own keymap.
- **Settings** (`g s`): `data`'s `SettingsVm`.

## Mobile

- Two destinations, `LayoutVm.mobile_tab`, set with `NavEvent::SetMobileTab`.
- Mobile shells ignore focus geometry: they send `Click`, `Activate`, `ToggleDone`, `Drop`, `Swipe` and `NavEvent::OpenDetail`.
- **Select mode** is `NavEvent::SelectMode { on }`. In it a tap toggles a row, and `SelectionVm.actions` lists the bulk commands for a toolbar.
- `NavEvent::Back` unwinds in this order: the editor, the dialog, select mode, an overlay, the detail.
- The plan is `PlanVm.days`, drawn as one list with sticky headers (`DayVm.long_label`). A drag past a header is `DropAt::List { Day }` or `DropAt::Row` in that day.

## Quick capture

`Event::Capture { text }` (`iwilldo add`, share targets) and the capture editor parse PLAN §5's syntax with `capture::parse_capture` and create the task. The toast reads "Added “title”".

- An error goes to `EditingVm.error` when the editor is open, and to a toast otherwise.
- The preview lists the title, where the task goes, its day, its nature, whether it is stashed, and the parser's warnings.
- In a `capture_only` process the view model holds only the capture editor and its preview (no sources or plan), `Submit` captures even without an open editor, and a successful capture also sends `Platform::CloseWindow`.

## Layout and preferences

`LayoutVm` has `sources_visible` and `detail_visible` (both false in zen), `zen`, `mobile_tab` and `select_mode`. `ToggleZen` is a toggle (deviation `keys-1`). Turning on the sources or the detail pane ends zen.

The `ui` half persists its preferences with `data::set_pref` under a `ui.` prefix:

| Key | Values |
|---|---|
| `ui.source` | `today`, `inbox`, `stash`, or `project:<id>` |
| `ui.plan_mode` | `two_weeks` or `today` |
| `ui.sources_pane`, `ui.detail_pane`, `ui.zen`, `ui.yours` | `1` or `0` |
| `ui.collapsed` | collapsed tree nodes (new ones start expanded) |
| `ui.folded` | sections with folded done tasks |
| `ui.mobile_tab` | `plan` or `sources` |

The plan's week isn't persisted: it always starts on this week.

## View models

- Everything is pre-formatted:
  - row days: "Today", "Tomorrow", "Mon 21", "overdue 3d";
  - homes: "Home › Week" chips with the project's colour and icon;
  - checklist counts: "1/3";
  - list subtitles: "3 left";
  - plan titles: "14 – 27 Dec 2026", "Today, Wed 16 Dec".
- A **day column** renders `list.rows` (the todo rows, or the placeholder), then `upcoming`, then `list.done`. That is the order focus moves in.
- The **sources pane** renders `entries`, then `lists`.
- The **detail** shows the last focused task, template or occurrence while the detail pane is visible.
- Every screen is snapshot-tested and exported to `fixtures/viewmodels/` as a whole `ViewModel`. The prefix names what the file shows:
  - `app__`: the desktop panes;
  - `dialog__`: a dialog;
  - `overlay__`: an overlay;
  - `mobile__`: the mobile destinations and select mode;
  - `capture__`: the quick-add popup.
- Regenerate the fixtures after an intended change:

  ```sh
  INSTA_UPDATE=always cargo nextest run -p iwilldo-core viewmodel
  UPDATE_VIEWMODEL_FIXTURES=1 cargo nextest run -p iwilldo-core exported
  ```

  A stale export fails the test.
