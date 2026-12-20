# Fork: recurring templates

Paths are relative to `~/local/projects/Ido` @ `251ba447`. npm code is cited as `<package>@<version>:<path inside the package>` (resolved from `node_modules/.pnpm`).

Kept in IWillDo (PLAN §0, §3 "Recurrence"). Cut parts are marked **[cut]**: the template `time`/`durationMinutes` (times and durations), `coverAttachmentId` and attachment copying (attachments), comments, notes.

## 1. The `TaskTemplate` row

`apps/slices/src/space/tables.ts:69-102`, table `task_templates`, discriminator `type: "template"`, synced (`registerSpaceSyncableTable`, :99).

```ts
export const taskTemplateType = "template";
export const taskTemplatesTable = defineTable("task_templates", {
  type: v.literal(taskTemplateType),
  id: v.string(),
  title: v.string().with(undoIgnore()),
  content: v.optional(v.string()).with(undoIgnore()),
  titleDoc: v.optional(v.string()).with(undoIgnore()),
  contentDoc: v.optional(v.string()).with(undoIgnore()),
  orderToken: v.string(),
  repeatRule: v.string(),
  repeatRuleDtStart: v.number(),
  createdAt: v.number(),
  lastGeneratedAt: v.number(),
  projectSectionId: v.string(),
  nature: v.optional(
    v.union(v.literal("red"), v.literal("green"), v.literal("unknown")),
  ),
  // Floating "HH:mm" given to each generated task's DailyEntry.
  time: v.optional(v.union(v.string(), v.null())),
  durationMinutes: v.optional(v.union(v.number(), v.null())),
  coverAttachmentId: v.optional(v.union(v.string(), v.null())).with(undoIgnore()),
  // Copied to each generated task (see the task's field).
  assignee: v.optional(v.union(v.string(), v.null())),
  createdBy: v.optional(v.string()),
  createdByAgent: v.optional(v.string()),
})
  .index("byIds", ["id"])
  .index("byProjectSectionIdOrderStates", ["projectSectionId", "orderToken"]);
```

| Field | Meaning | Ref |
|---|---|---|
| `id` | uuidv7 (`template.id \|\| uuidv7()`), or a caller-given id for conversions | `taskTemplates.ts:517`, `:605` |
| `title`, `content` | Markdown text; `titleDoc`/`contentDoc` are base64 Yjs states **[cut: Yjs]** | `tables.ts:73-76` |
| `orderToken` | position among the section's items (tasks, templates, notes share one order space) | `tables.ts:77` |
| `repeatRule` | an RFC 5545 RRULE string, see §2 | `tables.ts:78` |
| `repeatRuleDtStart` | Unix ms, a real instant; the rule's DTSTART. `0`/falsy falls back to `createdAt` ("legacy templates") | `taskTemplates.ts:160-163` |
| `createdAt` | Unix ms | |
| `lastGeneratedAt` | Unix ms **generation checkpoint**, not the last occurrence (§4.3) | `taskTemplates.ts:798-806` |
| `projectSectionId` | the template's home section | |
| `nature` | optional; absent on templates converted in the web app (§7.1) | |
| `time` **[cut]** | `"HH:mm"` (`/^([01]\d\|2[0-3]):[0-5]\d$/`, `utils.ts:60`) given to each generated DailyEntry, daily-or-coarser rules only | `taskTemplates.ts:768-769` |
| `durationMinutes` **[cut]** | 1..`7*24*60` | `utils.ts:61` |
| `assignee` | absent / `null` / user id, copied to generated tasks (see `assignees-and-members.md`) | `taskTemplates.ts:116` |
| `createdBy`, `createdByAgent` | creator, kept by generated tasks and conversions | `taskTemplates.ts:107` |

Checklist items hang off a template with `parentType: "template"` (`tables.ts:302-335`).

On the task side, `templateId: string | null` and `templateDate: number | null` (`tables.ts:36-37`, indexed `byTemplateId` :61) link a generated instance to its template and occurrence epoch (§4.4). Both are `null` on ordinary tasks.

Defaults when a template is created (`createTaskTemplate`, `taskTemplates.ts:507-537`): `title: "New template"`, `repeatRule: defaultRule` where `const defaultRule = "FREQ=DAILY;INTERVAL=1"` (:132), `repeatRuleDtStart: now`, `createdAt: now`, `lastGeneratedAt: now`, plus `createdByField()`; caller fields override (`...template`, :530). `orderToken` and `projectSectionId` are required (:511-514). Time and duration are validated (`assertValidTaskTime`, `assertValidTaskDuration`, :518-519; messages `Invalid task time "${time}", expected HH:mm` and `` `Invalid task duration ${minutes}, expected 1-${maxTaskDurationMinutes} minutes` ``, `utils.ts:75-87`). **The RRULE is not validated in the slice**, only by the REST schema (§9).

