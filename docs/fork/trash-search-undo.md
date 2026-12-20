# Fork behaviour: trash, search, undo/redo

All paths are relative to `~/local/projects/Ido` @ `251ba447` unless prefixed with `hyperdb:`, which means the npm package `@will-be-done/hyperdb` **0.15.0** (installed at `node_modules/.pnpm/@will-be-done+hyperdb@0.15.0_react-dom@19.2.7_react@19.2.7__react@19.2.7/node_modules/@will-be-done/hyperdb/`), path inside the package.

Legend: **[kept]** feature IWillDo keeps, **[cut]** feature PLAN §0 cuts (notes, mindmaps, comments, attachments, viewers), **[PLAN≠]** the fork models it differently from PLAN §3.

---

## 1. Trash

### 1.1 Storage: the `trashed_tasks` snapshot table [kept, PLAN≠]

Trashing does **not** flag the task. It deletes the task row (and its entries and checklist items) and inserts one synced row holding a JSON snapshot.

```ts
// apps/slices/src/space/tables.ts:556-568
export const trashedTaskType = "trashedTask";
// A deleted Task's or Note's snapshot, keyed by its ID. Restoring re-inserts
// the snapshot rows, which revives their tombstoned IDs.
export const trashedTasksTable = defineTable("trashed_tasks", {
  type: v.literal(trashedTaskType),
  id: v.string(),          // == the trashed Task's (or Note's) id
  trashedAt: v.number(),   // ms epoch, Date.now() at trash time
  // JSON-encoded TrashSnapshot: synced rows carry only primitive values.
  snapshot: v.string(),
})
  .index("byIds", ["id"])
  .index("byTrashedAtId", ["trashedAt", "id"]);
registerSpaceSyncableTable(trashedTasksTable, trashedTaskType);
```

```ts
// apps/slices/src/space/tables.ts:656-672
export const taskTrashSnapshot = v.object({
  task: tasksTable.v(),                                   // the full Task row
  checklistItems: v.array(checklistItemsTable.v()),       // parentType "task", parentId == task.id
  dailyEntry: v.union(dailyEntriesTable.v(), v.null()),   // incl. dailyListId, orderToken, time [time: cut]
  stashEntry: v.union(stashEntriesTable.v(), v.null()),
  // Absent in snapshots taken before mindmaps existed.
  mindmapNodes: v.optional(v.array(mindmapNodesTable.v())),   // [cut]
});
export const noteTrashSnapshot = v.object({                   // [cut]
  note: notesTable.v(),
  mindmapNodes: v.optional(v.array(mindmapNodesTable.v())),
});
export const trashSnapshot = v.union(taskTrashSnapshot, noteTrashSnapshot);
export type TrashedTask = TrashSnapshot & { id: string; trashedAt: number };
```

- The row id is the task id (`apps/slices/src/space/tasks.ts:253`), so a task has at most one trash row. A snapshot is a task snapshot iff it has a `task` key, a note snapshot iff it has a `note` key (`apps/slices/src/space/trash.ts:63`, `:120-121`).
- `decodeTrashedTask` is `{ id, trashedAt, ...JSON.parse(snapshot) }` with no validation (`apps/slices/src/space/trash.ts:26-30`). Validation happens only when a backup is loaded: `parseTrashSnapshot` drops a row whose snapshot fails `trashSnapshot.normalize`, or whose `task.id`/`note.id`, checklist `parentId`/`parentType`, `dailyEntry.taskId`, `stashEntry.taskId` or mindmap node `taskId`/`noteId` don't point at the row id (`apps/slices/src/space/backup.ts:694-728`); a trash row whose id is also a live item is skipped (`backup.ts:1037`); a trashed `dailyEntry.dailyListId` is remapped to the target space's DailyList id, or dropped to `null` if the list isn't in the backup (`backup.ts:1052-1066`). **Importer:** apply the same checks.
- DailyList ids are per-space uuidv5 (`genUUIDV5(dailyListType, date)` = `uuidv5("dailyList/<YYYY-MM-DD>", spaceId)`, `apps/slices/src/space/dailyLists.ts:272-278`, `apps/slices/src/traits/dbId.ts:20-40`), so the importer maps a snapshot's `dailyEntry.dailyListId` to its date through the `daily_lists` table. DailyLists are never deleted (`apps/slices/src/space/trash.ts:99`, `docs/sync.md:505-508`).

### 1.2 Trashing a task: `trashTasks` [kept]

`apps/slices/src/space/tasks.ts:227-270`:

1. `tasksByIds({ ids })`; unknown ids are silently ignored; no-op if none exist (`:231-232`).
2. Reads the tasks' checklist items (`byParentOrder`, parentType `"task"`), their DailyEntry and StashEntry (by task id), and mindmap nodes (`:234-247`).
3. `trashedAt = Date.now()`, one value for the whole batch (`:248`).
4. Builds one `TrashedTaskRow` per task: `{ type: "trashedTask", id: task.id, trashedAt, snapshot: JSON.stringify({ task, checklistItems, dailyEntry: entry ?? null, stashEntry: entry ?? null, mindmapNodes }) }` (`:250-265`).
5. `deleteTasks({ ids })` (`:267`) = delete the task's checklist items (`deleteForParents`), the task row, its DailyEntries, its StashEntries, and detach mindmap nodes (`:212-225`). Every delete is a sync tombstone.
6. `insert(trashedTasksTable, trashed)` (`:268`).

