# Fork behaviour: the MCP server (`/api/mcp`)

Paths are relative to `~/local/projects/Ido` @ `251ba447`. Code in dependencies is cited by package and version (`@modelcontextprotocol/sdk@1.32.2`, `zod@4.4.3`; both resolved under the fork's `node_modules/.pnpm/`).

This is the contract M2 B3 implements and T4 diffs. It covers everything a client of `POST /api/mcp` can observe: transport, auth, space resolution, every tool's description, input schema, behaviour, errors and output text.

**How the schemas were obtained.** The JSON Schemas below are not hand-derived. The zod source of `apps/api/src/mcp/server.ts` was copied verbatim into a scratch script that registered the same 19 tools on the fork's own `McpServer` (SDK 1.32.2 and zod 4.4.3 imported read-only from the fork's `node_modules`), and the raw `tools/list` and `initialize` results the server sent were captured. They were then compared, key-order-insensitively, with the tool definitions the live `ido` server advertises to Claude Code (read from the harness's cached tool list; no call was made to the live server): **all 19 descriptions and input schemas are identical**, so the live build matches `251ba447` for this surface. Each schema block below is the exact `inputSchema` object in the server's key order; `JSON.stringify` of it gives the server's bytes.

## 1. Source map

| File | Role |
|---|---|
| `apps/api/src/mcp/routes.ts` | Fastify route `POST /mcp` (+ 405 for GET/DELETE), bearer auth, agent check, per-request `McpServer` + transport |
| `apps/api/src/mcp/server.ts` | `createMcpServer`: server name/version/instructions, the 19 tool registrations, result/error mapping, read-back |
| `apps/api/src/mcp/space.ts` | `openSpace`: space resolution, role check, member/agent profile upserts, recurring generation, caller traits |
| `apps/api/src/mcp/bulk.ts` | One HyperDB action per write tool (all-or-nothing), `BatchEntryError` |
| `apps/api/src/mcp/views.ts` | Text renderers: `renderProjects`, `renderProject`, `renderAgenda`, `renderSearch`, `renderItems`, `renderTasks` |
| `apps/api/src/mcp/views.test.ts` | Stash paging unit test |
| `apps/api/src/e2e/mcp.test.ts` | End-to-end tests through the SDK client against the real server |
| `docs/mcp.md`, `docs/proposals/2026-12-15-feat-mcp-server.md` | Design notes |

## 2. Transport

### 2.1 Endpoint and request pipeline

- `POST /api/mcp`: route `server.post("/mcp", …)` (`apps/api/src/mcp/routes.ts:50`) registered under prefix `/api` (`apps/api/src/server.ts:142`).
- `GET /api/mcp` and `DELETE /api/mcp` return **405**, header `Allow: POST`, body (`apps/api/src/mcp/routes.ts:106-119`):
  ```json
  {"jsonrpc":"2.0","error":{"code":-32000,"message":"Method not allowed"},"id":null}
  ```
  Other methods are unregistered and fall to the 404 handler (`apps/api/src/server.ts:191`).
- Per POST, in order:
  1. The global per-IP rate limit, 300 requests per minute (`apps/api/src/rateLimit.ts:57-60`, keyed `global:ip:<ip>` at `:178-182`), registered before every route (`apps/api/src/server.ts:73-77`).
  2. Fastify's JSON body parser, `bodyLimit: 100485760` bytes (`apps/api/src/server.ts:62`). A non-JSON or malformed body fails here with Fastify's own error JSON (not JSON-RPC), before auth.
  3. Bearer auth and the agent check (section 3); failures are **401** before any MCP processing.
  4. A fresh `McpServer` for the caller and a `WebStandardStreamableHTTPServerTransport({ sessionIdGenerator: undefined, enableJsonResponse: true })` (`apps/api/src/mcp/routes.ts:70-78`). The comment at `:38-39`: "Stateless Streamable HTTP: every POST builds a server for its user, so no session state lives in the process and any instance can answer."
  5. `transport.handleRequest(toWebRequest(request), { parsedBody: request.body })`. The Web `Request` is rebuilt from Fastify's headers and URL without a body; the already-parsed body is passed in (`apps/api/src/mcp/routes.ts:14-26,80-82`).
  6. The response status and every response header are copied onto the Fastify reply, the body is sent as text (`:98-100`), and the server is closed in `finally` (`:101-103`).
  7. A PostHog event `public_api_used` with `operation: "mcp:<tool>"` is captured for `tools/call` (`:85-96`); no effect on the response.
- No CORS plugin is registered (no `cors` in `apps/api/src/server.ts`), and the transport's DNS-rebinding protection is off (no `allowedHosts`/`allowedOrigins` passed).

### 2.2 Streamable HTTP behaviour (SDK, stateless + JSON response mode)

From `@modelcontextprotocol/sdk@1.32.2` `dist/esm/server/webStandardStreamableHttp.js` unless noted. All error bodies have the shape `{"jsonrpc":"2.0","error":{"code":<code>,"message":"<message>"},"id":null}` with `Content-Type: application/json` (`:120-136`).

| Condition | Status | JSON-RPC code | Message |
|---|---|---|---|
| `Accept` lacks `application/json` or `text/event-stream` (substring check) | 406 | -32000 | `Not Acceptable: Client must accept both application/json and text/event-stream` (`:470-472`) |
| `Content-Type` not JSON | 415 | -32000 | `Unsupported Media Type: Content-Type must be application/json` (`:476-478`; Fastify usually rejects first) |
| Batch array longer than 100 (`MAX_BATCH_SIZE = 100`, `dist/esm/server/requestBody.js:4`) | 400 | -32600 | `Invalid Request: Batch must not exceed 100 messages` (`:504-507`) |
| Body is not a JSON-RPC message | 400 | -32700 | `Parse error: Invalid JSON-RPC message` (`:510-521`) |
| More than one `initialize` in a batch | 400 | -32600 | `Invalid Request: Only one initialization request is allowed` (`:538-541`) |
| Non-initialize request with an `MCP-Protocol-Version` header not in the supported list | 400 | -32000 | `Bad Request: Unsupported protocol version: <v> (supported versions: 2025-11-25, 2025-06-18, 2025-03-26, 2024-11-05, 2024-10-07)` (`:774-781`; list at `dist/esm/types.js:2-4`) |
| Only notifications/responses (e.g. `notifications/initialized`) | 202 | — | empty body (`:573-579`) |
| One request | 200 | — | the JSON-RPC response object (`:931-943`) |
| Batch with requests | 200 | — | a JSON array of responses (`:940-945`) |

- **No sessions.** With `sessionIdGenerator: undefined`, `validateSession` returns early (`:737-742`): no `Mcp-Session-Id` is issued or checked, and `initialize` is not required before other methods. The e2e test posts a bare `tools/list` and gets 200 (`apps/api/src/e2e/mcp.test.ts:65-90`).
- A missing `MCP-Protocol-Version` header is accepted (defaults to `2025-03-26`, `dist/esm/types.js:3`).
- Response key order, as the SDK builds messages: `{"result":{…},"jsonrpc":"2.0","id":<id>}` (captured; see 2.3).
- An unknown JSON-RPC method returns error `{"code":-32601,"message":"Method not found"}` (`dist/esm/shared/protocol.js:311-315`).

### 2.3 `initialize`

Server identity and options (`apps/api/src/mcp/server.ts:129-133`):

```ts
const server = new McpServer(
  { name: "ido", version: "1.0.0" },
  { instructions, maxToolInputElements: 10_000 },
);
```

The server answers with the client's `protocolVersion` if it is supported, otherwise `2025-11-25` (`@modelcontextprotocol/sdk@1.32.2` `dist/esm/server/index.js:259-270`). Captured raw response to an `initialize` with `protocolVersion: "2025-11-25"`:

```json
{
  "result": {
    "protocolVersion": "2025-11-25",
    "capabilities": {"tools": {"listChanged": true}},
    "serverInfo": {"name": "ido", "version": "1.0.0"},
    "instructions": "<the instructions text below>"
  },
  "jsonrpc": "2.0",
  "id": 0
}
```

Capabilities are only `tools` (no resources, prompts or logging). The `instructions` text, verbatim (`apps/api/src/mcp/server.ts:44-53`; identical to what the live server sends):

```text
Ido is a task manager.
- Folder: groups projects in the sidebar. Folders and projects nest in one tree.
- Project: contains ordered sections; one project is the inbox.
- Section: contains tasks, notes and recurring templates.
- Daily list: the tasks scheduled for a date (YYYY-MM-DD), optionally at a time (HH:mm, no time zone).
- Stash: unscheduled tasks the user keeps at hand.
- Comment: a dated remark on a task, note or template, with one level of replies. get_items shows them.
Read with list_projects, get_project, get_agenda, search and get_items; every line carries IDs you can pass to write tools.
Write tools take arrays: put every change of one request into a single call. A batch is all or nothing.
Dates are the user's local dates; resolve "today" and "next week" yourself before calling.
```

(No trailing newline. Lines are joined with `\n`.)

### 2.4 `tools/list`

The 19 tools, in registration order (asserted at `apps/api/src/e2e/mcp.test.ts:110-130`): `list_projects`, `get_project`, `get_agenda`, `search`, `get_items`, `create_tasks`, `update_tasks`, `schedule_tasks`, `move_tasks`, `delete_tasks`, `add_comments`, `update_comments`, `delete_comments`, `create_project`, `create_folder`, `update_projects`, `update_folders`, `delete_projects`, `delete_folders`.

Each entry is emitted as `{"name","title","description","inputSchema","annotations","execution":{"taskSupport":"forbidden"}}` in that key order (`@modelcontextprotocol/sdk@1.32.2` `dist/esm/server/mcp.js:117-148`; `execution` from `registerTool`, `:753-759`). `inputSchema` is zod 4's `toJSONSchema(z.object(shape), { target: "draft-7", io: "input" })` (`dist/esm/server/zod-json-schema-compat.js`, `toJsonSchemaCompat`), so:

- every schema starts with `"$schema": "http://json-schema.org/draft-07/schema#"`;
- no `additionalProperties` anywhere (input mode);
- fields with `.default()` are not `required` and carry `"default"`;
- `z.number().int()` without bounds gets `"minimum"`/`"maximum"` of ±9007199254740991;
- `.describe()` placement decides where `description` lands (inside or outside `anyOf`).

Annotation objects (`apps/api/src/mcp/server.ts:77-83`):

```ts
const readOnly = { readOnlyHint: true, openWorldHint: false };
const writeCall = { write: true };
const write = {
  readOnlyHint: false,
  destructiveHint: false,
  openWorldHint: false,
};
```

## 3. Authentication

- `Authorization` must start with exactly `Bearer ` (case-sensitive, one space); the rest, untrimmed, is the token. Anything else, or an empty token, is unauthenticated (`apps/api/src/services/authentication.ts:39-46`).
- **Tokens are stored in plaintext**: the bearer string is the `id` of a row in the main DB's `tokens` table, looked up by `getTokenById` (`apps/api/src/slices/authSlice.ts:72-81`). Agent tokens are `crypto.randomUUID()` (UUIDv4) strings (`apps/api/src/slices/agentsSlice.ts:71-77`, comment: "Not uuidv7: in the same millisecond it would share the public agent ID's timestamp and counter, leaving only 32 random bits.").
- `validateToken` (`apps/api/src/slices/authSlice.ts:172-209`) returns `{ user, agentId }` and rewrites the token's `lastUsedAt`/`lastUsedIp`/`lastUsedUserAgent` unless the last write is under `TOKEN_USAGE_WRITE_INTERVAL_MS = 5 * 60 * 1000` (`:170`) old with the same IP and user agent.
- Main-DB tables (`apps/api/src/slices/tables.ts:24-45`):
  ```ts
  export const tokensTable = defineTable("tokens", {
    id: v.string(),
    userId: v.string(),
    createdAt: v.string(),
    lastUsedAt: v.optional(v.string()),
    lastUsedIp: v.optional(v.string()),
    lastUsedUserAgent: v.optional(v.string()),
    // Set on an AI assistant's token; its MCP writes record the agent.
    agentId: v.optional(v.string()),
  }).index("byUserId", ["userId"]);

  export const agentsTable = defineTable("agents", {
    id: v.string(),
    userId: v.string(),
    name: v.string(),
    createdAt: v.string(),
    deletedAt: v.optional(v.string()),
  }).index("byUserId", ["userId"]);
  ```
- Agents are created in the app (Settings → API tokens and MCP → AI assistants) through the tRPC mutation `createAgent`, input `{ name: z.string().trim().min(1).max(100) }` (`apps/api/src/appRouter.ts:357-372`). `createAgent` inserts the agent (`id: uuidv7()`, ISO `createdAt`) and one token with `agentId`, and returns `{ id, name, createdAt, token }`; the token is shown once (`apps/api/src/slices/agentsSlice.ts:65-83`).
- Deleting an agent deletes its tokens and sets `deletedAt`, keeping the row so its items stay named (`apps/api/src/slices/agentsSlice.ts:85-106`).

The route (`apps/api/src/mcp/routes.ts:44-68`):

| Case | Status | Body |
|---|---|---|
| No/malformed header, unknown token, token's user gone, validation threw | 401, header `WWW-Authenticate: Bearer` | `{"jsonrpc":"2.0","error":{"code":-32001,"message":"A valid bearer token is required"},"id":null}` |
| Valid token without `agentId` (a plain API token), or its agent missing or `deletedAt` set | 401, header `WWW-Authenticate: Bearer` | `{"jsonrpc":"2.0","error":{"code":-32001,"message":"This token is not an AI assistant's. Create one under Settings → API tokens and MCP → AI assistants."},"id":null}` |

A deleted agent's tokens are gone, so in practice it hits the first row (`apps/api/src/e2e/mcp.test.ts:92-101`). v1 REST accepts both plain and agent tokens but never records the agent (`docs/mcp.md:116-123`).

The caller passed to the tool layer is `{ user: { id, email }, agent: { id, name } }` (`apps/api/src/mcp/routes.ts:70-73`, type `McpCaller` at `apps/api/src/mcp/space.ts:20-23`). Note that the user's display name and colour are **not** passed (see 4.2).

## 4. Opening the space on every call (`openSpace`)

Every tool call runs `openSpace(caller, spaceId, write)` first (`apps/api/src/mcp/server.ts:135-145`, `apps/api/src/mcp/space.ts:49-88`). `write` is `true` for all 14 write tools (`writeCall`, `server.ts:78`).

### 4.1 Space resolution and access

`spaceId` is optional on every tool (`spaceIdField`, `apps/api/src/mcp/server.ts:55-60`). The candidate list is the user's own `spaces` table (user DB), sorted by the `byIds` index, i.e. by space ID (`apps/api/src/services/spaces.ts:36-47`, `apps/slices/src/user/spaces.ts:37-44`).

| Situation | Result text (`isError: true`) | Source |
|---|---|---|
| `spaceId` given, not in the user's list | `Space not found` | `apps/api/src/mcp/space.ts:61`; `ResourceNotFoundError` message is `` `${resource} not found` `` (`apps/api/src/services/errors.ts:1-6`) |
| no `spaceId`, zero spaces | `This account has no spaces` | `apps/api/src/mcp/space.ts:62-64` |
| no `spaceId`, several spaces | `` `Pass spaceId. This account has several spaces: ${spaces.map((s) => `${s.name} (${s.id})`).join(", ")}` `` | `apps/api/src/mcp/space.ts:65-67` |
| role lookup: space deleted or unregistered and unknown | `Space not found` | `apps/api/src/services/databaseAccess.ts:49,61` |
| role lookup: registered to another user and no membership | `You do not have access to this space` | `apps/api/src/services/databaseAccess.ts:50-51,73`, mapped at `apps/api/src/mcp/server.ts:116-121` |
| write tool and role `viewer` | `You have view-only access to this space` | `apps/api/src/mcp/space.ts:73`, `apps/api/src/services/databaseAccess.ts:24-30` |

The role comes from the main DB (`getSpaceRole`, `apps/api/src/services/databaseAccess.ts:33-75`), "The main DB's role is the authority; the listed role is only a copy." (`space.ts:71`). `canWrite = (role) => role !== "viewer"` (`apps/slices/src/user/tables.ts:29`). Read tools are open to every role.

### 4.2 Side effects of every call (committed even if the tool then fails)

In order (`apps/api/src/mcp/space.ts:75-87`):

1. **Member profile upsert** `recordMemberProfileIfChanged(db, caller.user)` (`apps/api/src/sharing/memberProfiles.ts:14-38`): writes `member_profiles` row `{ id: userId, email, name, color? }` when it differs. `name` is `user.name ?? defaultMemberName(email)` where `defaultMemberName = (email) => email.split("@")[0] || email` (`apps/slices/src/space/memberProfiles.ts:13-14`). **Bug in the fork:** MCP passes only `{ id, email }`, so every MCP call rewrites the profile's name to the email's local part and drops the colour whenever the user has set a display name or colour; the next sync session or v1 call (which pass the full user, `apps/api/src/http/v1.ts:97`, `apps/api/src/sync/routes.ts:93`) writes them back.
2. **Agent profile upsert** `recordAgentProfileIfChanged` (`apps/api/src/mcp/space.ts:28-45`, action `recordAgentProfile` at `apps/slices/src/space/memberProfiles.ts:87-97`): writes `agent_profiles` row `{ type: "agentProfile", id: agentId, userId, name }` when the name or user changed.
3. **Recurring generation** for members who can write: `generateDueRecurringTasks(db)` (`apps/api/src/services/recurringTasks.ts:9-23`) dispatches `generateTasksFromTemplates({ toDate: Date.now() })` at most once per `WBD_TASK_GENERATION_INTERVAL_MS` (default `60000`, minimum 1000, `apps/api/src/env.ts:63`) per process and space DB; errors are logged and swallowed (`space.ts:78-86`). Runs for read tools too, so "what's today" includes generated tasks.
4. The DB handle gets the trait `currentUserTrait(userId, agentId)` (`space.ts:87`, `apps/slices/src/traits/currentUser.ts:12-17`). Every row the tool **creates** gets `createdBy: userId` and `createdByAgent: agentId` through `createdByField()` (`apps/slices/src/traits/currentUser.ts:38-45`). Updates and deletes are not attributed.

The space DB itself ensures the inbox (`createInboxIfNotExists`) and the derived tables (section stats, scheduled todo tasks, daily counts, search index) when the server opens it (`apps/api/src/db/db.ts:388-393`).

## 5. Results, errors and batches

### 5.1 Result envelopes

- **Success:** `{ content: [{ type: "text", text }] }`, no `isError`, no `structuredContent` (`apps/api/src/mcp/server.ts:85-87`).
- **Tool failure** (`toolError`, `apps/api/src/mcp/server.ts:105-127`), key order `isError` first:

  | Thrown | Text |
  |---|---|
  | `BadRequestError`, `ResourceNotFoundError`, `ConflictError` (incl. `BatchEntryError`) | `error.message` |
  | `SpaceReadOnlyError` | `You have view-only access to this space` |
  | other `DatabaseAccessDeniedError` | `You do not have access to this space` |
  | anything else (e.g. a plain `Error` from a slices action) | `Internal server error` (logged as `MCP tool failed`) |

- **SDK-level failures** are also tool results with `isError: true`, HTTP 200, shaped `{"content":[{"type":"text","text":…}],"isError":true}` (`@modelcontextprotocol/sdk@1.32.2` `dist/esm/server/mcp.js:183-191,202-212`). Their text is an `McpError` message, `` `MCP error ${code}: ${message}` `` (`dist/esm/types.js:2029-2035`):
  - unknown tool: `MCP error -32602: Tool <name> not found` (`mcp.js:151-153`);
  - input validation: `MCP error -32602: Input validation error: Invalid arguments for tool <name>: <issues>`, where each zod issue renders as `<message> at <dot.path[i]>` and several issues are joined with `\n` (`mcp.js:216-236`, `dist/esm/server/zod-compat.js:141-153`);
  - more than 10 000 array elements plus object keys in the arguments (`maxToolInputElements: 10_000`, `apps/api/src/mcp/server.ts:132`; counter at `mcp.js:11-37`): `MCP error -32602: Invalid arguments for tool <name>: arguments contain more than the maximum of 10000 elements`.

  Captured validation texts (zod 4.4.3 English messages):

  | Arguments | Text after `…Invalid arguments for tool <name>: ` |
  |---|---|
  | `create_tasks {"tasks":[]}` | `Too small: expected array to have >=1 items at tasks` |
  | `create_tasks {"tasks":[{"title":"  "}]}` | `Too small: expected string to have >=1 characters at tasks[0].title` (trimmed first) |
  | `create_tasks … "date":"2026-02-30"` | `Invalid ISO date at tasks[0].date` |
  | `create_tasks … "time":"9:30"` | `Expected a 24-hour time in HH:mm format at tasks[0].time` |
  | `create_tasks … "durationMinutes":0` | `Too small: expected number to be >=1 at tasks[0].durationMinutes` |
  | `create_tasks … "nature":"blue"` | `Invalid option: expected one of "red"\|"green"\|"unknown" at tasks[0].nature` |
  | `update_tasks … "assignee":"not-an-email"` | `Invalid email address at updates[0].assignee` |
  | `get_agenda {"from":"2026-12-01"}` | `Invalid input: expected string, received undefined at to` |
  | `search {"query":"x","limit":51}` | `Too big: expected number to be <=50 at limit` |
  | `get_project {"projectId":"p","offset":-1}` | `Too small: expected number to be >=0 at offset` |

- **Unknown keys are silently stripped** (zod objects strip by default): `create_tasks {"tasks":[{"title":"x","extra":1}]}` reaches the handler as `{"tasks":[{"title":"x"}]}` (captured). **Defaults and transforms apply before the handler**: `get_agenda` gets `includeOverdue: true, includeStash: true, includeDone: false`; `search` gets `limit: 20`; `.trim()` fields (titles, `search.query`, comment text) arrive trimmed (`{"query":"  milk  "}` → `"milk"`).

### 5.2 All or nothing

Each write tool dispatches **one** HyperDB action for the whole batch (`apps/api/src/mcp/bulk.ts:54-55`; `asyncDispatch(db, createTasks({ tasks }))` etc. in `server.ts`), so a throw anywhere rolls back every earlier entry and produces one sync change set (`docs/mcp.md:36-47`). Only the `openSpace` side effects (4.2) are outside that transaction. Entries are processed in array order, each seeing the effects of the previous ones.

Entry errors use `BatchEntryError` (`apps/api/src/mcp/bulk.ts:56-66`):

```ts
// An entry is its index in the batch, or a path such as "project #2, section
// #1, task #3" inside a nested create.
type Entry = number | string;

export class BatchEntryError extends BadRequestError {
  constructor(entry: Entry, message: string) {
    super(
      `Nothing was applied. ${typeof entry === "number" ? `Entry #${entry + 1}` : entry}: ${message}`,
    );
  }
}
```

So the text is `Nothing was applied. Entry #<1-based index>: <message>` for array tools, and `Nothing was applied. <path>: <message>` inside nested creates (paths in section 7). Limits per write tool: `maxBatch = 100` entries (`apps/api/src/mcp/server.ts:42`), enforced by the input schema (`.min(1).max(maxBatch)`), plus the 10 000-element cap.

### 5.3 Read-back after writes

Writes that echo results render them after the transaction committed (`apps/api/src/mcp/server.ts:89-103`):

```ts
// The write has committed by the time its result is read back. A failed read
// must not look like a failed write, or the assistant would repeat a create.
async function readBack(
  done: string,
  render: () => Promise<string>,
  ids: string[] = [],
) {
  try {
    return `${done}:\n${await render()}`;
  } catch (error) {
    console.error("MCP read-back failed", error);
    const created = ids.length ? ` (${ids.join(", ")})` : "";
    return `${done}${created}. The change is saved, but reading it back failed; do not repeat the call.`;
  }
}
```

Success: `<done>:\n<rendered lines>`. Failure (still a success result, not `isError`): `<done>[ (<id>, <id>…)]. The change is saved, but reading it back failed; do not repeat the call.` Only `create_tasks`, `create_project` and `create_folder` pass `ids`.

## 6. Output grammar (shared by all tools)

Every line that names an object ends its title with ` (<id>)`: "Every line carries the item's ID in parentheses; that is the contract write tools rely on." (`docs/mcp.md:59-60`). IDs are printed raw (UUIDs, or deterministic UUIDv5 for the inbox). Lines are joined with `\n`; outputs have no trailing newline. The separator between parts is ` · ` (space, U+00B7 MIDDLE DOT, space).

### 6.1 Helpers (`apps/api/src/mcp/views.ts`)

- `oneLine(text) = text.replace(/\s+/g, " ").trim()` (`:292-294`). Applied to task, template, note, checklist-item and mindmap-topic titles. **Not** applied to project, folder or section titles.
- Titles are printed as stored. App-edited titles are stored as Markdown, so they can show escapes such as `https\://www\.` and `&#x20;` (`docs/proposals/2026-12-15-feat-mcp-server.md:89-92`). Titles written by `create_tasks` are stored verbatim; `update_tasks` title/content changes go through `syncItemRichText` (Yjs → Markdown, `apps/slices/src/space/richTextItems.ts:40-62`) and may come back normalised.
- `weekday(date)` = `new Date(`${date}T00:00:00Z`).toLocaleDateString("en-US", { weekday: "short", timeZone: "UTC" })` → `Mon`…`Sun` (`:296-301`).
- `utcMinute(ms)` = ISO string's first 16 chars with `T` → space, plus ` UTC`, e.g. `2026-12-03 09:30 UTC` (`:703-705`).
- `moreLine(hidden, hint)` = `- …<hidden> more (<hint>)` when `hidden > 0`, else nothing (`:398-400`). `…` is U+2026.

### 6.2 Creator markers (`:222-290`)

Loaded once per render: the caller's `userId`/`agentId` from the trait, all `member_profiles` (`id → email`) and all `agent_profiles` (`id → name`) (`:224-256`).

```ts
function creatorParts(row: Creator, creators: Creators) {
  const parts: string[] = [];
  if (row.createdBy !== undefined && row.createdBy !== creators.callerId) {
    parts.push(`by ${creators.emails.get(row.createdBy) ?? "another member"}`);
  }
  if (
    row.createdByAgent !== undefined &&
    row.createdByAgent !== creators.callerAgentId
  ) {
    parts.push(
      `via ${creators.agents.get(row.createdByAgent) ?? "an AI assistant"}`,
    );
  }
  return parts;
}
```

- `by <email>` when another member created the row; `via <agent name>` when another agent did (even if it is the same user's other agent). What the calling user and agent made carries no marker (`docs/mcp.md:63-65`).
- Comments additionally get `via you` when the calling agent wrote them (`commentAuthorParts`, `:277-286`).
- `withCreator(line, row, creators)` = `[line, ...creatorParts(row)].join(" · ")` (`:288-290`).
- Folders have no creator fields (`apps/slices/src/space/tables.ts:159-166`); project and section lines in `list_projects`/`get_project` print no creators.

### 6.3 The task line (`taskLine`, `apps/api/src/mcp/views.ts:368-396`)

```ts
function taskLine(task: Task, context: TaskContext) {
  const parts = [
    `- [${task.state === "done" ? "x" : " "}] ${oneLine(task.title)} (${task.id})`,
  ];
  const schedule = context.schedules.get(task.id);
  if (schedule) {
    parts.push(
      schedule.time ? `${schedule.date} ${schedule.time}` : schedule.date,
    );
  }
  if (context.stashed.has(task.id)) parts.push("stash");
  if (task.nature && task.nature !== "unknown") parts.push(task.nature);
  if (task.durationMinutes) parts.push(`${task.durationMinutes}m`);
  if (task.assignee) {
    parts.push(
      `for ${
        task.assignee === context.creators.callerId
          ? "you"
          : (context.creators.emails.get(task.assignee) ?? "another member")
      }`,
    );
  }
  const checklist = context.checklist.get(task.id);
  if (checklist) parts.push(`checklist ${checklist.done}/${checklist.total}`);
  const location = context.locations.get(task.projectSectionId);
  if (location) parts.push(`in ${location}`);
  parts.push(...creatorParts(task, context.creators));
  return parts.join(" · ");
}
```

Grammar, parts in this fixed order, each present only when it applies:

```
- [ ] <title> (<id>) · <YYYY-MM-DD>[ <HH:mm>] · stash · red|green · <N>m · for you|for <email>|for another member · checklist <done>/<total> · in <location> · by <email> · via <agent>
```

- `[x]` for done, `[ ]` for todo.
- Schedule: the task's daily list date, plus ` HH:mm` when its DailyEntry has a time (`getTaskSchedules`, `apps/api/src/services/tasks.ts:107-137`).
- `stash`: the task has a StashEntry (independent of the schedule).
- Nature: `red` or `green`; `unknown` and absent print nothing.
- Duration: `<n>m` when `durationMinutes` is truthy.
- Assignee: nothing when absent or `null` ("anyone"); `for you` when it is the calling user; else the member's email, or `another member` without a profile.
- Checklist: only when the task has at least one checklist item; `done` counts items with `state: "done"`.
- Location (only in views that load it, see each tool): `<project title> / <section title>`, collapsed to `<project title>` when the two are equal (so the inbox prints `in Inbox`); `?` when the project is missing (`loadLocations`, `:351-366`).

### 6.4 Other line shapes

- Template in `get_project`: `- template: <oneLine(title)> (<id>) · repeats <repeatRule>` + creators (`:503-512`). `repeatRule` is printed raw.
- Note in `get_project`: `- note: <oneLine(title)> (<id>)` + creators (`:513-522`).
- Note in `search`: `- note: <oneLine(title)> (<id>)[ · in <location>]` + creators (`:675-682`).
- Mindmap topic in `search`: `- mindmap topic: <oneLine(title)> (<id>) · mindmap <mindmapId>` (no creators) (`:683`).
- Checklist block in `get_items`: `checklist:` then `- [x|  ] <oneLine(content)> (<id>)` per item in checklist order (`:692-701`).

## 7. The tools

Each tool lists: title, description (verbatim), annotations (emitted object), zod source (verbatim), the emitted JSON Schema, behaviour (with the slices actions it calls), errors, and output.

### 7.1 `list_projects`

- Title `List projects`. Annotations `{"readOnlyHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:147-157`.
- Description: `All projects with their sections and todo counts. Start here to find project and section IDs.`
- Input: `inputSchema: spaceIdField` where

  ```ts
  const spaceIdField = {
    spaceId: z
      .string()
      .optional()
      .describe("Space ID. Omit when the account has one space."),
  };
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {"spaceId":{"description":"Space ID. Omit when the account has one space.","type":"string"}}
}
```

- Behaviour: `renderProjects(db)` (`apps/api/src/mcp/views.ts:413-462`). Reads `allProjects` (by `orderToken`), `projectTree` (`apps/slices/src/space/projectTree.ts:155-160`), sections of all projects (`projectSectionsByProjectIds`, index `byProjectIdOrderToken`, `apps/slices/src/space/projectSections.ts:105-115`) and the derived `project_section_task_stats` rows (todo count per section).
- Output:

  ```
  Folders and projects (todo counts):
  - <inbox title> (<id>) [inbox] · <N> todo
    - section: <section title> (<id>) · <n>
  <tree, depth-first, 2 spaces of indent per level>
  ```

  - First the inbox project(s) (`isInbox`) at indent 0, then the sidebar tree, which excludes the inbox (`buildProjectTree`, `projectTree.ts:120-131`; `isTreeRow`, `:46`).
  - Project line: `` `${indent}- ${project.title} (${project.id})${project.isInbox ? " [inbox]" : ""} · ${todo} todo` `` where `todo` sums the project's section todo counts (`:429-439`).
  - Section lines follow their project at `indent + "  "`: `` `${indent}  - section: ${section.title} (${section.id}) · ${todo}` `` (bare number, no "todo") (`:440-444`).
  - Folder line: `` `${indent}- folder: ${folder.title} (${folder.id})` `` (`:450-453`).
  - Children of a folder **or of a project** follow at `indent + "  "` (`:454`); a nested project's lines come after its parent's section lines.
  - Siblings sort by `orderToken`, then `id` (`compareRows`, `projectTree.ts:35-44`). A parent that is missing or the inbox puts the node at the root; a parent cycle is broken at its smallest ID (`projectTreeParentsOf`, `:48-87`).
  - Todo counts include every todo task of the section, scheduled or not.
  - No empty-state line; a space always has the inbox.

### 7.2 `get_project`

- Title `Get project`. Annotations `{"readOnlyHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:159-183`.
- Description: `One project with every section and its todo tasks, notes and recurring templates, in display order. A long project is cut off; sectionId with offset continues one section where it says.`
- Input (`:165-170`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    projectId: z.string(),
    sectionId: z.string().optional(),
    offset: z.number().int().min(0).optional(),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "projectId": {"type":"string"},
    "sectionId": {"type":"string"},
    "offset": {"type":"integer","minimum":0,"maximum":9007199254740991}
  },
  "required": ["projectId"]
}
```

- Behaviour: `renderProject(db, projectId, sectionId === undefined ? undefined : { sectionId, offset: offset ?? 0 })` (`server.ts:173-182`, `views.ts:465-545`). `offset` without `sectionId` is ignored.
  - Sections of the project in `orderToken` order; with a page, only that section.
  - Rows per section: **todo** tasks, **all** templates and **all** notes of the section (`todoItemsOfSections`, `views.ts:79-100`), merged and sorted by `orderToken` with a plain string comparison and no ID tie-break (JS sort is stable, so ties keep the order tasks, templates, notes) (`:529-531`).
  - Task lines are `taskLine` **without** location (`withLocations: false`, `:488`).
  - A budget of `projectViewItemLimit = 500` rows (`:43`) is shared across sections in order; each section shows `rows.slice(start, start + max(budget, 0))` with `start = page?.offset ?? 0` (`:527-543`).
- Errors: `Project not found` (`:474`); with `sectionId` not a section of this project, `Section not found` (`:481-483`).
- Output:

  ```
  # <project title> (<project id>)[ [inbox]]
  ## <section title> (<section id>) · <rows.length> items
  <rows>
  - …<hidden> more (get_project with sectionId <section id> and offset <start + shown>)
  ```

  - Header `` `# ${project.title} (${project.id})${project.isInbox ? " [inbox]" : ""}` `` (`:524-526`).
  - Section header `` `## ${section.title} (${section.id}) · ${rows.length} items` `` (`:532`): the count is the section's total rows (not the shown ones), always plural `items` (`1 items`, `0 items`).
  - An empty section prints only its header. Once the budget is spent, later sections print the header and a more-line with `offset 0`.

### 7.3 `get_agenda`

- Title `Get agenda`. Annotations `{"readOnlyHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:185-214`.
- Description (template literal with `agendaMaxDays = 62`, `views.ts:45`): ``Tasks scheduled on each day of a date range (at most 62 days), plus overdue todo tasks scheduled before `from` and the stash. Use it for any question about days, weeks or planning.``
- Input (`:190-200`), with `const DateSchema = z.iso.date().describe("Date in YYYY-MM-DD format");` (`:61`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    from: DateSchema,
    to: DateSchema,
    includeOverdue: z.boolean().default(true),
    includeStash: z.boolean().default(true),
    includeDone: z
      .boolean()
      .default(false)
      .describe("Also show completed tasks on each day"),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "from": {
      "type": "string",
      "format": "date",
      "pattern": "^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))$",
      "description": "Date in YYYY-MM-DD format"
    },
    "to": {
      "type": "string",
      "format": "date",
      "pattern": "^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))$",
      "description": "Date in YYYY-MM-DD format"
    },
    "includeOverdue": {"default":true,"type":"boolean"},
    "includeStash": {"default":true,"type":"boolean"},
    "includeDone": {"default":false,"description":"Also show completed tasks on each day","type":"boolean"}
  },
  "required": ["from","to"]
}
```

- Validation (`:205-211`): `days = (Date.parse(to) - Date.parse(from)) / 86_400_000 + 1`; if `days < 1 || days > 62`, error `from..to must span 1 to 62 days` (so `to` before `from` fails).
- Behaviour (`renderAgenda`, `views.ts:547-652`):
  - **Overdue** (if `includeOverdue`): `listScheduledTasks` over the derived `scheduled_todo_tasks` table with `toExclusive` = local midnight of `from` (`parse(from, "yyyy-MM-dd", new Date())`), limit `agendaListLimit = 100` (`views.ts:44,584-595`). Rows are todo tasks with a DailyEntry, ordered by their list's date (as local-midnight ms) then task ID ascending (`apps/slices/src/space/taskStats.ts:69-71,426-505`). Done tasks never appear here, whatever `includeDone` says.
  - **Days**: every date from `from` to `to` inclusive (UTC iteration, `:625-639`). Tasks of a day are its DailyEntries in list order (index `byDailyListIdTokenOrdered`, i.e. `orderToken`), filtered to `state === "todo"` unless `includeDone` (`:577-582,632-636`).
  - **Stash** (if `includeStash`): the first 100 **todo** tasks of the stash in stash order (`stashTodoPage`, `:121-162`; entries sharing a token across a page edge are handled, `views.test.ts:43-70`).
  - All task lines are `taskLine` **with** location.
- Output, sections in this order:

  ```
  ## Overdue (scheduled before <from>)
  <task lines>
  - …more overdue tasks (call again with a later `from` or reschedule these to see the rest)
  - none
  ## <YYYY-MM-DD> <Weekday>[ · free]
  <task lines>
  …one header per date…
  ## Stash
  <task lines>
  - …more stash tasks after the first 100 (use search to find one)
  - none
  ```

  - Overdue: the more-line only when there is a next page; `- none` when no overdue tasks (`:612-621`).
  - Day header `` `## ${date} ${weekday(date)}${tasks.length ? "" : " · free"}` `` (`:637`): ` · free` when no task is **shown** (a day with only done tasks reads free unless `includeDone`).
  - Stash: more-line when `hasMore`; `- none` when empty (`:641-650`).
  - A task can appear twice (overdue and stash, or a day and stash).

