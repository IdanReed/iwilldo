# Fork REST subset (what `ido-api` uses)

Paths are relative to `~/local/projects/Ido` @ `251ba447` unless they start with `~` or `/`.

PLAN §4 keeps six endpoints: `GET /api/v1/spaces`, `POST /api/v1/spaces/{s}/tasks/{id}/move`, `POST /api/v1/spaces/{s}/tasks/{id}/schedule`, `GET /api/v1/spaces/{s}/daily-lists/{date}/items`, `GET /api/v1/spaces/{s}/sections/{id}/items`, and `GET /api/health`. This document gives their exact wire behaviour in the fork.

The consumer is the `ido-api` helper (`/home/idan/.nix-profile/bin/ido-api`). It runs `curl -sS --fail-with-body -w '\n' -X METHOD -H 'Authorization: Bearer <token>' [-H 'content-type: application/json' --data-binary JSON] https://ido.svc.idanreed.com/api/v1PATH`. A literal `{space}` in PATH is replaced with `.spaces[0].id` from `GET /spaces`, and the helper refuses unless `.spaces | length == 1` (it prints `"  \(.id)  \(.name)"` per space otherwise). The token it sends is the MCP **agent** token from `/run/secrets/ido/mcp-token`. The `ido-tasks` skill documents the calls it makes: move and schedule with `placement`, then read back with the two `items` endpoints.

## 1. Server, mounting and framework

- Fastify 5 with `fastify-type-provider-zod` ^7 and zod ^4 (`apps/api/package.json:57,58,70`). Zod schemas both validate requests and serialize responses (`apps/api/src/server.ts:70-71`). Response serialization parses through the zod response schema, so keys not in the schema are dropped and `undefined` optionals are omitted.
- The v1 plugin is mounted at the prefix `/api/v1` (`apps/api/src/server.ts:137-141`). Health is a root route (`apps/api/src/server.ts:167`).
- Body limit: `bodyLimit: 100485760` bytes (`apps/api/src/server.ts:62`). Exceeding it gives 413 `{"code":"BAD_REQUEST","message":<fastify message>}` inside v1 (`apps/api/src/http/v1.ts:63-73`).
- `trustProxy: ["loopback", "linklocal", "uniquelocal"]` (`apps/api/src/server.ts:65`). This only affects `request.ip` for rate limiting and token-usage bookkeeping.
- OpenAPI: generated at `/api/openapi.json` (`apps/api/src/server.ts:164-166`) and committed as `apps/api/openapi.json`. The security scheme is `bearerAuth` (`http`/`bearer`) (`apps/api/src/server.ts:93-99`).
- Unknown `/api/*` path: 404 `{"error":"Not found"}` when the frontend is served, which is the production setting (`apps/api/src/server.ts:191-203`).

### Request pipeline for every `/api/v1/spaces/:spaceId/...` route

The order is Fastify's: `onRequest` (rate limit) → `preValidation` (the v1 hook) → zod validation → handler.

1. **Global rate limit** (`onRequest`): 300 requests per minute per normalized IP by default, keyed `global:ip:<ip>`. The limit is `WBD_RATE_LIMIT_GLOBAL_MAX`, default `"300"`, and it can be disabled with `WBD_RATE_LIMIT_ENABLED` (`apps/api/src/rateLimit.ts:57-60,161-183`, `apps/api/src/env.ts:55-58`). It covers `/api/health` too (`apps/api/src/rateLimit.test.ts:247-248`). On excess the response is 429 with the `@fastify/rate-limit` default body. The v1 error handler doesn't map it: it rethrows everything that isn't a validation or 413 error (`apps/api/src/http/v1.ts:56-75`). None of the per-policy limits (`apps/api/src/rateLimit.ts:29-55`) apply to these six routes.
2. **v1 `preValidation` hook** (`apps/api/src/http/v1.ts:77-117`). It runs only when the route has a `:spaceId` param:
   - It authenticates the bearer token. If that fails, the hook returns silently and the handler sends the 401 later. **Consequence:** an unauthenticated request with an invalid body gets the 400 validation error, not 401, because validation runs before the handler.
   - It looks up the caller's role in the space (`getSpaceRole`). A request counts as a write when it isn't `GET`/`HEAD` and the route isn't `/spaces/:spaceId` itself (`apps/api/src/http/v1.ts:85-89`). A write by a `viewer` gets 403 before body validation.
   - It records or refreshes the caller's `member_profiles` row in the space (`apps/api/src/sharing/memberProfiles.ts:14-38`). It writes only when email, name or colour changed. The name defaults to `defaultMemberName(email)`.
   - For writers only (`canWrite(role)`, i.e. not `viewer`) it runs `generateDueRecurringTasks(db)`, **on GETs too** (`apps/api/src/http/v1.ts:101-116`). It is throttled per process per space DB to once every `WBD_TASK_GENERATION_INTERVAL_MS`, default `60000` (`apps/api/src/services/recurringTasks.ts:5-23`, `apps/api/src/env.ts:63`). It is skipped for `PATCH /task-templates/:templateId`. Errors are logged and swallowed.
   - Errors in role lookup or profile recording go through `sendError` with the fallback `"Failed to prepare space data"` (`apps/api/src/http/v1.ts:98-100`).
