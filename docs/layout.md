# Desktop layout

The contract for the TUI and the GUI. The core decides everything here except pixels; shells render `SourcesVm`, `PlanVm` and `LayoutVm`.

The idea: tasks move one way, from the **left side** (where they live) to the **plan** (when they happen).

```
side by side (default)                     stacked
┌──────┬───────────┬───────┐│┌──────────┐  ┌──────┬─────────┬─────────┬───────┐
│ Inbox│ Section A │ Stash │││ Mon 21   │  │ Inbox│Section A│Section B│ Stash │
│ Stash│  task     │  task │││ Tue 22   │  │ Stash│ task    │ task    │ task  │
│ Proj…│ Section B │       │││ …        │  │ Proj…│         │         │       │
│      │  task     │       │││ Sun 27   │  ├──────┴─────────┴─────────┴───────┤
└──────┴───────────┴───────┘│└──────────┘  │ the plan                         │
```

## Left side

- The **tree**: Inbox, Stash, then folders and projects. Today is not an entry.
- The **selected source's lists**: one list for the Inbox or the Stash, one per section for a project. Side by side, the lists are stacked in one scrolling column. Stacked, each list is a column of its own with its own vertical scroll, and the row of columns scrolls horizontally when it doesn't fit.
- The **stash column** (`SourcesVm.stash`): `ToggleStash` (`\`) opens and closes it beside whatever is selected. It isn't shown while the Stash is the selected source. Persisted.
- A device with no stored source, or whose stored source is gone (including the old `today`), starts on the Inbox.

## Plan

| Mode | Shows | `days` |
|---|---|---|
| Today | the overdue group, then today | 1 |
| Week | one column, Monday at the top, Sunday at the bottom | 7 |
| 2 weeks | two such columns, the first week on the left | 14 |
| Month | a calendar: Monday to Sunday across, one row per week | 28–42 |

- The header has a segmented control (Today / Week / 2 weeks / Month), the title, and previous / this / next.
- `PrevWeek` and `NextWeek` step a week in Week and 2 weeks and a month in Month; in Today mode they do nothing. `ThisWeek` returns to the period holding today. Changing the mode keeps the shown period: Month shows the month of the shown week's Thursday; from Month, Week and 2 weeks show the week of today when that month holds today, else the month's first week. The period isn't persisted.
- The overdue group shows in Today mode. The other modes show `overdue_label` in the header with the roll-to-today action.
- Week and 2 weeks: the seven days share the height. A day takes what its rows need, days with room to spare give it to the full ones, and the whole column scrolls once nothing more can shrink. Every day keeps its header and one row.
- Month: cells clip with "+N more"; the focused cell scrolls.
- The week arrangement is the same in both split directions.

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

## Focus geometry

Columns, left to right, in both directions:

1. The tree.
2. The selected source's lists: one column of stacked lists side by side; one column per list stacked.
3. The stash column, when open.
4. The plan: Today one column (overdue, today); Week one column of seven days; 2 weeks two columns of seven; Month seven weekday columns, one segment per week.
5. The detail's checklist, when open.

- `FocusUp` / `FocusDown` run through a column's lists.
- Between plan columns, `FocusLeft` / `FocusRight` keep the segment (the weekday in 2 weeks, the week in Month).
- From the left side into the plan, focus lands on today's list if it is shown, else on the first day. From the plan's first column, focus goes back to the last left column.
- Between left columns: the same index, clamped. Entering the tree lands on the selected entry; leaving it to the right lands on the first row of the next column.
- With nothing focused, the first move focuses today in the plan, else the plan's first day.

## Moving

Keyboard:

| | Up / down (`Ctrl-k` / `Ctrl-j`) | Right (`Ctrl-l`) | Left (`Ctrl-h`) |
|---|---|---|---|
| A list on the left | reorder; past the end, the previous / next section (in both directions of the split) | **schedule**: the end of today if today is shown, else of the first shown day (Month: the 1st, never a neighbouring month's day) | nothing |
| Today | reorder; overdue rows move down into today | nothing | unschedule |
| Week, 2 weeks | reorder; past the end, the previous / next day, running on from Sunday to the next column's Monday | the same weekday a week later when shown | a week earlier; from the first column, unschedule |
| Month | reorder; past the end, the same weekday in the previous / next week | the next day, running on from Sunday to the next Monday | the previous day; from the first day, unschedule |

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

## Preferences (device)

`ui.plan_mode` (`today`, `week`, `two_weeks`, `month`; default `today`, on phones `two_weeks`), `ui.split` (`side_by_side`, `stacked`), `ui.plan_share.<split>.<mode>`, `ui.stash_pane` (`1` / `0`).

`config.toml` `[layout]`: `plan` takes the four modes, `split` takes the two directions; both apply at start and are optional. `sources_width` sizes the tree, as a percentage of the window.

## Mobile

Both phone shells offer the four plan modes and default to 2 weeks. Today is a plan mode, not a source.

- **Phone width.** Sources and Plan are separate tabs. Today, Week and 2 weeks are one vertical list in date order with sticky day headers. Month is a compact grid (each date with the number of tasks left) above the same list for the whole month; a tap on a date scrolls the list to it. The Stash is a source of its own, not a column.
- **Wide screens** (tablet, unfolded, landscape) follow the desktop: the sources on the left, the plan on the right, side by side with the core's share per mode. The divider drags, and a double tap resets it. 2 weeks are two columns, one per week, when the plan is wide enough. Month is a calendar with titles and "+N more"; a tap on a title opens the task, a tap elsewhere in a day shows its week. The menu opens the Stash on the left side.
- **Overdue.** Today mode lists the overdue tasks above the day. The other modes show a bar with the count. Both have "Roll to today".
- **Planning.** In every mode a task can be dragged onto a day, and the schedule sheet plans it without a drag. A day of the month takes the drop at its end.
- **Left to the desktop.** The stacked split and project sections in columns: the mobile shells are always side by side and show a project's sections as one vertical list.

The widths and the reasons are in `docs/android.md` (Decisions) and `docs/ios.md`.