### 7.4 `search`

- Title `Search`. Annotations `{"readOnlyHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:216-231`.
- Description: `Full-text search over task titles and descriptions, notes and mindmap topics. Matches word prefixes.`
- Input (`:222-226`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    query: z.string().trim().min(1),
    limit: z.number().int().min(1).max(50).default(20),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "query": {"type":"string","minLength":1},
    "limit": {"default":20,"type":"integer","minimum":1,"maximum":50}
  },
  "required": ["query"]
}
```

- Behaviour: `renderSearch(db, query, limit)` (`views.ts:654-690`) over `searchSpace({ query, limit })` (`apps/slices/src/space/search.ts:799-960`): items containing every query word as a word prefix (quoted phrases must also occur), ranked todo before done, then BM25F score descending, then `createdAt` descending, cut to `limit`. Tokenizer and ranking details: see `docs/fork/trash-search-undo.md`. Done tasks are included (`[x]`).
- Output: one line per hit in rank order. Task hits use `taskLine` with location; note and mindmap-topic lines per 6.4.
  - No hits: exactly `No matches.` (`:671`).
  - When `hits.length === limit` (a full page), a last line `- …there may be more matches (raise limit, at most 50, or narrow the query)` (`:686-689`).

### 7.5 `get_items`

- Title `Get items`. Annotations `{"readOnlyHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:233-246`.
- Description: `Full details of tasks, notes or recurring templates by ID: description, checklist items and comments.`
- Input (`:239-242`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    ids: z.array(z.string()).min(1).max(50),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "ids": {"minItems":1,"maxItems":50,"type":"array","items":{"type":"string"}}
  },
  "required": ["ids"]
}
```

- Behaviour: `renderItems(db, ids)` (`views.ts:745-829`): looks each ID up as a task, template or note; checklist items of tasks and templates; comments of all three (`commentsOfItems`, `:196-220`, oldest first per item; a reply whose parent is gone is dropped).
- Output: one block per requested ID **in request order** (a repeated ID repeats its block), blocks joined by a blank line (`\n\n`, `:828`). Unknown IDs (including mindmap nodes, sections, projects): `### Not found: <id>`.
  - Task block (`:780-793`):
    ```
    ### Task
    <taskLine with location>
    content:
    <content.trim(), verbatim, multi-line>
    checklist:
    - [ ] <item> (<id>)
    comments:
    …
    ```
  - Template block (`:794-811`): `### Recurring template: <oneLine(title)> (<id>)`, then `` withCreator(`repeats ${template.repeatRule}${template.time ? ` at ${template.time}` : ""} · in ${location ?? "?"}`) ``, then content, checklist, comments.
  - Note block (`:812-826`): `### Note: <oneLine(title)> (<id>)`, then `withCreator(`in ${location ?? "?"}`)`, then content, comments.
  - `content:` and the trimmed text only when the trimmed content is non-empty (`contentLines`, `:741-743`). `checklist:` only with at least one item.
  - Comments (`commentLines`, `:714-739`): a `comments:` line, then per top-level comment `- comment (<id>) · <utcMinute(createdAt)>[ · by <email>][ · via <agent>][ · via you][ · edited]` and its Markdown text trimmed, split on `\n`, each non-empty line indented 2 spaces (empty lines stay empty); each reply follows its parent as `  - reply (<id>) · …` with text indented 4 spaces. `edited` when `editedAt` is set.