3. **Validation errors** from zod in params, query or body: 400 `{"code":"BAD_REQUEST","message":<fastify validation message>}` (`apps/api/src/http/v1.ts:56-62`). The message text is Fastify's formatting of the zod issues and is not a stable contract.
4. **Handler**: it re-authenticates (`authenticateRequest`) and returns 401 if there is no user. It then opens the space DB through `getSpaceDatabase` (`apps/api/src/services/databaseAccess.ts:191-203`), which re-checks access and wraps the DB with `currentUserTrait(userId)`.
5. **`onResponse`**: analytics only (`apps/api/src/http/v1.ts:119-138`). Not relevant.

## 2. Authentication and authorization

- **Header only.** `Authorization: Bearer <token>`. There are no cookies and no query tokens (`apps/api/src/services/authentication.ts:34-47,75-89`). A missing `Bearer ` prefix or an empty token gives `null`, which becomes 401.
- **Token = row id.** `validateToken` looks the token up with `getTokenById({id: token})` in the main DB `tokens` table, then loads its user (`apps/api/src/slices/authSlice.ts:172-209`). Tokens are stored **in plaintext as the primary key**: `tokens.id`, plus `userId`, `createdAt`, `lastUsedAt?`, `lastUsedIp?`, `lastUsedUserAgent?` and `agentId?` (`apps/api/src/slices/tables.ts:24-34`).
  - User API tokens are `uuidv7()` (`apps/api/src/slices/authSlice.ts:120,155`).
  - Agent tokens are `crypto.randomUUID()` (uuidv4) with `agentId` set (`apps/api/src/slices/agentsSlice.ts:71-81`).
- **Both token kinds are accepted by v1.** Nothing in v1 rejects an agent token or requires one. Contrast `/api/mcp`, which refuses a token without `agentId` with `"This token is not an AI assistant's. Create one under Settings → API tokens and MCP → AI assistants."` (`apps/api/src/mcp/routes.ts:66`).
- **No agent attribution in v1.** `AuthenticatedUser.agentId` is set (`apps/api/src/services/authentication.ts:7-15,61-68`), but `getSpaceDatabase` applies only `currentUserTrait(userId)` (`apps/api/src/services/databaseAccess.ts:201-202`). Rows created over REST get `createdBy = user`, never `createdByAgent`. The ido-tasks skill relies on this ("a REST-created task is not attributed to the assistant").
- **Usage bookkeeping.** Each validation may upsert `lastUsedAt`/`lastUsedIp`/`lastUsedUserAgent`, at most once per `TOKEN_USAGE_WRITE_INTERVAL_MS = 5 * 60 * 1000`, unless the IP or user agent changed (`apps/api/src/slices/authSlice.ts:168-205`).
- **Space access** (`getSpaceRole`, `apps/api/src/services/databaseAccess.ts:121-164`):
  - A `space_members` row for (space, user) supplies the role.
  - Otherwise, if the space DB is registered (`dbs` row) and `deletedAt` is set: 404 `Space not found`.
  - If it is registered to another user: 403.
  - If it is unregistered and not in the caller's own user-DB space list: 404 `Space not found`.
  - Otherwise `resolveSpaceRole({register: !registered})`, which may register the space with the caller as owner (a main-DB write). A falsy role gives 403.
- **Roles** are `"owner" | "admin" | "editor" | "viewer"` (`apps/api/src/sharing/tables.ts:9`, `apps/slices/src/user/tables.ts:12-19`). `canWrite = role !== "viewer"` and `canManage = owner | admin` (`apps/slices/src/user/tables.ts:29-31`).

### Error envelope (all v1 errors)

```ts
// apps/api/src/http/schemas.ts:32-44
export const ErrorResponseSchema = z
  .object({
    code: z.enum([
      "BAD_REQUEST",
      "UNAUTHORIZED",
      "FORBIDDEN",
      "NOT_FOUND",
      "CONFLICT",
      "INTERNAL_SERVER_ERROR",
    ]),
    message: z.string(),
  })
  .describe("Error response");
```

`sendError` maps error classes to statuses (`apps/api/src/http/errors.ts:20-54`):