The task row is gone from `tasks`, so it leaves every view, count and the search index (`docs/search.md:126`). Comments and attachment links of a trashed item are **kept** until purge (`apps/slices/src/space/trash.ts:112`) [cut].

Trashing a note (`trashNotes`, `apps/slices/src/space/notes.ts:137-165`) is the same with a `{ note, mindmapNodes }` snapshot [cut; importer archives trashed notes].

Sync semantics of the tombstones (from the sync rules): an entity is deleted when its deletion HLC is newer than its restore HLC; "Only a restore revives an entity … Locally, inserting a row whose ID is tombstoned records a restore." Each restore starts a new incarnation; "Edits made concurrently with a delete are lost even if the delete is later restored" (`docs/sync.md:478-489`, invariant 10 at `docs/sync.md:670-671`).

### 1.3 Restore: `restoreTrashedTasks({ ids })` [kept]

`apps/slices/src/space/trash.ts:53-110`. No-op on `[]`; unknown ids are ignored (the select returns only existing rows). For each task snapshot:

- **Section gone → inbox.** `projectSectionId: section?.id ?? inboxProjectSectionId()` (`:84`, `:92`). (Test: `apps/slices/src/space/trash.test.ts:316-331`.)
- **Template gone → detach.** If `task.templateId` is set and the template no longer exists, the restored task gets `templateId: null, templateDate: null` (`:85-87`, `:93`). (Test `trash.test.ts:194-197`: a task whose template is `"missing-template"` comes back with both null.)
- Re-inserts the task row (same id → revives the tombstone), all checklist items, the DailyEntry (same id, list, `orderToken`, `time`) and the StashEntry (same id and `orderToken`) (`:89-101`). The day and stash position come back exactly as they were; no conflict check is made against entries created meanwhile (the uniqhash `byTaskId` index can't clash locally because the task's entries were deleted at trash time; across devices, duplicate entries for one task are resolved by the sync entry merge, `docs/sync.md:490-491`).
- Mindmap nodes are re-inserted only if their mindmap still exists (`:45-51`) [cut].
- Finally deletes the `trashed_tasks` rows (`:105-108`).
- Note snapshots: same section→inbox fallback (`:63-75`) [cut].

Insert is a plain `insert`: restoring an id that is live again (not reachable through the UI) is not guarded.

### 1.4 Permanent deletion and the 30-day purge [kept]

```ts
// apps/slices/src/space/trash.ts:24
export const TRASH_RETENTION_MS = 30 * 24 * 60 * 60 * 1000;
```

- `deleteTrashedTasks({ ids })` ("Delete forever" on one row) and `emptyTrash({})` both call `purgeTrashRows` (`trash.ts:128-148`), which deletes the `trashed_tasks` rows and then the item-attachment links and comments of those task/note ids (`trash.ts:113-126`) [links/comments: cut]. The task row itself was tombstoned at trash time; nothing else is deleted at purge.
- `purgeExpiredTrash({ now })` purges rows with `trashedAt < now - TRASH_RETENTION_MS` (strict; a row exactly 30 days old stays) (`trash.ts:150-159`; test `trash.test.ts:333-346`).
- **Who runs the purge — both sides:**
  - every browser space DB, via `dispatchWithoutUndo([generateTasksFromTemplates({ toDate: now }), purgeExpiredTrash({ now })])`, first after 2 s, then every minute (`apps/web/src/store/configs.ts:63-74`, `:169`; `apps/web/src/store/maintenance.ts:3`); skipped for read-only (viewer) spaces (`configs.ts:67`) [viewer: cut];
  - the server, in `runSyncMaintenance` for every space DB **currently loaded in the process** ("Browsers purge too; this covers spaces used only through the API", `apps/api/src/sync/maintenance.ts:21-30`; `getLoadedHyperDBs`, `apps/api/src/db/db.ts:215-220`), on server ready and then every `SYNC_MAINTENANCE_INTERVAL_MS = 15 * 60 * 1000` (`apps/api/src/sync/routes.ts:41`, `:107-127`).
  - Both write ordinary synced deletes, so whichever replica purges first wins.

### 1.5 Listing [kept]

`trashedTasks` selector: all rows by `byTrashedAtId` **descending** (newest trashed first; ties by id descending), decoded (`apps/slices/src/space/trash.ts:33-42`). Tasks and notes are mixed in one list.

Web Trash view (`apps/web/src/components/Trash/TrashView.tsx`):
- Row: title (or italic "Untitled"), struck through if `task.state === "done"`, a note icon for notes (`:27-53`); subline `Deleted {formatDistanceToNow(trashedAt, { addSuffix: true })} · {N} days left` / `1 day left`, where `daysLeft = max(0, ceil((trashedAt + TRASH_RETENTION_MS - now) / DAY_MS))` (`:18-25`, `:55-58`).
- Buttons "Restore" (`:60-66`) and "Delete forever" with `confirm("Delete this task forever?")` / `"… note forever?"` (`:31-34`, `:67-73`).
- Header "Trash", caption "Deleted tasks and notes are removed forever after 30 days." (`:99-104`); "Empty trash" button with `confirm("Delete everything in the trash forever?")` shown when non-empty (`:86-89`, `:106-114`); empty state "Trash is empty" (`:117-120`).
- Restore, delete-forever and empty-trash are plain dispatches, so they are recorded in undo history (§3) — even "Empty trash" can be undone with `u` in the same tab.

