# Fork sync protocol (reference)

Paths are relative to `~/local/projects/Ido` @ `251ba447`. Code under `node_modules` is `@will-be-done/hyperdb` 0.15.0 (path given inside the package).

This is a reference for IWillDo's own protocol (PLAN.md §3), which deliberately differs. The fork's normative description is `docs/sync.md` (695 lines); this file quotes its invariants with line numbers and checks them against the code. Each section ends with an **IWillDo:** note (kept / changed / dropped).

## 1. Databases and what syncs

| DB | File (`WBD_DB_ENGINE=sqlite`, the default) | Synced? | Syncable tables |
|---|---|---|---|
| main | `<WBD_DB_PATH>/main-main.sqlite` | never | — (users, tokens, agents, dbs, sharing, backups: `apps/api/src/db/db.ts:172-189`) |
| user | `<WBD_DB_PATH>/user-<userId>.sqlite` | yes, as its own sync DB | `spaces` only (`apps/slices/src/user/spaces.ts:138`, `apps/api/src/db/configs.ts:20-33`) |
| space | `<WBD_DB_PATH>/space-<spaceId>.sqlite` | yes, one sync DB per space | every table passed to `registerSpaceSyncableTable` (`apps/slices/src/space/tables.ts`, `apps/api/src/db/configs.ts:35-75`) |

- File naming: `dbName = dbType + "-" + dbId`, path `path.join(WBD_DB_PATH, dbName + ".sqlite")` (`apps/api/src/db/db.ts:77-83`). `WBD_DB_PATH` defaults to `${WBD_STORAGE_PATH}/db` and `WBD_STORAGE_PATH` to `/var/lib/will-be-done` (`apps/api/src/env.ts:35-40,138`). Engines `sqlite | turso-cloud | tursod`, default `sqlite` (`apps/api/src/env.ts:37-40`).
- SQLite pragmas: `journal_mode=WAL`, `synchronous=NORMAL`, `foreign_keys = ON`, `busy_timeout=5000` (`apps/api/src/db/db.ts:88-92`).
- Registry: `registerSpaceSyncableTable(table, modelType, { serverOwned })` fills `registeredSpaceSyncableTableNameMap` and, for server-owned tables, `serverOwnedSpaceTables` ("Synced to clients but written only by the server; backups skip them.") (`apps/slices/src/space/syncMap.ts:8-20`). User DB: `registerUserSyncableTable` (`apps/slices/src/user/syncMap.ts:7-14`).
- The user DB's `spaces` row (`id, type:"space", name, role?: "owner"|"admin"|"editor"|"viewer", createdAt, updatedAt`) is the user's list of spaces; `role` is written by the server ("the client only reads it to adapt the UI") (`apps/slices/src/user/tables.ts:6-22`). When a member joins, the server writes the row into the member's user DB (`putSpaceInList` → `putSharedSpace`, `apps/api/src/sharing/service.ts:79-94`), which reaches the member's devices through user-DB sync. Membership itself lives in the never-synced main DB.
- Server-owned space tables: `external_calendars`, `external_events`, `member_profiles`, `agent_profiles` (`apps/slices/src/space/tables.ts:584-586,615-617,634-636,651-653`).

### Storage format of every HyperDB table (for the importer)

Each HyperDB table is one SQLite table named after `tableName`:

```sql
CREATE TABLE IF NOT EXISTS <tableName> ( id TEXT PRIMARY KEY, data TEXT NOT NULL , <one BLOB column per physical index> )
```

(`node_modules/@will-be-done/hyperdb` 0.15.0, `dist/sqlite-common-YBFtp0gw.js:435-444`; insert columns `id, data, <index cols>` at `:415-422`). `data` is the row as JSON; the BLOB columns are sort keys named with the `_sort_key_v2` prefix (`:201`). Schema bookkeeping lives in `_hyperdb_schema_metadata (table_name TEXT PRIMARY KEY, signature TEXT NOT NULL, verified_schema_version INTEGER NOT NULL)` (`:201,244-246`); user tables may not use that name (`:225`). The importer reads only `id` and `data`.

Tables in a server space file (`apps/api/src/db/configs.ts:39-50`): the syncable domain tables; derived, never-synced `project_section_task_stats`, `scheduled_todo_tasks`, `daily_task_counts`, `search_tokens`, `search_docs`, `search_stats`, `space_migrations`; sync metadata `changes`, `syncState`; the server sync tables of §5; `attachmentSweepMarksTable`. A user file has `spaces`, `changes`, `syncState` and the server sync tables (`configs.ts:24-29`).

**Deleted rows are physically removed from domain tables; the tombstone lives only in `changes`** (`apps/slices/src/common/changes.ts:709-713,751`). So a domain table holds exactly the live rows; trashed tasks are not rows of `tasks` but snapshots in `trashed_tasks` (`apps/slices/src/space/tables.ts:556-568`).

**IWillDo:** changed. One server DB with per-space logs instead of one SQLite file per space and per user; spaces, members and profiles are server-side and come back in the sync response (PLAN §3 "Response"). The importer reads `data` JSON of the domain tables and can ignore `changes`, `syncState`, every `*_v4` table, the derived tables and `_hyperdb_schema_metadata` (PLAN §3: "Every imported register gets one import stamp"). Copy the `-wal` file with each `.sqlite` (or checkpoint first): the files are in WAL mode.

## 2. Hybrid logical clock

Format (`docs/sync.md:83-89`, `apps/slices/src/common/hlc.ts:9-36`):

```text
<16-digit physical milliseconds>-<8-digit logical counter>-<actor id>
```

```ts
type HlcTimestamp = string;                         // hlc.ts:1
interface HlcParts { physical: number; logical: number; actorId: string } // hlc.ts:3-7
const PHYSICAL_WIDTH = 16;                          // hlc.ts:9
const LOGICAL_WIDTH = 8;                            // hlc.ts:10
const MAX_LOGICAL = 10 ** LOGICAL_WIDTH - 1;        // hlc.ts:11  (99_999_999)
```

