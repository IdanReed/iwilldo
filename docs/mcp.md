# IWillDo's MCP server (`/api/mcp`)

The contract Claude Code talks to: the fork's MCP server (`docs/fork/mcp.md`, which has every kept description, schema and output line verbatim) minus notes, comments, times and durations, plus `placement` on two tools. Code: `crates/server/src/mcp/`. T4 (`crates/wbd-diff`, `nix run .#wbd-diff`) diffs it against the pinned fork image.

Moving Claude Code over changes only the URL (`https://iwilldo.svc.idanreed.com/api/mcp`), the MCP server name and the token; prompts written for the `ido` server keep working (removed parameters are accepted and ignored).

## 1. Transport

Stateless Streamable HTTP with JSON responses, **hand-rolled** (`transport.rs`). PLAN §1 pins rmcp `=3.16.0` with a hand-rolled fallback "if rmcp's stateless mode can't match the current responses"; it can't: rmcp 3.16.0's streamable HTTP server answers 406 and 415 with plain-text bodies (the fork sends JSON-RPC error objects), parses a body as one message (the fork accepts JSON-RPC batches of up to 100), and follows the 2026 protocol revisions for sessions and version headers. rmcp is therefore not a dependency (ADR 0001's rmcp row: unused, fallback taken).

Every POST stands alone: no `initialize` needed, no `Mcp-Session-Id`. Checked in the fork's order (Fastify's body parser, then the route's bearer check, then the SDK transport):

| Condition | Status | Body |
|---|---|---|
| `Content-Type: application/json` with an empty body | 400 | `{"statusCode":400,"code":"FST_ERR_CTP_EMPTY_JSON_BODY","error":"Bad Request","message":"Body cannot be empty when content-type is set to 'application/json'"}` |
| … with invalid JSON | 400 | `{"statusCode":400,"code":"FST_ERR_CTP_INVALID_JSON_BODY",…,"message":"Body is not valid JSON but content-type is set to 'application/json'"}` |
| A content type other than `application/json` or `text/plain` (or none, with a body) | 415 | `{"statusCode":415,"code":"FST_ERR_CTP_INVALID_MEDIA_TYPE","error":"Unsupported Media Type","message":"Unsupported Media Type"}` |
| No valid bearer | 401, `WWW-Authenticate: Bearer` | `{"jsonrpc":"2.0","error":{"code":-32001,"message":"A valid bearer token is required"},"id":null}` |
| `Accept` lacks `application/json` or `text/event-stream` | 406 | JSON-RPC error -32000 `Not Acceptable: Client must accept both application/json and text/event-stream` |
| `text/plain` body | 415 | JSON-RPC error -32000 `Unsupported Media Type: Content-Type must be application/json` |
| A batch of more than 100 | 400 | -32600 `Invalid Request: Batch must not exceed 100 messages` |
| Not a JSON-RPC message (strict request/notification/response shapes) | 400 | -32700 `Parse error: Invalid JSON-RPC message` |
| Two `initialize` requests in a batch | 400 | -32600 `Invalid Request: Only one initialization request is allowed` |
| `MCP-Protocol-Version` not supported (not on `initialize`) | 400 | -32000 `Bad Request: Unsupported protocol version: <v> (supported versions: 2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05, 2024-10-07)` |
| Only notifications/responses (or `[]`) | 202 | empty, `text/plain; charset=utf-8` |
| One request | 200 | the response object |
| Several requests | 200 | an array, in request order; a repeated id answers once, with its first answer |
| `GET`, `DELETE` | 405, `Allow: POST` | -32000 `Method not allowed` |
| Other methods | 404 | `{"error":"Not found"}` |

JSON bodies are `application/json; charset=utf-8`; key order is the SDK's (`{"result":…,"jsonrpc":"2.0","id":…}`, errors `{"jsonrpc":"2.0","id":…,"error":{…}}`).

**Auth.** An agent token (minted in Settings or `iwilldo-server agent create`, stored as SHA-256) or the user's own OIDC bearer, through the server seam's `authenticate(.., Accept::UserOrAgent)`. The fork's second 401 ("This token is not an AI assistant's…") doesn't exist: a user bearer is accepted (its calls carry no agent).

**Methods.** `initialize`, `ping` (`{}`), `tools/list`, `tools/call`; anything else is -32601 `Method not found`. Params that don't match the SDK's request schema answer -32603 with zod's issue list as the message (`JSON.stringify(issues, null, 2)`), e.g. `tools/call` without params.

**`initialize`** echoes a supported `protocolVersion` (else `2025-11-25`), with `capabilities {"tools":{"listChanged":true}}`, `serverInfo {"name":"iwilldo","version":"<crate version>"}` and these instructions:

```text
IWillDo is a task manager.
- Folder: groups projects in the sidebar. Folders and projects nest in one tree.
- Project: contains ordered sections; one project is the inbox.
- Section: contains tasks and recurring templates.
- Daily list: the tasks scheduled for a date (YYYY-MM-DD).
- Stash: unscheduled tasks the user keeps at hand.
Read with list_projects, get_project, get_agenda, search and get_items; every line carries IDs you can pass to write tools.
Write tools take arrays: put every change of one request into a single call. A batch is all or nothing.
Dates are the user's local dates; resolve "today" and "next week" yourself before calling.
```

## 2. Tools

`tools/list` gives the 16 kept tools in the fork's order (`crates/server/src/mcp/tools.json`, the exact bytes): `list_projects`, `get_project`, `get_agenda`, `search`, `get_items`, `create_tasks`, `update_tasks`, `schedule_tasks`, `move_tasks`, `delete_tasks`, `create_project`, `create_folder`, `update_projects`, `update_folders`, `delete_projects`, `delete_folders`. Each entry is `{name,title,description,inputSchema,annotations,execution:{"taskSupport":"forbidden"}}` with the fork's titles and annotations; `inputSchema` is draft-07 as zod emits it.

Changes from the fork (`docs/fork/mcp.md` §9), everything else verbatim:

| Tool | Change |
|---|---|
| `add_comments`, `update_comments`, `delete_comments` | Removed (comments are cut). Calling one: `MCP error -32602: Tool add_comments not found`. |
| `get_project` | Description drops notes. No `- note:` rows; `· N items` counts todo tasks and templates. |
| `search` | Description: `Full-text search over task titles and descriptions. Matches word prefixes.` Tasks only. |
| `get_items` | Description: `Full details of tasks or recurring templates by ID: description and checklist items.` No notes or comments; the template line has no ` at HH:mm`. A note's or a trashed task's id prints `### Not found: <id>`. |
| `create_tasks` (and nested tasks of `create_project`/`create_folder`) | `time` and `durationMinutes` leave the schema: sent anyway, they are stripped like any unknown key (accepted and ignored). `time needs a date` can't happen. |
| `update_tasks` | `durationMinutes` leaves the schema (ignored); description drops `duration`. |
| `schedule_tasks` | `time` leaves the schema (ignored). New `placement` (below). Errors: `pass date or stash` (was `pass date, time or stash`), `placement needs a date`; the time errors are gone. Description: `… date: null unschedules; stash: false removes from the stash; placement puts the task at a position in the date's list. Scheduling does not remove a task from the stash.` |
| `move_tasks` | New `placement` (below). Description: `Move up to 100 todo tasks to other sections in one call: to the end of the section, or where placement says.` |
| `delete_projects` | Description and result say tasks only: `Deleted N projects; their tasks are in the trash.` |

**`placement`** is the REST `PlacementSchema`: `{"kind":"first"}`, `{"kind":"last"}`, `{"kind":"before"|"after","anchorId":"<id>"}` (strict objects, `anchorId` non-empty).

- `move_tasks` entries `{id, sectionId, placement?}`: where the task goes among the section's todo tasks and templates; anchors are those items. Omitted: the end (the fork's behaviour).
- `schedule_tasks` entries `{id, date?, stash?, placement?}`: where the task goes in `date`'s list (so it needs a string `date`); anchors are the tasks of that day. Omitted: a new date appends, the same date keeps the task's place (the fork's behaviour). `first`/`last` on the task's current day move it there, as an anchor does (what the fork's REST `placement` does).
- An anchor not in the destination list: `Nothing was applied. Entry #N: Placement anchor must be an entity in the destination collection`.

**Validation** (`zod.rs`, `args.rs`) re-does zod 4.4.3 for these schemas, so a bad call reads the same: type first, then checks in order; length and format issues let later checks run, `int`/enum/type issues don't; an array's length checks run only if no element issue aborted; issues print `<message> at <path>` joined by `\n`, inside `MCP error -32602: Input validation error: Invalid arguments for tool <name>: …` (an `isError` result, HTTP 200). More than 10 000 array elements plus object keys: `MCP error -32602: Invalid arguments for tool <name>: arguments contain more than the maximum of 10000 elements`. Titles and the search query are trimmed with JavaScript's whitespace set; defaults (`includeOverdue`, `includeStash`, `includeDone`, `limit`) apply before the tool runs.

**Dates** are `YYYY-MM-DD` as zod checks them; IWillDo's dates span 1900-01-01..2199-12-31, so a valid date outside that is an entry error `date <d> is outside 1900-01-01..2199-12-31` (proposed deviation `mcp-2`).

## 3. Behaviour

- **Space.** `spaceId` is optional: the caller's spaces (sorted by id) decide — `Space not found` for one that isn't theirs, `This account has no spaces`, or `Pass spaceId. This account has several spaces: <name> (<id>), …`. A seam failure reads `You do not have access to this space` (403), `Space not found` (404) or `Internal server error`.
- **Reads** go through `read_space` (which runs due recurring generation at most once a minute per space) and render the outlines in `render.rs`. Lists come from the domain queries (`project_sections`, `section_items`, `tree`, `stash_list`, `checklist`, `agenda`, `SearchIndex`); the agenda's day lists interleave done tasks by position when `includeDone`, and overdue tasks are every todo task scheduled before `from`, by date then id, as the fork.
- **Writes** go through `write_space` with domain operations; each entry of a batch sees the earlier ones (a working copy), writes are compacted to one per register (one HLC tick stamps the batch), and any failing entry writes nothing: `Nothing was applied. Entry #N: <message>`, or `Nothing was applied. project #2, section #1, task #3: <message>` inside nested creates. The MCP wording of every entry error is checked in `tools.rs` before the domain runs (the domain's messages serve REST too).
- **Read-back.** After a write: `<done>:\n<lines>` from a fresh read; if that read fails, `<done>[ (<ids>)]. The change is saved, but reading it back failed; do not repeat the call.` (`create_tasks`, `create_project`, `create_folder` list their ids).
- `create_project` with `sections` creates exactly those sections (the default Week/Month/Ideas are left out of the write rather than created and deleted). Projects and folders are created first under their parent; a folder's projects are appended in order.
- `update_projects`/`update_folders` move a node first among its new parent's children (`null`: the top level); the inbox can be renamed but not moved.
- `delete_projects` refuses the inbox and projects holding templates; their tasks go to the trash and nested nodes lift (deviation `del-1`). `delete_folders` lifts the children.
- Done tasks can be scheduled but not moved (`completed tasks cannot be moved`) or stashed (`completed tasks cannot be stashed`).
- Assignees are given by email, matched case-insensitively against the space's member profiles (`no member has email <email>`); `null` means anyone.

## 4. Output grammar

As `docs/fork/mcp.md` §6, without times, durations, notes, mindmap topics and comments:

```
- [ ] <title> (<id>) · <YYYY-MM-DD> · stash · red|green · for you|for <email>|for another member · checklist <done>/<total> · in <project>[ / <section>] · by <email> · via <agent>
```

- Titles go through the fork's `oneLine` (JavaScript `\s+` → one space, trimmed); project, folder and section titles print as stored.
- `by`/`via` name another member (by email) and another agent (by name); what the caller and its own agent made carries no marker. A user bearer has no agent, so every agent-made row shows `via`.
- `list_projects`: `Folders and projects (todo counts):`, the inbox, then the tree (two spaces per level), sections under their project. `get_project`: `# <title> (<id>)[ [inbox]]`, `## <section> (<id>) · N items`, at most 500 rows with `- …N more (get_project with sectionId <id> and offset <n>)`. `get_agenda`: `## Overdue (scheduled before <from>)`, `## <date> <Mon…Sun>[ · free]` per day, `## Stash`, with the fork's caps of 100 and more-lines. `search`: hits in rank order, `No matches.`, a more-line on a full page. `get_items`: `### Task` / `### Recurring template: …` blocks with `content:` and `checklist:`, `### Not found: <id>`, separated by a blank line.

## 5. T4

`nix run .#wbd-diff -- --cases N [--seed S] [--jobs J]` (`crates/wbd-diff`, `nix/wbd.nix`): each case gets fresh users, agents and spaces on the fork's container and on IWillDo (the real server in process, `iwilldo_server::start_with` over a fresh SQLite store, provisioned through `ServerStore`; `--memory` swaps in the in-memory double the unit tests use), runs one generated script on both, normalises (ids by capture name or first appearance, dates relative to today, datetimes, epoch ms, emails) and rewrites the fork's answers by the deviations' visible effects (times and durations, the delete wording, `pass date or stash`, REST roles, empty `content`, the schedule answer's `assignee`, templates' `lastGeneratedAt`). A difference is minimised and written to `fixtures/wbd-diff/`, which `cargo nextest` (T1) replays against IWillDo alone (the real server), with a regression corpus recorded from the fork.

**Migration round trip.** Each case's closing reads (the whole space: `list_projects`, every `get_project`, a 25-day `get_agenda` with done tasks, `get_items` of its tasks) are kept with the fork's answers; after the run the container's database is dumped, imported into a fresh store as `iwilldo-server import-wbd` does (`iwilldo_migrate::migrate` + `ServerStore::import_dataset`), and the reads are asked again with the fork's own agent tokens (imported hashed). The import keeps the fork's ids, so both sides normalise with the same names and must be equal.

The generator avoids what the fork itself decides by timing: two tasks created by one call never share a searchable word (the fork stamps each row with its own `Date.now()`, so their search tie breaks by timing), a task done before later inserts into its section is never reopened (the fork's jittered keys put it anywhere among them, `order-3`). Scheduling a task to its own day, with `first`, `last` or no placement, is generated (no deviation since F2).