### 7.6 `create_tasks`

- Title `Create tasks`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:248-281`.
- Description: `Create up to 100 tasks in one call. Each one can be scheduled, stashed and given a checklist at creation. Without sectionId a task goes to the inbox.`
- Input: shared task fields (`:62-75`) plus `sectionId` (`:254-265`), with `TaskTimeSchema` and `DurationMinutesSchema` from `apps/api/src/http/schemas.ts:18-30` (`taskTimePattern = /^([01]\d|2[0-3]):[0-5]\d$/`, `maxTaskDurationMinutes = 7 * 24 * 60`, `apps/slices/src/space/utils.ts:60-61`):

  ```ts
  const NatureSchema = z
    .enum(["red", "green", "unknown"])
    .describe("red: must do, green: nice to do");

  const NewTaskFields = {
    title: z.string().trim().min(1),
    content: z.string().optional().describe("Description, plain text"),
    nature: NatureSchema.optional(),
    durationMinutes: DurationMinutesSchema.optional(),
    date: DateSchema.optional().describe("Schedule on this date"),
    time: TaskTimeSchema.optional().describe("Time on the scheduled date"),
    stash: z.boolean().optional().describe("Also put the task in the stash"),
    checklist: z.array(z.string().min(1)).max(50).optional(),
  };

  // apps/api/src/http/schemas.ts:18-30
  export const TaskTimeSchema = z
    .string()
    .regex(taskTimePattern, "Expected a 24-hour time in HH:mm format")
    .describe(
      "Floating wall-clock time in 24-hour HH:mm format, without a time zone",
    );

  export const DurationMinutesSchema = z
    .number()
    .int()
    .min(1)
    .max(maxTaskDurationMinutes)
    .describe("Estimated duration in whole minutes");

  // server.ts:254-265
  inputSchema: {
    ...spaceIdField,
    tasks: z
      .array(
        z.object({
          ...NewTaskFields,
          sectionId: z.string().optional(),
        }),
      )
      .min(1)
      .max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "tasks": {
      "minItems": 1,
      "maxItems": 100,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "title": {"type":"string","minLength":1},
          "content": {"description":"Description, plain text","type":"string"},
          "nature": {
            "type": "string",
            "enum": ["red","green","unknown"],
            "description": "red: must do, green: nice to do"
          },
          "durationMinutes": {
            "type": "integer",
            "minimum": 1,
            "maximum": 10080,
            "description": "Estimated duration in whole minutes"
          },
          "date": {
            "description": "Schedule on this date",
            "type": "string",
            "format": "date",
            "pattern": "^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))$"
          },
          "time": {
            "description": "Time on the scheduled date",
            "type": "string",
            "pattern": "^([01]\\d|2[0-3]):[0-5]\\d$"
          },
          "stash": {"description":"Also put the task in the stash","type":"boolean"},
          "checklist": {"maxItems":50,"type":"array","items":{"type":"string","minLength":1}},
          "sectionId": {"type":"string"}
        },
        "required": ["title"]
      }
    }
  },
  "required": ["tasks"]
}
```

- Behaviour: action `mcpCreateTasks` (`apps/api/src/mcp/bulk.ts:188-198`) runs `createOneTask` per entry (`:150-186`):
  1. `sectionId ?? inboxProjectSectionId()`; the inbox section ID is `uuidv5("projectCategory/inbox", spaceId)` (`apps/slices/src/space/projectSections.ts:95-103`, `apps/slices/src/traits/dbId.ts:20-40`). Missing section → `section <id> not found`.
  2. `time` without `date` → `time needs a date`.
  3. `createTaskInSection({ projectSectionId, position: "append", taskAttrs: { title, content?, nature?, durationMinutes? } })` (`apps/slices/src/space/projectSections.ts:349-375`) → `createTask` (`apps/slices/src/space/tasks.ts:292-322`): new UUIDv7, `state: "todo"`, `lastToggledAt = createdAt = Date.now()`, `templateId: null`, `templateDate: null`, `nature` defaulting to `"unknown"`, creator fields from the trait, order token after the section's last item. `content` is stored as given (no Yjs doc). No assignee is set (absent = unset).
  4. If `stash`: `addToStash({ taskId, position: "append" })` (`apps/slices/src/space/stashEntries.ts:574-612`), at the end of the stash.
  5. If `date`: `scheduleTask({ taskId, date, position: "append", time? })` (`apps/slices/src/space/dailyEntries.ts:743-760`): creates the DailyList if missing, appends a DailyEntry, sets the time. Creating the DailyEntry applies the project's default assignee to a task whose `assignee` is absent (`assignProjectDefaultOwner`, `:512-526`, called from `createDailyEntry`, `:528-553`).
  6. Each `checklist` string → `createItem({ item: { parentType: "task", parentId, content } })` (`apps/slices/src/space/checklistItems.ts:151-190`), appended, `state: "todo"`. Checklist strings are not trimmed.
- Errors (entry-scoped): `section <id> not found`, `time needs a date`.
- Output: `readBack("Created <n> tasks", renderTasks(ids), ids)` (`server.ts:272-277`): `Created <n> tasks:` then one `taskLine` **with** location per created task in input order (`renderTasks`, `views.ts:402-411`). The count is never singularised (`Created 1 tasks:`).

### 7.7 `update_tasks`

- Title `Update tasks`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false,"idempotentHint":true}`. Registered at `apps/api/src/mcp/server.ts:283-322`.
- Description: `Change up to 100 tasks in one call: title, description, done/todo, nature, duration, assignee (a space member's email). null clears a field; a null assignee means anyone.`
- Input (`:289-305`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    updates: z
      .array(
        z.object({
          id: z.string(),
          title: z.string().trim().min(1).optional(),
          content: z.string().nullable().optional(),
          state: z.enum(["todo", "done"]).optional(),
          nature: NatureSchema.nullable().optional(),
          durationMinutes: DurationMinutesSchema.nullable().optional(),
          assignee: z.email().nullable().optional(),
        }),
      )
      .min(1)
      .max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "updates": {
      "minItems": 1,
      "maxItems": 100,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "id": {"type":"string"},
          "title": {"type":"string","minLength":1},
          "content": {"anyOf":[{"type":"string"},{"type":"null"}]},
          "state": {"type":"string","enum":["todo","done"]},
          "nature": {
            "anyOf": [
              {
                "type": "string",
                "enum": ["red","green","unknown"],
                "description": "red: must do, green: nice to do"
              },
              {"type":"null"}
            ]
          },
          "durationMinutes": {
            "anyOf": [
              {
                "type": "integer",
                "minimum": 1,
                "maximum": 10080,
                "description": "Estimated duration in whole minutes"
              },
              {"type":"null"}
            ]
          },
          "assignee": {
            "anyOf": [
              {
                "type": "string",
                "format": "email",
                "pattern": "^(?!\\.)(?!.*\\.\\.)([A-Za-z0-9_'+\\-\\.]*)[A-Za-z0-9_+-]@([A-Za-z0-9][A-Za-z0-9\\-]*\\.)+[A-Za-z]{2,}$"
              },
              {"type":"null"}
            ]
          }
        },
        "required": ["id"]
      }
    }
  },
  "required": ["updates"]
}
```

- Behaviour: action `mcpUpdateTasks` (`apps/api/src/mcp/bulk.ts:200-239`). Member profiles are loaded once if any entry has a truthy `assignee`. Per entry:
  - `requireTask` → `task <id> not found` (`:144-148`).
  - `assignee` (truthy): case-insensitive match of the email against `member_profiles.email` (only users who have synced or called v1/MCP in the space have a profile; `apps/api/src/e2e/mcp.test.ts:362`), else `no member has email <as given>`; stored as the member's user ID. `assignee: null` stores `null` ("anyone"). Omitted leaves it.
  - `title`: replaced (trimmed by the schema). `content: "<text>"` replaced; `content: null` deletes the field. `nature: "<v>"` replaced; `nature: null` deletes the field (reads back as `unknown`, `mcp.test.ts:214-218`). `durationMinutes: <n>` or `null` stored as given.
  - `state`: only when different from the current state, sets it and `lastToggledAt = Date.now()`; no other side effect (no stash or schedule change), same as the app's `toggleTaskState` (`apps/slices/src/space/tasks.ts:475-489`).
  - Writes `replaceTask({ task: syncItemRichText(current, proposed) })` (`apps/api/src/services/tasks.ts:65-88`): a whole-row upsert keeping Yjs docs and Markdown text in step.
  - An entry with no fields besides `id` is accepted and rewrites the row unchanged.
- Errors: `task <id> not found`, `no member has email <email>`.
- Output: `readBack("Updated <n> tasks", renderTasks(update ids))` (`server.ts:312-318`), `n = updates.length`, lines in input order (duplicates repeat).

### 7.8 `schedule_tasks`

- Title `Schedule tasks`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false,"idempotentHint":true}`. Registered at `apps/api/src/mcp/server.ts:324-360`.
- Description: `Schedule, reschedule, unschedule, stash or unstash up to 100 tasks in one call. date: null unschedules; time: null clears the time; stash: false removes from the stash. Scheduling does not remove a task from the stash.`
- Input (`:330-343`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    changes: z
      .array(
        z.object({
          id: z.string(),
          date: DateSchema.nullable().optional(),
          time: TaskTimeSchema.nullable().optional(),
          stash: z.boolean().optional(),
        }),
      )
      .min(1)
      .max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "changes": {
      "minItems": 1,
      "maxItems": 100,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "id": {"type":"string"},
          "date": {
            "anyOf": [
              {
                "type": "string",
                "format": "date",
                "pattern": "^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))$",
                "description": "Date in YYYY-MM-DD format"
              },
              {"type":"null"}
            ]
          },
          "time": {
            "anyOf": [
              {
                "type": "string",
                "pattern": "^([01]\\d|2[0-3]):[0-5]\\d$",
                "description": "Floating wall-clock time in 24-hour HH:mm format, without a time zone"
              },
              {"type":"null"}
            ]
          },
          "stash": {"type":"boolean"}
        },
        "required": ["id"]
      }
    }
  },
  "required": ["changes"]
}
```

- Behaviour: action `mcpChangeSchedules` (`apps/api/src/mcp/bulk.ts:241-299`). Per entry:
  1. `requireTask` → `task <id> not found`.
  2. None of `date`, `time`, `stash` given → `pass date, time or stash`.
  3. Day:
     - `date: null`: if `time` is truthy → `time needs a date`; else `removeFromDailyList` (deletes the DailyEntry; a no-op when unscheduled) (`apps/slices/src/space/dailyEntries.ts:644-650`).
     - `date: "<d>"` equal to the current list's date: only `setDailyEntryTime` when `time` is given; the position is kept.
     - `date: "<d>"` different (or unscheduled): `scheduleTask({ position: "append", time? })` (`dailyEntries.ts:743-760`): the existing DailyEntry is moved (same entry ID, `upsertDailyEntry`) to the end of the new day, keeping its time unless `time` is given; a new entry is created when unscheduled (which applies the project default assignee, 7.6 step 5).
     - only `time` (no `date`): unscheduled task → `task is not scheduled; pass a date with the time`; else `setDailyEntryTime` (`dailyEntries.ts:652-661`). `time: null` clears.
  4. Stash: `stash: true` on a done task → `completed tasks cannot be stashed`; when not already stashed, `addToStash(append)`; already stashed keeps its position. `stash: false` → `removeFromStash` (no-op when absent) (`apps/slices/src/space/stashEntries.ts:565-571`).
  - Scheduling never touches the stash, and stashing never touches the day. Scheduling a **done** task is allowed.
- Errors: `task <id> not found`, `pass date, time or stash`, `time needs a date`, `task is not scheduled; pass a date with the time`, `completed tasks cannot be stashed`.
- Output: `readBack("Changed <n> tasks", renderTasks(change ids))` (`server.ts:350-356`).

### 7.9 `move_tasks`

- Title `Move tasks`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false,"idempotentHint":true}`. Registered at `apps/api/src/mcp/server.ts:362-391`.
- Description: `Move up to 100 todo tasks to the end of other sections, in one call.`
- Input (`:368-373`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    moves: z
      .array(z.object({ id: z.string(), sectionId: z.string() }))
      .min(1)
      .max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "moves": {
      "minItems": 1,
      "maxItems": 100,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {"id":{"type":"string"},"sectionId":{"type":"string"}},
        "required": ["id","sectionId"]
      }
    }
  },
  "required": ["moves"]
}
```

- Behaviour: action `mcpMoveTasks` (`apps/api/src/mcp/bulk.ts:331-355`). Per entry: `requireTask`; done → `completed tasks cannot be moved`; missing section → `section <id> not found`; then `updateTask({ id, task: { projectSectionId, orderToken } })` (`apps/slices/src/space/tasks.ts:272-290`) with `orderToken = generateJitteredKeyBetween(last, null)` (`fractional-indexing-jittered`), where `last` is the greatest of three tokens: the last todo task, the last template and the last note of the target section, each skipping the moving task (it reads the last two rows of each table, descending, and takes the first that is not the moving task; `null` for an empty section) (`lastOrderTokenOfSection`, `bulk.ts:301-329`). Done tasks of the section are ignored. Moving within the same section moves the task to its end. The day and stash are untouched.
- Errors: `task <id> not found`, `completed tasks cannot be moved`, `section <id> not found`.
- Output: `readBack("Moved <n> tasks", renderTasks(move ids))` (`server.ts:381-387`).

### 7.10 `delete_tasks`

- Title `Delete tasks`. Annotations `{"readOnlyHint":false,"destructiveHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:393-414`.
- Description: `Move up to 100 tasks to the trash, where the user can restore them.`
- Input (`:399-402`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    ids: z.array(z.string()).min(1).max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "ids": {"minItems":1,"maxItems":100,"type":"array","items":{"type":"string"}}
  },
  "required": ["ids"]
}
```

- Behaviour: action `mcpDeleteTasks` (`apps/api/src/mcp/bulk.ts:357-364`): every ID must be a task (`task <id> not found`), then one `trashTasks({ ids })` (`apps/slices/src/space/tasks.ts:227-270`), which snapshots each task with its checklist items, DailyEntry, StashEntry and mindmap nodes into `trashed_tasks` and deletes the rows. Done tasks can be trashed.
- Output (no read-back): `` `Moved ${ids.length} tasks to the trash.` `` (`server.ts:410`).

### 7.11 `add_comments` (cut in IWillDo)

- Title `Add comments`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:420-450`.
- Description: `Comment on up to 100 tasks, notes or recurring templates in one call. replyToId answers a comment on the same item; replies are one level deep.`
- Input (`:416, 426-438`):

  ```ts
  const CommentTextSchema = z.string().trim().min(1).describe("Markdown");
  inputSchema: {
    ...spaceIdField,
    comments: z
      .array(
        z.object({
          itemId: z.string(),
          text: CommentTextSchema,
          replyToId: z.string().optional(),
        }),
      )
      .min(1)
      .max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "comments": {
      "minItems": 1,
      "maxItems": 100,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "itemId": {"type":"string"},
          "text": {"type":"string","minLength":1,"description":"Markdown"},
          "replyToId": {"type":"string"}
        },
        "required": ["itemId","text"]
      }
    }
  },
  "required": ["comments"]
}
```

