# IWillDo's REST subset (what `ido-api` uses)

The five space routes the `ido-api` helper calls, with the fork's paths, bodies, statuses and errors (`docs/fork/rest.md` has the fork's side in full). Code: `crates/server/src/rest/`; mounted under `/api/v1` next to B2's management API. `GET /api/health` (`{"ok":true}`) is B2's. T4 diffs every route against the fork.

| Route | Answer |
|---|---|
| `GET /api/v1/spaces` | `{"spaces":[{id,name,role,createdAt,updatedAt}]}` |
| `POST /api/v1/spaces/{s}/tasks/{id}/move` | `{"task": PublicTask}` |
| `POST /api/v1/spaces/{s}/tasks/{id}/schedule` | `{"task": PublicTask, "date": "YYYY-MM-DD"}` |
| `GET /api/v1/spaces/{s}/daily-lists/{date}/items[?state=todo|done]` | `{"items": [PublicTask]}` |
| `GET /api/v1/spaces/{s}/sections/{id}/items[?taskState=todo|done]` | `{"items": [PublicTask | PublicTemplate]}` |

## Auth and pipeline

An agent token or the user's OIDC bearer (`authenticate(.., Accept::UserOrAgent)`). The fork's order is kept for the space routes:

1. The body parser (Fastify): `application/json` must parse (400 `FST_ERR_CTP_EMPTY_JSON_BODY` / `FST_ERR_CTP_INVALID_JSON_BODY`), `text/plain` is a string, no body is `null`, other types are 415 `FST_ERR_CTP_INVALID_MEDIA_TYPE`.
2. With a valid token, the space: `404 Space not found` for a path segment that isn't a space id, else the seam's answer for a space that isn't the caller's, `403 You do not have access to this space` (the fork answers 404 for a well-formed id it doesn't know, 403 for another user's space; the server doesn't tell the two apart, proposed `rest-5`).
3. Validation, params then body then query; the first failing part answers 400 `{"code":"BAD_REQUEST","message":"<part>/<path> <zod message>, …"}`, e.g. `body/date Invalid ISO date`, `params/date Invalid ISO date`, `querystring/state Invalid option: expected one of "todo"|"done"`, `body/ Unrecognized key: "extra"`.
4. Without a valid token: 401 `{"code":"UNAUTHORIZED","message":"A valid bearer token is required"}` (so a bad body without a token is a 400, as in the fork).

Errors are `{"code","message"}`: `NOT_FOUND` (`Task not found`, `Project section not found`, `Space not found`), `CONFLICT` (`Completed tasks cannot be moved`, `Placement anchor must be an entity in the destination collection`), `BAD_REQUEST`, `INTERNAL_SERVER_ERROR` with the route's fallback text.

## Routes

- **spaces**: the caller's spaces by id; `role` is `owner` or `member` (deviation `roles-1`); `createdAt`/`updatedAt` are the space id's uuidv7 time (spaces carry no timestamps; proposed `rest-1`).
- **move**: body (strict) `{"projectSectionId": "<id>", "placement": Placement}`. A missing task 404, a done task 409, a missing section 404, then the placement among the section's todo tasks and templates (an anchor elsewhere, or the task itself, 409). Day, stash and assignee are untouched.
- **schedule**: body (strict) `{"date": "YYYY-MM-DD", "time"?: "HH:mm" | null, "placement"?: Placement}`. `time` is validated as the fork does and then ignored (times are cut), so old helper calls work. Done tasks may be scheduled. `placement` defaults to the end of a new day, and without one a task already on that day stays where it is; `first`/`last` on the task's own day move it there, as an anchor (a task of that day) does (the fork's behaviour). The stash is untouched; the project's default assignee fills an unset assignee when the task first gets a day. **The answer is the task after the write** (the fork answers with the task as it was before, so a just-applied default assignee was missing; proposed `rest-2`). Dates outside 1900-01-01..2199-12-31 are 400 `body/date date <d> is outside 1900-01-01..2199-12-31` (proposed `mcp-2`).
- **daily-list items**: `state=todo` (default): the day's todo tasks in list order; `done`: its done tasks, most recently toggled first; `[]` for an empty or unknown day.
- **section items**: `taskState=todo` (default): todo tasks and templates in display order (`(key, id)`, deviation `order-1`); `done`: done tasks, most recently toggled first.

## Wire types

`PublicTask`, in the fork's key order: `type` (`"task"`), `id`, `title`, `content` (only when not empty), `state`, `projectSectionId`, `nature`, `createdBy`, `createdByAgent`, `createdAt` (ms), `lastToggledAt` (ms), `scheduledDate` (or null), `assignee` (a user id, or null for both unset and anyone, as the fork). Dropped: `scheduledTime`, `durationMinutes`, `coverAttachmentId` (cut).

`PublicTemplate`: `type` (`"template"`), `id`, `title`, `content` (only when not empty), `projectSectionId`, `nature`, `repeatRule`, `repeatRuleDtStart` (the start day's UTC midnight, ms), `assignee`, `createdBy`, `createdByAgent`, `createdAt`, `lastGeneratedAt` (the generation checkpoint day's UTC midnight; the fork has the exact time, proposed `rest-3`). Dropped: `time`, `durationMinutes`.

Empty `content` is omitted, where the fork can send `"content":""` (IWillDo's descriptions are plain strings with no absent state; proposed `rest-4`).
