# Spike S4: the old-Ido harness and the HyperDB reader

Status: done (M0, 2026-12-20). Owner paths: `nix/wbd.nix`, `tools/old-ido/`,
`crates/migrate/`, `fixtures/wbd/`. Brief: `docs/briefs/m0-s4-old-ido.md`.

**Outcome.** The pinned fork image runs locally under Docker from a nix app,
provisions four synthetic users, two agents and two spaces headlessly in about
3 s, answers a 64-step scripted session (42 MCP calls, 21 REST calls, 1
restart), and dumps its SQLite files consistently. A Rust reader
(`iwilldo-migrate`) decodes every row of the dump strictly, and the first
fixture set, `fixtures/wbd/m0-first`, is committed. Two fresh runs of the script give
identical normalised transcripts, so `nix run .#wbd-diff` (the M0 T4 stub)
replays it against the committed fixture.

R0's source survey (`docs/fork/`) and these runs agree wherever they overlap.
This report is the empirical side: what the running image does and stores.
The source-level detail with line references is in `docs/fork/mcp.md`
(transport, tools), `docs/fork/recurrence.md` §4.3 (the generation window),
`docs/fork/assignees-and-members.md` §6 (the member-profile reset) and
`docs/fork/data-model.md`.

## 1. Running the fork

`nix run .#old-ido -- up` (see `tools/old-ido/old_ido.py`):

- **Image**: `ghcr.io/idanreed/ido:0.17.0-3@sha256:cb547657f5759c6f52d34353251f58dfd99f650737bb00e2c8200d0f4ad032ac`,
  always by digest, pulled if missing. `ido-v0.17.0-3` is an annotated tag on
  `251ba447`. The image's `org.opencontainers.image.revision` label comes from
  the `oven/bun` base image, not from the fork.
- **Command**: the image's own (`bun --preload src/instrument.ts src/start.ts`,
  Fastify on port 3000). `docker run -d` with:
  - `--user $(id -u):$(id -g)` (bun runs fine as non-root with `HOME=/tmp`, and the data stays owned by you);
  - `-p 127.0.0.1:<free port>:3000`;
  - `-v <state>/data:/data`;
  - `--dns 127.0.0.1`, so nothing in the container can resolve an outside host;
  - label `iwilldo.old-ido.instance=<instance>`.
- **Instances**: one container and state directory per worktree by default
  (`iwilldo-old-ido-wt-<hash of the git toplevel>`, state in
  `~/.cache/iwilldo/old-ido/<instance>/`). Override with `--instance`/`--state-dir` or
  `IWILLDO_OLD_IDO_INSTANCE`/`IWILLDO_OLD_IDO_STATE`. `up` always starts
  from an empty data directory; `down` removes the container and keeps the
  data until the next `up`.
- **Health**: `GET /api/health` → `{"ok":true}` about 2 s after start.

### Environment

`apps/api/src/env.ts` parses everything; the harness sets only these:

| Variable | Value | Why |
|---|---|---|
| `WBD_STORAGE_PATH` | `/data` | The bind mount. Attachments go to `$WBD_STORAGE_PATH/attachments`. |
| `WBD_DB_PATH` | `/data/db` | SQLite files (default `$WBD_STORAGE_PATH/db`). |
| `WBD_DB_ENGINE` | `sqlite` | The default. `turso-cloud` and `tursod` are the alternatives. |
| `WBD_SYNC_NOTIFICATIONS_BACKEND` | `memory` | The default; `redis` needs `WBD_REDIS_URL`. |
| `WBD_RATE_LIMIT_ENABLED` | `false` | The default is 300 requests a minute per IP; scripts exceed it. |
| `WBD_TASK_GENERATION_INTERVAL_MS` | `86400000` | See §6: makes recurring generation happen only where a script restarts. |
| `TZ` | `UTC` | The harness computes "today" in UTC. |
| `HOME` | `/tmp` | Writable home for the non-root user. |