There is no REST or MCP endpoint to list, restore or purge the trash; it is app-only.

### 1.6 What "delete" means per model and entry point

The web's generic delete (`appDeleteModel`, `apps/slices/src/space/app.ts:163-181`) dispatches the registered slice's `delete`:

| Model | slice `delete` | Effect | Ref |
|---|---|---|---|
| task | `trashTasks` | to trash | `apps/slices/src/space/tasks.ts:563-569` |
| dailyEntry | `deleteDailyEntries` | removes the entry = **unschedule**; task untouched | `apps/slices/src/space/dailyEntries.ts:487-493`, `:769` |
| stashEntry | `deleteStashEntries` | removes from stash; task untouched | `apps/slices/src/space/stashEntries.ts:435-441`, `:618` |
| stash (virtual column) | `stashColumnDelete` | no-op | `stashEntries.ts:706-712`, `:747` |
| template | `deleteTemplates` | **hard delete**, never trash | `apps/slices/src/space/taskTemplates.ts:569-591`, `:868` |
| note | `trashNotes` | to trash [cut] | `apps/slices/src/space/notes.ts:358` |
| checklistItem | `deleteItems` | hard delete (undo only) | `apps/slices/src/space/checklistItems.ts:533` |
| projectSection | `deleteProjectSections` | hard delete incl. contents | `apps/slices/src/space/projectSections.ts:600` |
| project | `deleteProjects` | hard delete incl. contents | `apps/slices/src/space/projects.ts:622` |

**Keyboard in the web (feeds `ui-commands.md`):** on a focused row, `Backspace`/`d`/`x` with no modifiers runs `appDeleteModel` on the **row's list item** (`apps/web/src/components/Task/Task.tsx:400-406`, `:1122-1126`): in a project section that trashes the task; in a day column it only unschedules; in the stash it only unstashes; on a template row it deletes the template. `Cmd/Ctrl+Backspace` on a day-column row trashes the task (`Task.tsx:925-929`, `:1062-1069`). With a multi-selection, `Backspace`/`d`/`x` → `deleteListItems` (per-ref `appDeleteModel`, `apps/slices/src/space/selection.ts:185-193`; `apps/web/src/components/Task/Task.tsx:1005-1009`; `apps/web/src/components/Selection/useSelectionActions.ts:251-257`) and `Cmd/Ctrl+Backspace` → `trashListItemTasks` (trash the tasks behind every selected row, `selection.ts:195-204`; `Task.tsx:967-971`; `useSelectionActions.ts:259-265`). All of them go through `withUndoToast` (§3.4).

#### Templates [kept]
`deleteTemplates({ taskTemplateIds })` (`apps/slices/src/space/taskTemplates.ts:569-591`): for every generated task (`taskIdsOfTemplateId`) set `templateId: null, templateDate: null` (the instances stay as ordinary tasks); delete the template's checklist items; delete the template rows; delete its attachment links and comments [cut]. Not trashable. Web "remove repeat" calls it with an undo toast (`apps/web/src/components/ItemDetails/TaskBody.tsx:121-128`). REST `DELETE /spaces/:spaceId/task-templates/:templateId` → 404 `"Task template not found"` or `deleteTemplates` (`apps/api/src/services/taskTemplates.ts:201-217`; `apps/api/src/http/v1/taskTemplates.ts:181`).

#### Sections [kept]
`deleteProjectSections({ ids })` (`apps/slices/src/space/projectSections.ts:421-468`) collects, per section, its templates, notes, todo tasks and done tasks and calls `deleteItemsByIds` (`:462-464`) = `deleteTasksByIds` + `deleteTemplates` + note deletes (`apps/slices/src/space/items.ts:171-181`). `deleteTasksByIds` is a **hard delete** ("Nothing goes to the trash here, so their links go too.", `apps/slices/src/space/tasks.ts:551-560`). Then deletes the section rows. Recoverable only through app undo.
- REST `DELETE /spaces/:spaceId/sections/:sectionId`: 404 `"Project section not found"`; on the inbox's section **409** `{ code: "CONFLICT", message: "Inbox section cannot be deleted" }` (`apps/api/src/services/sections.ts:226-249`; ConflictError→409 at `apps/api/src/http/errors.ts:46-47`).
- No MCP tool deletes sections.

