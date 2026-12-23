# Desktop layout

The contract for the TUI and the GUI. The core decides everything here except pixels; shells render `SourcesVm`, `PlanVm` and `LayoutVm`.

The idea: tasks move one way, from the **left side** (where they live) to the **plan** (when they happen).

```
side by side (default), Week               stacked, Week
┌──────┬─────────┬─────────┬───────┐│┌────────┐  ┌──────┬─────────┬─────────┬───────┐
│ Inbox│Section A│Section B│ Stash │││ Mon 21 │  │ Inbox│Section A│Section B│ Stash │
│ Stash│ task    │ task    │ task  │││ Tue 22 │  │ Stash│ task    │ task    │ task  │
│ Proj…│         │         │       │││ …      │  ├──────┴─────────┴─────────┴───────┤
│      │         │         │       │││ Sun 27 │  │ Mon │ Tue │ Wed │ Thu │ … │ Sun  │
└──────┴─────────┴─────────┴───────┘│└────────┘  └──────────────────────────────────┘
```

## Left side

- The **tree**: Inbox, Stash, then folders and projects. Today is not an entry.
- The **selected source's lists**: one list for the Inbox or the Stash, one per section for a project. `LayoutVm.sources_flow` says how they run: `Across` (the default everywhere) gives each list a column of its own with its own vertical scroll, and the row of columns scrolls horizontally when it doesn't fit; `Down` stacks them in one scrolling column.
- The **stash column** (`SourcesVm.stash`): `ToggleStash` (`\`) opens and closes it beside whatever is selected. It isn't shown while the Stash is the selected source. Persisted.
- A device with no stored source, or whose stored source is gone (including the old `today`), starts on the Inbox.

## Plan

| Mode | Shows | `days` |
|---|---|---|
| Today | the overdue group, then today | 1 |
| Week | the seven days, Monday first | 7 |
| 2 weeks | the fourteen days, one line per week | 14 |
| Month | a calendar: Monday to Sunday across, one row per week | 28–42 |

- The header has a segmented control (Today / Week / 2 weeks / Month), the title, and previous / this / next.
- `PrevWeek` and `NextWeek` step a week in Week and 2 weeks and a month in Month; in Today mode they do nothing. `ThisWeek` returns to the period holding today. Changing the mode keeps the shown period: Month shows the month of the shown week's Thursday; from Month, Week and 2 weeks show the week of today when that month holds today, else the month's first week. The period isn't persisted.
- The overdue group shows in Today mode. The other modes show `overdue_label` in the header with the roll-to-today action.
- Today, Week and 2 weeks run as `LayoutVm.plan_flow` says. `Down`: a week is one column, Monday at the top, 2 weeks are two such columns with the first week on the left, and the overdue group is above today. `Across`: a week is one row, Monday on the left, 2 weeks are two rows with the first week on top, and the overdue group is a column left of today (today alone fills the width). The days of a row are columns of the same width, each with its own scroll; the row scrolls horizontally rather than make them unreadably narrow.
- `Down`: the seven days share the height. A day takes what its rows need, days with room to spare give it to the full ones, and the whole column scrolls once nothing more can shrink. Every day keeps its header and one row.
- Month: cells clip with "+N more"; the focused cell scrolls.

## The split

- `LayoutVm.split` and `LayoutVm.plan_share` (percent of the width side by side, of the height stacked). The detail pane, when open, is outside the split.
- Defaults:

| | Today | Week | 2 weeks | Month |
|---|---|---|---|---|
| Side by side | 30 | 40 | 55 | 65 |
| Stacked | 40 | 55 | 55 | 60 |

- Dragging the divider sends `NavEvent::SetPlanShare` (the GUI moves it live and sends the final value on release). Double-clicking it runs `ResetSplit`. `GrowPlan` / `ShrinkPlan` step 5. All are clamped to 15–85 and stored per mode and direction on the device, so each mode remembers its own size; `ResetSplit` forgets the current one.
- `ToggleSplit` (`|`) switches direction. Persisted.
- Shells enforce their own minimum sizes on top of the share.

## Arrangements

Every split with every plan mode has an arrangement of its own, kept on the device: how the sources' lists run, how the plan's days run, and the plan's share.

| Default | Today | Week | 2 weeks | Month |
|---|---|---|---|---|
| Sources, both splits | `Across` | `Across` | `Across` | `Across` |
| Plan, side by side | `Down` | `Down` | `Down` | calendar |
| Plan, stacked | `Across` | `Across` | `Across` | calendar |

- `RotateSources` (`g l`) and `RotatePlan` (`g p`) turn the current one; `RotatePlan` does nothing in Month.
- Settings has a Layout section with all eight (`SettingsVm.arrangements`): both directions and the share are edited there with `SettingsEvent::SetArrangement`, and `ResetArrangements` forgets them all and the pane sizes. Editing the one on screen changes it at once.
- `ResetSplit` forgets the current share only.
- Phones ignore the flows.

## Pane sizes

- Every divider drags: tree | lists, between the section columns, lists | stash, left side | plan, and the detail pane's edge. The first, second, third and last send `NavEvent::SetPaneSize` in thousandths of the window's width on release (live while dragging, as the plan's divider does), and a double click forgets the size.
- The section columns share one width: dragging any of their edges sizes them all. Without a stored size they share the room they have, down to the shell's minimum.
- The core clamps to 50–600 and stores them per device, in every split and mode. `LayoutVm.sizes` is `None` where nothing is stored: then `config.toml` or the shell's default applies.
- Shells enforce their own minimum and keep every pane on screen when the window shrinks, without storing the squeezed value.

## Themes

- Eight colour themes (`crates/core/src/palette.rs`): Claude Dark, Gruvbox Dark, VS Code Dark, Tokyo Night, Catppuccin Mocha, Claude Light, Gruvbox Light, GitHub Light. Shells draw with `ThemeVm.palette` and mix no text colours of their own. `config.toml`'s `[theme]` roles still win over the palette.
- The device keeps a dark and a light theme (`ui.palette.dark`, `ui.palette.light`; Claude by default). `ThemeChoice::System` switches between the two; picking a theme (`SetPalette`) makes it its side's theme and sets the choice to that side.
- The panes differ in shade (`tree`, `lists`, `plan`, `detail`), and a task is a block of its own (`card`): rounded, padded, with a gap to the next one, `card_hover` under the pointer, `card_selected` when selected, an `accent` ring when focused. Done tasks keep the block with muted text.
- The desktop app draws in Consolas where the system has it, else in a bundled lookalike. `config.toml` `[theme]` `font` and `font_size` change it.

## Quick add

`QuickAdd` (`Ctrl-a`) names a task first and places it second, with nothing to type but the name.

1. **Name.** A popup with one line (`EditingVm` of kind `Capture` and `DialogVm::Capture`). The capture syntax still works (`@today`, `!r`, `+stash`, `#project/section`) but isn't needed. Enter goes on, Escape cancels, an empty name stays.
2. **Place.** The popup closes and `ViewModel.placing` is set. One list is the target (`ListVm.target`): the first list of the selected source, or the `#section` typed. The panes stay as they are, with a hidden left side or a zen view opened for the duration.
   - `FocusLeft`, `FocusRight`, `FocusUp`, `FocusDown` move the target between the source's lists the way they are laid out, and into the stash column when it is open. Moving left from the first column goes into the tree (`SourceEntryVm.target`); there up and down walk the entries, each project showing its lists at once with its first one also the target, and right goes back into the lists. On a folder, left and right collapse and expand it and there is no list target.
   - `Open` (Enter) puts the task at the end of the target list. On a folder it expands or collapses.
   - `ScheduleToday` (`t`) puts it in the target list and on today, after today's last task. From the stash, or a folder, it goes to the Inbox.
   - `Escape` goes back to the name, text kept; a second one cancels and shows the source that was selected before.
   - A click on a list (its header or its empty space), a day or a tree entry places it there (`NavEvent::PlaceIn`). A day schedules it, in the target list's section.
   - Nothing else runs while placing: other commands are ignored, so a stray key can't change a task.
3. **Focus.** The new task always gets the focus, scrolled into view: in today's list after `t` when the plan shows it, else in the list it went to. One undo takes it back.

A typed `@day` is kept when it is placed.

### The capture sheet

Where there are no panes to place in, one small sheet asks for the same things: the separate quick-add window (`iwilldo-desktop --quick-add`) and quick add on the phones. Nothing has to be typed but the name, and Enter (or Add) right after the name is always enough.

- **Name**, focused first. The capture syntax still works; what it says shows as the choices below, and a choice made by hand afterwards wins and stays until the sheet closes.
- **When**: No day (the default), Today, Tomorrow, another day (the date picker's shortcuts and calendar), and Stash.
- **Where**: the Inbox by default; the last places used, then every project with its sections, filtered by typing. On a phone with the Sources tab on, the first list of the source opened last is the default instead; if that is the Stash, "when" starts on Stash and the place is the Inbox.
- Keyboard, in the window: Tab and Shift-Tab go name → when → where, arrows choose, typing in "where" filters, Enter adds from anywhere, Escape closes.
- Nothing is guessed: a date that can't be read, or a "where" filter that matches nothing, keeps the sheet open and says so. One sheet adds one task, and it closes only once the task is saved.
- The core owns the sheet's state, texts and order. Shells draw it and report the choices.
- `iwilldo add` on the command line stays one line of text.

## Focus geometry

Columns, left to right:

1. The tree.
2. The selected source's lists: one column for them all in `Down`, one column per list in `Across`.
3. The stash column, when open.
4. The plan. `Down`: Today one column (overdue, today), Week one column of seven days, 2 weeks two columns of seven. `Across`: Today two columns (overdue, today), Week seven columns, 2 weeks seven weekday columns with a segment per week. Month: seven weekday columns with a segment per week.
5. The detail's checklist, when open.

- `FocusUp` / `FocusDown` run through a column's lists.
- Between plan columns, `FocusLeft` / `FocusRight` keep the segment (the weekday in 2 weeks `Down`, the week in 2 weeks `Across` and Month).
- From the left side into the plan, focus lands on today's list if it is shown, else on the first day. From the plan's first column, focus goes back to the last left column.
- Between left columns: the same index, clamped. Entering the tree lands on the selected entry; leaving it to the right lands on the first row of the next column.
- With nothing focused, the first move focuses today in the plan, else the plan's first day.

## Moving

Keyboard:

| | Up / down (`Ctrl-k` / `Ctrl-j`) | Right (`Ctrl-l`) | Left (`Ctrl-h`) |
|---|---|---|---|
| A list on the left | reorder; past the end, the previous / next section (in both flows) | **schedule**: the end of today if today is shown, else of the first shown day (Month: the 1st, never a neighbouring month's day) | nothing |
| Today | reorder; overdue rows move down into today | nothing (`Across`: overdue rows move into today) | unschedule |
| Week, 2 weeks, `Down` | reorder; past the end, the previous / next day, running on from Sunday to the next column's Monday | the same weekday a week later when shown | a week earlier; from the first column, unschedule |
| Week, 2 weeks, `Across`, and Month | reorder; past the end, the same weekday in the previous / next week | the next day, running on from Sunday to the next Monday | the previous day; from the first day, unschedule |

- A keyboard move never changes a task's project. `MoveToProject` (`m`) does.
- Scheduling from the left keeps the task in its section, and focus stays on that row (the row is still there), so `Ctrl-l` `j` `Ctrl-l` plans several in a row. A stash row can leave its list: then focus goes to the next row.
- A stash row that is scheduled leaves the stash, as a drag does.
- Pointer drops keep the domain's rules on every list, day and tree entry.

## Commands

| Command | Key |
|---|---|
| `TogglePlanMode` | `w` (Today → Week → 2 weeks → Month) |
| `PlanToday`, `PlanWeek`, `PlanTwoWeeks`, `PlanMonth` | `g d`, `g w`, `g 2`, `g m` |
| `ToggleSplit` | `\|` |
| `GrowPlan`, `ShrinkPlan` | `<`, `>` (the way the divider moves side by side) |
| `ResetSplit` | `=` |
| `RotateSources`, `RotatePlan` | `g l`, `g p` |

## Preferences (device)

`ui.plan_mode` (`today`, `week`, `two_weeks`, `month`; default `today`, on phones `two_weeks`), `ui.split` (`side_by_side`, `stacked`), `ui.plan_share.<split>.<mode>`, `ui.sources_flow.<split>.<mode>` and `ui.plan_flow.<split>.<mode>` (`down`, `across`), `ui.size.<pane>` (thousandths), `ui.palette.dark`, `ui.palette.light`, `ui.stash_pane` (`1` / `0`).

`config.toml` `[layout]`: `plan` takes the four modes, `split` takes the two directions; both apply at start and are optional. `sources_width` sizes the tree, as a percentage of the window.

## Mobile

Both phone shells offer the four plan modes and default to 2 weeks. Today is a plan mode, not a source.

- **Look.** The eight themes, with the core's palette for panes, task blocks and text, and the same choice in Settings. Phones keep the system's font.
- **Quick add** is the capture sheet (§Quick add).

- **Phone width.** Sources and Plan are separate tabs. Today, Week and 2 weeks are one vertical list in date order with sticky day headers. Month is a compact grid (each date with the number of tasks left) above the same list for the whole month; a tap on a date scrolls the list to it. The Stash is a source of its own, not a column.
- **Wide screens** (tablet, unfolded, landscape) follow the desktop: the sources on the left, the plan on the right, side by side with the core's share per mode. The divider drags, and a double tap resets it. 2 weeks are two columns, one per week, when the plan is wide enough. Month is a calendar with titles and "+N more"; a tap on a title opens the task, a tap elsewhere in a day shows its week. The menu opens the Stash on the left side.
- **Overdue.** Today mode lists the overdue tasks above the day. The other modes show a bar with the count. Both have "Roll to today".
- **Planning.** In every mode a task can be dragged onto a day, and the schedule sheet plans it without a drag. A day of the month takes the drop at its end.
- **Left to the desktop.** The stacked split and project sections in columns: the mobile shells are always side by side and show a project's sections as one vertical list.

The widths and the reasons are in `docs/android.md` (Decisions) and `docs/ios.md`.