Everything else stays unset, which switches it off. That covers Google/OIDC
login (`WBD_GOOGLE_*`, `WBD_OIDC_*`), email (`WBD_EMAIL_*`, so password
sign-up needs no verification), captcha (`WBD_CF_CAPTCHA_ENABLED`), S3
backups (`WBD_BACKUP_S3_*`), S3 attachments (`WBD_ATTACHMENTS_STORAGE`
defaults to `local`), Sentry (`WBD_SENTRY_DSN`), PostHog (`WBD_POSTHOG_KEY`),
Unsplash (`WBD_UNSPLASH_ACCESS_KEY`), calendars (`WBD_CALENDAR_ENCRYPTION_KEY`),
Turso and Redis. The log shows `[Backup] S3 backup system disabled` and
`rate limiting=disabled`.

## 2. Provisioning without a browser

No OIDC is needed: the fork still has password accounts. Provisioning goes
entirely through the fork's own API. The cast is in `tools/old-ido/cast.json`.

**tRPC** (`/api/trpc/<procedure>`) uses tRPC v11 with no transformer and no
batching. A mutation is `POST` with the raw input as the JSON body. The answer
is `{"result":{"data":…}}`, or `{"error":…}` on failure. Steps, in order:

1. `register {email, password≥8}` returns `{userId, token}`. The token is a session token (uuidv7).
2. `createAgent {name}` with `Authorization: Bearer <session>` returns `{id, name, createdAt, token}`. This agent token is the only kind `/api/mcp` accepts.
3. A space: REST `POST /api/v1/spaces {name}` returns `201 {space:{id, name, role, …}}`. Registering creates no space; MCP calls answer `This account has no spaces` until one exists.
4. Members: `sharing.invite {spaceId, email, role}` as the owner returns the invite with its `token`. Then `sharing.acceptInvite {token}` as the invitee. Roles: `admin`, `editor` and `viewer`.
5. A pending invite is `sharing.invite` alone. A retired agent is `createAgent`, then `deleteAgent {agentId}`.
6. `updateProfile {name, color|null}` sets `users.displayName` and `color` and copies them into each space's `member_profiles`.
7. Each member makes one `GET /api/v1/spaces/{id}/projects`. The v1 pre-validation hook records member profiles; the harness makes this call anyway.

The cast:
- **owner** (agent "Claude"), owner of space *Home*;
- **partner** (agent "Codex"), editor in *Home* and owner of space *Studio*;
- **helper**, admin in *Home*;
- **guest**, viewer in *Home*;
- a pending invite for `pending@example.test`;
- a retired agent, "Retired bot".

The state file `state.json` (mode 0600) holds the tokens for the run; it is
never committed.

## 3. Where the data lives

`$WBD_DB_PATH` holds one SQLite file per database (`apps/api/src/db/db.ts`).
The fork opens each file with `journal_mode=WAL` and `synchronous=NORMAL`.

| File | Holds |
|---|---|
| `main-main.sqlite` | Accounts, tokens, agents, the database registry, memberships, invites, public links, backups and email state. |
| `user-<userId>.sqlite` | The user's list of spaces, created on the first space list. |
| `space-<spaceId>.sqlite` | Everything in a space. It is created with the space, together with the inbox and a default background. |
| `$WBD_STORAGE_PATH/attachments/<spaceId>/<attachmentId>` | Attachment bytes. |

**Dump** (`old-ido dump DIR`):
1. `docker stop -t 30`, a graceful shutdown that closes every database.
2. Each `*.sqlite` is copied with SQLite's backup API, then switched to `journal_mode=DELETE`, `page_size=1024` and `VACUUM`, so no `-wal` files remain.
3. `attachments/` is copied.
4. `dump.json` records the identities (no secrets) and every table's row count.
5. The container restarts, unless `--leave-stopped`.

`DIR` mirrors the storage directory (`db/`, `attachments/`), which is what
`import-wbd` will read.

## 4. HyperDB layout

HyperDB (`@will-be-done/hyperdb` 0.15) creates every table as
`CREATE TABLE <t> (id TEXT PRIMARY KEY, data TEXT NOT NULL, idx_<index>_sort_key_v2 BLOB, …)`.
The row is the JSON in `data`, whose `id` equals the key. The BLOB columns are
index sort keys derived from `data`, and the reader ignores them.
`_hyperdb_schema_metadata(table_name, signature, verified_schema_version)`
holds each table's index signature. It is the only table without `data`.