#### Projects [kept]
`deleteProjects({ ids })` (`apps/slices/src/space/projects.ts:421-434`): `deleteProjectSections` on all its sections (hard delete of tasks, templates, notes as above), delete background links [cut], `liftProjectTreeChildren(ids)`, delete the project rows. **No inbox guard and no template guard in the slice.**
- Web: delete button (hidden for the inbox row on hover, `apps/web/src/components/ProjectView/ProvecjtView.tsx:424-470`), `Backspace`/`d`/`x` on a focused project row (`ProvecjtView.tsx:218-228`), project detail delete (`apps/web/src/components/ProjectView/ProjectDetailView.tsx:137-140`); all via `withUndoToast`, no confirm.
- REST `DELETE /spaces/:spaceId/projects/:projectId`: 404 `"Project not found"`; **409** `"Inbox project cannot be deleted"`; otherwise the slice `deleteProjects` — i.e. **hard-deletes** its tasks and templates (`apps/api/src/services/projects.ts:381-399`; route `apps/api/src/http/v1/projects.ts:209`).
- **MCP `delete_projects` differs** (`apps/api/src/mcp/bulk.ts:522-568`): per entry, `project ${id} not found`; `the inbox cannot be deleted`; if any section holds a template → `project "${project.title}" has recurring templates; delete or move them in the app first`; otherwise **trashes** all its tasks (`trashTasks`) and notes (`trashNotes`), then the slice `deleteProjects` (which then finds no tasks left). Comment at `bulk.ts:522-523`: "Tasks and notes go to the trash first so the user can restore them (into the inbox); templates can't be trashed, so a project holding one is refused." Tool description (`apps/api/src/mcp/server.ts:659-680`): "Delete up to 100 projects. Their tasks and notes go to the trash, where the user can restore them into the inbox. Projects nested inside move up. Refused for the inbox and for projects with recurring templates." Result text: `` `Deleted ${ids.length} projects; their tasks and notes are in the trash.` ``
- Restored tasks of a deleted project land in the inbox section (§1.3).
- Inbox safety net: `createInboxIfNotExists` re-creates the deterministic inbox (`id = genUUIDV5("project", "inbox")`, `apps/slices/src/space/projects.ts:151-156`, `:384-405`) at every browser DB start (`apps/web/src/store/configs.ts:160`) and server DB open (`apps/api/src/db/db.ts:393`).

#### Folders [kept]
`deleteProjectFolders({ ids })` (`apps/slices/src/space/projectTree.ts:485-492`): `liftProjectTreeChildren(ids)` then delete the folder rows. Nothing nested is deleted: "Moves the children of nodes about to be deleted into their place, under the nearest surviving ancestor, so deleting a folder or project never deletes what is nested in it." (`projectTree.ts:363-411`). Lifted children are grouped by their topmost deleted ancestor, ordered by their position in the flattened tree, and spliced into the parent's child list at the deleted node's position (`projectTree.ts:380-410`). The same lift runs for deleted projects (nested projects/folders move up).
- REST `DELETE /spaces/:spaceId/project-folders/:folderId`: 404 `"Project folder not found"` (`apps/api/src/services/projectFolders.ts:153-169`); description "Deletes the folder. Its folders and projects move into its place." (`apps/api/src/http/v1/projectFolders.ts:169-178`).
- MCP `delete_folders` (`apps/api/src/mcp/bulk.ts:570-582`): `folder ${id} not found` per entry; description "Delete up to 100 folders. Their projects and folders move up into their place; nothing inside is deleted."; result `` `Deleted ${ids.length} folders.` `` (`apps/api/src/mcp/server.ts:682-703`).

#### Tasks via APIs [kept]
- MCP `delete_tasks` (`apps/api/src/mcp/server.ts:393-413`, `apps/api/src/mcp/bulk.ts:357-364`): input `ids: z.array(z.string()).min(1).max(maxBatch)` with `maxBatch = 100` (`server.ts:42`); every id must exist (`task ${id} not found`, `bulk.ts:144-148`) before any is trashed; errors are wrapped as `` `Nothing was applied. Entry #${index + 1}: ${message}` `` (`bulk.ts:60-66`). Description: "Move up to 100 tasks to the trash, where the user can restore them." Result: `` `Moved ${ids.length} tasks to the trash.` `` Done tasks can be trashed.
- REST `DELETE /spaces/:spaceId/tasks/:taskId` → `trashTasks`, 204, 404 `"Task not found"`; description "Moves the task to the trash, where it can be restored from the app for 30 days." (`apps/api/src/http/v1/tasks.ts:296-320`; `apps/api/src/services/tasks.ts:346-363`).

---

## 2. Search

### 2.1 What is indexed [kept: tasks; cut: notes, topics]

- Tasks and Notes (title + `content`), and mindmap nodes that are topics (no `taskId`/`noteId`) (`apps/slices/src/space/search.ts:323-348`; `docs/search.md:117-128`).
- Text is converted from rich-text Markdown to plain text first (`richTextMarkdownToPlainText(text, "title" | "content")`, `search.ts:350-355`; `apps/slices/src/common/richText.ts:590-612`: block separator `" "` for titles, `"\n"` for content; Markdown syntax and link URLs are not searchable).
- **Not indexed:** TaskTemplates, trashed tasks (they leave `tasks`), projects, sections, checklist items, external events (`docs/search.md:126-128`). Done tasks **are** indexed and returned (ranked last).
- **IWillDo:** only tasks (title + description Markdown) remain.

### 2.2 Index tables (derived, per replica, never synced) [kept as a concept]

