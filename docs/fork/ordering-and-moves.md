# Fork: ordering and moves

Paths are relative to `~/local/projects/Ido` @ `251ba447`. Code from `node_modules` is cited by package name and version plus the path inside the package.

This document covers order tokens, how every ordered list is read, every way a task (and section, project, folder, checklist item) moves, the drop rules, the sync-time entry merge, multi-select bulk moves, and copy/cut/paste. Recurrence generation, trash, assignees and the MCP/REST wire formats have their own documents; they are referenced here only where they place things.

## 1. The rows that carry position

| Row | Position fields | Index used for order | Notes |
|---|---|---|---|
| `tasks` | `projectSectionId`, `orderToken`; `state`, `lastToggledAt` | `byProjectSectionIdOrderStates [projectSectionId, state, orderToken]`, `byProjectSectionIdStatesToggledAt [projectSectionId, state, lastToggledAt]` | `apps/slices/src/space/tables.ts:29-31,49-59` |
| `task_templates` | `projectSectionId`, `orderToken` | `byProjectSectionIdOrderStates [projectSectionId, orderToken]` | shares the section order space with tasks (`tables.ts:77,82,97-98`) |
| `notes` (cut) | `projectSectionId`, `orderToken` | `byProjectSectionIdOrder` | also shares the section order space (`tables.ts:112-113,121-122`) |
| `daily_lists` | `date` (`"yyyy-MM-dd"`) | `byDate` **uniqhash**, `byDateOrdered [date, id]` | one row per date (`tables.ts:195-202`) |
| `daily_entries` | own `id`, `taskId`, `dailyListId`, `orderToken`, `createdAt`, `time` (cut) | `byTaskId` **uniqhash**, `byDailyListIdTokenOrdered [dailyListId, orderToken]` | `tables.ts:209-222` |
| `stash_entries` | own `id`, `taskId`, `orderToken`, `createdAt` | `byTaskId` **uniqhash**, `byTokenOrdered [orderToken]` | one global stash per space (`tables.ts:287-296`) |
| `project_sections` | `projectId`, `orderToken` | `byProjectIdOrderToken` | `tables.ts:229-240` |
| `projects` | `parentId` (folder or project, null/absent = root), `orderToken`, `isInbox` | `byOrderToken` | `tables.ts:129-151` |
| `project_folders` | `parentId`, `orderToken` | `byOrderToken` | shares one order space per parent with projects (`tables.ts:156-168`) |
| `checklist_items` | `parentType` (`task`/`template`), `parentId`, `orderToken`, `state`, `checkedAt` | `byParentOrder [parentType, parentId, orderToken]` | `tables.ts:307-322` |

The day and the stash are **separate rows with their own IDs**, not fields of the task. A task has at most one day because `daily_entries.byTaskId` is a unique hash index (`tables.ts:221`), and at most one stash entry because `stash_entries.byTaskId` is too (`tables.ts:295`). The two tables are independent: a task can have one daily entry and one stash entry at the same time (test "allows one daily and one stash entry for the same task", `apps/slices/src/space/entryMerge.test.ts:608-655`).

**IWillDo mapping (PLAN §3):** `home = (projectSectionId, orderToken)`, `day = Option<(dailyList.date, dailyEntry.orderToken)>`, `stash = Option<stashEntry.orderToken>`. The entry IDs, `daily_lists` rows and entry `createdAt` disappear; the importer resolves `dailyEntry.dailyListId → daily_lists.date`. Entry IDs in live data are either uuidv7 (`dailyEntries.ts:541`, `stashEntries.ts:468`) or, for rows from the `entry-identity-v2` migration, uuidv5 of the task ID (`apps/slices/src/space/entryStorageMigration.ts:227-228`, namespace `"<modelType>-identity-v2"`); legacy tables `task_projections` / `stash_projections` (`entryStorageMigration.ts:20-23`) should not appear in current databases.

## 2. Order tokens

### 2.1 Library and alphabet

All order tokens are made by **`fractional-indexing-jittered` 1.0.0** (CC0, `apps/slices/package.json:26`, also a dependency of `apps/api` and `apps/web`), almost always through `generateJitteredKeyBetween(lower, upper)`; the project tree also uses `generateNJitteredKeysBetween` (`apps/slices/src/space/projectTree.ts:11-14`).

The character set (`fractional-indexing-jittered` 1.0.0, `lib/index.js:78-90`):

```js
chars: "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz",
firstPositive: "a",
mostPositive: "z",
mostNegative: "A"
```

- A key is an **integer part** plus an optional fraction, like the classic `fractional-indexing`: the integer head character fixes the integer length (`integerLength`, `lib/index.js:98-117`); `a0` is the first positive integer (`startKey`, `lib/index.js:242-244`), `a1`, `a2`, … follow, `Zz` precedes `a0`.
- `generateKeyBetween(lower, upper)` (`lib/index.js:382-404`): both null → `"a0"`; lower null → decrement the integer part of `upper`; upper null → increment the integer part of `lower`; both set → the base-62 midpoint (`midPoint`, `lib/index.js:148-162`). Throws `` `${lower} >= ${upper}` `` when `lower >= upper` (`lib/index.js:400-402`).
- **Jitter** (`generateJitteredKeyBetween`, `lib/index.js:415-422`): the key is padded with `"0"`s if needed and a random offset in `[0, jitterRange)` is added, `jitterRange = floor(62^3 / 5) = 47665` (`lib/index.js:10`). Padding is the smallest `n` with `62^n > jitterRange - distance` (`paddingNeededForDistance`, `lib/index.js:371-379`). In practice the first key is `"a0"` plus three random base-62 characters, e.g. `a0Xk9`, and a key between two neighbours is their midpoint plus up to three random characters. **Two replicas making the "same" move get different tokens.**
- Validation errors the importer may meet: `"invalid firstChar on key"` (`lib/index.js:100-102`), `"invalid order key length: " + key` (`lib/index.js:255-257`), `"invalid integer length: " + integer` (`lib/index.js:261-263`).
- `generateNJitteredKeysBetween(lower, upper, n)` (`lib/index.js:423-432`) spreads `n` keys by recursive bisection.

### 2.2 Comparison and tie-breaking

- Tokens are compared as **plain strings** (`<`, `>` in JS, i.e. UTF-16 code-unit order, which equals byte order for this ASCII alphabet): `projectSectionItems.ts:100-109`, `projectTree.ts:35-44`, `stashEntries.ts:321-328`, `selection.ts:270-272`.
- **HyperDB btree indexes always end with `id`:** if the last indexed column is not `id`, `id` is appended (`@will-be-done/hyperdb` 0.15.0, `dist/bptree-inmem-driver-C5jxtgRh.js:994`; same rule for SQLite, `dist/sqlite-common-YBFtp0gw.js:28`). So every single-table ordered read is by `(orderToken, id)` ascending (or both descending with `.order("desc")`).
- The **section list merges three tables** (todo tasks, templates, notes) and re-sorts with a JS sort on `orderToken` only (`projectSectionItems.ts:73-111`). On equal tokens the stable sort keeps tasks before templates before notes, each by `id` ascending. No `id` tie-break across tables.
- The **project tree** sorts siblings by `(orderToken, id)` explicitly (`projectTree.ts:35-44`; test "orders folders and projects under one parent by order token, then ID", `projectTree.test.ts:115-126`).