- Behaviour: `mcpAddComments` (`apps/api/src/mcp/bulk.ts:613-644`): the item is looked up as task, template, then note (`item <id> not found`, `:585-591`); `replyToId` must exist (`comment <id> not found`) and be on the same item (`comment <id> is on another item`); `createComment`; an empty result → `comment text is empty` (`:599-611`).
- Output: `` `Added ${created.length} comments:\n${commentRefs(created)}` `` with `commentRefs` lines `` `- comment (${c.id}) on ${c.parentId}` `` (`server.ts:417-418,446`).

### 7.12 `update_comments` (cut in IWillDo)

- Title `Update comments`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false,"idempotentHint":true}`. Registered at `apps/api/src/mcp/server.ts:452-476`.
- Description: `Replace the text of up to 100 comments in one call. They show as edited.`
- Input (`:458-464`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    updates: z
      .array(z.object({ id: z.string(), text: CommentTextSchema }))
      .min(1)
      .max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "updates": {
      "minItems": 1,
      "maxItems": 100,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {"id":{"type":"string"},"text":{"type":"string","minLength":1,"description":"Markdown"}},
        "required": ["id","text"]
      }
    }
  },
  "required": ["updates"]
}
```

- Behaviour: `mcpUpdateComments` (`bulk.ts:646-662`): `comment <id> not found`, `comment text is empty`.
- Output: `` `Updated ${updated.length} comments:\n${commentRefs(updated)}` `` (`server.ts:472`).

