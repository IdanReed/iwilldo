# Fork UI commands and keyboard shortcuts

Paths are relative to `~/local/projects/Ido` @ `251ba447`.

This document lists the web app's keyboard shortcuts and per-task command menu, as the starting point for IWillDo's TUI/GUI default keymap and `Event::Command` set (PLAN §1 "Shared desktop config", §5 "Keyboard"). For each binding it gives the key, the context where it applies, and the slices action it ends in. Drag-and-drop drop rules are covered in `docs/fork/ordering-and-moves.md`; undo internals and trash/restore in `docs/fork/trash-search-undo.md`.

## 1. How keys are dispatched

**Matching.** Bindings match `KeyboardEvent.code` (the physical key, so they are layout-independent) unless noted. A few dialogs match `event.key`: `?` (`apps/web/src/components/KeyboardShortcuts/KeyboardShortcutsDialog.tsx:377-378`), `/` (`apps/web/src/components/Search/SearchDialog.tsx:53-54`, which also matches `code === "Slash"` without Shift "in layouts like Russian"), and Enter/Escape in dialogs.

**"Focus" vs "edit".** Shortcuts only fire in focus mode. The focus store `useFocusStore` (`apps/web/src/store/focusSlice.ts:172-309`) holds:

| Field | Meaning |
|---|---|
| `focusItemKey` | the focused row |
| `editItemKey` | the row whose title is being edited |
| `isFocusDisabled` / `focusDisabledBy` | a counter: overlays call `disableFocus()`/`enableFocus()` and shortcuts resume only when the last one closes (`apps/web/src/store/focusSlice.ts:176-177,212-221`, test `apps/web/src/store/focusSlice.test.ts:8`) |
| `selectedKeys` | empty, or ≥ 2 keys; "a single selected item is just the focused one" (`apps/web/src/store/focusSlice.ts:178-180`) |
| `selectionAnchorKey` | anchor for range selection |

Every handler bails out when the event target is an input, when something is being edited, or when focus is disabled. Example: `apps/web/src/components/Task/Task.tsx:909-917`.

**Focus keys.** A focus key is `"<type>^^<id>[^^<component>]"` (`buildFocusKey`, `apps/web/src/store/focusSlice.ts:16-32`). The row *type* sets the context: `task` (a task row in a project section), `template`, `note`, `dailyEntry` (a task in a day column), `stashEntry` (a task in the stash), `projectSection`/`dailyList`/`stash`/`project` (column placeholders and project rows). **The same key does different things depending on whether the focused row is a task, a daily entry or a stash entry.** This is the main thing the core's command set must reproduce (see `d` and `S` below).

**Navigation geometry.** Navigation follows the DOM:

- `data-focus-column` marks one list. `data-focus-region-direction="row"` lays columns side by side: the day columns of the timeline board, and the project board view. `"column"` stacks them: the sections of the project list view (`apps/web/src/components/DaysBoard/DaysBoard.tsx:477`, `apps/web/src/components/ProjectView/ProjectDetailView.tsx:294`, `apps/web/src/components/ProjectView/ProjectTaskPanel.tsx:368,394`).
- `getDOMSiblings` gives up/down within a column and overflows into the adjacent stacked column at a boundary (`apps/web/src/components/Focus/domNavigation.ts:117-155`).
- `getDOMColumnSiblingFirstItems` gives left/right: the item in the adjacent column whose vertical midpoint is closest, or that column's placeholder when it is empty (`apps/web/src/components/Focus/domNavigation.ts:157-218`).

**Where the handlers live:**