### 2.3 Re-keying

- **Only the project tree re-keys.** `writeChildren` (`projectTree.ts:265-315`) places each run of moved rows between its unmoved neighbours with `generateNJitteredKeysBetween(before, after, runLength)`; if any run's neighbours are not strictly ordered (`before < after` fails, i.e. siblings share a token) it re-keys the **whole sibling list** in its shown order with `generateNJitteredKeysBetween(null, null, ordered.length)` (`projectTree.ts:289-299`). Tests: `projectTree.test.ts:304-318` ("moves next to siblings that share an order token"), `:320-328`.
- **Nothing else re-keys.** Sections, days, the stash, section lists and checklists only ever generate one new key between two neighbours. With equal neighbour tokens:
  - plain `generateJitteredKeyBetween(x, x)` throws `"x >= x"`; that is the path of `taskHandleDrop` (`tasks.ts:376-390`), `dailyEntryHandleDrop` (`dailyEntries.ts:446-462`), `stashEntryHandleDrop` (`stashEntries.ts:389-405`), `projectSectionHandleDrop` (`projectSections.ts:494-511`), `projectHandleDrop` (`projects.ts:468-481`);
  - `generateKeyPositionedBetween` in `apps/slices/src/space/utils.ts:89-107` guards against it by dropping a neighbour that is not strictly before/after the item (`before && before.orderToken < item.orderToken ? before.orderToken : null`), which avoids the throw but can place the new key on the wrong side of that neighbour. A second, unguarded `generateKeyPositionedBetween` lives in `apps/slices/src/utils.ts:22-42`.
- Ties are rare in practice because of jitter, but synced concurrent moves can produce them only by coincidence; the fork has no repair for item lists.

### 2.4 Position helpers

```ts
// apps/slices/src/space/utils.ts:113-134
export const orderPositionArg = v.union(
  v.literal("append"),
  v.literal("prepend"),
  { ...orderPositionPairArg, normalize(...) /* length must be 2: "expected array of length 2" */ },
);
export type OrderPositionArg = "append" | "prepend" | (OrderableItem | null)[];
```

- `generateOrderTokenPositioned(parentId, {firstChild, lastChild}, position)` (`utils.ts:18-47`): `"append"` → after the parent's last child, `"prepend"` → before its first child, `[a, b]` → between `a` and `b` (missing side = open).
- "First/last child" is computed over the **visible todo list**, not the raw table: `firstProjectSectionItem`/`lastProjectSectionItem` (`projectSectionItems.ts:47-71`) use the merged todo-tasks/templates/notes list; `firstDailyEntryChild`/`lastDailyEntryChild` (`dailyEntries.ts:339-365`) and `firstStashEntryChild`/`lastStashEntryChild` (`stashEntries.ts:254-282`) use todo tasks only. Exception: `addToDailyList` and `addToStash` append/prepend against **all** entries, done included (`dailyEntries.ts:707-725`, `stashEntries.ts:586-594`).

## 3. How each ordered list reads

| List | Todo part | Done part | Source |
|---|---|---|---|
| Section | todo tasks + templates + notes, by `orderToken` (§2.2) | done tasks by `lastToggledAt` **desc** (index desc, so ties by `id` desc). The web shows 5 and fetches 6 to know whether to offer "Show more" | `projectSectionItems.ts:73-111,256-279`; `tasks.ts:191-210` |
| Day | entries by `(orderToken, id)` whose task is todo | entries whose task is done, by task `lastToggledAt` desc (JS sort, stable over the token order) | `dailyEntries.ts:192-216,218-265,283-337` |
| Stash | entries by `(orderToken, id)` whose task is todo | done, by `lastToggledAt` desc then task `id` **asc** (`localeCompare`) | `stashEntries.ts:139-166,177-252` |
| Sections of a project | `(orderToken, id)` | — | `projectSections.ts:105-123` |
| Sidebar tree | per parent, projects and folders mixed, `(orderToken, id)`; the inbox is never in the tree | — | `projectTree.ts:105-133` |
| Pickers | the inbox, then the tree depth-first (projects only) | — | `projectTree.ts:163-181` |
| Checklist | `byParentOrder` `(orderToken, id)`; checking an item moves it (below) | — | `checklistItems.ts:75-87,251-293` |

**Done tasks keep their position fields.** Toggling sets `state` and `lastToggledAt = Date.now()` and touches nothing else: `toggleTaskState` (`tasks.ts:475-490`), `setListItemsTaskState` (`selection.ts:119-133`), the MCP `update_tasks` (`apps/api/src/mcp/bulk.ts:230-232`) and REST `updateTask` (`apps/api/src/services/tasks.ts:274-276`, only when the state changes). The task keeps its `orderToken`, daily entry and stash entry, so it shows in the done part of the same section, day and stash, and un-doing it puts it back at its old token. `createTask` also sets `lastToggledAt: Date.now()` (`tasks.ts:308`).

**Checklist items:** checking moves the item to the top of the done group (between the last todo and the first done item, or to the end if none is done) and sets `checkedAt`; unchecking keeps its token and clears `checkedAt` (`checklistItems.ts:251-293`). New items append (`checklistItems.ts:163-172`).

## 4. Every move

All of these are HyperDB actions in `apps/slices` run by the web client and by the server (MCP, REST), except where an API file is cited. "Edge" `top` means before the target / prepend into a container; `bottom` means after / append (§5.4).

### 4.1 Where new tasks go

| Entry point | Section position | Day / stash |
|---|---|---|
| `createTaskInSection(projectSectionId, position)` | `generateOrderTokenPositioned` over the todo section list (`projectSections.ts:349-380`) | — |
| `o` / `O` on a section row: `createTaskNextToSectionItem(itemId, "after"/"before")` | next to the item (`projectSectionItems.ts:363-396`) | — |
| `o` / `O` on a day row: `createDailyEntrySibling` | new task next to the original in **its section**, and a new daily entry next to the original entry (`dailyEntries.ts:607-642`) | day only |
| `o` / `O` on a stash row: `createStashEntrySibling` | same, in the section (`stashEntries.ts:529-562`) | stash only |
| `createTaskInList(dailyListId, projectId, listPosition, sectionPosition)` | in the project's first section (`dailyLists.ts:343-370`, `projects.ts:554-587`) | `addToDailyList` |
| `createTaskInStash` | first section of `projectId` (`stashEntries.ts:714-742`) | `addToStash` |
| MCP `create_tasks` | **append** to `sectionId` or the inbox section (`bulk.ts:150-170`) | `stash: true` → `addToStash(append)`; `date` → `scheduleTask(append)` (`bulk.ts:171-179`) |
| REST create in a section | `placement` (default `last`) via `resolveCreatePosition` (`apps/api/src/services/tasks.ts:181-224`) | — |
| REST create in the stash | inbox section, `prepend`; stash `placement` default `first` (`apps/api/src/services/stash.ts:150-190`) | stash |
| Recurring generation | right after its template in the template's section (`createTaskAfterSectionItem`, `taskTemplates.ts:780-783`, `projectSectionItems.ts:398-422`) | `createEntryInDailyList` **prepends** to the day (`dailyEntries.ts:663-688`, `taskTemplates.ts:790-794`) |