### 7.13 `delete_comments` (cut in IWillDo)

- Title `Delete comments`. Annotations `{"readOnlyHint":false,"destructiveHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:478-499`.
- Description: `Delete up to 100 comments for good, with their replies. There is no trash for comments.`
- Input (`:484-487`): `{ ...spaceIdField, ids: z.array(z.string()).min(1).max(maxBatch) }`.

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "ids": {"minItems":1,"maxItems":100,"type":"array","items":{"type":"string"}}
  },
  "required": ["ids"]
}
```

- Behaviour: `mcpDeleteComments` (`bulk.ts:664-671`): `comment <id> not found`, then delete with replies.
- Output: `` `Deleted ${ids.length} comments and their replies.` `` (`server.ts:495`).

### 7.14 `create_project`

- Title `Create project`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:522-551`.
- Description: `Create a project with its sections and tasks in one call, at the top of its parent.`
- Input (`:501-532`):

  ```ts
  const NewProjectFields = {
    title: z.string().trim().min(1),
    icon: z.string().optional().describe("An emoji"),
    sections: z
      .array(
        z.object({
          title: z.string().trim().min(1),
          tasks: z.array(z.object(NewTaskFields)).max(maxBatch).optional(),
        }),
      )
      .max(20)
      .optional()
      .describe(
        "Without sections the project gets the default Week, Month and Ideas sections",
      ),
  };
  const parentIdField = z
    .string()
    .optional()
    .describe("Folder or project ID to nest under. Omit for the top level.");

  inputSchema: {
    ...spaceIdField,
    ...NewProjectFields,
    parentId: parentIdField,
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "title": {"type":"string","minLength":1},
    "icon": {"description":"An emoji","type":"string"},
    "sections": {
      "description": "Without sections the project gets the default Week, Month and Ideas sections",
      "maxItems": 20,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "title": {"type":"string","minLength":1},
          "tasks": {
            "maxItems": 100,
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "title": {"type":"string","minLength":1},
                "content": {"description":"Description, plain text","type":"string"},
                "nature": {
                  "type": "string",
                  "enum": ["red","green","unknown"],
                  "description": "red: must do, green: nice to do"
                },
                "durationMinutes": {
                  "type": "integer",
                  "minimum": 1,
                  "maximum": 10080,
                  "description": "Estimated duration in whole minutes"
                },
                "date": {
                  "description": "Schedule on this date",
                  "type": "string",
                  "format": "date",
                  "pattern": "^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))$"
                },
                "time": {
                  "description": "Time on the scheduled date",
                  "type": "string",
                  "pattern": "^([01]\\d|2[0-3]):[0-5]\\d$"
                },
                "stash": {"description":"Also put the task in the stash","type":"boolean"},
                "checklist": {"maxItems":50,"type":"array","items":{"type":"string","minLength":1}}
              },
              "required": ["title"]
            }
          }
        },
        "required": ["title"]
      }
    },
    "parentId": {"description":"Folder or project ID to nest under. Omit for the top level.","type":"string"}
  },
  "required": ["title"]
}
```