**Conventions:**
- **Timestamps**: ISO-8601 strings in the main and user databases; epoch milliseconds in space databases.
- **IDs**: uuidv7 for new rows. Deterministic uuidv5 for:
  - each space's inbox project and section;
  - daily lists, per space and date (the same date has different ids in different spaces);
  - recurring instances, per template and occurrence.
- **Agent tokens** are random uuidv4.
- **Composite keys**: `space_members` rows are `<spaceId>:<userId>`, `changes` rows `<table>:<entityId>`, `search_tokens` rows `<docId>:<token>`, and `daily_task_counts` are keyed by date.
- **Rich text**: `title` and `content` are Markdown. `titleDoc` and `contentDoc` are base64 Yjs states, and the Markdown is re-derived from them on every write (`docs/rich-text.md` in the fork), so the importer can read the Markdown and drop the docs.

### main-main.sqlite (15 tables)

| Table | Rows in m0-first | Kept? |
|---|---|---|
| `users` | 4 | typed: `User` |
| `tokens` | 6 | typed: `Token` |
| `agents` | 3 | typed: `Agent` |
| `dbs` | 2 | typed: `DbRegistration` |
| `space_members` | 5 | typed: `SpaceMember` |
| `space_invites` | 1 | typed: `SpaceInvite` |
| `space_public_links` | 0 | raw (cut: public links) |
| `account_email_challenges`, `account_email_outbox` | 0 | raw (cut: email) |
| `google_auth_flows` | 0 | raw (login flow state) |
| `calendar_sources` | 0 | raw (cut: calendars) |
| `backup_file`, `backup_state`, `backup_tier_state` | 0 | raw (S3 backups) |
| `daily_background` | 0 | raw (cut: photo of the day) |

```json
{"id":"01a29493-9364-…","email":"partner@example.test","password":"$argon2id$v=19$m=655…","normalizedEmail":"partner@example.test","createdAt":"2026-12-20T17:50:29.220Z","updatedAt":"2026-12-20T17:50:29.636Z","displayName":"Pat","color":"orange"}
{"id":"65f6338d-f28c-…","userId":"01a29493-9322-…","createdAt":"…","lastUsedAt":"…","lastUsedIp":"172.17.0.1","lastUsedUserAgent":"Python-urllib/3.14","agentId":"01a29493-932b-…"}
{"id":"01a29493-93db-…","userId":"01a29493-9322-…","name":"Retired bot","createdAt":"…","deletedAt":"2026-12-20T17:50:29.342Z"}
{"id":"01a29493-93fc-…","type":"space","userId":"01a29493-9322-…"}
{"id":"<spaceId>:<userId>","spaceId":"…","userId":"…","role":"editor","createdAt":1797789029457}
{"id":"01a29493-94cd-…","spaceId":"…","email":"pending@example.test","role":"editor","tokenHash":"f3988b0a…","token":"9AsY5fk1…","invitedBy":"…","createdAt":1797789029581,"expiresAt":1798393829581}
```

(These are, in order, `users`, `tokens`, `agents`, `dbs`, `space_members` and `space_invites`.)

`users.googleSubject` holds the OIDC subject (the fork's generic OIDC reuses
the Google fields). It is absent for password users.

### user-&lt;id&gt;.sqlite (11 tables)

| Table | Kept? |
|---|---|
| `spaces` | typed: `UserSpace` |
| `changes`, `syncState`, `server_change_feed_v4`, `server_sync_state_v4`, `server_client_sync_state_v4`, `sync_upload_{sessions,items,chunks}_v4`, `sync_download_{sessions,chunks}_v4` | raw (sync bookkeeping) |

```json
{"id":"01a29493-93fc-…","type":"space","name":"Home","createdAt":"2026-12-20T17:50:29.372Z","updatedAt":"…"}
```

`role` is **absent on a space the user created** (absent means owner, per
`spaceRoleOf`). A joined space carries the member's role. The main database's
`space_members` table is the authority.

### space-&lt;id&gt;.sqlite (41 tables)