- Per-row task shortcuts: `handleTaskShortcutKeyDown` (`apps/web/src/components/Task/Task.tsx:882-1186`), registered on `window` via `useGlobalListener` (`apps/web/src/components/GlobalListener/hooks.tsx:28-51`, dispatched by `KeyPressedCtxProvider`, `apps/web/src/components/GlobalListener/KeyPressedCtxProvider.tsx:4-31`). Each mounted row checks `isFocused` itself (`apps/web/src/components/Task/Task.tsx:910`).
- Global navigation, undo/redo, Escape, clipboard and drag-drop: `apps/web/src/components/GlobalListener/GlobalListener.tsx:66-405`.
- Panel toggles: `\` (`apps/web/src/components/Stash/Stash.tsx:160-180`), `V` (`apps/web/src/components/ItemDetails/ItemDetails.tsx:113-141`), `P` (`apps/web/src/components/ProjectView/ProjectsSplit.tsx:51-72`), `Z` (`apps/web/src/components/DaysBoard/DaysBoard.tsx:663-686`).
- Dialog openers: `?`, `/`, Ctrl+A (capture-phase window listeners in their dialogs).

**Platform.** `MOD_KEY = isApple ? "⌘" : "Ctrl"` and `ALT_KEY = isApple ? "⌥" : "Alt"`, with `isApple = /Mac|iPhone|iPad|iPod/` (`apps/web/src/components/RichText/keys.ts:2-7`). This only affects how bindings are *displayed*. In code:

- Moves (Ctrl+hjkl/arrows) test `e.ctrlKey` only, so on macOS it is literally Control, not ⌘ (`apps/web/src/components/Task/Task.tsx:931-937`).
- Undo/redo accept `metaKey || ctrlKey` (`apps/web/src/components/GlobalListener/GlobalListener.tsx:91-109`).
- Quick add requires `ctrlKey && !metaKey` (`apps/web/src/components/QuickAdd/QuickAddDialog.tsx:92-98`).
- Copy/cut/paste ride the browser's native clipboard events (⌘ on macOS, Ctrl elsewhere) (`apps/web/src/components/GlobalListener/GlobalListener.tsx:272-357`).

## 2. The shortcut guide, verbatim

The `?` dialog's data is `shortcutGroups` (`apps/web/src/components/KeyboardShortcuts/KeyboardShortcutsDialog.tsx:52-296`). Each line is shown as `description: bindings`, where alternatives are separated by "or" and chords use "+". Cut-feature groups are marked.

**Global**: "Available anywhere in a space" (`:53-66`)
- Quick add task: `Ctrl+A`
- Search: `/`
- Toggle stash: `\`
- Toggle task details: `V`
- Toggle project view: `P`
- Enter zen mode: `Z`
- Show keyboard shortcuts: `?`

**Focused task**: "Actions for the selected task" (`:67-113`)
- Edit task: `I` or `Enter`
- Stop editing: `Esc`
- Move between tasks: `J` or `K`
- Move between columns: `H` or `L`
- Move task up or down: `Ctrl+J`, `Ctrl+K`, `Ctrl+↓`, `Ctrl+↑`
- Move task left or right: `Ctrl+H`, `Ctrl+L`, `Ctrl+←`, `Ctrl+→`
- Create task below: `O`
- Create task above: `Shift+O`
- Toggle task state: `Space`
- Move to another project: `M`
- Stash task: `Shift+S`
- Schedule date: `S`
- Schedule for today: `T`
- Reset schedule: `R`
- Delete task: `D` or `X` or `Backspace`
- Edit description: `E`
- Add checklist item: `C`
- Open action menu: `A`
- Copy task: `MOD+C`
- Cut task: `MOD+X`
- Paste below the task: `MOD+V`

**Multiple tasks**: "Select several items, then use the task actions above" (`:114-136`)
- Select a range: `Shift+Click`
- Add or remove from selection: `MOD+Click`
- Extend selection: `Shift+J`, `Shift+K`
- Clear selection: `Esc`

**Focused project**: "Actions for the selected project" (`:137-149`)
- Edit project: `I`
- Move between projects: `J` or `K`
- Delete project: `D` or `X` or `Backspace`

**Calendar** (CUT: calendar/time grid) (`:150-187`)
- Move between tasks and days: `H J K L ← ↓ ↑ →`
- Move to the previous or next day: `Ctrl+H`, `Ctrl+L`
- "Move 15 minutes later or earlier, down or up within the day in plan view, or a week in month view": `Ctrl+J`, `Ctrl+K`
- Open task details: `Enter`
- Toggle task state: `Space`
- Set nature: `1 2 3`
- Schedule for today: `T`
- Stash task: `Shift+S`
- Add a task right after: `O`
- Add a task right before: `Shift+O`
- Remove from the day: `D X Backspace`
- Delete task: `MOD+Backspace`

**Mindmap** (CUT): `:188-252`.

**Text formatting**: "In titles, descriptions, and checklist items" (`:253-270`). This is the Yjs editor; IWillDo edits plain Markdown text, so these are informational.
- Bold: `MOD+B` or `**text**`
- Italic: `MOD+I` or `*text*`
- Strikethrough: `MOD+Shift+S` or `~~text~~`
- Inline code: `MOD+E` or `` `text` ``
- "Paste a URL over selected text to link it": `MOD+V`

**Description formatting**: "Start a line with the Markdown and a space" (`:271-295`)
- Heading: `MOD+ALT+1–6`, `#`, `##`
- Bulleted list: `MOD+Shift+8`, `-`
- Numbered list: `MOD+Shift+7`, `1.`
- Quote: `MOD+Shift+B`, `>`
- Code block: `MOD+ALT+C`, ` ``` `
- Divider: `---`

The guide opens on `?` (`event.key === "?"` or `code === "Slash" && shiftKey`) with no Ctrl/Meta/Alt, not repeating, no dialog open and not editing text (`apps/web/src/components/KeyboardShortcuts/KeyboardShortcutsDialog.tsx:375-399`). It is also reachable from a floating `?` button on desktop pointers only (`:410-421`). While open it disables focus (`:401-406`).

**Implemented but missing from the guide:**

- `1`/`2`/`3` (nature) on a focused task, not only in Calendar (`apps/web/src/components/Task/Task.tsx:1015-1063`);
- `Shift+T` (convert to template; the action menu shows it as `T`, `apps/web/src/components/Task/DropdownMenu.tsx:360`) (`apps/web/src/components/Task/Task.tsx:947-952,1106-1109`);
- `U` (undo) and `Ctrl+R` / `MOD+Z` / `MOD+Shift+Z` (`apps/web/src/components/GlobalListener/GlobalListener.tsx:91-109`);
- `MOD+Backspace` on a day row (trash) (`apps/web/src/components/Task/Task.tsx:925-929,1064-1080`);
- `MOD+B` (toggle sidebar) (`apps/web/src/components/ui/sidebar.tsx:33,110-125`).

## 3. Global and panel shortcuts (actual handlers)

| Key | Condition | Effect | Ref |
|---|---|---|---|
| `Ctrl+A` | `ctrlKey`, no Meta/Alt/Shift, not repeat, no dialog open, not editing text, space editable | Opens **Quick add**. Form: title, project (default: the page's project, else the inbox), section (default: the project's first section), optional date (default: the page's date on a date route, not on the timeline), time (cut). Enter submits: `createProjectTask({position: "prepend"})` into the chosen section, then, if a date is set, `scheduleTask({position: "append"})` | `apps/web/src/components/QuickAdd/QuickAddDialog.tsx:61-78,91-113,156-212` |
| `/` | no modifiers, no dialog, not editing | Opens the search palette (see §8) | `apps/web/src/components/Search/SearchDialog.tsx:50-73` |
| `\` | no modifiers, not editing, focus enabled | Toggles the stash panel | `apps/web/src/components/Stash/Stash.tsx:160-180` |
| `V` | no modifiers, not editing a details field | Toggles the item-details panel (description, checklist, …) | `apps/web/src/components/ItemDetails/ItemDetails.tsx:125-140` |
| `Esc` | details panel visible, not editing | `resetFocus()` | `apps/web/src/components/ItemDetails/ItemDetails.tsx:113-123` |
| `P` | no modifiers | Toggles the projects view (the bottom split under the timeline board) | `apps/web/src/components/ProjectView/ProjectsSplit.tsx:51-72` |
| `Z` | no modifiers; **only where the timeline board (`DaysBoard`) is mounted** | "Zen mode": closes the stash, closes item details and hides the projects view. **One-way**: pressing `Z` again does nothing more; `\`, `V` and `P` reopen each panel | `apps/web/src/components/DaysBoard/DaysBoard.tsx:663-686` |
| `?` | see §2 | Shortcut guide | `apps/web/src/components/KeyboardShortcuts/KeyboardShortcutsDialog.tsx:375-399` |
| `MOD+B` | `event.key === "b"` with Meta or Ctrl, not already handled (editors take it as bold first) | Toggles the sidebar | `apps/web/src/components/ui/sidebar.tsx:33,110-125` |
| `U`, or `MOD+Z` (no Shift) | not in an input, focus enabled. **`U` matches `code === "KeyU"` with any modifiers** | Undo: `replayAndFocus(db, "undo")` | `apps/web/src/components/GlobalListener/GlobalListener.tsx:91-99` |
| `MOD+Shift+Z`, or `Ctrl+R` | same | Redo: `replayAndFocus(db, "redo")` | `apps/web/src/components/GlobalListener/GlobalListener.tsx:101-109` |
| `⌘Z` on macOS desktop | when the Electron Edit menu exists, the menu owns it (`onEditHistory`) | same as above | `apps/web/src/components/GlobalListener/GlobalListener.tsx:86-89,230-244` |
| `Esc` | in priority order: **(1)** clear a multi-selection; else **(2)** cancel a pending *cut* (clear the clipboard); else **(3)** if nothing is focused, `resetFocus()` | — | `apps/web/src/components/GlobalListener/GlobalListener.tsx:111-128` |
| `J`/`K` or `↓`/`↑` | a row focused, no Ctrl/Meta/Shift | Focus the next/previous row (`getDOMSiblings`); clears any selection | `apps/web/src/components/GlobalListener/GlobalListener.tsx:150-189` |
| `H`/`L` or `←`/`→` | same | Focus the vertically closest row in the previous/next column | `apps/web/src/components/GlobalListener/GlobalListener.tsx:190-204` |
| `Shift+J`/`Shift+K` (also `Shift+↓`/`Shift+↑`) | a row focused | `selectRangeTo(next)`: extend the range selection from the anchor | `apps/web/src/components/GlobalListener/GlobalListener.tsx:159-170`, `apps/web/src/store/focusSlice.ts:252-265` |
| Global quick add (desktop app) | `CmdOrCtrl+Shift+A`, system-wide | Opens the popup window (`/popup`): "Add to Inbox", Enter adds (`createTaskInSection({position: "prepend"})` in the inbox's first section, creating the inbox if missing), Esc closes. **CUT with the Electron app**; maps to `iwilldo-desktop --quick-add` | `apps/desktop/src/main/index.ts:611-619`, `apps/web/src/routes/popup.tsx:104-133`, `apps/web/src/store/popupStore.ts:108-128` |

## 4. Focused-row shortcuts (`handleTaskShortcutKeyDown`)

`noModifiers = !(shift || ctrl || meta || alt)` (`apps/web/src/components/Task/Task.tsx:919`). The table covers the **single-row** branch; §5 covers the multi-selection branch, which runs first when `hasMultiSelection()` is true (`apps/web/src/components/Task/Task.tsx:954-1013`). Row kinds: **T** = task in a section, **D** = daily entry (task in a day column), **S** = stash entry, **Tp** = template, **N** = note (cut).

| Key | Applies to | Effect (action) | Ref |
|---|---|---|---|
| `1` / `2` / `3` | T, D, S, Tp | Nature `red` / `green` / `unknown`. Tasks use `updateTask({task: {nature}})`, templates `updateTemplate` | `apps/web/src/components/Task/Task.tsx:1015-1063` |
| `MOD+Backspace` (no Shift) | **D only** | **Trash the task**: `trashTasks({ids: [taskId]})` with the undo toast. Focus moves down, else up, else is reset | `apps/web/src/components/Task/Task.tsx:925-929,1064-1080` |
| `Space` | tasks (T/D/S); no-op on Tp/N | `toggleTaskState`: flips `state` and sets `lastToggledAt = Date.now()`. Focus follows to the neighbour below (else above) whose state equals the *old* state | `apps/web/src/components/Task/Task.tsx:344-398`, `apps/slices/src/space/tasks.ts:475-490` |
| `A` | any | Opens the action menu (§6) | `apps/web/src/components/Task/Task.tsx:921,1083-1084` |
| `M` | any | Opens the project picker (§8). Picking a project: task → `moveTaskToProject` (to the **first section** of that project, **keeping its `orderToken`**); template → `moveTemplateToProject`; note → `moveNoteToProject` | `apps/web/src/components/Task/Task.tsx:1085-1088,1232-1251`, `apps/slices/src/space/tasks.ts:450-473` |
| `S` | tasks and templates | Opens the date picker. Picking a day: `scheduleTask({taskId, date, position: "append"})`. Clearing it: `removeFromDailyList`. Time inputs are **cut**. On a template, `S` opens "Time & duration" (**cut**) | `apps/web/src/components/Task/Task.tsx:938,1089-1099`, `apps/web/src/components/Task/TaskDatePicker.tsx:99-104,135,171`, `apps/web/src/components/Task/DropdownMenu.tsx:306-321` |
| `T` | tasks | Schedule for **today** (the live current date, `useCurrentDate`): `createDailyListIfNotPresent` + `addToDailyList({position: "append"})`. If already scheduled it moves the entry to the end of today. **The stash is untouched** | `apps/web/src/components/Task/Task.tsx:721-755,1100-1101`, `apps/web/src/components/DaysBoard/hooks.tsx:26-38` |
| `R` | tasks that are scheduled | "Reset schedule": `removeFromDailyList({taskId})`. A no-op if not scheduled | `apps/web/src/components/Task/Task.tsx:757-773,1102-1103` |
| `Shift+S` | tasks with `state === "todo"` and row ≠ S | Stash: `appHandleDrop({id: STASH_ID, modelType: "stash", dropId: listItem.id, dropModelType: listItem.type, edge: "top"})`, so it is prepended to the stash. **From a T row the day entry stays. From a D row the stash drop handler *deletes the daily entry*: stashing from a day column unschedules** (`stashColumnHandleDrop`, `apps/slices/src/space/stashEntries.ts:656-695`). Focus moves to the neighbour | `apps/web/src/components/Task/Task.tsx:775-803,1104-1105` |
| `Shift+T` | tasks with no `templateId` (not a generated instance) | Opens the repeat-rule dialog. Confirming runs `createTaskTemplateFromTask({task, now: Date.now(), data: {repeatRule}})` and focuses the new template | `apps/web/src/components/Task/Task.tsx:805-845,947-952,1106-1109` |
| `C` | tasks and templates | Creates an empty checklist item (`createItem({item: {parentId, parentType}})` in checklistItems) and focuses it for editing | `apps/web/src/components/Task/Task.tsx:602-624,1110-1113` |
| `Ctrl+H`/`Ctrl+L`, `Ctrl+←`/`Ctrl+→` | any row in a row region (day columns, board) | Moves the item to the adjacent column, next to the vertically closest item there (`getDOMColumnSiblingDropTarget`: edge `top` if the item's midpoint ≤ the target's, else `bottom`; an empty column gets its placeholder, edge `top`), via `appHandleDrop`. Focus follows to the moved row's new key (the entry id in a day or the stash) | `apps/web/src/components/Task/Task.tsx:446-506,1114-1117`, `apps/web/src/components/Focus/domNavigation.ts:220-314` |
| `Ctrl+J`/`Ctrl+K`, `Ctrl+↓`/`Ctrl+↑` | any | Moves the item one step down/up: `appHandleDrop` on the next/previous row with edge `bottom`/`top`. At a column boundary it crosses into the adjacent stacked column (sections in list view) through `getDOMAdjacentStackedPlaceholder`, landing at that column's near end | `apps/web/src/components/Task/Task.tsx:508-600,1118-1121`, `apps/web/src/components/Focus/domNavigation.ts:316-350` |
| `D` / `X` / `Backspace` | any | `appDeleteModel({id: listItem.id, modelType: listItem.type})` with the undo toast. **What is deleted depends on the row:** T → `trashTasks` (the tasks slice's delete); **D → `deleteDailyEntries` (removes it from the day only: unschedule)**; **S → `deleteStashEntries` (unstash only)**; Tp → template delete; N → note delete. Focus moves down, else up | `apps/web/src/components/Task/Task.tsx:400-444,1122-1126`, `apps/slices/src/space/app.ts:163-181`, `apps/slices/src/space/tasks.ts:562-569`, `apps/slices/src/space/dailyEntries.ts:766-775`, `apps/slices/src/space/stashEntries.ts:615-624` |
| `I` / `Enter` | any | Edit the title (`editByKey` + caret at end). Inside the editor, `Enter`/`Esc` exit edit mode back to focus (`RichTextExitKey = "Enter" \| "Escape"`) | `apps/web/src/components/Task/Task.tsx:1127-1134,1420-1423`, `apps/web/src/components/RichText/RichTextEditor.tsx:55` |
| `E` | any | Opens the details panel and starts editing the description | `apps/web/src/components/Task/Task.tsx:1135-1142` |
| `O` / `Shift+O` | any except a **done** task (no-op) | Create a sibling after/before (`createTaskNextToListItem({listItem, position, taskParams, projectSectionId})`, or `createNoteNextToSectionItem` on a note) and enter edit mode. The new task lands in the same list as the row: section, day or stash | `apps/web/src/components/Task/Task.tsx:626-678,1143-1150` |
| `O` / `A` / `I` (no modifiers) | an **empty column's placeholder** (day column, stash, section) | Add a task to that column (`onAddClick` / `handleAddTask`) | `apps/web/src/components/TasksGrid/TasksGrid.tsx:306-325`, `apps/web/src/components/ProjectView/ProjectTaskPanel.tsx:293-311` |
| `MOD+C` / `MOD+X` | focused row or selection, nothing being edited, no text selection | Copy/cut: the clipboard holds `{mode, keys, text}`, where `text` is each row's `data-copy-text` joined with `\n` and also written as `text/plain` | `apps/web/src/components/Selection/clipboard.ts:10-64` |
| `MOD+V` | a row focused and the system clipboard text still equals what was copied | **copy**: `pasteListItemCopies({listItems, id, modelType, edge: "bottom"})` makes copies after the target. **cut**: `appHandleDropMany` on the target, edge `bottom` (a move). The pasted items become the selection. A cut is consumed by one paste; pasting a cut onto one of its own items is a no-op. Pasting images onto a row attaches them (**cut**) | `apps/web/src/components/GlobalListener/GlobalListener.tsx:275-347`, `apps/web/src/components/Selection/useSelectionActions.ts:182-217`, `apps/slices/src/space/selection.ts:259-379` |

**Mouse selection.** `MOD+Click` toggles a row in the selection (`toggleSelected`). `Shift+Click` selects a range from the anchor (`selectRangeTo`). A plain click focuses and clears the selection (`apps/web/src/components/Task/Task.tsx:1269-1312`, `apps/web/src/store/focusSlice.ts:252-293`). There is **no "select all" shortcut**: `Ctrl+A` is quick add.

## 5. Shortcuts with a multi-selection (≥ 2 rows)

These run from any selected row's handler (`apps/web/src/components/Task/Task.tsx:954-1013`) and call `useSelectionActions` (`apps/web/src/components/Selection/useSelectionActions.ts:94-359`), which in turn calls the slices actions in `apps/slices/src/space/selection.ts`.

| Key | Effect | Slices action |
|---|---|---|
| `1`/`2`/`3` | Set nature on all | `setListItemsNature` (`apps/slices/src/space/selection.ts:135`) |
| `MOD+Backspace` | Trash all the tasks behind the rows (any row kind) | `trashListItemTasks` (`:195-204`) |
| `Space` | If any is todo, all become done; else all become todo | `setListItemsTaskState` (`:119`); rule in `apps/web/src/components/Selection/useSelectionActions.ts:219-233` |
| `A` | Action menu in bulk mode | — |
| `M` | Project picker; moves the items (not their entries) | `moveListItemsToProject`: `appHandleDropMany` on the project, edge `bottom` (`:244-257`). **Differs from single-row `M`**, which uses `moveTaskToProject` |
| `S` | Date picker, then schedule all | `scheduleListItems`: `scheduleTask({position: "append"})` per task (`:206-216`) |
| `T` | Schedule all for today | `scheduleListItems` |
| `R` | Unschedule all | `unscheduleListItems`: `deleteDailyEntriesByTaskIds` (`:218-229`) |
| `Shift+S` | Stash all (stash rows are skipped) | `stashListItems`: `appHandleDropMany` on the stash, edge `top` (`:231-242`) |
| `Ctrl+H/L/←/→` | Move all to the adjacent column | `appHandleDropMany` (`apps/web/src/components/Selection/useSelectionActions.ts:339-357`) |
| `Ctrl+J/K/↓/↑` | Move the block past the next unselected row | `appHandleDropMany` (`apps/web/src/components/Selection/useSelectionActions.ts:299-337`) |
| `D`/`X`/`Backspace` | Per row, the same as single-row `D` (trash, unschedule or unstash by row kind) | `deleteListItems`, which calls `appDeleteModel` per ref (`:185-193`) |
| Assign (menu only) | Set the assignee on all | `setListItemsAssignee` (`:160`) |

Not available with a selection (the handler returns `false`): `O`, `I`/`Enter`, `E`, `C` and `Shift+T`.

`hasMultiSelection()` drops a selection whose rows have scrolled out of the DOM, so single-row shortcuts work again (`apps/web/src/components/Selection/useSelectionActions.ts:64-73`).

## 6. Task action menu (`A`, or the "…" button): the command list

`TaskDropdownMenu` (`apps/web/src/components/Task/DropdownMenu.tsx:94-445`), wired in `apps/web/src/components/Task/Task.tsx:1632-1682`. The labels and the shortcut hints shown are verbatim. Inside the menu, `J`/`K` move between items (`:183-195`), and other keys are forwarded to the row shortcut handler (`:197-202`).

| # | Label | Hint | Enabled when (single row) | Bulk | Action |
|---|---|---|---|---|---|
| 1 | Open page | — | always; hidden in bulk | — | opens the item page/route |
| 2 | Mark as done / Mark as todo (bulk: Toggle done) | `Space` | `isTask(item)` | yes | `handleTick` / `selection.toggleDone` |
| 3 | Move to project | `m` | always | yes | project picker |
| 4 | Assign to ▸ `Anyone`, then each member by `memberName` | — | task or template, and the space has > 1 member | yes | `updateTask({assignee})` / `updateTemplate({assignee})`; bulk `setListItemsAssignee`. `Anyone` = `null`. The current value is check-marked as `(assignee ?? null) === option.id`, so **unset and Anyone both show as Anyone** (`:178-181,274-294`, `apps/web/src/components/Task/Task.tsx:1314-1320`) |
| 5 | Stash task (bulk: Stash tasks) | `S` | task, todo, row ≠ stash entry | yes | §4 `Shift+S` |
| 6a | Schedule Date | `s` | task | yes | date picker |
| 6b | Time & duration (templates instead of 6a) | `s` | template | — | **cut** |
| 7 | Schedule today | `t` | task | yes | §4 `T` |
| 8 | Reset schedule | `r` | task and scheduled | yes | §4 `R` |
| 9 | Add checklist item | `c` | task or template; hidden in bulk | — | §4 `C` |
| 10 | Convert to template | `T` | task without `templateId`; hidden in bulk | — | §4 `Shift+T` |
| 11 | Convert to note | — | task | — | **cut** (notes) |
| 12 | Convert to task | — | note | — | **cut** (notes) |
| 13 | Add task after / Add note after | `o` | not done; hidden in bulk | — | §4 `O` |
| 14 | Add task before / Add note before | `O` | not done; hidden in bulk | — | §4 `Shift+O` |
| — | *(separator)* | | | | |
| 15 | Move up | `^k` | always | yes | §4 `Ctrl+K` |
| 16 | Move down | `^j` | always | yes | §4 `Ctrl+J` |
| 17 | Move left | `^h` | always | yes | §4 `Ctrl+H` |
| 18 | Move right | `^l` | always | yes | §4 `Ctrl+L` |
| — | *(separator)* | | | | |
| 19 | Delete (bulk: ``Delete ${selectionCount} items``) | `d` | always | yes | §4 `D` |

There is no "Convert template to task" in this menu. That conversion is a v1/MCP route (`POST /task-templates/{id}/convert-to-task`, `apps/api/src/http/v1/taskTemplates.ts:309`).

On mobile, the focused row shows a toolbar with only **Delete** and **Task details** (`apps/web/src/components/Task/MobileTaskToolbar.tsx:32-75`).

## 7. Projects, folders, checklist

**Focused project row** (`ProjectItem`, `apps/web/src/components/ProjectView/ProvecjtView.tsx:204-254`):

| Key | Effect |
|---|---|
| `D`/`X`/`Backspace` | `deleteProjects({ids: [project.id]})` with the undo toast; focus moves to a neighbour |
| `I` | Rename (`editByKey(... "ProjectItem")`) |
| `A`/`O`, `Shift+A`/`Shift+O` | **No-op** (`// TODO: fix it`, `:243-253`) |