- Behaviour: action `mcpCreateProject` → `createOneProject(0, project, "prepend")` (`apps/api/src/mcp/bulk.ts:391-437`):
  1. `parentId` must be a non-inbox project or a folder (`requireTreeParent`, `:368-373`) → `folder or project <id> not found` (also for the inbox's ID).
  2. `createProject({ project: { title, icon: icon ?? "", parentId: parentId ?? null }, position: "prepend" })` (`apps/slices/src/space/projects.ts:317-382`): UUIDv7, `isInbox: false`, order token before every project and folder in the space (`projectTreeEdgeToken("first")`, `apps/slices/src/space/projectTree.ts:418-440`), so first under its parent; creator fields. It always creates the default sections `Week`, `Month`, `Ideas`.
  3. If `sections` is non-empty: the default sections are deleted (`deleteProjectSections`), then each given section is created in order (`createProjectSection`, append) and its tasks created with `createOneTask` (7.6) under the entry path `section #<i>, task #<j>` (1-based).
  - Note: no `color` or `defaultAssignee` can be set through MCP.
- Errors: `Nothing was applied. Entry #1: folder or project <id> not found`; task errors as `Nothing was applied. section #<i>, task #<j>: <message>`.
- Output: `readBack("Created project", renderProject(db, projectId), [projectId])` → `Created project:` followed by the full `get_project` view (7.2) (`server.ts:539-547`).

### 7.15 `create_folder`

- Title `Create folder`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:553-581`.
- Description: `Create a folder with its projects (each with sections and tasks) in one call, at the top of its parent.`
- Input (`:559-564`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    title: z.string().trim().min(1),
    parentId: parentIdField,
    projects: z.array(z.object(NewProjectFields)).max(20).optional(),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "title": {"type":"string","minLength":1},
    "parentId": {"description":"Folder or project ID to nest under. Omit for the top level.","type":"string"},
    "projects": {
      "maxItems": 20,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "title": {"type":"string","minLength":1},
          "icon": {"description":"An emoji","type":"string"},
          "sections": {
            "description": "Without sections the project gets the default Week, Month and Ideas sections",
            "maxItems": 20,
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "title": {"type":"string","minLength":1},
                "tasks": {
                  "maxItems": 100,
                  "type": "array",
                  "items": {
                    "type": "object",
                    "properties": {
                      "title": {"type":"string","minLength":1},
                      "content": {"description":"Description, plain text","type":"string"},
                      "nature": {
                        "type": "string",
                        "enum": ["red","green","unknown"],
                        "description": "red: must do, green: nice to do"
                      },
                      "durationMinutes": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 10080,
                        "description": "Estimated duration in whole minutes"
                      },
                      "date": {
                        "description": "Schedule on this date",
                        "type": "string",
                        "format": "date",
                        "pattern": "^(?:(?:\\d\\d[2468][048]|\\d\\d[13579][26]|\\d\\d0[48]|[02468][048]00|[13579][26]00)-02-29|\\d{4}-(?:(?:0[13578]|1[02])-(?:0[1-9]|[12]\\d|3[01])|(?:0[469]|11)-(?:0[1-9]|[12]\\d|30)|(?:02)-(?:0[1-9]|1\\d|2[0-8])))$"
                      },
                      "time": {
                        "description": "Time on the scheduled date",
                        "type": "string",
                        "pattern": "^([01]\\d|2[0-3]):[0-5]\\d$"
                      },
                      "stash": {"description":"Also put the task in the stash","type":"boolean"},
                      "checklist": {"maxItems":50,"type":"array","items":{"type":"string","minLength":1}}
                    },
                    "required": ["title"]
                  }
                }
              },
              "required": ["title"]
            }
          }
        },
        "required": ["title"]
      }
    }
  },
  "required": ["title"]
}
```

- Behaviour: action `mcpCreateFolder` (`apps/api/src/mcp/bulk.ts:439-460`): `requireTreeParent(0, parentId)`; `createProjectFolder({ folder: { title, parentId: parentId ?? null }, position: "first" })` (`apps/slices/src/space/projectTree.ts:444-467`; UUIDv7, no creator fields); then each project via `createOneProject("project #<k>", { ...project, parentId: folder.id }, "append")` so they keep the given order. Nested entry paths: `project #<k>` and `project #<k>, section #<i>, task #<j>`.
- Errors: `Nothing was applied. Entry #1: folder or project <id> not found`; e.g. `Nothing was applied. project #2, section #2, task #2: time needs a date` (`apps/api/src/e2e/mcp.test.ts:402-422`).
- Output: `readBack("Created folder", renderProjects(db), [folderId])` → `Created folder:` followed by the whole `list_projects` view (7.1) (`server.ts:571-577`).
- Size: up to 20 projects × 20 sections × 100 tasks in one call, bounded by the 10 000-element cap rather than by 100.

### 7.16 `update_projects`

- Title `Update projects`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false,"idempotentHint":true}`. Registered at `apps/api/src/mcp/server.ts:591-624`.
- Description: `Rename, change the icon of, or move up to 100 projects in one call.`
- Input (`:583-610`):

  ```ts
  const nullableParentId = z
    .string()
    .nullable()
    .optional()
    .describe(
      "Move under this folder or project, first among its children; null moves to the top level",
    );

  inputSchema: {
    ...spaceIdField,
    updates: z
      .array(
        z.object({
          id: z.string(),
          title: z.string().trim().min(1).optional(),
          icon: z.string().optional().describe("An emoji"),
          parentId: nullableParentId,
        }),
      )
      .min(1)
      .max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "updates": {
      "minItems": 1,
      "maxItems": 100,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "id": {"type":"string"},
          "title": {"type":"string","minLength":1},
          "icon": {"description":"An emoji","type":"string"},
          "parentId": {
            "description": "Move under this folder or project, first among its children; null moves to the top level",
            "anyOf": [{"type":"string"},{"type":"null"}]
          }
        },
        "required": ["id"]
      }
    }
  },
  "required": ["updates"]
}
```

- Behaviour: action `mcpUpdateProjects` (`apps/api/src/mcp/bulk.ts:462-495`). Per entry: `project <id> not found`; no `title`/`icon`/`parentId` → `nothing to change`; inbox with `parentId` → `the inbox cannot be moved` (renaming the inbox is allowed); `updateProject` merges `title`/`icon`; then `moveInTree(parentId)` (`:376-389`): a non-null parent must pass `requireTreeParent`; `moveProjectTreeNode({ id, placement: { parentId, position: "first" } })` (`apps/slices/src/space/projectTree.ts:317-360`) puts it **first** among the new parent's children (also when the parent is unchanged). Errors thrown inside are wrapped as entry errors, e.g. `Cannot move a folder or project into itself`.
- Errors: `project <id> not found`, `nothing to change`, `the inbox cannot be moved`, `folder or project <id> not found`, `Cannot move a folder or project into itself`.
- Output: `readBack("Updated <n> projects", renderProjects(db))` (`server.ts:617-620`): the whole `list_projects` view.

### 7.17 `update_folders`

- Title `Update folders`. Annotations `{"readOnlyHint":false,"destructiveHint":false,"openWorldHint":false,"idempotentHint":true}`. Registered at `apps/api/src/mcp/server.ts:626-657`.
- Description: `Rename or move up to 100 folders in one call.`
- Input (`:632-643`):

  ```ts
  inputSchema: {
    ...spaceIdField,
    updates: z
      .array(
        z.object({
          id: z.string(),
          title: z.string().trim().min(1).optional(),
          parentId: nullableParentId,
        }),
      )
      .min(1)
      .max(maxBatch),
  },
  ```

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "updates": {
      "minItems": 1,
      "maxItems": 100,
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "id": {"type":"string"},
          "title": {"type":"string","minLength":1},
          "parentId": {
            "description": "Move under this folder or project, first among its children; null moves to the top level",
            "anyOf": [{"type":"string"},{"type":"null"}]
          }
        },
        "required": ["id"]
      }
    }
  },
  "required": ["updates"]
}
```