| Table | Rows (Home) | Kept? |
|---|---|---|
| `projects` | 4 | typed: `Project` |
| `project_folders` | 1 | typed: `ProjectFolder` |
| `project_sections` | 7 | typed: `ProjectSection` |
| `tasks` | 14 | typed: `Task` |
| `task_templates` | 3 | typed: `TaskTemplate` |
| `checklist_items` | 6 | typed: `ChecklistItem` |
| `daily_lists` | 7 | typed: `DailyList` |
| `daily_entries` | 10 | typed: `DailyEntry` |
| `stash_entries` | 2 | typed: `StashEntry` |
| `trashed_tasks` | 2 | typed: `TrashedTask` (`snapshot` is a JSON string → `TaskSnapshot`/`NoteSnapshot`) |
| `member_profiles` | 4 | typed: `MemberProfile` |
| `agent_profiles` | 2 | typed: `AgentProfile` |
| `notes`, `comments`, `attachments`, `item_attachments`, `mindmaps`, `mindmap_nodes` | 1, 3, 1, 2, 1, 2 | raw (cut → legacy archive) |
| `external_calendars`, `external_events` | 0 | raw (cut: calendars) |
| `changes`, `server_change_feed_v4` | 90, 90 | raw (sync log: per-entity, per-field HLC map) |
| `search_tokens`, `search_docs`, `search_stats` | 42, 17, 1 | raw (derived index) |
| `project_section_task_stats`, `scheduled_todo_tasks`, `daily_task_counts` | 5, 9, 5 | raw (derived) |
| `space_migrations` | 9 | raw (applied storage migrations) |
| `syncState`, `server_sync_state_v4`, `server_client_sync_state_v4`, `sync_*_v4` (5) | 1, 1, 0, 0 | raw (sync bookkeeping) |
| `project_categories`, `task_projections`, `stash_projections`, `attachment_sweep_marks` | 0 | raw (legacy or derived) |

Examples, one row per kept table:

```json
{"type":"project","id":"01a29493-9584-…","title":"Home chores","icon":"🏠","color":"blue","isInbox":false,"parentId":null,"defaultAssignee":"<partner>","orderToken":"Zx4ea","createdAt":1797789029764,"createdBy":"<owner>","createdByAgent":"<Claude>"}
{"type":"project","id":"50d8ceaa-9e17-5c90-…","title":"Inbox","icon":"","isInbox":true,"orderToken":"a06kq","createdAt":1797788561946,"createdBy":"<owner>"}
{"type":"projectFolder","id":"…","title":"Work stuff","parentId":null,"orderToken":"ZzBpS","createdAt":1797789029713}
{"type":"projectSection","id":"…","orderToken":"a099s","title":"Backlog","projectId":"…","createdAt":1797789029722,"createdBy":"<owner>","createdByAgent":"<Claude>"}
{"type":"task","id":"…","title":"Read book","content":"Chapter 3 next","contentDoc":"AAEAFKfimNsd…","state":"todo","projectSectionId":"<inbox section>","orderToken":"a25JU","lastToggledAt":1797789029811,"nature":"green","createdAt":1797789029811,"templateId":null,"templateDate":null,"createdBy":"<owner>","createdByAgent":"<Claude>"}
{"type":"task","id":"a0c28524-cf74-5f2d-…","title":"Weekly review","content":"","state":"todo","projectSectionId":"…","orderToken":"a22sX","lastToggledAt":1797724800000,"nature":"unknown","createdAt":1797724800000,"templateId":"<template>","templateDate":1797724800000,"durationMinutes":45,"assignee":"<partner>","createdBy":"<owner>"}
{"type":"template","id":"…","title":"Weekly review","content":"Look back at the week","orderToken":"a16CW","repeatRule":"FREQ=WEEKLY;INTERVAL=1","repeatRuleDtStart":1797724800000,"createdAt":1797789029948,"lastGeneratedAt":1797789029949,"projectSectionId":"…","time":"17:00","durationMinutes":45,"assignee":"<owner>","createdBy":"<owner>"}
{"type":"checklistItem","id":"…","parentId":"<task>","parentType":"task","orderToken":"a2ALs","state":"done","content":"2% milk","createdAt":1797789029804,"checkedAt":1797789029927,"createdBy":"<owner>","createdByAgent":"<Claude>"}
{"type":"dailyList","id":"dc58f42c-af0c-568e-…","date":"2026-12-20"}
{"type":"dailyEntry","id":"…","taskId":"…","orderToken":"a0BNA","dailyListId":"…","createdAt":1797789029825,"time":"18:00"}
{"type":"stashEntry","id":"…","taskId":"…","orderToken":"a10wv","createdAt":1797789029824}
{"type":"trashedTask","id":"<task id>","trashedAt":1797789032045,"snapshot":"{\"task\":{…},\"checklistItems\":[],\"dailyEntry\":{…}|null,\"stashEntry\":null,\"mindmapNodes\":[]}"}
{"type":"memberProfile","id":"<user id>","email":"guest@example.test","name":"Gus","color":"purple"}
{"type":"agentProfile","id":"<agent id>","userId":"<owner>","name":"Claude"}
```