A mouse-down outside resets focus (`:190-202`).

**Sidebar tree row menu** (`apps/web/src/components/Sidebar/SidebarProjectTree.tsx:483-524`):

- Project rows: "New sub-project", "New folder", "Move to…".
- Folder rows: "Rename" (prompt "Enter folder title"; `updateProjectFolder`), "New project", "New folder", "Move to…", "Delete folder" (`deleteProjectFolders`, with undo).
- `Enter`/`Space` on a folder row collapses or expands it (`:352-357`).
- Nesting and reordering are by drag or "Move to…" (`ProjectTreeMoveDialog`).

**Checklist** (`apps/web/src/components/Checklist/Checklist.tsx`):

- `Enter` while editing an item creates the next item (`createItemAfter`) and focuses it. `Esc` returns focus to the parent task (`:286-297`).
- Backspace in an empty item removes it (`onEmptyBackspace`, `:341`).
- With click-to-edit, `Enter`/`Space` on a read-only item starts editing (`:360-370`).
- The checkbox calls `toggleChecklistItemState` (`:314-327`).

## 8. Dialogs

**Search palette** (`apps/web/src/components/Search/SearchDialog.tsx:200-260`):

- Input placeholder "Search tasks, notes, and topics...".
- `↓` / `Ctrl+J` / `Ctrl+N` next result; `↑` / `Ctrl+K` / `Ctrl+P` previous; `Home`/`End`. The selection wraps around.
- `Enter` opens the selected hit (a task → its item page or location, `:72-87`).
- Ranking and indexing are in `docs/fork/trash-search-undo.md`.