- Behaviour: `mcpUpdateFolders` (`apps/api/src/mcp/bulk.ts:497-520`): `folder <id> not found`; `nothing to change`; `updateProjectFolder` for the title; `moveInTree` as in 7.16.
- Output: `readBack("Updated <n> folders", renderProjects(db))` (`server.ts:650-653`).

### 7.18 `delete_projects`

- Title `Delete projects`. Annotations `{"readOnlyHint":false,"destructiveHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:659-680`.
- Description: `Delete up to 100 projects. Their tasks and notes go to the trash, where the user can restore them into the inbox. Projects nested inside move up. Refused for the inbox and for projects with recurring templates.`
- Input (`:665-668`): `{ ...spaceIdField, ids: z.array(z.string()).min(1).max(maxBatch) }`.

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "ids": {"minItems":1,"maxItems":100,"type":"array","items":{"type":"string"}}
  },
  "required": ["ids"]
}
```

- Behaviour: action `mcpDeleteProjects` (`apps/api/src/mcp/bulk.ts:524-568`). Per ID: `project <id> not found`; inbox → `the inbox cannot be deleted`; any template in any of its sections → `` project "<title>" has recurring templates; delete or move them in the app first ``; then `trashTasks` for all its tasks (todo and done) and `trashNotes` for its notes. After the loop, one `deleteProjects({ ids })` (`apps/slices/src/space/projects.ts:421-434`): deletes the sections, background links, lifts nested folders/projects into the deleted node's place (`liftProjectTreeChildren`, `projectTree.ts:368-416`) and deletes the rows. Nested projects are not deleted. The app and v1 delete for good behind an in-session undo instead (`docs/mcp.md:101-107`).
- Output (no read-back): `` `Deleted ${ids.length} projects; their tasks and notes are in the trash.` `` (`server.ts:676`).

### 7.19 `delete_folders`

- Title `Delete folders`. Annotations `{"readOnlyHint":false,"destructiveHint":true,"openWorldHint":false}`. Registered at `apps/api/src/mcp/server.ts:682-703`.
- Description: `Delete up to 100 folders. Their projects and folders move up into their place; nothing inside is deleted.`
- Input (`:688-691`): `{ ...spaceIdField, ids: z.array(z.string()).min(1).max(maxBatch) }`.

```json
{
  "$schema": "http://json-schema.org/draft-07/schema#",
  "type": "object",
  "properties": {
    "spaceId": {"description":"Space ID. Omit when the account has one space.","type":"string"},
    "ids": {"minItems":1,"maxItems":100,"type":"array","items":{"type":"string"}}
  },
  "required": ["ids"]
}
```

- Behaviour: `mcpDeleteFolders` (`apps/api/src/mcp/bulk.ts:571-582`): every ID must be a folder (`folder <id> not found`), then `deleteProjectFolders({ ids })` (`apps/slices/src/space/projectTree.ts:485-492`): lift children, delete rows.
- Output: `` `Deleted ${ids.length} folders.` `` (`server.ts:699`).

## 8. Examples

Verbatim assertions from `apps/api/src/e2e/mcp.test.ts`, then full outputs reconstructed by following the renderers. `<…>` stands for an ID.

### 8.1 Asserted by the tests

| Call | Asserted text | Test |
|---|---|---|
| `create_tasks` with `{title:"Write spec", sectionId, date:"2026-12-03", time:"09:30", nature:"red", checklist:["Outline","Draft"]}` | contains `2026-12-03 09:30 · red · checklist 0/2`; no ` by ` | `:136-170` |
| `get_agenda {from:"2026-12-03", to:"2026-12-04"}` | contains `## 2026-12-03 Thu\n- [ ] Write spec`, `## 2026-12-04 Fri · free`, `## Stash\n- [ ] Buy milk` | `:177-183` |
| `update_tasks [{id, title:"Write the spec", state:"done", nature:null}]` | contains `- [x] Write the spec` | `:204-209` |
| `get_project` after `move_tasks` into the section | contains `## <section title> (<section id>) · 1 items\n- [ ] Inbox thought (<id>) · stash` | `:224-229` |
| `get_project` with `sectionId` and `offset: 1` | contains `(<section id>) · 1 items`, not the task's ID | `:231-237` |
| `get_items {ids:[<task>, "missing"]}` | contains `checklist:\n- [ ] Outline` and `### Not found: missing` | `:239-241` |
| `create_tasks` with entry 2 in `"missing-section"` | exactly `{isError:true, text:"Nothing was applied. Entry #2: section missing-section not found"}`; section stays empty | `:259-274` |
| `create_project {title:"Launch", sections:[{title:"Now", tasks:[{title:"Ship", date:"2026-12-05"}]}, {title:"Later"}]}` | matches `/^Created project:\n# Launch \(.+\)\n## Now \(.+\) · 1 items\n- \[ \] Ship \(.+\) · 2026-12-05\n## Later \(.+\) · 0 items$/` | `:283-293` |
| `list_projects` with two spaces | `isError`, text contains `(<space id>)` | `:297-310` |
| viewer's `search` for an owner-agent's task | matches `/Book venue \(.+\) · in .+ · by api-client-e2e-.+@example\.com · via Claude Desktop$/` | `:330-333` |
| viewer's `create_tasks` | exactly `{isError:true, text:"You have view-only access to this space"}` | `:335-341` |
| `update_tasks` assignee by upper-cased email | contains `Water plants (<id>) · for <email>`; the assignee's own agent sees `· for you` | `:369-378` |
| `update_tasks` unknown email | exactly `Nothing was applied. Entry #1: no member has email nobody@example.com` | `:380-387` |
| `create_folder` with a nested `time` without `date` | exactly `Nothing was applied. project #2, section #2, task #2: time needs a date` | `:402-422` |
| `create_folder {title:"Work", projects:[{title:"Hiring", sections:[{title:"Now", tasks:[{title:"Post job"}]}]}, {title:"Launch"}]}` | matches `/- folder: Work \(.+\)\n {2}- Hiring \(.+\) · 1 todo\n {4}- section: Now \(.+\) · 1\n {2}- Launch /` | `:424-439` |
| `update_projects` moving a project into the folder | matches `/- folder: Work \(.+\)\n {2}- Renamed /` (moved items go first) | `:442-448` |
| `update_folders` moving a folder under its own child | exactly `Nothing was applied. Entry #1: Cannot move a folder or project into itself` | `:449-456` |
| `delete_projects` where entry 2 holds a template | contains `Entry #2: project "Renamed" has recurring templates` | `:477-480` |
| `delete_projects` of the inbox | contains `the inbox cannot be deleted` | `:481-483` |
| comments thread in `get_items` | lines after `comments:` are `- comment (<id>) · YYYY-MM-DD HH:MM UTC`, `  From the app`, `- comment (<id>) · … UTC · via you`, `  Needs **a budget**`, `  - reply (<id>) · … UTC · via you · edited`, `    Budget is 6k` | `:564-581` |