`search_tokens { id: "${docId}:${token}", token, docId, titleCount, contentCount }` with indexes `byToken [token, docId]`, `byDocId [docId, token]`; `search_docs { id, docType, titleLength, contentLength }` (lengths in tokens); `search_stats { id: "all", docs, titleLength, contentLength }` (`apps/slices/src/space/tables.ts:401-443`; token id at `search.ts:366-372`). Not registered for sync (`docs/search.md:29-32`). The server indexes inside the writing transaction (`installSearchIndexHooks`, `search.ts:523-528`, installed at `apps/api/src/db/db.ts:298`); the web queues changed items in `search_queue` and drains after commit, so web search lags a write by one drain (`search.ts:534-544`, `:619-646`; `apps/web/src/store/searchIndexer.ts:19-80`; `docs/search.md:41-60`). Rebuild once per `searchIndexMigrationId = "search-index-v3"` in batches of 200 (`search.ts:41`, `:46`, `:723-772`; server at `apps/api/src/db/db.ts:392`). Writes that don't change indexed text skip the index (`search.ts:400-412`).

### 2.3 Tokenizer (identical for documents and queries) [kept]

```ts
// apps/slices/src/space/search.ts:43, 53-72, 85-99
const maxTokenLength = 64;                         // code points
const wordPattern = /[\p{L}\p{M}\p{N}]+/gu;
const unsegmentedRun =
  /([\p{scx=Han}\p{scx=Hiragana}\p{scx=Katakana}\p{scx=Hangul}\p{scx=Thai}\p{scx=Lao}\p{scx=Khmer}\p{scx=Myanmar}]+)/u;
const latinGreekMarks = /([\p{Script=Latin}\p{Script=Greek}])\p{Mn}+/gu;
const foldKana = (text) => text.replace(/[ァ-ヶヽヾ]/g, (c) => String.fromCharCode(c.charCodeAt(0) - 0x60));
const normalizeText = (text) => foldKana(text.normalize("NFKC").toLowerCase());
const foldWord = (word) => { const folded = word.normalize("NFD").replace(latinGreekMarks, "$1").normalize("NFC").replaceAll("ё", "е");
  return folded.length > maxTokenLength ? [...folded].slice(0, maxTokenLength).join("") : folded; };
const characterPairs = (run) => { const chars = [...run]; return chars.slice(0, -1).map((c, i) => c + chars[i + 1]); };
```

Algorithm (`searchTokensOf`, `search.ts:76-83`, `:102-116`):
1. `normalizeText`: NFKC, lowercase, katakana → hiragana.
2. Split into words by `wordPattern` (letters, marks, numbers; everything else separates).
3. Each word is split by `unsegmentedRun`; segmented parts become one token `foldWord(part)` (Latin/Greek combining marks stripped, `ё`→`е`, truncated to 64 code points); unsegmented runs (CJK, kana, Hangul, Thai, Lao, Khmer, Myanmar) become all overlapping character pairs **plus the last character alone** (`東京都` → `東京`, `京都`, `都`).
4. Counts per token per field.

No stop words, no stemming, no minimum length (one-letter queries work), no typo tolerance (`docs/search.md:232-240`). Examples (test `apps/slices/src/space/search.test.ts:201-218`): `"Buy MILK, then milk"` → `buy, milk, then`; `"Café naïve Ἀθῆναι"` → `cafe, naive, αθηναι`; `"2024年 plan"` → `2024, 年, plan`; `"ｶﾞｷﾞ ＡＢＣ１２"` → `がぎ, ぎ, abc12`.

**IWillDo:** the rules matter for T4 (MCP `search` results and order are diffed). Port the tokenizer and its test table verbatim.

### 2.4 Query matching [kept]

`parseSearchQuery` (`search.ts:159-207`): words → one prefix term each; unsegmented runs → their pairs as terms (a single char → itself), and a run longer than two characters is also a **phrase** that must occur as a substring of the item's normalized plain `title + "\n" + content` (`search.ts:917-922`). Duplicate terms collapse. A query whose last char is an open Korean syllable/initial gets an extra range (`search.ts:121-145`, `:162-171`; `docs/search.md:166-172`) — IWillDo may keep or drop this (Hangul IME, not needed for two users; flag as a deviation if dropped).

`searchSpace({ query, limit })` (`search.ts:804-960`):
- No terms or `limit <= 0` → `[]` (`:812`). A query of only punctuation therefore matches nothing (`search.test.ts:240`).
- **AND of prefixes:** every term must be a prefix of some token of the item (`gro list` finds "Grocery list"; `roceries` finds nothing). Prefix range is `[term, term + "￿"]` (`search.ts:119`).
- Candidates: the **longest** term (by `.length`, i.e. UTF-16 units) scans `byToken`, `.limit(candidateLimit = 500)` **token rows** (`:44`, `:814-830`); remaining terms are checked only against those candidates in OR chunks of `floor(400 / ranges)` (`:45`, `:832-851`). Consequence: a very common longest term returns an incomplete set (`docs/search.md:174-177`).

### 2.5 Ranking [kept]

BM25F (`search.ts:47-51`, `:796-797`, `:854-881`):