- `formatHlc` zero-pads both numbers; throws `"<name> must be a non-negative safe integer"`, `"HLC logical counter exceeds its encoded width"`, `"HLC actor id cannot be empty"` (`hlc.ts:13-36`).
- `parseHlc` splits on the **first two** `-`; the actor id is the rest and may itself contain `-`. Error: `` `Invalid HLC timestamp: ${timestamp}` `` (`hlc.ts:38-55`). `canonicalizeHlc = formatHlc(parseHlc(t))` (`hlc.ts:57-58`).
- `compareHlc`: physical, then logical (numeric), then `actorId` by JS string `<` (UTF-16 code units) (`hlc.ts:60-67`). With canonical widths this equals plain string order.
- `nextHlc({actorId, now, local, observed})`: `physical = max(now, local.physical, max(observed).physical)`; logical = `max(local,remote)+1` / `local+1` / `remote+1` / `0` depending on which parts share that physical; logical overflow bumps physical by 1 and resets logical to 0 (`hlc.ts:82-122`).
- `observedChangeClocks(change)` = `createdAt, updatedAt, deletedAt?, restoredAt?, ...rivalCreations, ...Object.values(changes)` (`hlc.ts:124-138`).
- `createHlcClock(actorId, initial?, timeSource)`: a callable `clock()` that advances `local`; `observe(ts[])` raises `local` to the max observed (never lowers); `calibrate(serverTimeMs)` anchors physical time to `serverTimeMs + (monotonic() - monotonicAtCalibration)` (`hlc.ts:157-193`). Calibration "never rewrites or lowers an HLC that has already been generated" (`docs/sync.md:100-105`).
- Actor ids:
  - Browser: `` `${clientId}:${writerInstanceId}` `` where `clientId` is a `nanoid()` persisted in `localStorage` under `clientId-<dbName>` (or `clientId-<dbName>-<driverKind>`), and `writerInstanceId = nanoid(8)` per tab (`apps/web/src/store/syncClock.ts:19-25,32-58`). The `Change.clientId` written by the browser is the persistent `clientId` without the tab suffix (`apps/web/src/store/storeRegistry.ts:94-99`).
  - Server: `` `server-${instanceId}-${dbName}` `` with `instanceId = WBD_INSTANCE_ID ?? FLY_MACHINE_ID ?? "local-" + crypto.randomUUID()` (`apps/api/src/serverInstance.ts:1-26`, used at `apps/api/src/db/db.ts:288-289`). Without `WBD_INSTANCE_ID` the actor id changes on every server restart.
- Writers observe the latest persisted clock on open and every clock they receive; the browser also observes the edited record's clocks before stamping (`docs/sync.md:91-98`, `apps/web/src/store/syncChangeHooks.ts:36-45`). The server observes the latest change cursor before each hook write (`apps/api/src/db/db.ts:309-310,327-328,356-357`) and the persisted clocks on open (`db.ts:375-380`).
- Drift bound: uploads may be at most `SYNC_V4_MAX_FUTURE_SKEW_MS = 5 * 60 * 1000` ahead of server wall time, never clamped; past clocks are never rejected (`apps/slices/src/common/syncV4.ts:14`, `docs/sync.md:107-119`, §6 below).
- `UNKNOWN_CREATION_CLOCK = formatHlc({ physical: 0, logical: 0, actorId: "unknown-creation" })` = `0000000000000000-00000000-unknown-creation` (`apps/slices/src/common/changes.ts:405-409`).

**IWillDo:** changed. PLAN §1/§3 use Idid's `habits-sync` HLC (its own encoding), a server node id, and a drift bound of ≤ 1 day validated on the server (PLAN §3 "Validation"), instead of +5 min future-only. Fork HLCs are not imported (one import stamp per register).

## 3. The change record (materialized change log)

One record per syncable row, id `` `${tableName}:${entityId}` `` (`apps/slices/src/common/changes.ts:150-151`, `docs/sync.md:199-216`):

```ts
// apps/slices/src/common/tables.ts:3-17
export const changesTable = defineTable("changes", {
  id: v.string(),
  entityId: v.string(),
  tableName: v.string(),
  createdAt: v.string(),                      // earliest creation HLC
  updatedAt: v.string(),                      // receipt/materialization HLC (the outbound cursor clock)
  deletedAt: v.union(v.string(), v.null()),
  // Absent until the entity is restored after a deletion.
  restoredAt: v.optional(v.string()),
  // Creation clocks of other devices that created the same ID, sorted. Absent
  // when only one creation was seen.
  rivalCreations: v.optional(v.array(v.string())),
  clientId: v.string(),                       // client that won the merge state
  changes: v.record(v.string(), v.string()),  // per top-level column -> HLC
}).index("byUpdatedAtId", ["updatedAt", "id"]);
```

- Field clocks are per top-level column, including `id` and `type`; values on the wire are primitives only (`string | number | boolean | null`), structured data is a JSON string column that merges as one field (`docs/sync.md:210-213`, `changes.ts:29-30`). A cleared optional field is an omitted key, never `undefined` (`changes.ts:874-876`).
- Local generation (hooks on every syncable table unless the write carries the `skip-sync` trait; browser `apps/web/src/store/syncChangeHooks.ts:24-112`, server `apps/api/src/db/db.ts:305-368`):
  - insert → `insertChangeFromInsert`: every column clocked with the creation clock, `createdAt = updatedAt = clock`; inserting an id whose record is deleted records `restoredAt = clock` instead ("Inserting a deleted ID restores that entity as a new incarnation") (`changes.ts:347-400`).
  - update → `insertChangeFromUpdate`: re-clocks only columns whose value changed (`isEqual`); a row without a record first gets a synthesized creation with every column at `UNKNOWN_CREATION_CLOCK` (`changes.ts:402-472`, `docs/sync.md:463-473`).
  - delete → `insertChangeFromDelete`: `deletedAt = updatedAt = clock` (`changes.ts:474-506`).
- `isDeletedChange(c) = c.deletedAt !== null && compare(c.deletedAt, c.restoredAt) > 0` (`changes.ts:210-216`).
- Outbound cursor: compound `[updatedAt, id]`, "The `id` tie-breaker is mandatory" (`docs/sync.md:215-216`, `changes.ts:231-251`).

Client persisted sync state (one row, id `deae72d6-ffca-4d20-9b3f-87e71acce8b6`) (`apps/slices/src/common/tables.ts:20-35`, `docs/sync.md:232-248`):

```ts
syncState: { id, lastSentClock: string, lastSentChangeId?, lastServerAppliedClock: string,
  serverConfirmedClientClock?, serverConfirmedClientChangeId?,      // what the server confirmed accepting
  localCoveredClientClock?, localCoveredClientChangeId?,            // receipt records for server data the server already knows
  lastServerAppliedRevision?: number,                              // newest server revision applied atomically
  serverConfirmedAppliedRevision?: number,                         // revision the server confirmed the client acknowledged
  syncV4ClocksMigrated?: boolean }
```

"These values must not be collapsed into one cursor" (`docs/sync.md:243-244`).