**Project picker for Move** (`apps/web/src/components/MoveTaskModel/MoveModel.tsx:23-156`):

- Lists `projectsInTreeOrder` minus `exceptProjectId`.
- Filter: case-insensitive substring over `"<path> / <title>"`.
- `↓`/`Ctrl+J`, `↑`/`Ctrl+K` move the highlight (clamped, no wrap). `Enter` picks.
- Disables focus while open.

**Quick add**: §3. **Repeat (convert to template)**: `RepeatModal`, opened by `Shift+T`.

## 9. Cut-feature shortcuts (do not port)

- **Calendar / time grid** (`apps/web/src/components/Calendar/useCalendarKeys.ts:64,84-302`): 15-minute moves, day moves, "Remove from the day".
- **Mindmap** (`apps/web/src/components/Mindmap/mindmapKeys.ts`, guide `:188-252`).
- **Notes**: Convert to note / task, Add note after/before.
- **Attachments**: image paste onto a row sets a cover (`apps/web/src/components/GlobalListener/GlobalListener.tsx:280-337`); the attachment preview's arrow keys (`apps/web/src/components/Attachments/AttachmentPreview.tsx:90`).
- **Times**: the date picker's time inputs (`apps/web/src/components/Task/TaskTimeInputs.tsx`); "Time & duration" for templates.
- **Comments.**
- **Rich-text formatting keys** (Yjs editor).
- **The Electron popup.** It is replaced by `iwilldo-desktop --quick-add`.