These are, in order: two `projects` rows (the second is the inbox), `project_folders`, `project_sections`, two `tasks` rows (the second is a recurring instance), `task_templates`, `checklist_items`, `daily_lists`, `daily_entries`, `stash_entries`, `trashed_tasks`, `member_profiles` and `agent_profiles`.

**Field semantics the importer needs:**
- **`assignee`** (task and template) has three states. Absent means never set: the project's `defaultAssignee` applies the first time the task is scheduled. `null` means anyone explicitly. A string is a user id. The reader models this as `Assignee::{Unset, Anyone, Member}`.
- **`defaultAssignee`**, **`parentId`** and **`color`** treat absent and `null` alike.
- **A recurring instance** has `templateId`, plus `templateDate = createdAt = lastToggledAt =` the occurrence (epoch ms of its abstract UTC day). Its id is uuidv5.
- **`changes.changes`** maps each field to an HLC string, `<ms, 16 digits zero-padded>-<counter, 8 digits>-<clientId>`. Server writes use clientId `server-local-<instance>-space-<spaceId>`.
- **A trashed task's snapshot** keeps its daily entry. A deleted project's tasks are trashed with their section id, which no longer exists, so restoring puts them in the inbox.
- **Every new space** gets one `item_attachments` row with `attachmentId: "preset:<photo>"`, `parentType: "background"` and `parentId: "timeline"`. It is the default background, not a user's file.

## 5. MCP transport (what M2 B3 must match)

Probed against the container (`apps/api/src/mcp/routes.ts`; the MCP SDK is `1.32.2`):

- **Endpoint**: `POST /api/mcp`, stateless Streamable HTTP with `enableJsonResponse`. Every POST builds a server and closes it afterwards.
- **Request headers**: `Authorization: Bearer <agent token>`, `Content-Type: application/json`, and `Accept: application/json, text/event-stream`. Both media types are required; with `application/json` alone the server answers `406` and `{"jsonrpc":"2.0","error":{"code":-32000,"message":"Not Acceptable: Client must accept both application/json and text/event-stream"},"id":null}`.
- **Responses** are always JSON (`Content-Type: application/json; charset=utf-8`), never SSE.
- **Sessions**: no `Mcp-Session-Id` is issued and none is needed. `tools/call` works without `initialize` first.
- **Notifications** (no `id`) get `202` with an empty body.
- **JSON-RPC batches** (arrays) are accepted and answered with an array.
- **`initialize`** echoes a supported `protocolVersion` (`2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`, `2024-10-07`). For anything else it answers `2025-11-25`. It returns:
  - `serverInfo {name:"ido", version:"1.0.0"}`;
  - `capabilities {tools:{listChanged:true}}`;
  - `instructions`, the fork's text, which still mentions times and comments.
- **An `mcp-protocol-version` header**, when sent, must be a supported version. Otherwise the answer is `400` with `{"error":{"code":-32000,"message":"Bad Request: Unsupported protocol version: …"}}`.
- **Auth failures** are `401` with `WWW-Authenticate: Bearer` and a JSON-RPC error `-32001`:
  - no token: `"A valid bearer token is required"`;
  - a session (non-agent) token: `"This token is not an AI assistant's. Create one under Settings → API tokens and MCP → AI assistants."`