```
k1 = 1.2; b = 0.75; titleWeight = 3
docCount       = max(stats.docs, candidateDocs.length)
averageTitle   = stats.titleLength / docCount || 1
averageContent = stats.contentLength / docCount || 1
titleNorm      = 1 - b + b * doc.titleLength / averageTitle
contentNorm    = 1 - b + b * doc.contentLength / averageContent
for each term:
  frequency = Σ over the doc's matching token rows of
              (len(term) / len(token)) * (titleWeight * titleCount / titleNorm + contentCount / contentNorm)
              // lengths in code points ([...s].length)
  df  = number of distinct docs among the term's own byToken scan (capped at 500 token rows)
  idf = ln(1 + (docCount - df + 0.5) / (df + 0.5))
  score += idf * frequency * (k1 + 1) / (k1 + frequency)
```

Final order (`search.ts:924-958`): drop topics whose mindmap is missing and items failing a phrase; sort by **todo before done** (notes/topics count as not done), then **score descending**, then **`createdAt` descending**; then `.slice(0, limit)`. Further ties keep the input order of the stable sort: tasks, then notes, then topics, each in the order the `byId` multi-`eq` select returned them. Test expectations (`search.test.ts:523-564`): `"groc tod"` ranks a title match above a content match; `car` ranks "Car" above "Cardigan"; shorter titles first; repeated words first; rarer word weighs more; `report` → `[newer, older, weaker, done]`.

The stats (`docs`, average lengths, IDF) count **notes and topics too**, so the same space scores tasks slightly differently in the fork than in an IWillDo replica holding only tasks.

### 2.6 Limits and API surfaces

| Surface | Query validation | Limit | Ref |
|---|---|---|---|
| MCP `search` | `query: z.string().trim().min(1)` | `z.number().int().min(1).max(50).default(20)` | `apps/api/src/mcp/server.ts:216-231` |
| REST `GET /spaces/:spaceId/search?q=&limit=` | `q: z.string().min(1).max(500)` refined `query.trim().length > 0`, message `"Enter a search query"` (untrimmed value is passed on, to keep a trailing space for Korean IME, `docs/search.md:171-172`) | `z.coerce.number().int().min(1).max(100).default(20)` | `apps/api/src/http/schemas.ts:996-1008`; `apps/api/src/http/v1/search.ts:13-51` (handler `:35-50`); `apps/api/src/services/search.ts:8-35` |
| Web search dialog | empty → no results | `resultLimit = 50` | `apps/web/src/components/Search/SearchDialog.tsx:44`, `:100-123` |

MCP tool description: "Full-text search over task titles and descriptions, notes and mindmap topics. Matches word prefixes." Output (`renderSearch`, `apps/api/src/mcp/views.ts:654-690`): `"No matches."` when empty; otherwise one line per hit in rank order (task lines via `taskLine`; `- note: …` and `- mindmap topic: …` lines [cut]); when `hits.length >= limit` a final line `- …there may be more matches (raise limit, at most 50, or narrow the query)`. (Line formats: see `docs/fork/mcp.md`.) REST returns `{ results: [Task | Note | MindmapNode] }` (`apps/api/src/http/schemas.ts:1010-1018`; `apps/api/src/services/search.ts:8-35`).

Highlighting (`searchHighlights`, `search.ts:242-314`) bolds the longest matched query prefix of each word in titles only; UI-only, optional for IWillDo shells.

---

## 3. Undo / redo

### 3.1 Scope [kept, PLAN≠ in placement: the fork's is a web-store concern]

```ts
// apps/web/src/store/undo.tsx:39-53
// History is per tab and in memory only; reloading the page starts it empty.
const histories = new WeakMap<SubscribableDB, History>();
export const installUndo = (db: SubscribableDB) => {
  if (histories.has(db)) return;
  const manager = undoMiddleware(db, {
    tables: registeredSpaceSyncableTables,
    // Sync and cross-tab merges are other devices' edits, not this tab's.
    skip: (traits) => traits.some((trait) => trait.type === "skip-sync"),
    maxUndoLevels: 100,
    maxRedoLevels: 100,
  });
  ...
```

- One history per **space DB per tab**, in memory (installed after each space DB init, `apps/web/src/store/configs.ts:167`, `:198`). The user DB (space list) has no undo. The server has no undo.
- Recorded tables: every space syncable table (tasks, templates, projects, folders, sections, daily lists/entries, stash entries, checklist items, trashed_tasks, …). Derived tables (search index, stats) are not recorded; hooks recompute them after replay.
- **Not recorded:** writes carrying the `skip-sync` trait (incoming sync and cross-tab merges); writes inside `withoutUndo` — background maintenance (template generation and trash purge, `apps/web/src/store/configs.ts:63-74`, `apps/web/src/store/database.ts:57-68`), auto-created DailyLists ("Views create lists just by showing a date; undo must not remove them.", `apps/slices/src/space/dailyLists.ts:305-317`), attachment bookkeeping [cut]; and loading a backup, which also clears both stacks (`apps/web/src/store/undo.tsx:275-288`).
- **`undoIgnore` fields** (`hyperdb: dist/undo.mjs:42`, `:113-114`, `:219-222`): an update that changes only ignored fields is not recorded, and replays never restore or conflict-check them. Ignored: task/template/note `title`, `content`, `titleDoc`, `contentDoc`, `coverAttachmentId`; checklist item `content`, `contentDoc`; comment `content`, `contentDoc`, `editedAt`; mindmap node text fields (`apps/slices/src/space/tables.ts:21-27`, `:73-76`, `:89-91`, `:314-315`, `:535-541`, `:378-384`). Reason: "The editor undoes rich text itself, and Yjs docs only merge forward, so app undo leaves these fields alone." (`tables.ts:21-22`). Inserts and deletes record the **full** row, so undoing a delete restores the text (test `apps/web/src/store/undo.test.ts:210-236`). Project, folder and section titles are **not** ignored (renames are undoable).