## 10. Proposed IWillDo command set, derived from the fork

One `Event::Command` per row. The default keys are the fork's, adjusted per PLAN §5.

`FocusUp/Down/Left/Right`, `ExtendSelectionUp/Down`, `ToggleSelect`, `ClearSelection` (Esc chain: selection → pending cut → focus), `MoveUp/Down/Left/Right`, `NewBelow/NewAbove`, `EditTitle`, `EditDescription`, `AddChecklistItem`, `ToggleDone`, `SetNature(Red|Green|Unknown)`, `PickDate`, `ScheduleToday`, `Unschedule`, `Stash`, `MoveToProject`, `ConvertToTemplate`, `RemoveFromList` (the fork's `d`: trash/unschedule/unstash by row kind), `Trash` (the fork's `MOD+Backspace`), `Assign(member|Anyone)`, `OpenActions`, `Copy/Cut/Paste`, `Undo/Redo`, `Search`, `QuickAdd`, `ToggleStash`, `ToggleDetails`, `ToggleProjectsView`, `Zen`, `Help`, `ToggleSidebar`.

These are new commands with no fork key: `PrevWeek/NextWeek`, `TogglePlanMode` (2 weeks ⇄ Today), `RollOverdueToToday`, `RestoreFromTrash`.

## Differences from PLAN.md