- **Other methods**: `GET` returns `405` with `Allow: POST`. So does `DELETE` without a body; with a JSON content type and no body, Fastify answers `400` first.
- **Tool errors** are results, not JSON-RPC errors: `{"result":{"content":[{"type":"text","text":…}],"isError":true}}`. Examples:
  - input validation: `MCP error -32602: Input validation error: Invalid arguments for tool get_agenda: …`;
  - an unknown tool: `MCP error -32602: Tool nope not found`;
  - more than 100 entries: `… Too big: expected array to have <=100 items at ids`;
  - a batch rule: `Nothing was applied. Entry #2: task <id> not found`.
- **Tools** (`fixtures/wbd/m0-first/tools-list.json`): 19.
  - Reads: `list_projects`, `get_project`, `get_agenda`, `search`, `get_items`.
  - Task writes: `create_tasks`, `update_tasks`, `schedule_tasks`, `move_tasks`, `delete_tasks`.
  - Comment tools (cut): `add_comments`, `update_comments`, `delete_comments`.
  - Project and folder writes: `create_project`, `create_folder`, `update_projects`, `update_folders`, `delete_projects`, `delete_folders`.
  - Each tool has `title`, `description`, `inputSchema` (JSON Schema draft-07), `annotations` and `execution.taskSupport:"forbidden"`.

MCP cannot create templates, notes, mindmaps or attachments, set a project's
colour or default assignee, or tick a checklist item. The script does those
through REST v1 (the same bearer scheme; session tokens work there too).

## 6. Op scripts, transcripts and normalisation (the base of T4)

`tools/old-ido/scripts/*.json` is `{description, steps:[…]}`. Each step is one of the following:

| Step | Does |
|---|---|
| `{"mcp": tool, "args": {...}, "as": user, "capture": {...}, "expect": "ok"\|"error", "expect_text": [...]}` | An MCP tool call with that user's agent token. |
| `{"rest": "METHOD /api/...", "body"\|"raw": ..., "as": user, "capture": {...}, "expect_status": n}` | A REST v1 call with the user's session token. `raw` is an octet-stream body, used for attachments. |
| `{"trpc": procedure, "input": {...}, "as": user, "capture": {...}}` | A tRPC call. |
| `{"rpc": method, "params": {...}}` | A raw MCP JSON-RPC call. |
| `{"sleep": s}` | Wait `s` seconds. |
| `{"restart": true}` | Restart the container. |

Any step may carry `"why"`, a note.

**Placeholders.** `${space.home}`, `${user.partner}`, `${email.partner}`,
`${agent.owner}`, `${today}`, `${today+3}` and `${ms:today}` (epoch ms at UTC
midnight) are built in, plus the names earlier steps captured.

**Captures.** From MCP outlines, `"name": "Title"` takes the id in
`Title (<id>)`; `{"title", "nth", "after"}` disambiguates. From JSON,
captures are dotted paths with `list[key=value]` filters. `old-ido validate`
checks scripts statically in T1.

**Transcripts** (`mcp.json`) store each step's request, status and raw
response, plus `today` and the captured `vars`. `old-ido compare A B`
re-normalises both sides and diffs them:
- UUIDs become `<capture name>`, or `<id:N>` in order of first appearance;
- dates become `<today±N>`, with the weekday after them `<weekday>`;
- datetimes become `<datetime>`;
- epoch ms become `<ms:today±N>` at midnight, `<epoch-ms>` otherwise.

Two fresh runs of `m0-first` on different instances and at different times
compare identical: 64 of 64 steps.

**Recurring generation timing.** `generateDueRecurringTasks` runs on a
space's MCP or REST call at most once per `WBD_TASK_GENERATION_INTERVAL_MS`
per process (`apps/api/src/services/recurringTasks.ts`). With the 1 s
minimum, whether a given call generated would depend on how long earlier
steps took. The harness therefore sets one day. Periodic
generation then happens only on each space's first call after a start, so a
script places it with `{"restart": true}`. REST template creation and
task-to-template conversion generate due instances at once, independently
(`apps/api/src/http/v1/taskTemplates.ts`).

## 7. Surprises and gotchas