### 8.2 Reconstructed full outputs

A space whose inbox is `Inbox` (section `Inbox`), with project `Work` (sections `Week`, `Month`, `Ideas`).

`create_tasks {"tasks":[{"title":"Write spec","sectionId":"<week>","date":"2026-12-03","time":"09:30","nature":"red","checklist":["Outline","Draft"]},{"title":"Buy milk","stash":true},{"title":"Inbox thought"}]}`:

```text
Created 3 tasks:
- [ ] Write spec (<t1>) · 2026-12-03 09:30 · red · checklist 0/2 · in Work / Week
- [ ] Buy milk (<t2>) · stash · in Inbox
- [ ] Inbox thought (<t3>) · in Inbox
```

`get_agenda {"from":"2026-12-03","to":"2026-12-04"}` right after:

```text
## Overdue (scheduled before 2026-12-03)
- none
## 2026-12-03 Thu
- [ ] Write spec (<t1>) · 2026-12-03 09:30 · red · checklist 0/2 · in Work / Week
## 2026-12-04 Fri · free
## Stash
- [ ] Buy milk (<t2>) · stash · in Inbox
```

`list_projects`:

```text
Folders and projects (todo counts):
- Inbox (<inbox>) [inbox] · 2 todo
  - section: Inbox (<inbox section>) · 2
- Work (<work>) · 1 todo
  - section: Week (<week>) · 1
  - section: Month (<month>) · 0
  - section: Ideas (<ideas>) · 0
```

`get_items {"ids":["<t1>","nope"]}`:

```text
### Task
- [ ] Write spec (<t1>) · 2026-12-03 09:30 · red · checklist 0/2 · in Work / Week
checklist:
- [ ] Outline (<c1>)
- [ ] Draft (<c2>)

### Not found: nope
```

`delete_tasks {"ids":["<t2>"]}` → `Moved 1 tasks to the trash.`

## 9. Changes for IWillDo

PLAN.md §4 keeps 16 tools with the same names, parameters and text-outline output, minus the cut features, plus REST `placement` on two tools. Item by item:

**Removed tools:** `add_comments`, `update_comments`, `delete_comments` (7.11-7.13).

**Instructions text** (2.3): the `Comment:` line goes; `Section: contains tasks, notes and recurring templates.` loses `notes`; `Daily list: … optionally at a time (HH:mm, no time zone).` loses the time clause; `Ido is a task manager.` presumably becomes `IWillDo is a task manager.` (open question). `serverInfo` `{name:"ido", version:"1.0.0"}` likewise (open question).

**Per tool:**

| Tool | Input changes | Output changes |
|---|---|---|
| `list_projects` | none | none |
| `get_project` | none; description drops `notes` (`…its todo tasks and recurring templates…`) | `- note:` rows gone; section `· N items` counts todo tasks + templates only |
| `get_agenda` | none | task lines lose ` HH:mm` (schedule part is the date only) and `<n>m` |
| `search` | none; description drops `notes and mindmap topics` | `- note:` and `- mindmap topic:` lines gone; done-and-score ranking unchanged |
| `get_items` | none; description drops `notes` and `comments` | `### Note:` blocks and `comments:` sections gone (a note ID prints `### Not found: <id>`); template line loses ` at HH:mm` |
| `create_tasks` | `time`, `durationMinutes` removed from task entries (and so from `create_project`/`create_folder` nested tasks); `time needs a date` error goes | task lines lose time and duration |
| `update_tasks` | `durationMinutes` removed; description drops `duration` | task lines lose duration |
| `schedule_tasks` | `time` removed; description drops `time: null clears the time`; **adds `placement`** (below) | `pass date, time or stash` becomes `pass date or stash` (or `…, stash or placement`); `time needs a date` and `task is not scheduled; pass a date with the time` go |
| `move_tasks` | **adds `placement`**; description changes from `to the end of other sections` | none |
| `delete_tasks` | none | none |
| `create_project` / `create_folder` | nested task entries lose `time`/`durationMinutes` | as `get_project` / `list_projects` |
| `update_projects` / `update_folders` | none | none |
| `delete_projects` | none; description `Their tasks and notes go to the trash` → tasks only | `Deleted N projects; their tasks and notes are in the trash.` → wording without notes |
| `delete_folders` | none | none |

- **Removed fields are silently ignored, not rejected**, if IWillDo keeps zod-like strip semantics (5.1): an old client sending `time` gets no error. Decide whether to strip (fork-compatible) or reject.
- **`placement`** (additive, REST shape): `{"kind":"first"} | {"kind":"last"} | {"kind":"before"|"after","anchorId":"<sibling task ID>"}` (from the `ido-tasks` skill; exact REST semantics in `docs/fork/rest.md`). Proposed: `move_tasks` entries `{id, sectionId, placement?}` (absent = today's "end of section"); `schedule_tasks` entries `{id, date?, stash?, placement?}` positioning the task within the target day (absent = today's behaviour: append on a new day, keep the position on the same day). Whether `placement` also applies to the stash, and the error texts for a bad anchor, are open.
- **Viewer role is cut** (PLAN §0), so `You have view-only access to this space` never occurs; every member writes.
- Notes in `delete_projects`: only tasks are trashed.
- **Creator and assignee markers use emails** (`by <email>`, `for <email>`, `update_tasks.assignee` is an email). IWillDo's `MemberProfile` must keep the email (see section 10).

## 10. Differences from PLAN.md

1. **`MemberProfile` lacks email.** PLAN §3 lists MemberProfile as `user id, name, colour`, but the kept MCP output (`by <email>`, `for <email>`, `6.2-6.3`) and the kept `update_tasks.assignee` input (a member's email, matched case-insensitively against profiles, `bulk.ts:204-218`) need the member's email per space. Either add `email` to MemberProfile (the fork's `member_profiles` row has `email`, `apps/slices/src/space/tables.ts:624-633`) or deviate (names instead of emails) with a `docs/deviations.md` entry and a T4 normalisation.
2. **Agent tokens are plaintext in the fork.** PLAN §1/§3 store agent tokens as SHA-256 and "carry over, hashed": the fork's bearer string *is* `tokens.id` (`apps/api/src/slices/authSlice.ts:72-81`), so the importer must hash `tokens.id` for rows with `agentId` (and decide about plain API tokens without `agentId`, which `/api/mcp` refuses but v1 accepts; `ido-api` uses the MCP token, `~/.claude/skills/ido-tasks/SKILL.md`).
3. **"All-or-nothing with at most 100 entries"** (PLAN §5) holds per array, but `create_project`/`create_folder` accept nested arrays (20 projects × 20 sections × 100 tasks), bounded only by the 10 000-element cap; and the `openSpace` side effects (profiles, recurring generation) commit even when the batch fails.
4. **"Unset assignee takes the project's default the first time the task is scheduled"** (PLAN §5) is, precisely: whenever a DailyEntry row is **created** while `assignee` is absent (`dailyEntries.ts:512-553`). Moving an existing entry to another day does not apply it; unscheduling then scheduling again does (if still unset). `null` never gets the default.
5. **Agent identity on writes**: the fork records `createdBy` + `createdByAgent` only on created rows; edits and deletes are not attributed (`docs/proposals/2026-12-15-feat-mcp-server.md:24-27`). PLAN §3 lists `created_by, created_by_agent` on Task only; the fork also stamps Projects, Sections, ChecklistItems and Templates (all have the fields, `apps/slices/src/space/tables.ts`), and MCP `by`/`via` markers appear on templates and tasks. Folders have none.
6. PLAN §4 says moving Claude Code over "changes only the URL and the MCP server name"; the fork's `serverInfo.name` is `ido` and the instructions start `Ido is a task manager.`. If IWillDo renames these, assistants see different text (harmless, but a T4 diff on `initialize`).

## 11. Open questions

1. `serverInfo` and instructions wording for IWillDo: keep `ido`/`Ido` for byte-compatibility, or rename to `iwilldo`/`IWillDo` (T4 normalises)?
2. Strip or reject the removed `time`/`durationMinutes` parameters (5.1)?
3. `placement` on `schedule_tasks`: does it position within the day only, or also within the stash when `stash: true`? Error text for an anchor not in the target list (REST's `InvalidPlacementError` is a `ConflictError`, `apps/api/src/services/errors.ts:22-27`, so its message would surface verbatim)?
4. Tie-breaking: `get_project` sorts by `orderToken` only (stable on tasks, templates, notes); the agenda and stash use index order on equal tokens. PLAN §3 says ties break by id. T4 needs equal-token cases normalised or the rule matched.
5. Fork bug, MCP clobbers member profiles (4.2): every MCP call resets the caller's profile name to the email local part and drops the colour. IWillDo should not copy this; T4 must not diff profile names after MCP calls.
6. `update_tasks` text normalisation: title/content edits go through Yjs → Markdown in the fork (`richTextItems.ts:40-62`), so the stored text can differ from the input (escapes). IWillDo stores text verbatim; T4 needs a Markdown-escape normalisation for edited titles/descriptions.
7. Overdue uses the server's local midnight for `from` and for each list date (`taskStats.ts:69-71`, `views.ts:589`); both sides use the same zone, so it reduces to `date < from`. IWillDo should compare date strings and not involve a time zone.
8. `get_agenda` returns at most 100 overdue and 100 stash tasks with fixed hint lines; keep the caps and wording?
9. Recurring generation runs on every MCP call (throttled to once a minute per space, 4.2): IWillDo's server generates on its own schedule (PLAN §3); for T4, generation must have happened before reads on both sides.