### 3.2 Granularity (hyperdb undo manager)

- **One step = one committed transaction**, i.e. one dispatched action, however many rows it touches (`hyperdb: dist/undo.mjs:127-129`, `:235-248`). Composite actions (drop-many, multi-select bulk actions, trash, delete project with all contents) are therefore one step. Explicit groups (`withGroup`/`createGroup`, `undo.mjs:183-206`) exist but the web app doesn't use them.
- A transaction whose net change is empty (or only ignored fields) is not recorded (`undo.mjs:69-88`, `:240`).
- Any new recorded step **clears the redo stack** (`undo.mjs:247`, `:266`).
- Stacks are capped at 100 each; the oldest entries are dropped (`undo.mjs:340-342`; `undo.tsx:49-50`).

### 3.3 Replay and conflicts

`replay(direction)` (`hyperdb: dist/undo.mjs:271-339`) runs in one transaction tagged `hyperdb.undo.replay` (its writes sync like normal edits; they aren't re-recorded, `undo.mjs:216`):
- Undo walks the step's changes in reverse. Per row, it checks the current row against the state the step left (`undo.mjs:283-301`):
  - undoing an **insert** (→ delete): conflict unless the current row equals the inserted row (ignored fields excepted);
  - undoing a **delete** (→ re-insert full row): conflict if a row with that id exists again;
  - undoing an **update**: conflict only if one of the **fields that step changed** now differs from what it set; otherwise only those fields are written back, so concurrent edits to other fields survive.
- After writing, every touched row is re-read and verified (`undo.mjs:313-318`). On commit the step moves to the opposite stack, unless a new edit landed during the replay (`undo.mjs:320-325`).
- On `UndoConflictError` (`Undo/redo conflict in table "${table}" for row "${id}"`, `undo.mjs:42-48`) the app rolls back, **drops** that step (`dropUndo`/`dropRedo`) and toasts `` `Couldn't ${direction}: it was changed on another device or tab` `` (`apps/web/src/store/undo.tsx:80-91`). The next press goes to the step before it (test `undo.test.ts:126-140`).
- Presses are queued one at a time per DB (`undo.tsx:55-72`; test `undo.test.ts:105-124`).
- After a replay the first replayed row that is on screen gets focus; otherwise the focus resets if its item vanished (`undo.tsx:94-118`).

### 3.4 Triggers and the undo toast

- Keys (global listener; ignored while focus is disabled, when the event is already handled, or inside an input/shadow root) (`apps/web/src/components/GlobalListener/GlobalListener.tsx:72-109`):
  - undo: `Cmd/Ctrl+Z` without Shift, or `u` (`e.code === "KeyU"`, no modifier check);
  - redo: `Cmd/Ctrl+Shift+Z`, or `Ctrl+R` (`e.code === "KeyR" && e.ctrlKey`).
  - The Electron desktop's Edit menu calls the same replay (`GlobalListener.tsx:86-89`, `:230-244`) [desktop app: cut].
- `withUndoToast(run)` (`apps/web/src/store/undo.tsx:229-264`) wraps deletes, conversions, trash and moves-out: if `run` added a step, it shows a toast for `5000` ms with an **Undo** action; the toast is dismissed as soon as history changes again (so Undo always replays that step). The message comes from the step's deleted rows, outermost level first (`undo.tsx:122-152`, `:164-223`):

| Deleted row type (first level found wins) | one | many | verb |
|---|---|---|---|
| projectFolder | Folder | folders | deleted |
| project | Project | projects | deleted |
| projectSection | Column | columns | deleted |
| mindmap [cut] | Mindmap | mindmaps | deleted |
| task / note [cut] / template | Task / Note / Repeating task | tasks / notes / repeating tasks (mixed: `items`) | deleted |
| mindmapNode [cut] | Node | nodes | removed |
| dailyEntry | Task | tasks | unscheduled |
| stashEntry | Task | tasks | removed from the stash |
| checklistItem | Checklist item | checklist items | deleted |
| comment [cut] | Comment | comments | deleted |

  Format: many → `` `${n} ${many} were ${verb}` ``; one with a title → `` `${one} "${title}" was ${verb}` `` (title = plain text of `title` or else `content`, truncated to 40 chars + `…`); one without → `` `${one} was ${verb}` ``. Task↔note conversion: `Task "x" was converted to a note` [cut]. No toast if nothing was deleted.

---

## Differences from PLAN.md

1. **Trash representation [PLAN≠].** PLAN §3: `trashed_at` on the task hides it; restore clears it; after 30 days the server writes a `deleted` tombstone that nothing resurrects. Fork: trashing **deletes** (tombstones) the task, its DailyEntry, StashEntry and checklist items, and inserts a synced `trashed_tasks` row `{id = task id, trashedAt, snapshot JSON}`; restore re-inserts the rows with the same ids (a sync "restore" that revives the tombstone, new incarnation); the 30-day purge only deletes the snapshot row. **Importer mapping:** each task snapshot → a task with `trashed_at = trashedAt`, fields from `snapshot.task`, `day` from `snapshot.dailyEntry` (`dailyListId` → date via `daily_lists`; `time` → the dropped-times CSV), `stash` from `snapshot.stashEntry.orderToken`, checklist from `snapshot.checklistItems`; note snapshots → legacy archive; snapshots failing the `parseTrashSnapshot` checks → report, don't import silently. Comments/attachments of trashed items still exist in the fork DB until purge → archive them too.
2. **Restore fallbacks** the fork has and PLAN doesn't state: section gone → the inbox's section; template gone → `templateId/templateDate` cleared. With PLAN's `home` register, the equivalent rule is "restore into the inbox when the home section no longer exists" — needs to be specified in the domain contract.
3. **Purge runner.** PLAN: the server writes the tombstone. Fork: every client (each minute) **and** the server (every 15 min, loaded DBs only) purge. Purge cutoff is strict `trashedAt < now − 30 d`.
4. **"A project holding templates can't be deleted" is MCP-only in the fork.** The web app and REST `DELETE /projects/:id` delete such a project and **hard-delete** its templates, tasks and notes (recoverable only by in-tab undo); only MCP `delete_projects` trashes tasks/notes and refuses projects with templates. Likewise sections are hard-deleted with their tasks everywhere. PLAN §5 states the MCP rule as general fork behaviour.
5. **"The inbox can't be deleted"** is enforced in REST and MCP; the slice has no guard (the web hides the button on the inbox row, and `createInboxIfNotExists` re-creates the inbox at the next start).
6. **Search scope.** Fork indexes notes and mindmap topics and counts them in BM25 stats; IWillDo indexes tasks only. T4 search diffs will differ in ranking for spaces holding notes/topics (only reachable through the migration round trip, since MCP can't create notes or topics).
7. **Undo placement and scope.** Fork: web-only, per tab, in memory, per space DB, 100 levels, one transaction per step, field-level conflict detection, title/description edits excluded (`undoIgnore`). PLAN: undo history in the core, never synced (matches "per device"), keys `u`/`Ctrl-r` (match). PLAN doesn't say whether title/description edits are undoable or what the history limit is.
8. **`d`/`x` semantics.** PLAN §5 "`d`/`x` trash". Fork: `Backspace`/`d`/`x` delete the focused **row's** model — trash in a project list, but **unschedule** on a day row, **unstash** on a stash row, and **hard-delete** on a template row; `Cmd/Ctrl+Backspace` trashes from a day row or a selection.
9. **No trash API.** The fork has no REST/MCP trash list/restore/purge; PLAN §5 puts trash list/restore/purge in every shell (app-only is consistent).

## Open questions

1. Project/section deletion in IWillDo: adopt MCP semantics everywhere (contents go to the trash, refuse when templates exist), or the web semantics (hard delete + undo)? The fork is inconsistent across entry points (§1.6). Recommend MCP semantics in the domain so every surface agrees; templates then need either a refusal or a trash of their own (templates aren't trashable in the fork).
2. Sections: the fork hard-deletes a section's tasks and templates (web and REST). Should IWillDo trash the tasks instead (restore would land them in the inbox)?
3. Restore when the task's day/stash position collides: the fork restores the old `orderToken`s verbatim with no re-key. IWillDo's order-key rules (re-key on ties) should cover it; confirm.
4. Should title/description edits be undoable in IWillDo? The fork excludes them only because Yjs/the rich-text editor owns their undo; with plain-text Markdown there's no such reason.
5. Undo history limit (fork 100/100) and whether "Empty trash"/"Delete forever"/"Restore" are undoable (they are in the fork, in-tab only).
6. Search final tie-break: after `createdAt` desc the fork relies on stable-sort input order (tasks by the `byId` multi-eq select). For deterministic T4 diffs IWillDo should add an explicit last key (e.g. id); confirm whether T4 must normalise equal-`createdAt` ties.
7. Keep the Korean IME open-syllable query ranges (`search.ts:121-145`)? Cheap to port, irrelevant for two users; dropping it is a deviation.
8. A trashed recurring instance: generation is checkpointed by `lastGeneratedAt` (`apps/slices/src/space/taskTemplates.ts:428-445`), so a trashed past instance is not regenerated, but inserting a tombstoned deterministic id would count as a restore (`docs/sync.md:481-483`). Whether any template edit resets the checkpoint and resurrects trashed instances is for `recurrence.md` to confirm.
9. The web project row's `Backspace`/`d`/`x` handler (`apps/web/src/components/ProjectView/ProvecjtView.tsx:218-228`) has no inbox check and the inbox row uses the same component (`:703-707`); it looks like the inbox can be deleted from the keyboard (then re-created empty with the same id at the next start). Not verified at runtime.