## 2. RRULE format and library

- Library: **`rrule@2.8.1`** (`apps/slices/package.json:35` `"rrule": "^2.8.1"`, resolved `node_modules/.pnpm/rrule@2.8.1`). The web app uses the same package (`apps/web/package.json:84`).
- Parsing: `RRule.fromString(ruleString.trim())` (`taskTemplates.ts:165-167`) for validation and display, and `RRule.parseString(ruleString.trim())` + `new RRule({ ...options, dtstart })` for expansion (`:178-181`). **Any DTSTART inside the string is overridden** by the template's computed dtstart.
- Accepted shapes (`rrule@2.8.1:dist/esm/parsestring.js:6-44`): the string is split on `\n`; each line is `RRULE:…`, `EXRULE:…`, `DTSTART…`, or a bare `KEY=VALUE;…` line (no header). Any other property throws `Unsupported RFC prop …`. So both `FREQ=DAILY;INTERVAL=1` (slice default, REST tests `apps/api/src/e2e/taskTemplates.test.ts:36`) and `RRULE:FREQ=DAILY;INTERVAL=1` (slice tests, `taskTemplates.test.ts:178`; web output) occur in data.
- Supported parts (`parsestring.js:45-80`): `FREQ`, `WKST`, `COUNT`, `INTERVAL`, `BYSETPOS`, `BYMONTH`, `BYMONTHDAY`, `BYYEARDAY`, `BYWEEKNO`, `BYHOUR`, `BYMINUTE`, `BYSECOND`, `BYDAY`/`BYWEEKDAY`, `UNTIL`, `DTSTART`/`TZID`.
- `isValidTaskTemplateRule(s)` = `RRule.fromString(s.trim())` does not throw (`taskTemplates.ts:169-176`).
- `isDailyOrCoarser(s)`: `options.freq !== undefined && options.freq <= RRule.DAILY` (`taskTemplates.ts:184-187`; rrule's enum is `YEARLY=0 … DAILY=3, HOURLY=4, MINUTELY=5, SECONDLY=6`). A rule with no `FREQ` counts as sub-daily.
- Display text: `taskTemplateRuleText` = `RRule.toText()` of the rule without dtstart (`taskTemplates.ts:317-324`), shown in task and template details (`apps/web/src/components/ItemDetails/TaskBody.tsx:102`, `TemplateBody.tsx:73`).

### 2.1 What the web UI produces (`apps/web/src/components/RepeatModal/RepeatModal.tsx`)

- Modes `"minutely" | "daily" | "weekly" | "monthly" | "yearly"` (:37); **minutely is offered only in dev builds** (`import.meta.env.DEV`, :306-313). HOURLY is never produced by the UI (REST accepts it).
- `buildRRule` (:150-177): `freq`, `interval` (≥1); weekly → `byweekday` from Mo..Su chips (may be empty: then no BYDAY); monthly → `bymonthday: [monthDay]`; yearly → `bymonth: [yearMonth]`, `bymonthday: [yearDay]`; end: never, `count`, or `until = parseISO("yyyy-MM-dd")` (local midnight).
- The string saved is `rule.toString()` (:582), which for an RRule without dtstart is `RRULE:` + `KEY=VALUE` pairs in option insertion order (`rrule@2.8.1:dist/esm/optionstostring.js:80-90`), e.g. `RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE`, `RRULE:FREQ=YEARLY;INTERVAL=1;BYMONTH=3;BYMONTHDAY=5;COUNT=5`. `UNTIL` is serialised in UTC (`timeToUntilString`, :61-62), i.e. local midnight of the chosen date expressed in UTC (see open question 3).
- Unparseable stored rules open the modal at defaults (`parseRule` catch, :145-147).

## 3. The time model ("abstract UTC days")

`taskTemplates.ts:121-251`. Two helpers shift a `Date` by the **device's** local offset at that instant:

```ts
function toUTC(date: Date): Date {   // local wall clock expressed as UTC fields
  const timezoneOffset = date.getTimezoneOffset() * 60000;
  return new Date(date.getTime() - timezoneOffset);
}
function fromUTC(date: Date): Date {
  const timezoneOffset = date.getTimezoneOffset() * 60000;
  return new Date(date.getTime() + timezoneOffset);
}
```

`buildRecurrencePolicy(template)` (:199-238), with `baseDtstart = toUTC(new Date(repeatRuleDtStart || createdAt))`:

| | Daily or coarser (`DAILY`/`WEEKLY`/`MONTHLY`/`YEARLY`) | Sub-daily (`HOURLY`/`MINUTELY`/…, or no FREQ) |
|---|---|---|
| `dtstart` | `startOfAbstractDay(baseDtstart)` = UTC midnight of the **local date** of dtstart (:189-193, :203) | `baseDtstart` |
| `between` inclusive | `true` | `false` |
| query range (`canonicalizeRange`) | `[toUTC(from), toUTC(to)]` | same |
| generation range (`canonicalizeGenerationRange`) | `from = startOfAbstractDay(toUTC(from))`, clamped to ≥ `dtstart`; `to = toUTC(to)` (:213-219) | `[toUTC(from), toUTC(to)]` |
| occurrence epoch | the abstract instant itself, `date.getTime()` = `Date.UTC(y, m-1, d)` of the local date (:221) | `fromUTC(date).getTime()`, a real instant (:236) |

`occurrenceEpochs` returns a `Set` of epochs, so "a timezone offset change can map two floating occurrences to one task ID" (:245-250; test `taskTemplates.test.ts:134-166`: an hourly rule over the spring DST jump yields 2 tasks, not 3).

The local date of an occurrence: `occurrenceDMY(template, epoch)` = `getDMY(isDailyOrCoarser ? fromUTC(new Date(epoch)) : new Date(epoch))` with `getDMY = format(date, "yyyy-MM-dd")` (date-fns, `utils.ts:49-53`) (`taskTemplates.ts:153-158`).

Consequence: for daily-or-coarser rules the epoch, and so the instance id and `templateDate`, depend only on the **local calendar date**, not on the device's timezone (tests `taskTemplates.test.ts:168-209`, `:211-251`, `:338-374`). "Today" itself is the generating device's local today, so the server (no `TZ` set in `Dockerfile`; assume UTC) generates a day's instance when **UTC** midnight passes, a client when **its local** midnight passes (tests `:376-449`).

## 4. Generation

### 4.1 Instance ids (deterministic)

```ts
const genTaskId = selector({ … handler: function* genTaskId({ taskTemplateId, epoch }) {
  return yield* genUUIDV5(taskType, taskTemplateId + "_" + epoch);
}});
```
(`taskTemplates.ts:75-84`) with (`apps/slices/src/traits/dbId.ts:20-40`):

```ts
uuidv5(`${objectType}/${identifier}`, spaceUUUIDTrait.dbId)
```

So **instance id = uuidv5(name = `"task/" + templateId + "_" + epochMs`, namespace = space id)**, where `epochMs` is the decimal integer of §3 (for daily+: `Date.UTC(y, m-1, d)` of the local occurrence date, e.g. `"task/<tid>_1772582400000"` for 2026-03-04). `uuid@13.0.2` (`apps/slices/node_modules/uuid` → `node_modules/.pnpm/uuid@13.0.2`). The namespace is the `dbIdTrait` of the space DB: the space id on the server (`apps/api/src/db/db.ts:119,135,151`, `dbIdTrait(dbType, dbId)`) and in the web app (`apps/web/src/store/storeDbs.ts:84`, `apps/web/src/store/popupStore.ts:79` `dbIdTrait("space", spaceId)`). Space ids are uuidv7 (`apps/slices/src/user/spaces.ts:50`), so valid v5 namespaces.

### 4.2 What a generated task gets

`templateToTask` (`taskTemplates.ts:86-119`) then `generateTasksForTemplateIds` (:752-810):

| Field | Value | Ref |
|---|---|---|
| `id` | §4.1 | :95-98 |
| `title` | `tmpl.title` | :99 |
| `content` | **`""` — the template's description is NOT copied** (nor `titleDoc`/`contentDoc`) | :100 |
| `state` | `"todo"` | :101 |
| `projectSectionId` | `tmpl.projectSectionId` | :102 |
| `orderToken` | `generateJitteredKeyBetween(template.orderToken, nextSibling?.orderToken)`: **right after the template** in its section (random jitter) | `createTaskAfterSectionItem`, `projectSectionItems.ts:398-422` |
| `lastToggledAt`, `createdAt` | `epoch` (abstract midnight for daily+) | :104, :106 |
| `nature` | `tmpl.nature`, then `createTask` defaults `?? "unknown"` | :105; `tasks.ts:314` |
| `createdBy`/`createdByAgent` | `keepCreatedBy(tmpl)`; if the template has none, `createTask`'s `createdByField()` (the current user trait) applies | :107; `tasks.ts:312`; `apps/slices/src/traits/currentUser.ts:38-54` |
| `templateId`, `templateDate` | `tmpl.id`, `epoch` | :108-109 |
| `durationMinutes` **[cut]**, `coverAttachmentId` **[cut]** | copied when set | :110-115 |
| `assignee` | copied when not `undefined` (absent stays absent) | :116 |
| checklist | `copyItems(template → task)`: every item re-inserted with **fresh `uuidv7()` id**, `state: "todo"`, `checkedAt: null`, `createdAt: Date.now()`; other fields (text, order, creator) kept | :784-789; `checklistItems.ts:340-375` |
| attachments **[cut]** | `copyItemAttachments` | :776-779 |
| DailyEntry | `createEntryInDailyList({ taskId, date: occurrenceDMY(template, task.createdAt), time })`: the day list is created if missing (deterministic id), the entry gets `id: uuidv7()` and `orderToken = generateJitteredKeyBetween(null, firstEntry?.orderToken)`: **top of the day** | :790-794; `dailyEntries.ts:663-688`, `:537-551` |
| entry `time` **[cut]** | `template.time` for daily+ rules, `null` for sub-daily | :768-769 |
| default assignee | `createDailyEntry` runs `assignProjectDefaultOwner`: if the task's `assignee` is still absent, it becomes the project's `defaultAssignee` | `dailyEntries.ts:509-526`, `:550` |
| stash | never stashed | |

Order inside one run: each instance is inserted directly after the template, so later occurrences end up **closer** to the template than earlier ones.

### 4.3 The window and the checkpoint

```ts
const MAX_GENERATION_WINDOW_MS = 14 * 24 * 60 * 60 * 1000; // 2 weeks
…
// Cap generation window to 2 weeks to avoid generating thousands of tasks
const earliestFrom = Math.max(template.lastGeneratedAt, toDate - MAX_GENERATION_WINDOW_MS);
const range = policy.canonicalizeGenerationRange(new Date(earliestFrom), to);
```
(`taskTemplates.ts:133`, `newTasksToGenForTaskTemplate` :418-461).

- **`toDate` is always "now"** at every call site (§5). The window is a **look-back cap for catch-up**, not a look-ahead: an occurrence is generated once its (local) day has started, never in advance; after a long offline gap at most the last 14 days (plus the partial checkpoint day) are filled in (test `taskTemplates.test.ts:302-336`: a 10-minute rule after a year offline yields ≤ 2016 tasks, none older than 14 days).
- For daily+ rules the range starts at the **start of the checkpoint's local day** and both ends are inclusive, so "today" stays in every scan until a later occurrence moves the checkpoint.
- A new template: `lastGeneratedAt = now` and dtstart clamped to the day start, so today's occurrence (if the rule hits today) is generated on the first run; earlier occurrences before creation are never generated (test `:569-638`: converting a task at 17:05 immediately creates the 00:00 instance of that day).
- Dedupe: an occurrence is skipped iff `taskById(id)` finds a row in `tasks` (:448-456). There is no other record of "already generated".
- Checkpoint: after a run, `lastGeneratedAt = toDate` **only if this template generated ≥1 task** (:798-806, comment: "It syncs to every device, so it moves only when tasks are generated"; tests `:640-673`, `:675-705`). The write goes through `updateTemplate` (an ordinary synced LWW edit).
- `generateTasksFromTemplates({ toDate })` loops over every template (`taskTemplateIds`, :812-819) inside one action; `generateTasksForTemplate({ templateId, toDate })` does one (:821-830). Both return the number generated. An exception in any template (e.g. an unparseable `repeatRule`) aborts the whole action.

### 4.4 Upcoming (not yet generated) occurrences

`taskTemplateUpcomingOccurrences({ fromDate, toDate })` (`taskTemplates.ts:363-416`) returns `{ id, template, date: "yyyy-MM-dd", time }` for occurrences in `[max(fromDate, checkpoint day), toDate]` whose id is not yet a task. Read-only projections: the web plan views draw them as greyed `ProjectedTaskCard`s ("A grayed, read-only preview of a Task that a template will generate later", `apps/web/src/components/Task/ProjectedTaskCard.tsx:14-23`) in `DaysBoard` and `DateView` (`DaysBoard.tsx:435`, `DateView.tsx:327`, via `useUpcomingOccurrences.ts:13-41`) and in the calendar. Focusing one shows the template; `o` adds a task to that day. **MCP and REST never show projections** (no use under `apps/api/src`).

`taskTemplateNewTasksInRange` (:326-361) is a test-only helper.

## 5. When and where generation runs

| Runtime | Trigger | toDate | Ref |
|---|---|---|---|
| Web client | `runSpaceMaintenance`: 2 s after the space opens, then every **1 minute** (`MAINTENANCE_INTERVAL = "1 minute"`), via `dispatchWithoutUndo([generateTasksFromTemplates({ toDate: now }), purgeExpiredTrash({ now })])`; skipped for read-only (viewer) spaces | `Clock.currentTimeMillis` | `apps/web/src/store/configs.ts:63-74`, `:168-169`; `apps/web/src/store/maintenance.ts:3-19` |
| Server, MCP | every MCP tool call (reads included) runs `generateDueRecurringTasks(db)` in `openSpace` when the caller `canWrite`; errors are logged and ignored | `Date.now()` | `apps/api/src/mcp/space.ts:78-86` |
| Server, REST | `preValidation` hook on every `/api/v1/spaces/:spaceId/...` request when the caller `canWrite`, except `PATCH /spaces/:spaceId/task-templates/:templateId` (that handler generates after applying the update instead) | `Date.now()` | `apps/api/src/http/v1.ts:76-117` |
| Server, REST template create/update | `generateTasksForTemplate({ templateId, toDate: Date.now() })` right after the write; failure logged, response still 2xx | `Date.now()` | `apps/api/src/http/v1/taskTemplates.ts:63-73`, `:158-168` |
| Conversion task → template | `generateTasksForTemplateIds({ templateIds: [template.id], toDate: now })` inside the action | `now` | `taskTemplates.ts:652-655` |

Server throttling (`apps/api/src/services/recurringTasks.ts:5-23`): per process and per `db` object (`WeakMap`), a full run happens at most once per `WBD_TASK_GENERATION_INTERVAL_MS` (default `"60000"`, minimum 1000; `apps/api/src/env.ts:63`). "Per process, not synced: a recurrence check is only an optimization." There is **no server-side timer/job**, and sync sessions do not trigger generation. Server generation runs without a user trait ("Generated tasks keep their template's creator, so no user trait", `mcp/space.ts:79`, `http/v1.ts:95`).

## 6. Convergence of independently generated instances

Two replicas (devices or the server) that generate the same occurrence write the **same task id**, but not the same values: the section `orderToken` and the entry `orderToken` are jittered, the DailyEntry id and every copied checklist-item id are `uuidv7()`, and checklist `createdAt` is `Date.now()`.

- Task row: the sync merge treats co-created ids specially: "Two devices can create the same ID independently, such as a recurring task instance, a daily list, or the inbox. Each creation clocks its fields with its creation HLC, and the change record keeps every creation HLC seen for the entity: the earliest as `createdAt`, the rest as `rivalCreations`. … Per field, an edit beats a default whatever the clocks, the later of two edits wins, and of two defaults the earliest creation wins." (`docs/sync.md:454-462`). So the fork gets "a real edit always wins" from creation-clock bookkeeping, not from deterministic stamps.
- DailyEntry: two entries for one task are resolved by the entry merge ("Entry conflicts such as multiple daily/stash entries for one task are resolved deterministically before the generic merge", `docs/sync.md:491-492`; see `ordering-and-moves.md`).
- **Checklist items are not deduplicated**: two generators each insert their own copies with different ids, so an instance generated on two replicas before they sync ends up with a doubled checklist (no merge rule covers it; inferred from `checklistItems.ts:358-367`). See open question 2.
- Tombstones: "Locally, inserting a row whose ID is tombstoned records a restore" (`docs/sync.md:483`), so generation re-inserting a deleted instance id revives it (§8).

## 7. Conversions

### 7.1 Task → template (`createTaskTemplateFromTask`, `taskTemplates.ts:593-658`)

Args `{ task, data: Partial<TaskTemplate>, now, id? = uuidv7() }`.

1. `if (newId === task.id) throw new Error("Conversion needs a new ID")` (:607; test `taskTemplates.test.ts:522-567`).
2. Reads the task's DailyEntry `time` **[cut]** before deleting (:609).
3. Copies the checklist to the template (fresh ids, reset to todo) (:610-615); moves attachments and comments **[cut]** (:616-623).
4. `deleteTasks({ ids: [task.id] })`: a **hard delete** (not trash) of the task, its checklist, its DailyEntry and its StashEntry (:624; `tasks.ts:212-225`).
5. Inserts the template: `title`, `content` (when defined), `orderToken`, `createdAt` and creator **from the task**; `repeatRule: defaultRule`, `repeatRuleDtStart: now`, `lastGeneratedAt: now`; `projectSectionId` from the task; `time` from the entry, `durationMinutes`, `coverAttachmentId`, `assignee` when set; then `...data`; `id: newId` (:626-647). **`nature` is not taken from the task**: only `data.nature` sets it. The REST service passes `nature: task.nature` in `data` (`apps/api/src/services/taskTemplates.ts:244`); the web app passes only `{ repeatRule }` (`apps/web/src/components/Task/Task.tsx:823-829`, `ItemDetails/TaskBody.tsx:161-167`), so **a web conversion drops the nature**.
6. Validates time/duration (:648-649), inserts, then immediately generates (§5): if the rule hits today, today's instance appears with a new id, in today's list (test `:569-638`). The task's old date is not used; the template starts today.
7. The task's done state, day and stash membership are lost.

Web guards: `handleConvertToTemplate` does nothing for a task that already has a `templateId` (`Task.tsx:805-809`, `:813-814`). In task details, "Repeat" on a generated instance edits **its template's** rule (`updateTemplate({ id: task.templateId, template: { repeatRule } })`), and on an ordinary task converts it (`TaskBody.tsx:145-176`).

### 7.2 Template → task (`createTaskFromTemplate`, `tasks.ts:492-548`)

Args `{ taskTemplate, id? = uuidv7() }`. Same `"Conversion needs a new ID"` check (:499). Copies the checklist (fresh ids, todo), moves attachments/comments **[cut]**, then deletes the template through the generic model delete (`appDeleteModel`, :514-517), i.e. `deleteTemplates` (§8.1): **already generated instances are detached** (`templateId`/`templateDate` → `null`). New task: `title`, `content`, `orderToken`, `projectSectionId`, `createdAt` and creator from the template; `state: "todo"`, `lastToggledAt: Date.now()`, `nature: taskTemplate.nature ?? "unknown"`, `templateId: null`, `templateDate: null`, `durationMinutes`/`coverAttachmentId`/`assignee` when set (:519-545). No DailyEntry or StashEntry is created. Assignee round trip: test `assignees.test.ts:197-212`.

## 8. Edits and deletes

### 8.1 Template edits

`updateTemplate({ id, template: Partial })` (`taskTemplates.ts:539-567`): `"Template not found"` if missing; validates time/duration; merges and upserts. **Edits never propagate to instances already generated**: there is no code that touches tasks by `templateId` on update. A new `repeatRule` applies from the checkpoint day on; occurrences that keep their epoch keep their id, so already generated days are not duplicated. Neither the web nor REST resets `lastGeneratedAt` or `repeatRuleDtStart` on a rule change (REST may set `repeatRuleDtStart` explicitly).

`moveTemplateToProject({ templateId, projectId })` (:843-863) puts it in the project's first section (`"Template not found"`, `"No sections found"`). Dropping items onto a template places them next to it in its section (`taskTemplateHandleDrop`, :660-750; templates never accept stash entries, :494-495).

### 8.2 Instance edits

A generated task is an ordinary task that keeps `templateId`/`templateDate`. Moving it to another day, completing it or editing it never affects the template; because it still exists in `tasks`, it is never regenerated.

### 8.3 Deleting a template

`deleteTemplates({ taskTemplateIds })` (`taskTemplates.ts:569-591`): sets `templateId: null, templateDate: null` on every instance (`taskIdsOfTemplateId`, `tasks.ts:129-139`), deletes the template's checklist, the template row (hard delete), attachment links and comments. Templates are **never trashed** ("templates can't be trashed", `apps/api/src/mcp/bulk.ts:522-523`). Restoring a trashed instance whose template is gone clears its link (`trash.ts:85-93`).

### 8.4 Deleting an instance (probable fork bug)

Trashing (`trashTasks`, `tasks.ts:227-270`) or hard-deleting an instance removes its `tasks` row. If its epoch is still inside the next scan (§4.3: the scan starts at the checkpoint's local day, and the checkpoint only moves when something is generated), the next run finds no row and **generates it again with the same id**, which revives the tombstone (§6). For a daily rule this is today's instance until tomorrow's run; for a weekly rule, the week's instance all week. Nothing in the slices, tests or docs handles this (searched for "regenerat"). Needs confirming against the running fork (S4/T4).

## 9. Templates over REST (`apps/api/src/http/v1/taskTemplates.ts`, `services/taskTemplates.ts`)

Not part of the `ido-api` subset IWillDo keeps (PLAN §4), but they define validation and the wire type. All routes `security: bearerAuth`; errors via `sendError` (400/401/403/404/409/500).

| Method, path | Body schema | Success |
|---|---|---|
| `POST /spaces/:spaceId/sections/:sectionId/task-templates` | `CreateTaskTemplateBodySchema` | 201 `{ template }`, then generation for it |
| `GET /spaces/:spaceId/task-templates/:templateId` | — | 200 `{ template }` |
| `PATCH /spaces/:spaceId/task-templates/:templateId` | `UpdateTaskTemplateBodySchema` | 200 `{ template }`, then generation |
| `DELETE /spaces/:spaceId/task-templates/:templateId` | — | 204 |
| `POST /spaces/:spaceId/task-templates/:templateId/move` | `{ projectSectionId: string(min 1), placement }` strict | 200 `{ template }` |
| `POST /spaces/:spaceId/tasks/:taskId/convert-to-template` | `ConvertTaskToTemplateBodySchema` | 200 `{ template }` |
| `POST /spaces/:spaceId/task-templates/:templateId/convert-to-task` | — | 200 `{ task }` |

Schemas (`apps/api/src/http/schemas.ts`):

```ts
const RepeatRuleSchema = z.string().trim().min(1)
  .refine(isValidTaskTemplateRule, "Invalid RFC 5545 recurrence rule")
  .describe("RFC 5545 recurrence rule");                              // :11-16
export const TaskTemplateSchema = z.object({                         // :418-436
  type: z.literal("template"), id: z.string(), title: z.string(),
  content: z.string().optional(), projectSectionId: z.string(),
  nature: TaskNatureSchema, repeatRule: z.string(),
  repeatRuleDtStart: z.number().int().nonnegative(),
  time: TaskTimeSchema.nullable(), durationMinutes: DurationMinutesSchema.nullable(),
  assignee: AssigneeSchema, createdBy: CreatedBySchema, createdByAgent: CreatedByAgentSchema,
  createdAt: z.number().int().nonnegative(), lastGeneratedAt: z.number().int().nonnegative(),
});
CreateTaskTemplateBodySchema = { title: z.string().trim().min(1), content?: string|null,
  nature?: enum|null, repeatRule?: RepeatRuleSchema, repeatRuleDtStart?: int ≥0,
  time?: TaskTimeSchema|null, durationMinutes?: …|null, placement?: PlacementSchema }.strict()   // :443-454
UpdateTaskTemplateBodySchema = all optional incl. assignee: z.string().min(1).nullable().optional(),
  .strict().refine(non-empty, "At least one field must be provided")                              // :456-470
ConvertTaskToTemplateBodySchema = { title?, content?, nature?, repeatRule?, repeatRuleDtStart?,
  time?, durationMinutes? }.strict()                                                               // :472-482
```

Service behaviour: create defaults `repeatRuleDtStart ?? now` and `placement = { kind: "last" }` (`services/taskTemplates.ts:104`, `:135`); `null` content/nature on update deletes the field (:67-68); updates bypass `updateTemplate` and upsert directly (`replaceTaskTemplate`, :34-41), so the slice's time check does not run there (the schema's does: `{ time: "7am" }` → 400, `e2e/taskTemplates.test.ts:238-241`). Not-found errors: `"Task template not found"`, `"Task not found"` (`ResourceNotFoundError`, `services/errors.ts:1-6`). Creating a template through REST does not take an `assignee` (only update does).

MCP has **no template tools**; templates appear read-only in `get_project` (`- template: <title> (<id>) · repeats <repeatRule>`, `apps/api/src/mcp/views.ts:507`) and `get_items` (`### Recurring template: <title> (<id>)`, then `repeats <repeatRule>[ at <time>] · in <location>`, `views.ts:798-800`). See `mcp.md`.

## 10. A project holding templates

- **MCP `delete_projects` refuses it** (`apps/api/src/mcp/bulk.ts:521-550`), whole batch, with:
  ```ts
  throw new BatchEntryError(index, `project "${project.title}" has recurring templates; delete or move them in the app first`);
  ```
  (the same action refuses the inbox: `"the inbox cannot be deleted"`, :531-533).
- **The web app and REST have no such guard.** `deleteProjects` (`apps/slices/src/space/projects.ts:421-433`) → `deleteProjectSections` (`projectSections.ts:421-467`) collects every template, note and task of each section and calls `deleteItemsByIds` (`items.ts:171-181`): tasks are **hard-deleted** (`deleteTasksByIds`, not trashed), templates deleted via `deleteTemplates`. REST `DELETE /spaces/:spaceId/projects/:projectId` only refuses the inbox (`ConflictError("Inbox project cannot be deleted")`, `apps/api/src/services/projects.ts:380-399`). The web wraps the delete in undo (`deleteWithUndo`, `apps/web/src/components/ProjectView/ProjectDetailView.tsx:139`).

## 11. Copy/paste and other creators

- Copying a template (`copiesOf`, `apps/slices/src/space/selection.ts:260-300`): new uuidv7 id, `createdAt` and `lastGeneratedAt` = now, creator = the copier, other fields (rule, dtstart, assignee) kept. Its instances get different ids (different template id).
- Templates are created in the web app only by converting a task (no "new template" action; `createTaskTemplate` has no web caller), by paste, and by the TickTick importer **[cut]**.

## Differences from PLAN.md

1. **"2-week generation window" is a look-back cap, not a look-ahead.** PLAN §3 says instances are expanded "in a 2-week generation window, on devices and on the server (for MCP reads)", and §5 "Recurring instances generate over a 2-week window". In the fork an instance is generated only once its day has started (`toDate = now` everywhere, §4.3, §5); the 14 days bound catch-up after downtime. Future occurrences exist only as web projections (§4.4), never as rows and never in MCP output. If IWillDo generated 2 weeks ahead, T4 would diff on every `get_agenda`/`get_items` and future instances would sync as real rows.
2. **Deterministic ids, but not deterministic values or stamps.** PLAN §3: "Recurring instances are generated with deterministic stamps, so two replicas that generate the same instance write identical values." The fork uses a deterministic task id (§4.1) but jittered order tokens and random entry/checklist ids; convergence comes from the creation-clock rules (`rivalCreations`, §6). IWillDo's composite `day`/`home` registers remove the separate entry id; the checklist ids still need a deterministic scheme.
3. **Instance id formula.** PLAN says uuidv5 of "template id + date". To keep imported instances and IWillDo-generated ones from duplicating after migration (the first scan after import starts at the imported checkpoint's day and dedupes by id only), IWillDo must use exactly `uuidv5("task/" + templateId + "_" + Date.UTC(y, m-1, d), namespace = spaceId)` (§4.1), or dedupe by `(templateId, templateDate)`.
4. **"A project holding templates can't be deleted"** (PLAN §5) holds only for MCP `delete_projects` in the fork; the web app and REST delete such a project, templates included, and hard-delete its tasks (§10).
5. **Generated tasks have an empty description** (§4.2) and **web conversions drop the nature** (§7.1). PLAN's Template entity has a description; whether IWillDo copies it to instances is a decision (deviation if yes).
6. **Template fields.** PLAN §3 lists `RRULE + start date`, `generated_until`, but no `created_at`/`created_by`; the fork also has `createdAt`, `createdBy`, `createdByAgent` (MCP output shows creators) and the cut `time`/`durationMinutes`. `generated_until` corresponds to `lastGeneratedAt`, which is a checkpoint that moves only when something was generated.
7. **Server generation is lazy** (on MCP/REST calls, throttled to once a minute per process), not a job; PLAN §2 lists "jobs (recurring generation, trash purge)". A scheduled server job generating at UTC midnight would change *when* instances appear relative to the fork, but not their ids.

## Open questions

1. **Deleted instances come back** (§8.4): trashing today's (or this week's) instance appears to regenerate it within a minute. Confirm on the S4 harness; decide whether IWillDo reproduces it (T4 parity) or fixes it (deviation: e.g. dedupe against tombstones/trash, or advance the checkpoint past a generated day).
2. **Doubled checklists** when two replicas generate the same instance before syncing (§6). IWillDo should derive checklist ids deterministically (e.g. uuidv5 of instance id + source item id); record as a deviation if T4 can observe it.
3. **`UNTIL` from the web modal is timezone-dependent** (§2.1): the chosen end date is stored as local midnight in UTC and compared against abstract-UTC occurrence midnights, so east of UTC the last day is excluded and west of UTC it is included. IWillDo should treat UNTIL as an inclusive local date; the importer must decide how to read existing values.
4. **Sub-daily rules** (HOURLY/MINUTELY; dev UI and REST only) use real instants and per-occurrence times. IWillDo cuts times: reject sub-daily FREQ, or import them as daily? Check whether the live data holds any.
5. **Server timezone**: the fork server decides "today" by its own TZ (likely UTC; the BBS stack's `TZ` was not checked). IWillDo server-side generation needs an explicit user timezone or must stay device-driven.
6. **`lastGeneratedAt` LWW**: every generating replica writes its own `toDate`; the last writer wins. Harmless in the fork because dedupe is by id; keep that property if IWillDo changes the dedupe.
7. Generated tasks keep `createdBy` of the template, but a template with no `createdBy` gets the generating user's id on web/REST (user trait present) and none on the server MCP path. Minor; affects T4 creator lines only for pre-sharing templates (backfilled on the server, `creatorBackfill.ts`).