`createProject` gives a new project the sections `Week`, `Month`, `Ideas` (appended in that order); the inbox gets one section `Inbox` with the deterministic id `uuidv5("projectCategory/inbox", spaceId)` (`projects.ts:356-378`, `projectSections.ts:95-103`, `apps/slices/src/traits/dbId.ts:24-40`: `uuidv5(`${objectType}/${identifier}`, dbId)`).

### 4.2 Reorder within a section

Dropping an item on a section row (`taskHandleDrop`, `tasks.ts:344-448`; template target: `taskTemplateHandleDrop`, `taskTemplates.ts:660-750`):

- neighbours come from `projectSectionItemSiblings` over the **todo** section list (`projectSectionItems.ts:310-336`);
- `edge: "top"` → key between the target's upper neighbour and the target; `"bottom"` → between the target and its lower neighbour (`tasks.ts:376-390`; the template target uses the guarded helper, `taskTemplates.ts:692-696`);
- the dropped task/template/note gets `projectSectionId = target.projectSectionId` and the new key, so the same handler also **moves it into the target's section** (`tasks.ts:392-415`).
- Keyboard `Ctrl-k`/`Ctrl-j` (and `Ctrl-↑/↓`) is the same drop on the row above/below (§9).

### 4.3 Move to another section or project

| Gesture / API | Lands | Code |
|---|---|---|
| Drop on a row of another section | next to that row (§4.2) | `tasks.ts:392-399` |
| Drop on a **section header** | `top` → before the first todo item, `bottom` → after the last; empty section → `generateJitteredKeyBetween(null, null)`. Rejected if the item is already in that section (`dropRules.ts:225-236`) | `projectSections.ts:515-570` |
| Drop on a **project** in the sidebar | the project's **first** section (by section order), `prepend`/`append` | `projects.ts:487-547` |
| Move dialog (`m`) on one task, task details, mindmap: `moveTaskToProject` | the project's first section, **`orderToken` unchanged** (it lands wherever its old token sorts there). Throws `"Task not found"` / `"No sections found"` | `tasks.ts:450-473`; callers `apps/web/src/components/Task/Task.tsx:1240-1243`, `ItemDetails/TaskBody.tsx:373` |
| Move dialog with a multi-selection: `moveListItemsToProject` | the project's first section, **appended in selection order** (drop on project, `bottom`) | `selection.ts:244-257`, test `selection.test.ts:202-220` |
| MCP `move_tasks` `{id, sectionId}` | **end** of the section: after the max token of the last todo task, last template and last note, excluding the moving task (`lastOrderTokenOfSection`) | `apps/api/src/mcp/bulk.ts:301-355` |
| REST `POST /tasks/{id}/move` `{projectSectionId, placement}` | `placement` resolved against the destination's todo section list **without the moving task** | `apps/api/src/services/tasks.ts:306-344` |

A section/project move changes only `projectSectionId` and `orderToken`. The task's daily entry and stash entry stay ("Keep the entry in the daily list", `tasks.ts:427`, `projectSections.ts:568`, `projects.ts:545`); a dropped **daily entry** moves its underlying task and keeps the entry (`tasks.ts:416-428`). A dropped **stash entry** is unwrapped to its task and its stash entry is deleted (§5.3). `state` never changes.

### 4.4 Schedule to a day

**Daily lists.** A day is a `daily_lists` row with `date: "yyyy-MM-dd"` (format `dailyDateFormat`, `utils.ts:49`) and a deterministic id `dailyListGetId(date) = uuidv5("dailyList/<date>", spaceId)` (`dailyLists.ts:272-278`, `traits/dbId.ts:37-39`). `createDailyListIfNotPresent(date)` creates it on demand, **outside undo** ("Views create lists just by showing a date; undo must not remove them", `dailyLists.ts:306-318`); views create lists for every shown date (`createManyDailyListsIfNotPresent`, `dailyLists.ts:320-333`). Lists are **never deleted**: the registered delete is a no-op so generic deletion can't tombstone them (`dailyLists.ts:335-341`; test `dailyLists.test.ts:135`). Concurrent creation on two devices converges on the same row (test `entryMerge.test.ts:176-268`).

**`scheduleTask({taskId, date, position, time?})`** (`dailyEntries.ts:743-764`): `createDailyListIfNotPresent(date)`, then `addToDailyList`, then (only if `time` is passed) `setDailyEntryTime` (cut). Returns the entry.

**`addToDailyList({taskId, dailyListId, position})`** (`dailyEntries.ts:690-741`), `"Task not found"` if missing:

- `"append"` → after the **last entry of the list including done ones** (`.order("desc").limit(1)` on `byDailyListIdTokenOrdered`);
- `"prepend"` → before the first entry (done included);
- `[a, b]` → between the two given entries;
- then `upsertDailyEntry`.

**`upsertDailyEntry`** (`dailyEntries.ts:580-605`): if the task already has an entry (`byTaskId`), **update** that entry's `dailyListId` and `orderToken` (same entry id; its `time` is kept); otherwise `createDailyEntry`. So scheduling replaces the old day; there is never a second entry.

**`createDailyEntry`** (`dailyEntries.ts:528-553`): new uuidv7 id, `createdAt: Date.now()`, then `assignProjectDefaultOwner(taskId)`: if the task's `assignee` is **absent** (`undefined`, not `null`), set it to the project's `defaultAssignee` if that is set (`dailyEntries.ts:509-526`). This runs only when an entry is **created**, not when an existing entry moves to another day. (Details in `assignees-and-members.md`.)

`updateDailyEntry` refuses to change `taskId`: `"Cannot change a daily entry taskId"` (`dailyEntries.ts:564-566`); `"Entry not found"` if missing.

Entry points:

| Entry point | Position | Stash |
|---|---|---|
| Date picker (`s`) on one task | `scheduleTask(append)` (`apps/web/src/components/Task/TaskDatePicker.tsx:99-104`) | kept |
| `t` (today) on one task | `addToDailyList(append)` on today (`Task.tsx:721-755`) | kept |
| Selection: date picker / `t` | `scheduleListItems` → `scheduleTask(append)` per task, in selection order (`selection.ts:206-216`) | kept |
| Drag/keyboard onto a **day column** (`dailyList` target) | `top` → prepend, `bottom` → append (`dailyLists.ts:372-415`) | **a dragged stash row leaves the stash** |
| Drag/keyboard onto a **day row** (`dailyEntry` target) | between the target entry and its neighbour, neighbours over all entries incl. done (`dailyEntries.ts:367-396,419-485`) | **a dragged stash row leaves the stash** |
| MCP `schedule_tasks {id, date}` | `scheduleTask(append)`; if the task is already on that date, nothing moves (only `time` is applied) (`bulk.ts:260-278`) | kept |
| REST `POST /tasks/{id}/schedule {date, time?, placement?}` | default `last`; `before`/`after` need `anchorId` = a **task** whose entry is on that date, else `"Placement anchor must be an entity in the destination collection"` (409) (`apps/api/src/services/scheduling.ts:21-85`, `placement.ts:15-28`) | kept |
| Recurring generation | prepend (`createEntryInDailyList`) | — |