1. **Recurring instances are generated only up to now.** In
   `newTasksToGenForTaskTemplate`, `MAX_GENERATION_WINDOW_MS` (14 days) caps
   how far back missed occurrences are generated. Nothing is generated ahead:
   the agenda for tomorrow shows no recurring instance. PLAN §3 and §5 say
   "a 2-week generation window"; A-domain and B3 should read that as a
   lookback, or record the difference in `docs/deviations.md`.
2. **Every MCP call resets the caller's member profile.**
   `apps/api/src/mcp/routes.ts` passes only `{id, email}`, so
   `recordMemberProfileIfChanged` rewrites the caller's `member_profiles` row
   with the default name (the email's local part) and no colour. In the
   fixture, Pat's profile reads `name: "partner"` after Pat's agent ran.
   The importer should take names and colours from `users.displayName` and
   `users.color` in the main database. A test pins this.
3. **A template's assignee reaches only instances generated after it is
   set.** REST template creation generated today's "Weekly review" before
   the template got its assignee. The instance therefore took the project's
   default (partner), while the template now says owner. That is consistent,
   but easy to misread as a bug.
4. **Tokens are stored in plain text.** Session tokens (uuidv7) and agent
   tokens (uuidv4) are the `tokens.id` itself, and invite tokens sit in
   `space_invites.token` next to `tokenHash`. PLAN §3's "carry over, hashed"
   means the importer hashes them; the fork never did.
5. **Order tokens are jittered** (`generateJitteredKeyBetween`): random
   fractional keys. T4 must compare order, never tokens. "First" placements
   produce keys below `a0…` (`Zx4ea`).
6. **The creator's own space carries no `role`** in `user-*.sqlite` (§4).
7. **Every space has a default background** `item_attachments` row whose
   `attachmentId` starts with `preset:`. It is not a file.
8. **Templates aren't searched.** After "Call plumber" became a template,
   `search plumb` found nothing. Done tasks are still found.
9. **Empty daily lists persist.** Trashing the only task of `today-2` left
   its `daily_lists` row behind.
10. **Rate limiting** is on by default (300 requests a minute per IP) and
    returns 429 to a fast script, so the harness turns it off.
11. **Tool annotations are part of `tools/list`**: `readOnlyHint`,
    `destructiveHint`, `idempotentHint` and `openWorldHint:false`. So is
    `execution.taskSupport:"forbidden"`, added by SDK 1.32. B3's `rmcp`
    output must match them byte for byte, or `compare` must normalise them.

## 8. Evidence (2026-12-20)

- `nix run .#old-ido -- up && nix run .#old-ido -- mcp tools/old-ido/scripts/m0-first.json && nix run .#old-ido -- dump <tmp> && nix run .#old-ido -- down`
  ran green: 4 users and 2 spaces provisioned; 64 steps (42 MCP, 21 REST, 6
  expected errors); 7 SQLite files with 581 rows and 1 attachment dumped.
- `nix run .#wbd-diff`:
  - `tools/list identical (19 tools)`;
  - `64 steps identical after normalisation`;
  - `wbd-inspect: 7 files (4 user, 2 space), 440 rows read (97 typed, 343 raw), 1 attachment files`;
  - `::: wbd-diff: 1 steps passed`.
- `nix flake check -L`: every check passed.
  - `rust-tests`: 26 tests, all passing. 15 are `iwilldo-migrate` tests: 7 on the fixture and 8 strictness tests.
  - `old-ido-contract`: ruff clean; selftest 9/9; the script validates (64 steps); the fixture's transcript and tools list re-normalise.

## 9. Follow-ups

- **M1 A-migrate**: map `WbdDump` to IWillDo entities, plus the legacy archive (notes, comments, attachments with their files, mindmaps as OPML, times and durations as CSV). Goldens on `fixtures/wbd/`. Add more cases through new op scripts (for example: a template-only project, a trashed note, deep folder nesting, `googleSubject` users).
- **M2 B3**: the `wbd-diff` runner.
  - Drive the fork through `old-ido up` and `state.json`.
  - Generate op scripts in this format, or port the runner to Rust.
  - Replay one script against both servers and `old-ido compare` the transcripts.
  - Minimise failing cases into `fixtures/wbd-diff/`.
  - Use the ID names from captures to map IDs across the two servers.