**IWillDo:** changed. PLAN §3 keeps per-field LWW, but with typed registers per entity field, and `home`/`day`/`stash` as composite registers on the task (the fork keeps day and stash as separate `daily_entries`/`stash_entries` rows with their own ids). IWillDo's device side is an outbox plus `local_seq` (PLAN §2 `store`), not a materialized record per row with three client cursors.

## 4. Merge rules

`mergeChanges` (`apps/slices/src/common/changes.ts:508-757`); space DBs go through `mergeSpaceChanges` first (`apps/slices/src/space/entryMerge.ts:291-404`). Normative text: `docs/sync.md:437-520`.

1. **Per-field LWW with creation defaults** (`changes.ts:800-880`):
   ```ts
   // A user edit beats a creation default whatever the clocks. Edits compare by
   // the latest clock, defaults by the earliest creation. Only the shared
   // unknown-creation clock can tie across devices, so the tie-break is the value.
   const fieldWins = (creations, a, b) => {
     const aIsDefault = creations.has(a.clock);
     const bIsDefault = creations.has(b.clock);
     if (aIsDefault !== bIsDefault) return bIsDefault;
     const order = compareHlc(a.clock, b.clock);
     if (order !== 0) return aIsDefault ? order < 0 : order > 0;
     return valueKey(a.value) > valueKey(b.value);   // valueKey = JSON.stringify, undefined -> ""
   };
   ```
   `creations` = every `createdAt` and `rivalCreations` of both sides, plus `UNKNOWN_CREATION_CLOCK` when either side uses it (`changes.ts:617-629`). The merged record keeps the earliest creation as `createdAt` and the rest, sorted, as `rivalCreations` (`changes.ts:683-696`). This is what lets two devices create the same deterministic id (recurring instance, daily list, inbox) and still let any real edit win (`docs/sync.md:454-462`).
2. **Lifecycle** (`changes.ts:582-606`, `docs/sync.md:478-490`): `deletedAt` and `restoredAt` each merge by maximum; deleted iff `deletedAt > restoredAt`. "Only a restore revives an entity." Each restore is a new incarnation: the side with the newer `restoredAt` wins **wholesale** (row and field clocks); per-field LWW applies only within one incarnation (`changes.ts:630-649`).
3. **A live change without its row is ignored**, not rejected (`changes.ts:574-578`, `docs/sync.md:474-477`).
4. **Idempotency**: `isSameMergedState` compares row, `createdAt`, `deletedAt`, `restoredAt`, `rivalCreations`, `clientId`, `changes`, ignoring the receipt `updatedAt`; a converged replay writes nothing (`changes.ts:697-707,759-774`).
5. **Winner client id**: the deleter if the delete wins, else the incoming client if its state changed anything, else the current one (`changes.ts:666-682`).
6. **Rich text**: fields registered with `registerRichTextFields` (title/content docs on tasks, templates, notes, mindmap nodes; checklist and comment content) hold base64 Yjs state and merge by CRDT union; the Markdown text field is re-derived from the merged doc (`changes.ts:42-149`, `apps/slices/src/space/tables.ts:12-15,63,100,324-326`, `docs/sync.md:439-453`, `docs/rich-text.md`).
7. **Entries** (`daily_entries`, `stash_entries`), before the generic merge (`entryMerge.ts`):
   - an entry's `taskId` is immutable: an incoming update that changes it is rewritten to the stored `taskId` (`entryMerge.ts:104-136`);
   - at most one live entry per task per table: the candidate with the **latest creation clock** wins (ties: greater id by `localeCompare`), losers get a tombstone stamped `nextClock` (`entryMerge.ts:89-102,146-289`, winner at `:242-244`); a retried loser reuses its stored tombstone (`:181-202`).
8. **Tree repairs on read, not on merge**: projects/folders `parentId` cycles and orphans (`docs/sync.md:499-504`); mindmaps (`:493-498`).
9. **DailyLists** are "deterministic, ensure-only date scaffolding", never user-deletable; backup omission never tombstones them (`docs/sync.md:505-508`).
10. **Server-owned tables** have no client action that writes them, but uploaded rows for them are still merged (server-backup recovery resends them) (`docs/sync.md:509-516`); `putChunk` only checks the table is known (`apps/api/src/sync/serverSyncV4.ts:123-129`).
11. **Commit order** of tables (`apps/api/src/db/configs.ts:52-73`): `project_folders, projects, project_sections, daily_lists, mindmaps, tasks, task_templates, notes, attachments, item_attachments, checklist_items, comments, daily_entries, stash_entries, mindmap_nodes, trashed_tasks, external_calendars, external_events, member_profiles, agent_profiles`. User DB: `["spaces"]` (`configs.ts:31`).

**IWillDo:**
- 1 changed: PLAN §3 gets "edit beats generated value" from deterministic stamps on recurring instances ("two replicas that generate the same instance write identical values and a real edit always wins"), not from a `rivalCreations` set. The contract needs a concrete rule that makes a generated stamp lose to any real edit, e.g. a fixed minimum stamp like the fork's `UNKNOWN_CREATION_CLOCK`.
- 2 changed: no restore-after-delete. Trash is a `trashed_at` register, and the 30-day `deleted` tombstone "nothing resurrects" (PLAN §3 "Trash").
- 6 dropped: Markdown text, one LWW register (deviation `plan-1`).
- 7 dropped: `day`/`stash` are composite registers on the task, so there are no entry rows to deduplicate. The fork's "latest-created entry wins" becomes "latest write of the `day` register wins", which is the same outcome for two concurrent schedules.
- 3, 4, 11 kept in spirit: re-push is idempotent (PLAN §3 invariants), and the server applies a request in one transaction.

## 5. Server state: revision, change feed, per-client cursors

Tables (`apps/api/src/sync/tables.ts`), present in every user and space file:

| Table | Fields | Ref |
|---|---|---|
| `server_sync_state_v4` | `id` (= `"server-sync-state"`), `currentRevision: number` | `:3-8` |
| `server_client_sync_state_v4` | `id` (= clientId), `acceptedClientClock: string\|null`, `acceptedClientChangeId: string\|null`, `acknowledgedServerRevision: number`, `lastSeenAt: number` | `:10-22` |
| `server_change_feed_v4` | `id` (= change id), `revision`, `tableName`, `entityId`, `changeId`; index `byRevisionId [revision, id]` | `:24-31` |
| `sync_upload_sessions_v4` | `id, userId, clientId, baseClientClock, baseClientChangeId, downloadFromRevision, status: "uploading"\|"committed"\|"failed", expiresAt, uploadedChangeCount, uploadedByteCount, maxObservedClock, maxClientClock, maxClientChangeId, resultJson` | `:33-61` |
| `sync_upload_items_v4` | `id, uploadId, sequence, tableName, entityId, changeId, payload, checksum` | `:63-77` |
| `sync_upload_chunks_v4` | `id, uploadId, sequence, checksum, changeCount, byteCount` | `:79-87` |
| `sync_download_sessions_v4` | `id, userId, clientId, serverRevision, chunkCount, changeCount, checksum, stagedByteCount?, status?: "available"\|"acknowledged", expiresAt` | `:89-105` |
| `sync_download_chunks_v4` | `id, downloadId, sequence, payload, checksum` | `:107-113` |