Rules: done tasks can't be dropped on a day (§5.2) but **can** be scheduled through MCP, REST, `t` and the date picker (no state check in `scheduleTask`, `scheduling.ts`, `bulk.ts:241-299`). Dropping a task on the column of the day it is already on is rejected (`dropRules.ts:217-224`); reordering inside a day goes through a row.

### 4.5 Unschedule

`removeFromDailyList({taskId})` → `deleteDailyEntriesByTaskIds` deletes the task's entry; the `daily_lists` row stays (`dailyEntries.ts:495-507,644-650`). Entry points: `r` (`Task.tsx:757-773`, only if the task is scheduled), delete (`d`/`x`/Backspace) on a **day row**, which runs `appDeleteModel` on the daily entry, i.e. unschedules, while the same key on a section row trashes the task (`Task.tsx:400-444`, `tasks.ts:563-568`), selection unschedule (`selection.ts:218-229`), MCP `schedule_tasks {date: null}` (`bulk.ts:255-259`, `"time needs a date"` if a time is passed with it), REST `DELETE /tasks/{id}/schedule` (`scheduling.ts:87-106`), and moving a day row to the stash (§4.6). The stash entry is untouched.

### 4.6 Stash and unstash

The stash is one ordered list per space (`allStashEntriesOrdered`, `stashEntries.ts:118-127`), modelled in drops as the virtual model type `"stash"` with id `STASH_ID = "stash-singleton"` (`stashEntries.ts:630-631`).

- **`addToStash({taskId, position})`** (`stashEntries.ts:573-613`): `append`/`prepend` against all stash entries (done included), or between a pair; then `upsertStashEntry`, which **updates** the existing entry's `orderToken` or creates one (uuidv7, `createdAt`) (`stashEntries.ts:457-527`). `"Task not found"`; `updateStashEntry` refuses `taskId` changes: `"Cannot change a stash entry taskId"` (`stashEntries.ts:488-490`).
- **`removeFromStash({taskId})`** deletes the entry (`stashEntries.ts:564-571`).

| Entry point | Effect | Day |
|---|---|---|
| `S` on one task: `appHandleDrop(stash, row, edge "top")` (`Task.tsx:775-803`); ignored for done tasks and stash rows | prepend to the stash | a **section** row keeps its day; a **day** row (`dailyEntry`) **loses its day** (`stashColumnHandleDrop`, `stashEntries.ts:655-695`) |
| Selection `S`: `stashListItems` → `appHandleDropMany(stash, top)` without stash rows (`selection.ts:231-242`) | prepend, selection order kept | same as above, per row |
| Drag onto the stash column / a stash row | `top`→prepend / `bottom`→append; or between neighbours (`stashEntries.ts:361-433`) | a dragged **day row loses its day** (`stashEntries.ts:414-421,677-692`) |
| MCP `schedule_tasks {stash: true}` | append; no-op if already stashed; done → `"completed tasks cannot be stashed"` (`bulk.ts:287-293`) | kept |
| MCP `schedule_tasks {stash: false}` | remove (`bulk.ts:294-296`) | kept |
| REST put in stash `{placement?}` | default `first`; no-op if already stashed and no placement; done → `"Completed tasks cannot be added to the stash"` (409); anchor must be another stashed task: `"Placement anchor must be a task in the destination stash"` (409) (`apps/api/src/services/stash.ts:34-66,92-129`) | kept |
| REST remove from stash | `"Stash task not found"` (404) if not stashed (`stash.ts:131-148`) | kept |

**Stash ⇄ day, summarised.** The model keeps them independent, and every *schedule* or *stash* command (date picker, `t`, MCP, REST, recurring generation) leaves the other side alone: **scheduling never unstashes**, and stashing through MCP/REST never unschedules. Only **moves between the two kinds of list** (dragging or `Ctrl-hjkl` a row from a day column into the stash column or vice versa, `S` on a day row) transfer the task: the source entry is deleted (`shouldMoveOutOfStash`, `dropRules.ts:181-190`; `app.ts:119-159`; `dailyLists.ts:398-413`; `dailyEntries.ts:472-480`; `stashEntries.ts:414-421,677-692`).

### 4.7 Roll overdue to today

**The fork has no such action.** "Overdue" exists only as a read:

- sidebar/project counts: todo tasks whose entry's list date is before `currentDate` (`scheduledTodoTasksTable.scheduledAt < currentDate`, `taskStats.ts:549-567`; older selectors `projects.ts:159-215,237-294` compare `parseDMY(date) < startOfDay(currentDate)`);
- the MCP `get_agenda` "## Overdue (scheduled before {from})" section (`apps/api/src/mcp/views.ts:584-620`);
- REST `GET /spaces/{s}/scheduled-tasks` with scope `overdue` (`apps/api/src/services/scheduledTasks.ts:27-44`, `http/v1/tasks.ts:94-100`).

Moving an overdue task to today is just a schedule (`t`, date picker, drag). PLAN §5's "Today = today's list plus overdue unfinished tasks" and the one-step "roll overdue to today" are **new IWillDo behaviour**, not a port.

### 4.8 Moving done tasks

| Path | Done task |
|---|---|
| Drop on a task/template row, a day, a day row, the stash, a stash row | **rejected** (`dropRules.ts:244-269`) |
| Drop on a section header or a project | **allowed**, moves it (state stays done) (`dropRules.ts:270-278`); a done task dragged from the stash's done list also leaves the stash; a done task dragged from a day's done list is **rejected** (only todo daily entries are accepted, `dropRules.ts:276`) |
| `moveTaskToProject` (move dialog) | allowed (no check) (`tasks.ts:450-473`) |
| MCP `move_tasks` | refused: `"completed tasks cannot be moved"` → `Nothing was applied. Entry #N: completed tasks cannot be moved` (`bulk.ts:337-339`, message format `bulk.ts:60-66`) |
| REST move | refused: `InvalidPlacementError("Completed tasks cannot be moved")` → 409 `CONFLICT` (`services/tasks.ts:325-327`, `services/errors.ts:22`, `http/errors.ts:46-48`) |
| Schedule (any path) | allowed (§4.4) |
| Stash: UI `S` ignores done tasks (`Task.tsx:776-782`); MCP/REST refuse (§4.6) | |

### 4.9 Sections