PLAN §5 "Keyboard (TUI and GUI)" says the default keymap "is the fork's shortcut set". Where it differs from the fork:

1. **`T` converts to a template**: the fork's key is **`Shift+T`**. `T` is "schedule today", which PLAN also binds to `t`, so this is consistent once read as case-sensitive: `t` today, `T` template. The fork's guide doesn't list `Shift+T` at all.
2. **`S` stashes**: matches the fork's `Shift+S`.
3. **`d`/`x` "trash"**: in the fork, `d`/`x`/`Backspace` trash only on a section row. On a **day row they unschedule**, on a **stash row they unstash** (`appDeleteModel` of the entry). Trashing from a day row is `MOD+Backspace`. PLAN's "trash" wording loses this; the core needs either both commands or a deviation entry.
4. **`z` zen mode**: the fork's `Z` is one-way (it closes the stash, details and projects view) and works only on the timeline board. PLAN implies a toggle.
5. **`u` undo**: matches. **Redo**: the fork has both `Ctrl+R` and `MOD+Shift+Z`, matching PLAN's TUI `Ctrl-r` and GUI `Ctrl-Shift-Z`.
6. **Ctrl vs Cmd**: the fork's moves use **Control on every platform** (`ctrlKey`), not ⌘. PLAN's `Ctrl-hjkl` matches.
7. **Not in PLAN but in the fork:**
   - `a` action menu;
   - `p` projects-view toggle;
   - `Ctrl+A` quick add (in-app);
   - `MOD+C/X/V` copy/cut/paste (PLAN's matrix row "copy, cut and paste" has no keys);
   - `Shift+J/K` extend selection;
   - `MOD+Click`/`Shift+Click`;
   - Esc chain;
   - `MOD+B` sidebar;
   - arrow-key aliases for hjkl.
8. **In PLAN but not in the fork:**
   - previous/next week keys (the fork has none; the timeline is an infinite scroller);
   - a one-key **Plan ⇄ Today toggle** (the fork's `P` toggles the *projects view*, a different panel);
   - "roll overdue to today" as one action (there is no such action anywhere in the fork; `overdue` appears in the web app only as sidebar/project counts, `apps/web/src/components/Sidebar/SidebarProjectTree.tsx`, `apps/web/src/components/ProjectView/ProvecjtView.tsx`);
   - nature `1/2/3` *is* in the fork, but undocumented outside the Calendar group.
9. **Quick-capture syntax** (PLAN §5, `@today #project !r +stash`) has no fork counterpart. The fork's quick add is a form with a title, project, section and date (`apps/web/src/components/QuickAdd/QuickAddDialog.tsx:181-212`), and its popup only adds plain titles to the Inbox. This is new behaviour, not a port.
10. **Help `?`**: matches.

## Open questions

1. **Single-row vs bulk "Move to project":** single uses `moveTaskToProject` (first section, keeps the old `orderToken`, `apps/slices/src/space/tasks.ts:450-473`); bulk uses `appHandleDropMany` on the project with edge `bottom`. Which placement should IWillDo's `MoveToProject` use for both? The ordering survey should confirm what a project drop does.
2. **`Shift+S` from a day row unschedules** (stash drop deletes the daily entry, `apps/slices/src/space/stashEntries.ts:676-693`), but from a section row it keeps the day. PLAN §5 "the stash is independent of the day; scheduling never unstashes" covers scheduling only. Keep the asymmetry for stashing?
3. **`d` semantics:** keep "remove from this list" (row-kind dependent), or make `d` always trash, per PLAN? This affects muscle memory in day columns.
4. **Zen:** toggle or one-way? Should it apply to every view in IWillDo, not just the plan?
5. **`u` with modifiers:** the fork's `U` undo ignores modifiers (`code === "KeyU"` alone). Probably accidental; IWillDo should bind plain `u` only.
6. **"Schedule today" on an already-scheduled task** moves it to the end of today's list, which re-orders it even when it is already today. Keep it?