- **Revision**: every `upsert` into `changes` on the server (merge, MCP, v1, jobs) runs `recordServerChanges` in the same transaction: `currentRevision += 1`, and one feed row per change is **upserted by change id** (`apps/api/src/db/db.ts:269-276`, `apps/api/src/sync/actions.ts:151-175`). The feed therefore keeps only the newest revision per entity. One commit can bump the revision several times (one per merged page); clients acknowledge only the final revision (`docs/sync.md:125-132`).
- On first open, existing `changes` are all put at revision 1 (`actions.ts:93-149`).
- Server-side domain writes (MCP, v1, recurring generation, trash purge) go through the same hooks with the server actor (`db.ts:305-368`).

**IWillDo:** kept in substance: a per-space log with a monotonic `seq`, keeping only the newest winning change per register so "a pull from 0 is exactly the state" (PLAN §3). The fork keys the log per entity, IWillDo per register. The per-client server state and staging tables are dropped (no chunked sessions).

## 6. Wire protocol (sync v4)

Routes are mounted under `/api/sync/v4` (`apps/api/src/server.ts:143-146`), base `/api/sync/v4/:dbType/:dbId` with `dbType ∈ {"user","space"}` (`docs/sync.md:618-628`). The browser builds `` `/api/sync/v4/${encodeURIComponent(dbType)}/${encodeURIComponent(dbId)}` `` (`apps/web/src/store/syncer.ts:511-513`). Auth: `Authorization: Bearer <token>` (any valid account token, agent tokens included; `apps/api/src/services/authentication.ts:34-89`), or a public-link guest's `x-share-token` header (`apps/api/src/sharing/guests.ts:13,43-46`).

| Method, path | Body limit | Request | Response |
|---|---|---|---|
| `POST /:dbType/:dbId/sessions` | 64 KiB | `SyncSessionRequest` | `SyncSessionResponse` |
| `PUT /:dbType/:dbId/sessions/:uploadId/chunks/:sequence` | 4 MiB (`SYNC_V4_MAX_CHUNK_BYTES * 4`) | `{ checksum, payload }` | `{ changeCount: number, replay: boolean }` |
| `POST /:dbType/:dbId/sessions/:uploadId/commit` | 64 KiB | `SyncCommitRequest` | `SyncCommitResponse` |
| `GET /:dbType/:dbId/downloads/:downloadId/chunks/:sequence` | — | — | `{ sequence, checksum, changesets }` |
| `POST /:dbType/:dbId/downloads/:downloadId/ack` | 64 KiB | `{}` | `{ acknowledged: boolean }` |

(`apps/api/src/sync/routes.ts:179-242`, `apps/api/src/sync/serverSyncV4.ts:36-39,58-197`.)

Wire types (`apps/slices/src/common/syncV4.ts:17-109`):

```ts
ClientCursor = { clock: string; changeId: string }   // nullable on the wire
SyncSessionRequest = {
  syncVersion: 16;                 // z.literal(CURRENT_SYNC_VERSION)
  dbId: string; dbType: "user" | "space"; clientId: string;
  expectedAcceptedClientCursor: ClientCursor | null;
  coveredClientCursor: ClientCursor | null;
  expectedAcknowledgedServerRevision: number;   // int >= 0
  appliedServerRevision: number;                // int >= 0
}
SyncSessionResponse = {
  uploadId: string; uploadFromCursor: ClientCursor | null;
  downloadFromRevision: number; serverAcknowledgedRevision: number;
  serverHistoryLost: boolean; serverAhead: boolean; expiresAt: number;
  serverTimeMs: number;
  limits: { maxChunkChanges: number; maxChunkBytes: number; maxFutureSkewMs: number };
}
SyncUploadChunk = { checksum: string; payload: string }   // payload = JSON text of a ChangesetArray; checksum = hex SHA-256 of payload
SyncCommitRequest = { chunkCount: number; changeCount: number; throughCursor: ClientCursor | null; checksum: string }
                    // checksum = hex SHA-256 of the chunk checksums joined by "\n"
SyncCommitResponse = {
  acceptedClientCursor: ClientCursor | null; serverRevision: number;
  download: { type: "inline"; changesets: Changeset[] }
          | { type: "staged"; downloadId: string; chunkCount: number; changeCount: number; checksum: string };
}
```

`Changeset` (`apps/slices/src/common/changes.ts:882-914`):

```ts
Changeset = { tableName: string; data: Array<{ row?: Record<string, string|number|boolean|null> & { id: string }; change: Change }> }
// Change on the wire: { id, entityId, tableName, deletedAt: string|null, restoredAt?, rivalCreations?, clientId, changes: Record<string,string>, createdAt, updatedAt }
```

A deleted change travels without `row` (`changes.ts:304-315`).

Limits (`apps/slices/src/common/syncV4.ts:6-15`, `docs/sync.md:563-573`):

```ts
SYNC_V4_MAX_CHUNK_CHANGES = 256
SYNC_V4_MAX_CHUNK_BYTES = 1024 * 1024
SYNC_V4_MAX_SESSION_BYTES = 256 * 1024 * 1024
SYNC_V4_MAX_SESSION_CHUNKS = 4096
SYNC_V4_MAX_ACTIVE_UPLOAD_SESSIONS = 8
SYNC_V4_INLINE_DOWNLOAD_CHANGES = 256
SYNC_V4_INLINE_DOWNLOAD_BYTES = 1024 * 1024
SYNC_V4_SESSION_TTL_MS = 24 * 60 * 60 * 1000
SYNC_V4_MAX_FUTURE_SKEW_MS = 5 * 60 * 1000
SYNC_CLIENT_CURSOR_ADVANCED = "SYNC_CLIENT_CURSOR_ADVANCED"
```

Server behaviour per step:

- **Session** (`actions.ts:177-297`): `serverHistoryLost = storedCursor < expectedAcceptedClientCursor || storedAck < expectedAcknowledgedServerRevision`; `serverAhead = storedCursor > expected || storedAck > expected || appliedServerRevision < storedAck` (`:194-206`). With 8 active uploading sessions for this client, the oldest empty one is deleted, else 409 (`:208-233`). Then (`:235-265`):
  - history lost: `uploadFromCursor = stored`, `downloadFromRevision = storedAck` (nothing persisted);
  - normal: `uploadFromCursor = max(stored, coveredClientCursor)`, `ack = max(storedAck, min(appliedServerRevision, currentRevision))`, both persisted, `downloadFromRevision = ack`;
  - server ahead: `uploadFromCursor = stored`, `downloadFromRevision = min(appliedServerRevision, currentRevision)`.
  The server also records the caller's member profile once per session (`routes.ts:183-186`, `apps/api/src/sharing/memberProfiles.ts:12-38`). A stale-snapshot rollback is retried once (`serverSyncV4.ts:71-78`).
- **Chunk** (`serverSyncV4.ts:90-142`, `actions.ts:309-423`): sequence must be a safe integer in `[0, 4096)`; payload ≤ 1 MiB and `sha256(payload) === checksum`; parsed with `ChangesetArray`; 1..256 changes; every table known. Same `(uploadId, sequence)` with the same checksum is a replay (`replay: true`), different checksum 409. Items are staged per change with `sequence * 1_000_000 + itemIndex`; the max observed clock is checked against the future-skew bound before staging.
- **Commit** (`actions.ts:475-862`): a committed session returns its stored `resultJson` (`:507-509`); otherwise the manifest must be complete and contiguous (`chunkCount`, sequences `0..n-1`, summed `changeCount`, SHA-256 manifest) and `throughCursor` must equal the staged max cursor (`:523-547`); the client's stored cursor must still equal the session's base cursor, else `SYNC_CLIENT_CURSOR_ADVANCED` (`:549-566`). It merges table by table in dependency order, 256 items per page (`:568-603`), sets the accepted cursor to `throughCursor ?? stored` (the acknowledged revision is not advanced here; the next session's handshake advances it) (`:605-619`), then builds the download: first **corrections** (canonical state of uploaded entities that differs semantically from what was staged, `:697-751`), then the feed after `session.downloadFromRevision` minus entities staged in this upload (`:753-821`). Inline while ≤ 256 changes and ≤ 1 MiB, otherwise staged chunks with a SHA-256 manifest (`:637-695,823-851`). The result is persisted for retries (`:852-860`).
- **Download chunk / ack** (`actions.ts:864-905`): a chunk read of an acknowledged or expired download is 404; ack marks it `acknowledged` with `expiresAt: 0` for cleanup and is idempotent.

Errors (`apps/api/src/sync/routes.ts:132-177`, `apps/api/src/sync/errors.ts`, messages from `serverSyncV4.ts` and `actions.ts`):

| Status | Body | When |
|---|---|---|
| 401 | `{ "error": "Unauthorized" }` | no valid token / guest |
| 400 | `{ "error": "Invalid sync request" }` | any `ZodError` (incl. a `syncVersion` other than 16) |
| 400 | `{ "error": <message> }` | `"Invalid database type"`, `"Database path and body differ"`, `"Invalid chunk sequence"`, `"Invalid sync chunk"`, `` `Unknown sync table: ${tableName}` ``, `"Too many sync chunks"` |
| 403 | `{ "error": "You have view-only access to this space", "code": "SPACE_READ_ONLY" }` | viewer (or guest) sends a chunk, or commits with `chunkCount > 0` |
| 403 | `{ "error": "Forbidden" }` | `DatabaseAccessDeniedError` (not a member; another user's user DB) |
| 404 | `{ "error": "Space not found" }` | space deleted, or unknown to the server and not in the caller's space list |
| 404 | `{ "error": <message> }` | `"Upload session not found"`, `"Sync upload session is not active"`, `"Chunk not found"`, `"Sync download session is not active"` |
| 409 | `{ "error": "Client cursor advanced in another sync session", "code": "SYNC_CLIENT_CURSOR_ADVANCED" }` | another session advanced this client's cursor |
| 409 | `{ "error": <message> }` | `"Too many active sync upload sessions for this client"`, `"Sync upload chunk checksum conflicts with retry"`, `"Sync upload session is not accepting new chunks"`, `"Sync upload session exceeds its byte limit"`, `"Sync upload session cannot be committed"`, `"Sync upload has too many chunks"`, `"Incomplete sync upload"`, `"Sync upload manifest does not match staged changes"` |
| 413 | `{ "error": "Sync request body is too large" }` | Fastify body limit |
| 422 | `{ "error": "A sync change timestamp is too far ahead of server time", "code": "SYNC_CLOCK_SKEW", "observedClock", "serverTimeMs", "maxFutureSkewMs" }` | clock > server time + 5 min, at stage or commit (`errors.ts:24-47`, `serverSyncV4.ts:154`) |
| 500 | `{ "error": "Internal server error" }` | anything else (details only in logs) |

Client handling: 404 on a resumed upload, or 409 with `SYNC_CLIENT_CURSOR_ADVANCED`, discards the frozen upload and starts over; other 409s stay errors (`apps/web/src/store/syncErrors.ts:90-97`, `docs/sync.md:595-601`).

**IWillDo:** changed. PLAN §3 has one endpoint, `POST /api/v1/sync`, with `{api_version, node, spaces: [{space_id, server_id, cursor, changes}]}` → per space `{server_id, cursor, changes since cursor}` plus memberships and profiles, one transaction per space, 403 for non-members, 400 for any invalid change. No sessions, chunks, manifests or checksums: a 2xx acks the outbox and re-sending is always safe. If request sizes ever need bounding, the fork's numbers (256 changes, 1 MiB) are a tested reference.

## 7. Recovery: server restore, client restore, lost responses

- Guarantee: "A restored server is not automatically authoritative for history that occurred after its backup: synchronized clients are recovery sources" (`docs/sync.md:36-55`). The per-client accepted cursor is part of the backup, so a restored server sees `serverHistoryLost` and asks for an **incremental** resend from its restored cursor; a full resend happens only when it has no cursor for that client (`docs/sync.md:218-230,352-372`). Resent clocks are not rejected for being ahead of the restored server (the skew check is against wall time, `docs/sync.md:115-119`).
- Client restored or lost a response: `serverAhead`; the server stays authoritative and never moves a cursor backward (`docs/sync.md:374-389`). A lost commit response is answered from the stored result (`actions.ts:507-509`).
- There is **no server identity** in the fork: `serverInstance.ts` only names the server's HLC actor. Detection relies on the client's claims (`expected*`) compared with the server's persisted per-client state.
- The 17 rules for future changes (`docs/sync.md:655-685`) include: never use HLC as the download cursor; never drop the `id` tie-breaker; never trust a higher covered cursor while the server is behind; never move a server cursor backward; never apply part of a logical batch; never acknowledge before commit; never suppress an echo without semantic equality; never discard tombstones; never clamp a received timestamp.

**IWillDo:** changed. PLAN §3 uses Idid's server identity (ADR 0004 Amendment 1): on a new `server_id` the device re-queues its full state, which is simpler than per-client cursors and covers the same restore case with a full instead of an incremental resend. PLAN adds a **dataset id** with no fork counterpart: on a new dataset the device discards its replica instead of re-sending.

## 8. Echo suppression and idempotency

- The commit response omits an uploaded change only when the canonical server state is semantically identical to the staged state (row, creation/deletion state, winning client, field clocks; `updatedAt` ignored); otherwise the canonical correction is returned, even when it predates the client's feed cursor. "Never suppress changes solely because `clientId` matches." (`docs/sync.md:522-539`, `actions.ts:455-473,697-751,786-814`).
- Every retry boundary is effect-idempotent: chunk identity `(uploadId, sequence)`, manifest check at commit, stored commit result, semantic merge comparison, checksummed download chunks, atomic apply + revision advance, idempotent ack, max-merged lifecycle clocks (`docs/sync.md:541-561`).

**IWillDo:** kept as invariants (PLAN §3: "re-push is idempotent", "merge is commutative and associative"). Echo suppression is an optimisation PLAN does not require; returning the caller's own winning changes is harmless.

## 9. Versioning

```ts
// apps/slices/src/common/syncProtocol.ts:1-38
export const CURRENT_SYNC_VERSION = 16;
export const MIN_SUPPORTED_SYNC_VERSION = 16;
export const MAX_SUPPORTED_SYNC_VERSION = 16;
export const SYNC_VERSION_UNSUPPORTED = "SYNC_VERSION_UNSUPPORTED";
// UnsupportedSyncVersionError message:
// "This app version can no longer sync. Update Will Be Done to continue."
```

- "A new synced table always needs a version bump"; versions 5–16 are listed with what each added (16: task/template `assignee`, project `defaultAssignee`, member profile name and colour) (`docs/sync.md:8-34`).
- The session schema requires `syncVersion: z.literal(16)` (`syncV4.ts:46`), so an old client's session gets **400 `Invalid sync request`**. The structured version error is raised only by the WebSocket subscription: `TRPCError PRECONDITION_FAILED` with `data.syncVersion = { code: "SYNC_VERSION_UNSUPPORTED", received, minimum, maximum }` (`apps/api/src/syncVersion.ts:7-18`, `apps/api/src/trpc.ts:104-119`), on which the client stops syncing and shows "update required" (`apps/web/src/store/syncer.ts:300-306,358`).
- `migrateSyncV4Clocks` canonicalizes legacy clocks once per DB, flagged by `syncV4ClocksMigrated` (`apps/slices/src/common/syncV4Migration.ts:21-86`).
- Browser channel names embed the version: `` `${channel}-v${CURRENT_SYNC_VERSION}-${clientId}` `` (`apps/web/src/store/syncCompatibility.ts:9-12`).

**IWillDo:** changed. `api_version` in the request (PLAN §3). With four shells released together, a single supported version plus a clear "update required" response is the reference behaviour worth copying.

## 10. Authorization and membership during sync

`prepare()` (`apps/api/src/sync/routes.ts:43-101`):
- User DB: only its owner (`userId === dbId`), else 403 (`apps/api/src/services/databaseAccess.ts:91-96`).
- Space DB: `getSpaceRole` (`databaseAccess.ts:33-75`): a member row in main → its role; a deleted space → 404 `Space not found`; a space registered to another user → 403; an unregistered space must be in the caller's own `spaces` list (created offline), else 404, and is then **registered with the caller as owner** (`resolveSpaceRole({ register: true })`).
- Writes: chunk PUT always counts as a write; commit counts as a write only when `chunkCount > 0`, rechecked at commit ("the member may have lost write access since staging chunks"); viewers sync with empty uploads (`routes.ts:192-220`, `databaseAccess.ts:98-99`, `canWrite = role !== "viewer"` at `apps/slices/src/user/tables.ts:29`).
- Guests (public links, `x-share-token`): read-only, their table map omits `member_profiles`, `agent_profiles`, `external_calendars`, `external_events` (`routes.ts:62-84`, `apps/api/src/sharing/guests.ts:17-24`, `docs/sync.md:644-649`).

**IWillDo:** changed. Two roles, both can write (PLAN §3 Space; viewer and guest links are cut, PLAN §0). Non-member → 403. Spaces are created on the server, so the "register on first sync" path goes away.

## 11. Live updates

- Server: an `afterChange` hook on every syncable table publishes at most one notification per microtask, `NotificationData = { dbId, dbType, timestamp: Date.now() }` (`apps/api/src/db/db.ts:238-267`, `apps/api/src/subscriptionManager.ts:13-17,441-443`). The bus is in-memory or Redis (`WBD_SYNC_NOTIFICATIONS_BACKEND`, channel `` `${prefix}:${dbType}:${encodeURIComponent(dbId)}` ``, default prefix `wbd:sync:v1`) (`subscriptionManager.ts:41-71,401-403,459-470`, `apps/api/src/env.ts:50-62`).
- Transport: tRPC subscription `onChangesAvailable` over WebSocket at `/api/trpc` (`apps/api/src/server.ts:148-161`), input `{ dbId, dbType: "user"|"space", syncVersion?: int, shareToken?: string(1..128) }`; the token rides in the URL query `?token=` (`apps/api/src/trpc.ts:87-95`). Access is checked before the subscription starts, and re-authorized before each notification is yielded (`apps/api/src/appRouter.ts:209-278`, `docs/sync.md:140-154`).
- The notification is "only a wake-up hint. It carries no authoritative cursor and may be duplicated or lost" (`docs/sync.md:145-147`). On `Started` the client wakes at most once per 10 s (`SUBSCRIPTION_START_WAKE_MS`), delaying rather than dropping (`apps/web/src/store/syncer.ts:67,315-346`); a failed subscription is retried only after the next completed session (`syncer.ts:386-392,423-425`).

**IWillDo:** changed transport, same semantics. SSE `GET /api/v1/events` carrying a hint that names the space and its new `seq`; mobile listens only in the foreground (PLAN §1 "Live updates").

## 12. Client syncer (browser)

`apps/web/src/store/syncer.ts`:

```ts
const SYNC_POLL_INTERVAL_MS = 60000;           // :65
const SYNC_START_DELAY_MS = 2000;              // :66
const SUBSCRIPTION_START_WAKE_MS = 10_000;     // :67
const SYNC_REQUEST_TIMEOUT_MS = 5 * 60_000;    // :68
const SYNC_UPLOAD_TIMEOUT_MS = 30 * 60_000;    // :69
const SYNC_SESSION_STALE_MS = 24 * 60 * 60 * 1000; // :70
```

- **Triggers** (all feed one `Queue.sliding(1)` of wake-ups, so wakes coalesce; a wake during a session starts another session right after, `:109-111,398-447`):
  - every durable local write (`onPersisted`, `apps/web/src/store/localPersistQueue.ts:142-145`, `apps/web/src/store/storeRegistry.ts:125-128`); there is **no debounce**, only coalescing;
  - an applied cross-tab merge (`storeRegistry.ts:121`);
  - `visibilitychange` to visible, `online`, `focus` (`syncer.ts:176-180`);
  - server notifications (`:348-363`);
  - a 60 s poll outside development (`:796-807`);
  - after a 404 on a space session, the next completed user-DB sync (a space created offline reaches the server through user sync) (`:436-446,798-802`, `docs/sync.md:169-175`).
  - The first session waits 2 s unless the app waits on an initial sync (`:394-396`).
- **Session** (`syncer.ts:515-794`): resume a pending frozen upload or handshake → `calibrate(serverTimeMs)` → `recordSyncV4Handshake` (`serverConfirmedClient*`, `serverConfirmedAppliedRevision`, `apps/web/src/store/syncActions.ts:353-368`) → freeze every change after `uploadFromCursor` into local chunk rows in one transaction (`syncActions.ts:96-245`; errors `"Sync snapshot exceeds the chunk-count limit"`, `"Sync snapshot exceeds the session byte limit"`, `"A sync change exceeds the upload byte limit"`) → PUT chunks → commit → stage the download (verify each chunk's and the manifest's SHA-256: `"Sync download chunk checksum mismatch"`, `"Sync download manifest checksum mismatch"`) → apply → ack a staged download.
- **Apply does not merge** (`syncActions.ts:370-475`): if any local change is newer than `acceptedClientCursor`, the apply is skipped, both transfers discarded and a new session forced (`:396-407`, `syncer.ts:770-779`). Otherwise the server's canonical rows overwrite or delete local rows, and each received record is re-stamped `updatedAt = nextClock()`, `clientId = own`; these receipt records advance `localCoveredClientCursor`, so the next handshake skips them (`syncActions.ts:409-454`).
- Handshake state sent (`syncActions.ts:65-94`): `expectedAcceptedClientCursor = serverConfirmedClient*`, `coveredClientCursor = localCoveredClient*`, `appliedServerRevision = lastServerAppliedRevision ?? 0`, `expectedAcknowledgedServerRevision = serverConfirmedAppliedRevision ?? 0`.
- Local transfer tables `client_sync_upload_sessions_v4`, `client_sync_upload_chunks_v4`, `client_sync_download_sessions_v4`, `client_sync_download_chunks_v4` (`apps/web/src/store/syncV4Tables.ts:3-52`); stale ones are dropped after 24 h (`syncer.ts:519-524`).
- **Failures**: no backoff. A failed session sets status `error` and waits for the next trigger (wake or 60 s poll) (`syncer.ts:426-446`). User-facing messages (`apps/web/src/store/syncErrors.ts:33-51`): `"You can only view this space, so changes made here can't be saved."` (`SPACE_READ_ONLY`), `"You no longer have access to this space."` (403), `"Sign in again to resume syncing."` (401), `` `The server could not complete sync (${status}).` ``, `"Could not reach the server. Sync will retry automatically."`, otherwise `"Sync could not finish. It will retry automatically."`.
- **Status** phases: `waiting`, `connecting`, `preparing`, `uploading` (with `{completed,total}` chunk progress), `committing`, `downloading`, `applying`, `synced`, `error`, `update-required`, labelled e.g. `"Waiting to sync"`, `"Sending changes"` (`apps/web/src/store/syncStatus.ts:4-24`, set in `syncer.ts:405-431,573,619-622,652,674,761`; `docs/sync.md:177-190`).
- **Tabs**: one leader per database runs the loop (elected with the `broadcast-channel` package's `createLeaderElection`, `apps/web/src/services/browserLive.ts:2`), followers forward `request-sync` and mirror status (`syncer.ts:229-238,264-273,365-377`, `docs/sync.md:185-195`). Committed local changesets are broadcast to other tabs, which merge them with the `cross-tab` and `skip-sync` traits (`docs/sync.md:250-327`, `localPersistQueue.ts:128-160`). Pending local writes are flushed on `beforeunload`, `pagehide`, hidden (`localPersistQueue.ts:113-126`).

**IWillDo:** changed. PLAN §3 triggers: 2 s debounce after local edits, foreground, SSE hint, periodic (WorkManager / BGAppRefresh / desktop timer), manual. Two fork lessons transfer to the desktop shared replica (PLAN §1, several processes on one `replica.db`): pair a record's clocks with its row from one snapshot, and stamp an edit after the clocks of the record it overwrites (`docs/sync.md:268-316`, `syncChangeHooks.ts:36-45`). The fork's "apply only if nothing local changed since the freeze, else retry" is also a simple way to avoid merging on the device.

## 13. Validation of incoming changes

What the fork checks:
- Shape only: `ChangesetArray` (zod: `row` is a record of primitives with a string `id`; `change` fields as in §6) (`changes.ts:882-914`; the browser uses the equivalent `changesetArraySchema`, `apps/web/src/store/syncValidators.ts:23-46`).
- Known table name; chunk size 1..256 changes and ≤ 1 MiB; checksum; HLC ≤ server time + 5 min (§6).
- Entry `taskId` immutability and one live entry per task (§4.7).

What it does **not** check on the server: column types against the table schema, string lengths, date formats, order-token syntax, RRULE syntax, unknown columns. `runtimeRowsValidation` is on only under `NODE_ENV` `development`/`test`, and "the production API runs without NODE_ENV" (`apps/slices/src/builders.ts:3-11`). A bad row is accepted and merged.

**IWillDo:** changed. PLAN §3: "Validation bounds every field (lengths, dates 1900–2199, RRULE parse, order keys, HLC drift ≤ 1 day, ids). One invalid change rejects the whole request with 400." (The fork's rejection unit is also all-or-nothing: a chunk, and the commit.)

## 14. Maintenance

Every 15 min, and once on server ready, for every **loaded** DB (`apps/api/src/sync/routes.ts:41,107-130`, `apps/api/src/sync/maintenance.ts:21-66`):
- space DBs: `purgeExpiredTrash({ now: Date.now() })` ("Browsers purge too; this covers spaces used only through the API") (`maintenance.ts:27-30`);
- `cleanupExpiredSyncSessions` in passes of `CLEANUP_ROW_BUDGET = 10_000` rows, at most `CLEANUP_PASS_LIMIT = 100` passes, under `skip-sync` (`maintenance.ts:7-8,38-51`, `actions.ts:907-974`);
- staging byte metrics logged as `"Sync v4 staging metrics updated"`; a failing DB logs `"Sync v4 maintenance failed for database"` and the loop continues.

**IWillDo:** the trash purge is kept as a server job (PLAN §2 `server`: "jobs (recurring generation, trash purge)"); there is no staging to clean. Note the fork purges only DBs that happen to be loaded in memory.

## 15. Tests that pin this behaviour

`apps/slices/src/common/{hlc,changes,changes.property,syncProtocol,syncV4Migration}.test.ts`, `apps/slices/src/space/entryMerge.test.ts`, `apps/api/src/sync/{actions,routes,maintenance}.test.ts`, `apps/api/src/{syncVersion,serverInstance,subscriptionManager}.test.ts`, `apps/api/src/services/syncNotifications.test.ts`, `apps/web/src/store/{syncer,syncActions,syncClock,crossTabChanges,syncCompatibility}.test.ts`. The merge property tests run `numRuns: Number(process.env.PROPERTY_RUNS ?? 200)` (`apps/slices/src/common/changes.property.test.ts:59`); `docs/sync.md:687-695` lists what every sync change must test. Per-test port status is in `docs/test-port.md`.

## Differences from PLAN.md

1. **Entries vs composite registers.** The fork models the day and the stash as separate rows (`daily_entries`, `stash_entries`, each with its own id and `orderToken`, one live row per task enforced by `entryMerge.ts`). PLAN §3 makes `day` and `stash` composite registers on the task. Equivalent for concurrent schedules ("latest wins"); the importer maps each live entry to the task's register.
2. **Trash and tombstones.** The fork deletes the task row (tombstone in `changes`) and keeps a JSON snapshot in `trashed_tasks`; restore re-inserts, which bumps `restoredAt` and starts a new incarnation. PLAN §3 uses a `trashed_at` register and a later permanent `deleted` tombstone with no resurrection.
3. **Restore detection.** The fork has no server identity; it detects a restored server from per-client cursors persisted in the backup and resends incrementally. PLAN §3 uses `server_id` (full re-queue) plus a dataset id, which the fork doesn't have.
4. **Transport.** Fork: a session, chunk PUTs, commit, staged downloads, ack, under `/api/sync/v4/:dbType/:dbId`, one DB per request, with user and space DBs synced separately. PLAN: one `POST /api/v1/sync` carrying all spaces, with memberships and profiles in the response.
5. **Live updates.** Fork: tRPC over WebSocket with the token in the URL. PLAN: SSE `GET /api/v1/events` with `{space, seq}`.
6. **Validation.** Fork: shape, table, checksum and +5 min future skew only; no field bounds in production. PLAN: field bounds and ±1 day drift, 400 on any invalid change.
7. **Concurrent creation of one id.** Fork: `rivalCreations` set, "edit beats creation default". PLAN: deterministic stamps on generated instances. The contract has to state the stamp rule (see the open questions).
8. **Rich text.** Fork: Yjs CRDT union. PLAN: Markdown LWW (deviation `plan-1`).
9. **Roles.** Fork: viewers sync read-only (`SPACE_READ_ONLY`), and guests via `x-share-token`. PLAN: owner and member both write; guests cut.
10. **Spaces.** Fork: a space can be created offline in the user DB and is registered to its creator on first sync. PLAN: a space is a server entity.
11. **Client apply.** Fork devices never merge downloads: they overwrite with server canonical state and defer the apply if anything changed locally since the freeze. PLAN §3 doesn't say; Idid's device merge applies unless the contract adopts the fork's approach.
12. **Triggers.** Fork: no debounce (coalescing wake queue, 2 s initial delay, 60 s poll). PLAN: 2 s debounce.
13. **Log granularity.** Fork feed: newest revision per entity (upsert by change id). PLAN: newest per register. Both satisfy "a pull from 0 is exactly the state".

## Open questions

1. **Generated-instance stamps (PLAN §3 "IDs").** What exact stamp makes a generated recurring instance lose to any real edit on every replica? The fork needs `rivalCreations` plus `UNKNOWN_CREATION_CLOCK` for this. A fixed minimum stamp (physical 0, a reserved node id) is the simplest equivalent, but two generators must then write byte-identical values or the value tie-break decides (the fork breaks ties with `JSON.stringify` order, `changes.ts:813-817`).
2. **Cursor tie-break collation.** The fork orders client cursors with `changeId.localeCompare` (`syncV4.ts:32`) while HyperDB indexes order by its own sort keys. Locale collation and binary order can disagree for ids with mixed case or punctuation. IWillDo should specify byte order everywhere.
3. **Engine of the live Ido.** Confirm that the live stack runs `WBD_DB_ENGINE=sqlite` (the default) so `/mnt/fast/ido` holds `main-main.sqlite`, `user-*.sqlite`, `space-*.sqlite` (+ `-wal`). S4's harness image can confirm this without touching BBS.
4. **Server-owned rows uploaded by clients.** The fork merges client uploads into server-owned tables (`member_profiles`, `agent_profiles`) for backup recovery. In IWillDo, should profile registers be server-only, with client writes rejected (400)? This fits PLAN's validation rule better.
5. **Agent tokens on the sync endpoint.** The fork accepts any valid bearer token on sync routes, agent tokens included (`authentication.ts:34-73`, no agent check in `routes.ts:85-90`). PLAN §4 restricts agent tokens to `/api/mcp` and the REST subset. Confirm that `POST /api/v1/sync` and SSE must reject them.
6. **Purging unloaded spaces.** The fork's server-side trash purge runs only for DBs loaded in memory (`maintenance.ts:25`), so a space nobody opened since the restart is purged only by browsers. IWillDo's job should cover every space. Expected, but worth a test.