- `moveLeft` / `moveRight` (buttons in the project view: `apps/web/src/components/ProjectItemsList/ProjectItemList.tsx:126,135`, `ProjectView/ProjectTaskPanel.tsx:198,208`) swap a section with its previous/next sibling by keying it before the previous one / after the next one (`projectSections.ts:263-307`).
- Dropping a section on a section: only within the **same project** (`dropRules.ts:225-228`); `top` → before the target, `bottom` → after (`projectSections.ts:490-513`).
- New sections: `createProjectSection(sectionDraft, position)` (`projectSections.ts:309-347`).
- REST `moveProjectSection {projectId, placement}` can move a section to **another project**: `"Inbox section cannot be moved"`, `"Inbox project cannot contain project sections"` (409), `"Project section not found"` / `"Project not found"` (404) (`apps/api/src/services/sections.ts:167-224`). The UI has no cross-project section move.
- Deleting a section deletes its templates, notes and todo and done tasks (`deleteItemsByIds`) (`projectSections.ts:421-468`).

### 4.10 Projects and folders (sidebar tree)

- `moveProjectTreeNode({id, placement})` (`projectTree.ts:317-361`), with

  ```ts
  // projectTree.ts:221-231
  export const projectTreePlacement = v.union(
    v.object({ parentId: v.union(v.string(), v.null()), position: v.union(v.literal("first"), v.literal("last")) }),
    v.object({ siblingId: v.string(), edge: v.union(v.literal("before"), v.literal("after")) }),
  );
  ```

  Errors: `"Project or folder not found"` (also for the inbox, which is never a tree row), `"Sibling not found"`, `"Parent not found"` (also when the parent is the inbox), `"Cannot move a folder or project into itself"` (also into a descendant) (`projectTree.ts:326-353`; test `projectTree.test.ts:213-256`). Moving next to itself is a no-op (`projectTree.ts:332`).
- **Repair on read** (`projectTreeParentsOf`, `projectTree.ts:48-87`): a missing parent or the inbox as parent puts the node at the root; a parent cycle is broken at its **smallest ID**, which goes to the root. Every replica repairs the same way. **On write** (`treeRowsForWrite`, `projectTree.ts:234-263`) every broken cycle edge is stored as `parentId: null` first, so the node can't jump back later (test `projectTree.test.ts:330-353`).
- **Delete lifts children** into the deleted node's place under the nearest surviving ancestor, in shown order (`liftProjectTreeChildren`, `projectTree.ts:363-411`; used by `deleteProjects`, `projects.ts:421-434`, and `deleteProjectFolders`, `projectTree.ts:485-492`).
- New projects/folders: `"append"`/`"prepend"` use `projectTreeEdgeToken`, a key after/before **every** project and folder anywhere ("Keys are only compared within one parent, so the smallest or largest key anywhere also places a node first or last under any parent", `projectTree.ts:413-442`; `projects.ts:327-338`; `createProjectFolder` default `"last"`, `projectTree.ts:444-467`).
- The web sidebar uses `moveProjectTreeNode` (`apps/web/src/components/Sidebar/SidebarProjectTree.tsx:464,538`); MCP moves a project/folder to the **first** position under its new parent (`bulk.ts:375-389`, "Moved items go first under their new parent, as new ones do in the app"); REST passes a placement through (`apps/api/src/services/projects.ts:179,201,368`, `projectFolders.ts:60`).
- Legacy: `projectHandleDrop` with a project dropped on a project re-keys against `projectSiblings`, a flat list of **all** projects ignoring parents and folders (`projects.ts:466-486`, `projectsAll.ts:72-93`). The sidebar no longer goes through it.

## 5. Drop rules

### 5.1 The facts a drop is decided on

```ts
// apps/slices/src/space/dropRules.ts:9-97 (abridged to the shapes)
type DropTask = Pick<Task, "id" | "state" | "projectSectionId">;
type TaskDropModelData        = { modelId; modelType: "task";       task: DropTask; dailyListId?: string };
type DailyEntryDropModelData  = { modelId; modelType: "dailyEntry"; task: DropTask; dailyListId: string };
type StashEntryDropModelData  = { modelId; modelType: "stashEntry"; task: DropTask; dailyListId?: string };
type TaskTemplateDropModelData= { modelId; modelType: "template";   projectSectionId: string };
type NoteDropModelData        = { modelId; modelType: "note";       projectSectionId: string };
type ProjectDropModelData     = { modelId; modelType: "project" };
type ProjectSectionDropModelData = { modelId; modelType: "projectSection"; projectId: string };
type DailyListDropModelData   = { modelId; modelType: "dailyList" };
type StashDropModelData       = { modelId; modelType: "stash" };
type ChecklistItemDropModelData = { modelId; modelType: "checklistItem" };
type TaskChecklistDropModelData = { modelId; modelType: "task"; role: "checklist"; task: DropTask };
type TaskTemplateChecklistDropModelData = { modelId; modelType: "template"; role: "checklist"; projectSectionId: string };
```

`dailyListId` on a task or stash row is the day the task is scheduled on, if any (`app.ts:52-72`). `getDropModelData` returns `undefined` for an entry whose task is missing (`dropRules.ts:131-156`). `appCanDrop` reads both sides from the DB and is false if either is missing (`app.ts:74-91`; test `dropRules.test.ts:457-482`). The web uses the same `canDropModel` on DOM data for drag feedback (`apps/web/src/lib/dnd/models.ts:67-80`).

### 5.2 `canDropModel(source, target)` (verbatim, `dropRules.ts:192-282`)

```ts
if (source.modelId === target.modelId && source.modelType === target.modelType) return false;
if ("task" in source && "task" in target && source.task.id === target.task.id) return false;   // another appearance of the same task
if ("role" in target && target.role === "checklist" && source.modelType !== "checklistItem") return false;
if (target.modelType === "dailyList" && "task" in source && "dailyListId" in source
    && source.dailyListId === target.modelId) return false;                                   // already on that day
if (target.modelType === "projectSection") {
  if (source.modelType === "projectSection") return source.projectId === target.projectId;   // sections: same project only
  const sectionId = "task" in source ? source.task.projectSectionId
    : source.modelType === "template" || source.modelType === "note" ? source.projectSectionId : undefined;
  if (sectionId === target.modelId) return false;                                             // already in that section
}
// Leaving the stash moves the underlying task, then removes its stash entry.
const dropped = source.modelType === "stashEntry" && shouldMoveOutOfStash(target.modelType, source.modelType)
  ? { ...source, modelId: source.task.id, modelType: "task" } : source;
const isTodoTask = (dropped.modelType === "task" || "dailyEntry" || "stashEntry") && dropped.task.state === "todo";
const isSectionItem = isTodoTask || dropped.modelType === "template" || dropped.modelType === "note";
switch (target.modelType) {
  case "task":       return target.task.state === "todo" && (isSectionItem || dropped.modelType === "checklistItem");
  case "template":   return isSectionItem || dropped.modelType === "checklistItem";
  case "note":       return isSectionItem;
  case "dailyEntry":
  case "stashEntry": return target.task.state === "todo" && isTodoTask;
  case "dailyList":
  case "stash":      return isTodoTask;
  case "project":
  case "projectSection":
    return dropped.modelType === "task" || dropped.modelType === "template" || dropped.modelType === "note"
      || (dropped.modelType === "dailyEntry" && isTodoTask) || dropped.modelType === target.modelType;
  case "checklistItem": return dropped.modelType === "checklistItem";
}
```