| Error class (source) | Status | Body |
|---|---|---|
| no / invalid bearer (`unauthorized`, `apps/api/src/http/errors.ts:13-18`) | 401 | `{"code":"UNAUTHORIZED","message":"A valid bearer token is required"}` |
| `SpaceReadOnlyError` (`apps/api/src/services/databaseAccess.ts:111-119`) | 403 | `{"code":"FORBIDDEN","message":"You have view-only access to this space"}` |
| `SharingForbiddenError` | 403 | `{"code":"FORBIDDEN","message":<its message>}` |
| `DatabaseAccessDeniedError` (`apps/api/src/services/databaseAccess.ts:104-109`) | 403 | `{"code":"FORBIDDEN","message":"You do not have access to this space"}` (fixed text; the class's own message `Access denied to space` is not sent) |
| `BadRequestError` (`apps/api/src/services/errors.ts:8-13`) | 400 | `{"code":"BAD_REQUEST","message":<message>}` |
| `ResourceNotFoundError(resource)` (`apps/api/src/services/errors.ts:1-6`) | 404 | `{"code":"NOT_FOUND","message":"<resource> not found"}`, e.g. `"Task not found"`, `"Project section not found"`, `"Space not found"` |
| `ConflictError` / `InvalidPlacementError` (`apps/api/src/services/errors.ts:15-27`) | 409 | `{"code":"CONFLICT","message":<message>}` |
| anything else | 500 | `{"code":"INTERNAL_SERVER_ERROR","message":<route fallback>}` (logged) |

### Shared wire types

```ts
// apps/api/src/http/schemas.ts:46-69
export const PlacementSchema = z
  .discriminatedUnion("kind", [
    z.object({ kind: z.literal("first") }).strict(),
    z.object({ kind: z.literal("last") }).strict(),
    z
      .object({
        kind: z.literal("before"),
        anchorId: z
          .string()
          .min(1)
          .describe("Sibling to place the entity before"),
      })
      .strict(),
    z
      .object({
        kind: z.literal("after"),
        anchorId: z
          .string()
          .min(1)
          .describe("Sibling to place the entity after"),
      })
      .strict(),
  ])
  .describe("Position within an ordered collection");
```

JSON: `{"kind":"first"}`, `{"kind":"last"}`, `{"kind":"before","anchorId":"…"}`, `{"kind":"after","anchorId":"…"}`. Extra keys are rejected (`.strict()`, OpenAPI `additionalProperties: false`, `apps/api/openapi.json:7433ff`).

**PublicTask**: the zod schema is at `apps/api/src/http/schemas.ts:383-416` and the TS type at `apps/api/src/services/tasks.ts:39-56`. `toPublicTask` is at `apps/api/src/services/tasks.ts:139-161`. Every key is required except `content` (OpenAPI `required` lists 15 keys).

| Field | Type | Source / rule |
|---|---|---|
| `type` | `"task"` | literal |
| `id` | string | `task.id` |
| `title` | string | `task.title` (the plain-text mirror of the Yjs title) |
| `content` | string, **optional** | omitted when `task.content === undefined` (`apps/api/src/services/tasks.ts:147`) |
| `state` | `"todo" \| "done"` | |
| `projectSectionId` | string | the task's home section |
| `nature` | `"red" \| "green" \| "unknown"` | `task.nature ?? "unknown"`, never null |
| `createdBy` | string \| null | `task.createdBy ?? null` |
| `createdByAgent` | string \| null | `task.createdByAgent ?? null` |
| `createdAt` | int ≥ 0 | Unix ms |
| `lastToggledAt` | int ≥ 0 | Unix ms of the last state change (sort key of done tasks) |
| `scheduledDate` | `YYYY-MM-DD` \| null | the date of the task's DailyEntry's DailyList, or null |
| `scheduledTime` | `HH:mm` \| null | `entry.time ?? null` (**cut in IWillDo**) |
| `durationMinutes` | int 1..max \| null | **cut in IWillDo** |
| `coverAttachmentId` | string \| null | **cut in IWillDo** |
| `assignee` | string \| null | `task.assignee ?? null`. **Absent ("unset") and `null` ("anyone") both serialize as `null`**, so the wire cannot tell them apart. |

The task's stash membership is **not** in PublicTask.

## 3. `GET /api/v1/spaces`

`operationId: "listSpaces"` (`apps/api/src/http/v1/spaces.ts:25-62`).

- **Auth:** bearer. The v1 hook does nothing here because there is no `:spaceId`.
- **Request:** no params, no query, no body.
- **Response 200:** `ListSpacesResponseSchema` (`apps/api/src/http/schemas.ts:258-274`):

```json
{ "spaces": [ { "id": "…", "name": "…", "role": "owner|admin|editor|viewer",
                "createdAt": "2026-01-01T00:00:00.000Z", "updatedAt": "…" } ] }
```

- `id`, `name`, `createdAt` and `updatedAt` come from the caller's **user DB** `spaces` table. `createdAt`/`updatedAt` are ISO-8601 strings, `z.string().datetime()` (`apps/api/src/http/schemas.ts:266-267`).
- `role` is `space.role ?? "owner"`. It is absent on spaces created before sharing (`apps/api/src/services/spaces.ts:31-34`, `apps/slices/src/user/tables.ts:27-28`).
- **Order:** the `byIds` index of the user DB `spaces` table (`apps/slices/src/user/spaces.ts:37-44`), so ascending `id`. Ids are uuidv7 (`apps/slices/src/user/spaces.ts:50`), so in practice this is creation order.
- **Errors:** 401 `{"code":"UNAUTHORIZED","message":"A valid bearer token is required"}`; 500 `{"code":"INTERNAL_SERVER_ERROR","message":"Failed to list spaces"}` (`apps/api/src/http/v1/spaces.ts:44-59`).
- Tests: `apps/api/src/e2e/spaces.test.ts:31-32,51-57`.

## 4. `POST /api/v1/spaces/{spaceId}/tasks/{taskId}/move`

`operationId: "moveTask"` (`apps/api/src/http/v1/tasks.ts:464-501`). Moves a task to a section, at a position among that section's items. This is the only REST way to set a position inside a section.

- **Path params:** `TaskParamsSchema`, `spaceId` and `taskId` both `z.string().min(1)` (`apps/api/src/http/schemas.ts:373-376`).
- **Body** (`.strict()`, required):

```ts
// apps/api/src/http/schemas.ts:705-710
export const MoveTaskBodySchema = z
  .object({
    projectSectionId: z.string().min(1),
    placement: PlacementSchema,
  })
  .strict();
```

`placement` is **required** here; there is no default.

- **Semantics** (`moveTask`, `apps/api/src/services/tasks.ts:306-344`):
  1. A missing task gives 404 `Task not found`.
  2. `current.state === "done"` gives **409 `{"code":"CONFLICT","message":"Completed tasks cannot be moved"}`** (`apps/api/src/services/tasks.ts:325-327`).
  3. `requireSection(db, projectSectionId)`: a missing section gives 404 `Project section not found` (`apps/api/src/services/sectionQueries.ts:12-19`).
  4. The sibling list is `itemsInSection(db, projectSectionId, taskId)`: the destination section's **todo tasks, templates and notes**, merged and sorted by `orderToken` (JS string `<`/`>`, stable sort, **no id tie-break**). The moved task itself is excluded (`apps/api/src/services/sectionQueries.ts:21-32`, `apps/slices/src/space/projectSectionItems.ts:73-111`). An anchor may therefore be a template or a note.
  5. The new `orderToken` comes from `resolveOrderToken({entities, placement})` (`apps/api/src/services/placement.ts:47-66`):
     - `first`: between null and the first sibling.
     - `last`: between the last sibling and null.
     - `before X`: between X's predecessor and X.
     - `after X`: between X and its successor.
     - Keys come from `generateJitteredKeyBetween` (package `fractional-indexing-jittered`), so they are random-jittered and not deterministic.
     - An anchor that isn't among the siblings, including the moved task itself, gives **409 `{"code":"CONFLICT","message":"Placement anchor must be an entity in the destination collection"}`** (`apps/api/src/services/placement.ts:15-28`).
  6. It writes `updateTask({id, task: {projectSectionId, orderToken}})` (`apps/slices/src/space/tasks.ts:272-290`).
- **What a move does not touch:** the DailyEntry (day and its order), the StashEntry and the `assignee`. Moving to another project does **not** apply that project's `defaultAssignee`.
- **Response 200:** `{"task": PublicTask}`. It is re-read after the write (`getTask`), so it is current.
- **Errors:**
  - 400 validation;
  - 401;
  - 403 viewer or no access;
  - 404 `Task not found` / `Project section not found` / `Space not found`;
  - 409 the two messages above;
  - 500 `{"code":"INTERNAL_SERVER_ERROR","message":"Failed to move task"}` (`apps/api/src/http/v1/tasks.ts:497-499`).
- Tests: `apps/api/src/e2e/tasks.test.ts:108-130`.

## 5. `POST /api/v1/spaces/{spaceId}/tasks/{taskId}/schedule`

`operationId: "scheduleTask"`. Its description: `"Schedules or reschedules a task on a date. Existing schedules are replaced."` (`apps/api/src/http/v1/tasks.ts:397-462`).

- **Path params:** `TaskParamsSchema` (as above).
- **Body** (`.strict()`, required):

```ts
// apps/api/src/http/schemas.ts:594-604
export const ScheduleTaskBodySchema = z
  .object({
    date: z.iso.date().describe("Schedule date in YYYY-MM-DD format"),
    time: TaskTimeSchema.nullable()
      .optional()
      .describe(
        "Time on the date; omit to keep the current time, null to clear",
      ),
    placement: PlacementSchema.optional(),
  })
  .strict();
```

- `date` is a strict calendar date. The OpenAPI pattern includes leap-year rules (`apps/api/openapi.json`, path `/api/v1/spaces/{spaceId}/tasks/{taskId}/schedule`). There is no range bound beyond `YYYY`.
- `time`: `TaskTimeSchema = z.string().regex(taskTimePattern, "Expected a 24-hour time in HH:mm format")` with `taskTimePattern = /^([01]\d|2[0-3]):[0-5]\d$/` (`apps/api/src/http/schemas.ts:18-23`, `apps/slices/src/space/utils.ts:60`). `"9:00"` gives 400 (`apps/api/src/e2e/tasks.test.ts:291-300`).
- `placement` defaults to `{kind: "last"}` (`apps/api/src/services/scheduling.ts:125`).

**Semantics** (`scheduleTask`, `apps/api/src/services/scheduling.ts:119-183`):

1. A missing task gives 404 `Task not found`. **There is no `done` check**: a completed task can be scheduled over REST, unlike move.
2. `previousDate` is the current schedule date, if any. It is used only for analytics.
3. **Position:**
   - `first`/`last` become `prepend`/`append` (`apps/api/src/services/placement.ts:37-38`).
   - `before`/`after`: `anchorId` is a **task id**, not an entry id, looked up with `dailyEntryByTaskId`.
   - If the target day's list doesn't exist, the anchor has no entry, or the anchor's entry is on another day, the fallback `resolveCreatePosition({entities: [], placement})` throws **409 `"Placement anchor must be an entity in the destination collection"`**.
   - Otherwise the position is `[prevEntry, anchorEntry]` or `[anchorEntry, nextEntry]`, from `dailyEntrySiblings` (`apps/slices/src/space/dailyEntries.ts:367-396`).
4. It dispatches the slices `scheduleTask` action (`apps/slices/src/space/dailyEntries.ts:743-764`):
   - **`createDailyListIfNotPresent({date})`** (`apps/slices/src/space/dailyLists.ts:306-318`).
   - **`addToDailyList`** computes the key (`apps/slices/src/space/dailyEntries.ts:690-741`):
     - `append`: `generateJitteredKeyBetween(lastToken, null)`, where `lastToken` is the day's last entry, which may be the task itself;
     - `prepend`: `(null, firstToken)`;
     - otherwise between the two siblings' tokens.
   - It then calls **`upsertDailyEntry`** (`apps/slices/src/space/dailyEntries.ts:580-605`):
     - **An existing entry for the task is moved**: same entry id, new `dailyListId` + `orderToken`, time kept. This is what enforces "a task has at most one day". `daily_entries.byTaskId` is a `uniqhash` index (`apps/slices/src/space/tables.ts:221`).
     - Otherwise **`createDailyEntry`** inserts a uuidv7 entry with `createdAt: Date.now()` and runs `assignProjectDefaultOwner` (`apps/slices/src/space/dailyEntries.ts:528-553`).
   - **Default assignee** (`assignProjectDefaultOwner`, `apps/slices/src/space/dailyEntries.ts:509-526`):
     - It applies **only when a new DailyEntry is created**, i.e. the first schedule or a schedule after an unschedule;
     - only when `task.assignee === undefined` (an explicit `null`, "anyone", is kept);
     - only when the section's project has a truthy `defaultAssignee`.
     - It writes `assignee = project.defaultAssignee`, the project's value and never the caller's. Rescheduling an already-scheduled task never re-applies it.
     - Test: `apps/api/src/e2e/tasks.test.ts:307-348`.
   - If `time !== undefined`, `setDailyEntryTime` sets or clears the entry's time. When `time` is omitted the time is kept, even across a date change (`apps/api/src/e2e/tasks.test.ts:224-231`).
5. **The stash is untouched.** Scheduling never deletes the task's StashEntry, because the REST path calls `scheduleTask` directly and not a drop handler. (Contrast the drag-drop path `dailyEntryHandleDrop`, which deletes the stash entry when the dragged item *is* a stash entry: `apps/slices/src/space/dailyEntries.ts:472-480`.)

**Response 200**, `ScheduleTaskResponseSchema` (`apps/api/src/http/schemas.ts:606-609`):

```json
{ "task": PublicTask, "date": "YYYY-MM-DD" }
```

- `date` echoes the requested date. `previousDate` is stripped before sending (`apps/api/src/http/v1/tasks.ts:425`).
- **Quirk:** `task` is `toPublicTask(<task read before the write>, {date, time: entry?.time ?? null})` (`apps/api/src/services/scheduling.ts:135-139,178-182`). `scheduledDate`/`scheduledTime` are current, but **every other field is pre-write**. In particular a just-applied default `assignee` is *not* in the response; it shows up on the next read (the test re-reads with `getTask`, `apps/api/src/e2e/tasks.test.ts:344-348`).

**Errors:**

- 400 validation (bad date, bad time, extra key);
- 401;
- 403;
- 404 `Task not found` / `Space not found`;
- 409 anchor;
- 500 `{"code":"INTERNAL_SERVER_ERROR","message":"Failed to schedule task"}` (`apps/api/src/http/v1/tasks.ts:453-460`).

**Related route, not in the subset:** `DELETE /spaces/{s}/tasks/{id}/schedule` (`apps/api/src/http/v1/tasks.ts:346-395`) returns 204 and calls `removeFromDailyList` (`apps/slices/src/space/dailyEntries.ts:644-650`). The REST helper never unschedules; the skill uses MCP `schedule_tasks {date: null}`.

## 6. `GET /api/v1/spaces/{spaceId}/daily-lists/{date}/items`

`operationId: "listDailyListItems"`. Its description: `"Returns scheduled todo tasks in daily-list order by default, or completed tasks ordered by most recently completed."` (`apps/api/src/http/v1/dailyLists.ts:80-133`).

- **Path params:** `spaceId` `min(1)`, `date` `z.iso.date()` (`apps/api/src/http/schemas.ts:611-614`).
- **Query:** `state` `"todo" | "done"`, default `"todo"` (`apps/api/src/http/schemas.ts:616-618`). It is **not `.strict()`**: unknown query keys are ignored.
- **Response 200:** `{"items": PublicTask[]}` (`apps/api/src/http/schemas.ts:620-622`). Only tasks; there is no discriminated union here.
- **Semantics** (`listDailyListItems`, `apps/api/src/services/dailyLists.ts:14-49`):
  - No DailyList for the date gives `{"items": []}` (200, not 404). An existing empty list also gives `[]`.
  - `todo`: the day's entries in `byDailyListIdTokenOrdered` order (index `["dailyListId","orderToken"]`, `apps/slices/src/space/tables.ts:222`), mapped to tasks, keeping only `state === "todo"` (`apps/slices/src/space/dailyEntries.ts:192-216`).
  - `done`: the day's done tasks sorted by `lastToggledAt` descending (`apps/slices/src/space/dailyEntries.ts:207-209`).
  - Each item gets `scheduledDate = date` and `scheduledTime = entry.time ?? null`.
  - There is no pagination; the whole day is returned.
  - The stash plays no part: a task that is both scheduled and stashed appears here.
- **Errors:** this route has its own catch instead of `sendError` (`apps/api/src/http/v1/dailyLists.ts:114-131`):
  - 403 `"You do not have access to this space"` (`DatabaseAccessDeniedError`, which includes the viewer-write subclass, but a GET is never a write);
  - 404 `<resource> not found`;
  - 500 `{"code":"INTERNAL_SERVER_ERROR","message":"Failed to list daily-list items"}`.
  - A `BadRequestError` would fall to 500 here, but none can occur.
- Tests: `apps/api/src/e2e/dailyLists.test.ts:87-92`, `apps/api/src/e2e/tasks.test.ts:233-239`.

## 7. `GET /api/v1/spaces/{spaceId}/sections/{sectionId}/items`

`operationId: "listSectionItems"`, tag `Project sections`. It is defined in **`tasks.ts`**, not `sections.ts`. Its description: `"Returns todo tasks and templates in display order by default. When taskState is done, returns completed tasks only."` (`apps/api/src/http/v1/tasks.ts:142-180`).

- **Path params:** `SectionTasksParamsSchema`, `spaceId` and `sectionId` both `min(1)` (`apps/api/src/http/schemas.ts:368-371`).
- **Query:** `taskState` `"todo" | "done"`, default `"todo"` (`apps/api/src/http/schemas.ts:538-540`). Note the name: `taskState` here, `state` on the daily-list route.
- **Response 200:** `{"items": Item[]}`, where `Item = z.discriminatedUnion("type", [TaskSchema, TaskTemplateSchema, NoteSchema])` (`apps/api/src/http/schemas.ts:532-544`). The discriminator `type` is `"task" | "template" | "note"`.
  - **PublicTaskTemplate** (`apps/api/src/http/schemas.ts:418-436`, `apps/api/src/services/items.ts:13-29,57-77`): `type: "template"`, `id`, `title`, `content?`, `projectSectionId`, `nature` (`?? "unknown"`), `repeatRule` (string), `repeatRuleDtStart` (int ms), `time` (`HH:mm`|null, cut), `durationMinutes` (int|null, cut), `assignee` (string|null; same unset/null collapse), `createdBy` (string|null), `createdByAgent` (string|null), `createdAt` (int ms), `lastGeneratedAt` (int ms).
  - **PublicNote** (`apps/api/src/http/schemas.ts:495-504`, `apps/api/src/services/items.ts:31-55`): `type: "note"`, `id`, `title`, `content?`, `projectSectionId`, `createdBy`, `createdByAgent`, `createdAt`. **Notes are cut in IWillDo.**
- **Semantics** (`listSectionItems`, `apps/api/src/services/items.ts:79-127`):
  - A missing section gives 404 `Project section not found`.
  - `taskState=todo` (default): `projectSectionItems` returns the section's **todo tasks + templates + notes**, concatenated in that order, then stably sorted by `orderToken` with JS string comparison and no id tie-break (`apps/slices/src/space/projectSectionItems.ts:73-111`). Each task gets its schedule (`getTaskSchedules`, `apps/api/src/services/tasks.ts:107-137`).
  - `taskState=done`: **only done tasks**, ordered by `lastToggledAt` descending (index `byProjectSectionIdStatesToggledAt`, `.order("desc")`, `apps/slices/src/space/tasks.ts:191-210`). No templates or notes.
  - There is no pagination.
- **Errors:**
  - 400 validation;
  - 401;
  - 403;
  - 404 `Project section not found` / `Space not found`;
  - 500 `{"code":"INTERNAL_SERVER_ERROR","message":"Failed to list items"}` (`apps/api/src/http/v1/tasks.ts:176-178`).
- Tests: `apps/api/src/e2e/projectSections.test.ts:96-101`.

## 8. `GET /api/health`

- `server.get("/api/health", async () => ({ ok: true }))` (`apps/api/src/server.ts:167`). It returns 200 `{"ok":true}`.
- There is no auth and no DB check. It is subject to the global per-IP rate limit (`apps/api/src/rateLimit.test.ts:247-248`).
- Fastify's default `exposeHeadRoutes` also answers `HEAD`.
- Not in the OpenAPI spec (registered outside the v1 plugin, untagged).

## 9. Other v1 routes (not in the subset; listed so nothing else is assumed)

All are under `/api/v1/spaces/:spaceId` unless shown otherwise.

- `POST /spaces` create space (`apps/api/src/http/v1/spaces.ts:64`); `GET /spaces/:spaceId` (`:107`); `DELETE /spaces/:spaceId?action=delete|leave` (`:147`); `PATCH /spaces/:spaceId` rename (`:198`).
- Projects: `GET|POST /projects` (`apps/api/src/http/v1/projects.ts:32,79`); `GET|PATCH|DELETE /projects/:projectId` (`:125,161,209`); `POST /projects/:projectId/move` (`:255`).
- Folders: `GET|POST /project-folders` (`apps/api/src/http/v1/projectFolders.ts:33,67`); `GET|PATCH|DELETE /project-folders/:folderId` (`:101,134,169`).
- Sections: `GET|POST /projects/:projectId/sections` (`apps/api/src/http/v1/sections.ts:25,67`); `GET|PATCH|DELETE /sections/:sectionId` (`:110,150,193`); `POST /sections/:sectionId/move` (`:234`).
- Tasks:
  - `GET /tasks` paginated (`apps/api/src/http/v1/tasks.ts:53`);
  - `GET /scheduled-tasks?scope=overdue|upcoming` (`:93`);
  - `POST /sections/:sectionId/tasks` create (`:182`);
  - `GET|PATCH|DELETE /tasks/:taskId` (`:221,257,296`);
  - `DELETE /tasks/:taskId/schedule` (`:346`).
- Daily lists: `GET /daily-lists?from&to&state&cursor&limit`, range ≤ 30 days (`apps/api/src/http/v1/dailyLists.ts:21`, `apps/api/src/http/schemas.ts:624-645`).
- Stash: `GET|POST /stash/tasks` (`apps/api/src/http/v1/stash.ts:23,67`); `PUT|DELETE /stash/tasks/:taskId` (`:112,158`).
- Templates:
  - `POST /sections/:sectionId/task-templates` (`apps/api/src/http/v1/taskTemplates.ts:31`);
  - `GET|PATCH|DELETE /task-templates/:templateId` (`:86,127,181`);
  - `POST /task-templates/:templateId/move` (`:222`);
  - `POST /tasks/:taskId/convert-to-template` (`:266`);
  - `POST /task-templates/:templateId/convert-to-task` (`:309`).
- Checklists:
  - `GET|POST /tasks/:taskId/checklist-items` (`apps/api/src/http/v1/checklistItems.ts:33,74`);
  - `GET|POST /task-templates/:templateId/checklist-items` (`:118,159`);
  - `GET|PATCH|DELETE /checklist-items/:checklistItemId` (`:203,243,300`);
  - `POST /checklist-items/:checklistItemId/move` (`:340`).
- Search: `GET /search` (`apps/api/src/http/v1/search.ts:13`).
- Cut features:
  - notes (`apps/api/src/http/v1/notes.ts:24,60,98,134,173,214`);
  - comments (`apps/api/src/http/v1/comments.ts:34,63,95,125`);
  - mindmaps (`apps/api/src/http/v1/mindmaps.ts:47-286`);
  - attachments and item-attachments (`apps/api/src/http/v1/attachments.ts:99-440`).
- Outside v1: `/api/mcp` (`apps/api/src/server.ts:142`), `/api/sync/v4` (`:143-146`), `/api/trpc` (`:148-162`), `/api/docs` (`:107`) and `/api/openapi.json` (`:164`).

## Changes for IWillDo

- **`time` goes.** `ScheduleTaskBodySchema.time` is dropped, and with it the "omit keeps / null clears" rule. PublicTask drops `scheduledTime`, `durationMinutes` and `coverAttachmentId`; PublicTaskTemplate drops `time` and `durationMinutes`.
  - **Decision needed:** remove the keys, or keep them as constant `null` for helper compatibility. Removing them is safe for `ido-api`, which never sends `time` in the skill's examples.
  - A body containing `time` would then be rejected by `.strict()`; the fork accepts it.
- **Notes go.** The section-items union loses `NoteSchema`, leaving only `"task" | "template"`.
- **Roles.** `SpaceSchema.role` becomes `"owner" | "member"` (PLAN §3). This is a visible wire change. Old values `admin`/`editor`/`viewer` disappear, and so does the viewer-write 403 `"You have view-only access to this space"`.
- **Auth.** Agent tokens are stored as SHA-256 (PLAN §1), whereas the fork stores the plaintext token as the row id. PLAN restricts agent tokens to `/api/mcp` and the REST subset. Behaviourally the fork accepts *any* valid token (user API or agent) on every v1 route. OIDC JWTs are a new token kind on top.
- **Daily-list anchor semantics** stay: `anchorId` is a task id. For a section move it is any sibling item id, including a template.
- **Keep the quirks or fix them** (each needs a `docs/deviations.md` entry if changed):
  - the schedule response carries the pre-write task fields (stale `assignee`);
  - schedule accepts done tasks while move refuses them;
  - unset and `null` assignees both serialize as `null`;
  - an unauthenticated request with a bad body gets 400, not 401;
  - the daily-list items route returns 500 for a `BadRequestError` (unreachable today).
- **Side effects of every space-scoped call:** member-profile refresh, plus recurring generation for writers throttled to 60 s. IWillDo's server generates recurrences itself (PLAN §3), so only the observable effect matters: generated instances exist before a read.

## Differences from PLAN.md

- PLAN §4 says agent tokens "are accepted only by `/api/mcp` and the REST subset". The fork accepts agent tokens on **all** v1 routes and accepts plain user API tokens on v1 too. Only `/api/mcp` is agent-only (`apps/api/src/mcp/routes.ts:66`). IWillDo restricting them is a tightening; nothing in `ido-api` notices.
- PLAN §3/§4 says tokens carry over "hashed". The fork's tokens are plaintext row ids (`apps/api/src/slices/tables.ts:24-34`), so the importer must hash `tokens.id` (SHA-256) itself. Agent tokens are uuidv4 (`crypto.randomUUID()`); user tokens are uuidv7.
- PLAN §1 "Users map by OIDC subject (the fork keeps it in `googleSubject`)". Confirmed that the field exists (`apps/api/src/slices/tables.ts:8`). REST doesn't use it; noted only because REST auth resolves the user through `tokens.userId`.
- PLAN §5 "scheduling never unstashes" holds for REST schedule. REST `move` also leaves the day and the stash alone. Neither route applies a project default assignee on *move*.

## Open questions

1. **`time` on the schedule body in IWillDo:** reject it as an unknown key (strict, like the fork's schema shape), or accept and ignore it for backward compatibility with old helper invocations? The `ido-tasks` skill mentions "time omitted keeps it, null clears it" in its `ido-api` example comment.
2. **The stale-assignee schedule response:** should IWillDo reproduce it for T4 parity, or return the post-write task? T4's normaliser would need to know.
3. **Scheduling a done task:** REST allows it, MCP (per the skill) refuses moves of done tasks. Confirm what MCP `schedule_tasks` does with done tasks (the MCP fork's doc) before freezing the REST rule.
4. **Section-items ordering ties:** with equal `orderToken`s the fork keeps concatenation order (tasks, then templates, then notes) and the index order within each table, with no id tie-break. PLAN §3 says ties break by id. This is a minor intentional deviation; confirm.
5. **`GET /spaces` order:** ascending space id (uuidv7, so creation time). IWillDo spaces with uuidv7 ids keep this. Imported spaces keep their ids?
6. **Rate limiting:** the fork applies 300 req/min/IP globally, including health. Does IWillDo want any limiter on the tailnet-only server?