```ts
// dropRules.ts:181-190
export function shouldMoveOutOfStash(targetModelType, sourceModelType) {
  return sourceModelType === "stashEntry" && targetModelType !== "stashEntry" && targetModelType !== "stash";
}
```

**Acceptance matrix** (the ported test, `dropRules.test.ts:190-213,345-370`; sources and targets are in *different* sections/days, so the same-container rules don't fire). `todo`/`done` = section task rows, `daily-*` = day rows, `stash-*` = stash rows:

| Target ↓ accepts → | todo | done | template | note | daily-todo | daily-done | stash-todo | stash-done | checklist | project | section |
|---|---|---|---|---|---|---|---|---|---|---|---|
| todo task | ✓ | | ✓ | ✓ | ✓ | | ✓ | | ✓ | | |
| done task | | | | | | | | | | | |
| template | ✓ | | ✓ | ✓ | ✓ | | ✓ | | ✓ | | |
| note (cut) | ✓ | | ✓ | ✓ | ✓ | | ✓ | | | | |
| daily-todo | ✓ | | | | ✓ | | ✓ | | | | |
| daily-done / stash-done | | | | | | | | | | | |
| stash-todo | ✓ | | | | ✓ | | ✓ | | | | |
| project | ✓ | ✓ | ✓ | ✓ | ✓ | | ✓ | ✓ | | ✓ | |
| section | ✓ | ✓ | ✓ | ✓ | ✓ | | ✓ | ✓ | | | ✓ (same project) |
| dailyList | ✓ | | | | ✓ | | ✓ | | | | |
| stash (virtual) | ✓ | | | | ✓ | | ✓ | | | | |
| checklist container (`role: "checklist"`) | | | | | | | | | ✓ (todo task or template only) | | |
| checklist item | | | | | | | | | ✓ | | |

Other tested rules: self drops and drops onto another appearance of the same task are rejected (`dropRules.test.ts:433-440`); each appearance is rejected on its own section header and day column (`:249-279`); the drop is **revalidated inside the action** against current rows, so a task that became done or moved during the drag changes nothing, stash entry included (`:281-343,484-532`); raw item handlers (`taskCanDrop`, `taskTemplateCanDrop`, `projectCanDrop`, `projectSectionCanDrop`) refuse `stashEntry` sources, which only `appHandleDrop` unwraps (`:372-410`; e.g. `tasks.ts:331-333`).

### 5.3 `appHandleDrop({id, modelType, dropId, dropModelType, edge})` (`app.ts:93-161`)

1. `appCanDrop` on current rows; return silently if false ("Validate current rows before moving anything or removing a stash entry").
2. If `shouldMoveOutOfStash(target, source)`: the source becomes the stash entry's **task** (`modelType: "task"`).
3. Call the target type's `handleDrop(targetId, dropId, dropType, edge)` (registered per type in `maps.ts:48-72`; a missing target row is only legal for the virtual `stash`).
4. If step 2 applied, delete the stash entry.

Per-target effect (source after unwrapping):

| Target | Source | Effect | Code |
|---|---|---|---|
| task row | task, template, note | gets the target's section, key next to it (§4.2) | `tasks.ts:392-415` |
| task row | daily entry | its **task** moves next to the target; the day entry stays | `tasks.ts:416-428` |
| task row | checklist item | moves into that task's checklist, `top`→prepend / `bottom`→append | `tasks.ts:429-444`, `checklistItems.ts:377-406,495-529` |
| template row | same as task row | same, via the guarded helper | `taskTemplates.ts:660-750` |
| section header | task, template, note, daily entry (its task) | first/last of that section (§4.3); section → reorder within project | `projectSections.ts:470-572` |
| project | task, template, note, daily entry (its task) | first section, prepend/append; project → legacy reorder | `projects.ts:436-552` |
| day column | task, daily entry, stash entry | `addToDailyList` prepend/append; a stash entry source is deleted | `dailyLists.ts:372-415` |
| day row | task, daily entry, (stash entry → already unwrapped by step 2) | `upsertDailyEntry` between the target and its neighbour | `dailyEntries.ts:419-485` |
| stash column | task, daily entry, stash entry | `addToStash` prepend/append; a **daily entry source is deleted** | `stashEntries.ts:655-695` |
| stash row | task, daily entry, stash entry | `upsertStashEntry` between neighbours; a **daily entry source is deleted** | `stashEntries.ts:361-433` |
| checklist item | checklist item | before/after it, possibly in another parent | `checklistItems.ts:408-463` |

### 5.4 Edges

- `edge` is `"top" | "bottom"` everywhere in slices. The web maps the drop indicator's closest edge, with columns reordering horizontally: `left → top`, `right → bottom`, default `top` (`apps/web/src/components/GlobalListener/GlobalListener.tsx:375-382`).
- Row targets: `top` = insert before the target, `bottom` = after. Containers (`project`, `projectSection`, `dailyList`, `stash`): `top` = prepend, `bottom` = append.
- **`appHandleDropMany({id, modelType, drops, edge})`** (`app.ts:183-221`) runs `appHandleDrop` once per drop and keeps the drops in the given order: it iterates in reverse when `isContainer === (edge === "top")` (prepending into a container, or inserting after a row), else forward. Drops the rules reject (e.g. onto themselves) are skipped, the rest still apply (tests `selection.test.ts:133-176`).

## 6. Entry merge at sync time

`mergeSpaceChanges` (`apps/slices/src/space/entryMerge.ts:291-404`) runs before the generic LWW `mergeChanges` on the server (`apps/api/src/sync/actions.ts:568`) and when merging another browser tab's changes (`apps/web/src/store/crossTabChanges.ts:108`). It only touches `daily_entries` and `stash_entries`, separately (one daily **and** one stash entry per task is fine):

1. **Task identity is immutable** (`preserveEntryTaskIdentity`, `entryMerge.ts:104-136`): an incoming live update to an existing entry id has its `taskId` rewritten to the stored one. Changing which task an entry represents must be a delete plus a new entry id.
2. **One live entry per task** (`resolveEntriesSharingTask`, `entryMerge.ts:146-289`): the candidates are the incoming live entries and the stored ones for the same task. The winner is the entry with the **newest creation clock** (its `Change.createdAt` HLC; an update or retry never makes an entry look newer than its stored creation clock), ties broken by **larger entry id** (`compareCreation`, `entryMerge.ts:89-102`; test "uses entry id as a deterministic creation-time tie-breaker", `entryMerge.test.ts:538-562`). Every loser gets a tombstone `Change` stamped with the merge's `nextClock` (`loserTombstone`, `entryMerge.ts:62-71`).
3. **Idempotent redelivery:** a retried live version of an entry that already lost reuses the stored tombstone, and only a **newer `restoredAt`** revives a tombstoned entry id (`entryMerge.ts:181-202`; tests `:393-446,657-768`, plus a replay fixed-point property test `:770`).

So when two devices schedule the same task concurrently, the **later-created entry** wins outright (its day and position), not field by field. A recurring instance generated on two devices gets two different uuidv7 entry ids, and this rule picks one.

**IWillDo:** the composite `day`/`stash` LWW registers of PLAN §3 replace this: one register per task, newest HLC wins, no entry ids, no tombstoning of losers. The observable difference: the fork picks the later *creation*, so a later re-order of the older entry still loses to a newer schedule on another device; with one register the later *write* wins. Worth a `docs/deviations.md` entry if T4 ever exercises concurrency (it doesn't through MCP alone).

## 7. Multi-select bulk actions

Selection refs are `{id, modelType}` list rows (`task`, `template`, `note`, `dailyEntry`, `stashEntry`), in display order (`selection.ts:44-48`). `itemsOfListItems` resolves entries to their tasks and **dedupes** by item id (a task and its own day row count once) (`selection.ts:50-117`).

| Action | Slice action | Behaviour | Code |
|---|---|---|---|
| Toggle done (Space) | `setListItemsTaskState` | `done` if any selected task is todo, else `todo`; changed tasks get one shared `lastToggledAt` | `selection.ts:119-133`; web `useSelectionActions.ts:219-233` |
| Nature (`1`/`2`/`3`) | `setListItemsNature` | tasks and templates | `selection.ts:135-158` |
| Assignee | `setListItemsAssignee` | tasks and templates; `null` = anyone | `selection.ts:160-183` |
| Delete (`d`, `x`, Backspace) | `deleteListItems` | `appDeleteModel` per **row**: a section task row → trash; a day row → removes the day entry only; a stash row → removes the stash entry only; template/note → deleted | `selection.ts:185-193`, `useSelectionActions.ts:251-257` |
| Trash (`Ctrl/Cmd-Backspace`) | `trashListItemTasks` | trashes the underlying tasks | `selection.ts:195-204` |
| Schedule / today | `scheduleListItems` | append each, in order; stash kept | `selection.ts:206-216` |
| Unschedule | `unscheduleListItems` | delete day entries | `selection.ts:218-229` |
| Stash (`S`) | `stashListItems` | drop onto the stash, `top`, without stash rows; day rows leave their day | `selection.ts:231-242` |
| Move to project (`m`) | `moveListItemsToProject` | move the **items** (not entries) to the first section, appended in order; day and stash entries stay | `selection.ts:244-257` |
| Drag a selection / `Ctrl-hjkl` | `appHandleDropMany` on the target | §5.4; the web re-keys the selection to the rows' new keys in the target list | `useSelectionActions.ts:131-172,299-357` |

All of these are one HyperDB action, so one undo step. A selection whose rows left the screen is dropped so single-item shortcuts work again (`useSelectionActions.ts:64-73`).

## 8. Copy, cut and paste (web)

- **Clipboard state** (`apps/web/src/components/Selection/clipboard.ts:10-21`):

  ```ts
  export type ItemClipboard = {
    mode: "copy" | "cut";
    keys: FocusKey[];   // list keys of the copied rows, for pasting into lists
    text: string;
    mindmap?: { mindmapId: string; nodeIds: string[] };  // cut feature
  };
  ```

  kept in an in-memory zustand store, not the system clipboard.
- **Copy/cut** (`clipboard.ts:46-64`, wired to the document `copy`/`cut` events in `GlobalListener.tsx:272-274,349-351`): only when no text field, edit or text selection would take the event (`clipboard.ts:25-36`). Source = the multi-selection in DOM order, else the focused row (`clipboard.ts:38-44`). Writes `text/plain` = each row's `data-copy-text` (the displayed title, `Task.tsx:1539`) joined by `"\n"`, and stores `{mode, keys, text}`. Cut deletes nothing yet.
- **Paste** (`clipboard.ts:66-83`, `GlobalListener.tsx:275-347`): needs a focused row as target, and the system clipboard's `text/plain` must still equal the stored `text` (CRLF normalised); otherwise the paste is not an item paste. Pasting image files onto a task instead attaches them (cut feature). A cut clipboard is cleared on paste, and pasting a cut onto one of its own rows does nothing.
  - **Cut + paste = move:** `moveSelection(keys, target, "bottom")`, i.e. `appHandleDropMany` after the focused row (`useSelectionActions.ts:186-191`). All drop rules apply (e.g. day rows pasted into the stash leave their day).
  - **Copy + paste = duplicate:** `pasteListItemCopies({listItems, id, modelType, edge: "bottom"})` (`selection.ts:379-407`): for each distinct item, an unsaved copy is built **right after its original in the original's section** (`copiesOf`, `selection.ts:259-303`): new uuidv7 id, `createdAt = now`, creator = whoever pastes (`createdBy`/`createdByAgent` of the original dropped), tasks reset to `state: "todo"`, `lastToggledAt: now`, `templateId: null`, `templateDate: null`; templates get `lastGeneratedAt: now`. Copies the target would reject are discarded **before** insert ("leaves nothing behind"). The rest are inserted with copies of their checklists (and attachments, cut), then dropped onto the target with `appHandleDropMany(..., "bottom")`. Originals, their days and their stash entries are untouched; a copy pasted into a day is also in the original's section, right after the original (tests `selection.test.ts:222-322`).
  - After the paste, the pasted rows are selected and the last is focused, except when the target is a sidebar project (`useSelectionActions.ts:204-216`).

## 9. Gestures → commands (web, as a reference for shells)

The web turns every move gesture into an `appHandleDrop` / `appHandleDropMany` with a target row or container and an edge; nothing else decides what a move means.

- **Pointer drag** (`@atlaskit/pragmatic-drag-and-drop`): the innermost drop target that `canDropModel` accepts wins (`apps/web/src/lib/dnd/models.ts:71-80`); on drop, a dragged multi-selection goes to `selection.dropOn`, otherwise `appHandleDrop` (`GlobalListener.tsx:360-403`).
- **`Ctrl-j` / `Ctrl-k` (and arrows)** — `handleMoveStacked` (`Task.tsx:508-600`) / `selection.moveStacked` (`useSelectionActions.ts:299-337`): target = the row below/above in DOM order; if there is none, the placeholder of the adjacent stacked column (`getDOMAdjacentStackedPlaceholder`, `apps/web/src/components/Focus/domNavigation.ts:316-347`). Edge: within a column `up → top`, `down → bottom`; when crossing into another column, `up → bottom`, `down → top`.
- **`Ctrl-h` / `Ctrl-l` (and arrows)** — `handleMoveColumn` (`Task.tsx:446-506`) / `selection.moveColumn` (`useSelectionActions.ts:339-357`): target = the row in the previous/next column whose vertical midpoint is closest to the moving row's, edge `top` if the moving row's midpoint is above the target's, else `bottom`; an empty column uses its placeholder with `top` (`getDOMColumnSiblingDropTarget`, `domNavigation.ts:220-315`). Placeholders are keyed by the column's model (`dailyList`, `stash`, `projectSection`) (`apps/web/src/components/TasksGrid/TasksGrid.tsx:307-312`).
- Key bindings (full list in `ui-commands.md`): `s` date picker, `t` today, `r` unschedule, `S` stash, `T` convert to template, `m` move dialog, `o`/`O` new after/before (`Task.tsx:919-952`).

**IWillDo:** the core should take the same gesture — `(source rows, target row or container, edge)` — and own `canDropModel`, the stash unwrapping, and the per-target effects of §5.3. The DOM geometry of `Ctrl-h/l` (closest midpoint) has to become a core rule over the ViewModel (e.g. same index in the neighbouring column).

## 10. API placement helpers

```ts
// apps/api/src/services/placement.ts:4-8
export type Placement =
  | { kind: "first" } | { kind: "last" }
  | { kind: "before"; anchorId: string } | { kind: "after"; anchorId: string };
```

- REST schema: `PlacementSchema`, a strict discriminated union on `kind`, `anchorId` a non-empty string ("Sibling to place the entity before/after", "Position within an ordered collection") (`apps/api/src/http/schemas.ts:46-69`).
- `resolveCreatePosition({entities, placement})` (`placement.ts:30-45`): `first → "prepend"`, `last → "append"`, `before → [entities[i-1] ?? null, entities[i]]`, `after → [entities[i], entities[i+1] ?? null]`; an anchor not in `entities` throws `InvalidPlacementError("Placement anchor must be an entity in the destination collection")` (`placement.ts:15-28`).
- `resolveOrderToken` (`placement.ts:47-66`) turns that into a key with `generateJitteredKeyBetween`; `first`/`last` use `entities[0]` / the last entity.
- `InvalidPlacementError extends ConflictError` (`apps/api/src/services/errors.ts:15-27`) → HTTP 409 `{"code":"CONFLICT","message":…}`; `ResourceNotFoundError(resource)` → `"<resource> not found"`, 404 (`errors.ts:1-6`, `apps/api/src/http/errors.ts:43-48`).
- Destination collections: a section's todo items minus the moving task (`apps/api/src/services/sectionQueries.ts:21-32`); a day's entries (anchor = a task id on that day, `scheduling.ts:49-68`); the stash minus the moving task (`stash.ts:34-66`, `stashEntryPlacementNeighbors`, `stashEntries.ts:308-337`); sections of a project (`sections.ts:201-214`); tree placements (`projectTree.ts:221-231`).
- MCP tools take no placement; they always append (create, schedule, stash, move) or put a moved project/folder first. The REST wire details are in `rest.md`, the MCP ones in `mcp.md`.

## Differences from PLAN.md

1. **Entries are rows, not registers.** The fork stores day and stash as `daily_entries` / `stash_entries` rows with their own ids, plus `daily_lists` rows per date. PLAN §3's `day: Option<(date, order key)>` and `stash: Option<order key>` registers drop the entry ids, `daily_lists`, entry `createdAt` and the entry-merge machinery (§6). The importer must map `dailyEntry.dailyListId → daily_lists.date`.
2. **Concurrent schedule resolution differs** (§6): fork = the entry with the newest creation clock wins (ties: larger id); PLAN = newest register write wins.
3. **Order keys:** the fork's keys are base-62 fractional keys from `fractional-indexing-jittered` with **random jitter**; PLAN/Idid ADR 0004 `key_between` is deterministic. Both compare as plain strings, so imported keys can be kept verbatim if IWillDo's key functions accept any base-62 string (including jittered, padded keys like `a0Xk9`) as a bound. Ties: the fork breaks them by `id` within a table, and by table (tasks, templates, notes) across the merged section list; PLAN says "ties broken by id" — say whether IWillDo needs the cross-table rule.
4. **Re-key on ties:** the fork re-keys only the project tree; item lists never re-key (and `generateJitteredKeyBetween(x, x)` throws). PLAN's "re-key on ties" for every list is stricter and fine.
5. **"Roll overdue to today" and "Today = today + overdue"** don't exist in the fork (§4.7). New behaviour; no fork test to port.
6. **Recurring instances are not deterministic in position:** the generated task's section `orderToken` and its day entry's token are jittered, and the entry id is a random uuidv7 (§4.1, §6). PLAN §3 wants generation with "deterministic stamps, so two replicas … write identical values" — IWillDo must also make the generated `home` and `day` order keys deterministic (e.g. derived from the template key and date), which is a deliberate improvement over the fork.
7. **Move-to-project from the move dialog keeps the old `orderToken`** (`moveTaskToProject`), while the selection version, the project drop and MCP append. PLAN §5's schedule sheet "Move to project" should pick one rule (append is what MCP does).
8. **Stash ⇄ day moves:** PLAN §5 says "the stash is independent of the day; scheduling never unstashes". True for schedule/stash commands, but the fork's **drag and `Ctrl-hjkl` between the stash and a day, and `S` on a day row, move the task out of the source list** (§4.6). The core's drop rules need this to match.
9. **Done tasks:** the UI can drag a done task onto a section or project (and out of the stash's done list), but MCP/REST refuse to move done tasks; scheduling a done task is allowed everywhere except by drag. PLAN doesn't say; T4 only sees the MCP/REST side.

## Open questions

1. **Cross-table ties in a section** (§2.2): equal tokens between a task and a template sort task-first by table, not by id. Keep it, or use `(orderToken, id)` across kinds?
2. **`moveTaskToProject` keeps the old token** while every other move-to-project appends. Bug or intent? Recommend: append (as MCP and the selection move do) and record a deviation.
3. **Append on days/stash counts done entries** (`addToDailyList`/`addToStash` use the raw index) while "first/last child" elsewhere counts todo only. Harmless for display (done rows render separately) but affects which neighbour a new key is generated against; IWillDo can ignore done rows.
4. **A done task in the stash's done list can be dragged onto a project/section (and leaves the stash), but one in a day's done list cannot** (`dropRules.ts:276` vs the stash unwrapping). Inconsistent; pick one.
5. **`dailyEntryHandleDrop` / item handlers throw on equal neighbour tokens** (§2.3). Only reachable after a coincidental tie; IWillDo's re-keying removes it.
6. **The daily entry's `time` survives a reschedule** (`upsertDailyEntry` updates only `dailyListId`/`orderToken`). Cut in IWillDo, but the importer exports times per entry, so the CSV reflects the current day only.
7. **The default project assignee is applied on entry creation only**, so a task that was scheduled once (no default then) and later rescheduled after the project gained a default stays unassigned; a task unscheduled and scheduled again *does* get it if still absent. PLAN says "the first time the task is scheduled" — the fork's rule is "whenever a new day entry is created while `assignee` is absent". See `assignees-and-members.md`.
8. **Project-on-project drops** (`projectHandleDrop`) still re-key against a flat, folder-blind project list. Dead in the current web UI; don't port.
