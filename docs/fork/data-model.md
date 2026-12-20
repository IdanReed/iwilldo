# Fork data model

Paths are relative to `~/local/projects/Ido` @ `251ba447` unless prefixed with a package name. `hyperdb` means the npm package `@will-be-done/hyperdb@0.15.0` (`node_modules/.pnpm/@will-be-done+hyperdb@0.15.0_…/node_modules/@will-be-done/hyperdb/dist/`).

This document lists every HyperDB table the kept features use, with every field, the defaults new rows get, the invariants, the ID schemes and the database file each table lives in. Fields and tables that exist only for cut features (PLAN §0) are listed in [§7](#7-cut-features-what-the-importer-archives) so the importer can archive them. Behaviour (moves, recurrence, trash, sync) is in the sibling documents; this one is the storage shape.

## 1. Database files and physical layout

### 1.1 Files

The server opens one SQLite file per logical database, named `<dbType>-<dbId>.sqlite` in `WBD_DB_PATH` (`apps/api/src/db/db.ts:77-83`):

| File | `dbType` / `dbId` | Holds | Opened by |
|---|---|---|---|
| `main-main.sqlite` | `main` / `main` | accounts, tokens, agents, the `dbs` registry, sharing (members, invites, public links), backup bookkeeping, OAuth flows, email challenges, calendar sources, daily backgrounds | `getMainHyperDB` (`apps/api/src/db/db.ts:166-203`, tables loaded at `:174-189`) |
| `user-<userId>.sqlite` | `user` / the user's id | the user's **space list** (`spaces`) plus sync bookkeeping | `userDBConfig(userId)` (`apps/api/src/db/configs.ts:20-33`; called with the user id at `apps/api/src/services/spaces.ts:28`, `apps/api/src/services/databaseAccess.ts:56`) |
| `space-<spaceId>.sqlite` | `space` / the space id | all domain rows of one space plus derived and sync tables | `spaceDBConfig(spaceId)` (`apps/api/src/db/configs.ts:35-75`) |

- Pragmas on every file: `journal_mode=WAL`, `synchronous=NORMAL`, `journal_size_limit=6144000`, `foreign_keys = ON`, `busy_timeout=5000` (`apps/api/src/db/db.ts:88-92`). A dump must include the `-wal` file or be checkpointed first.
- Other engines (`turso-cloud`, `tursod`) use the same `${dbType}-${dbId}` names remotely (`apps/api/src/db/db.ts:124-154`); cut (PLAN §0).
- **A deleted space keeps its file.** Deleting sets `dbs.deletedAt` and removes members, invites and the public link, but the `space-<id>.sqlite` file stays (`apps/api/src/sharing/actions.ts:432-453`, `apps/api/src/sharing/service.ts:416-436`). The importer must skip spaces whose `dbs` row has `deletedAt`.

### 1.2 HyperDB physical layout

Every HyperDB table is one SQLite table named after `defineTable`'s first argument:

```sql
CREATE TABLE IF NOT EXISTS <tableName> (
  id TEXT PRIMARY KEY,
  data TEXT NOT NULL
  [, <one BLOB sort-key column per physical index>]
)
```

(`hyperdb` `dist/sqlite-common-YBFtp0gw.js:435-445`; indexes are partial `CREATE [UNIQUE] INDEX … WHERE <col> IS NOT NULL` at `dist/sqlite-common-YBFtp0gw.js:446-455`.) `data` is the row object as JSON text. Schema signatures live in `_hyperdb_schema_metadata(table_name, signature, verified_schema_version)` (`:201`, `:244-246`). The sort-key BLOB columns are an encoding detail; **the importer only needs `id` and `data`**.

JSON conventions inside `data`:

- **Optional fields are absent, never `undefined`.** Code spreads `{}` when a value is missing (e.g. `apps/slices/src/traits/currentUser.ts:37-45`, `apps/slices/src/space/tasks.ts:530-543`). `v.optional(v.union(X, v.null()))` therefore has three states: absent, `null`, value. For `assignee` the difference is load-bearing ([§4.6](#46-tasks-tasks-type-task)).
- `type` is a string discriminator on every synced domain table (`"task"`, `"template"`, `"project"`, …); derived and sync tables have none.
- Timestamps in **space** tables are Unix milliseconds (`number`); in **main** and **user** tables they are ISO-8601 strings, except `space_members.createdAt`, `space_invites.createdAt/expiresAt` and `dbs.deletedAt`, which are numbers (`apps/api/src/sharing/tables.ts:18,35-36`, `apps/api/src/slices/tables.ts:51-52`).
- Rows are physically deleted on delete (`deleteRows`); deleted ids survive only as tombstones in `changes` (see `sync.md`) and, for trashed tasks, as snapshots in `trashed_tasks`.

### 1.3 Which table lives where

Space DB (`apps/api/src/db/configs.ts:39-50`):

| Table | Kind | Kept? |
|---|---|---|
| `project_folders`, `projects`, `project_sections`, `tasks`, `task_templates`, `checklist_items`, `daily_lists`, `daily_entries`, `stash_entries`, `trashed_tasks` | synced domain | kept |
| `member_profiles`, `agent_profiles` | synced, server-owned | kept |
| `notes`, `mindmaps`, `mindmap_nodes`, `attachments`, `item_attachments`, `comments`, `external_calendars`, `external_events` | synced domain | **cut** (archive) |
| `project_section_task_stats`, `scheduled_todo_tasks`, `daily_task_counts`, `search_tokens`, `search_docs`, `search_stats` | derived, never synced | ignore |
| `space_migrations` | migration markers | ignore (but see §1.4) |
| `changes`, `syncState`, `server_sync_state_v4`, `server_client_sync_state_v4`, `server_change_feed_v4`, `sync_upload_sessions_v4`, `sync_upload_items_v4`, `sync_upload_chunks_v4`, `sync_download_sessions_v4`, `sync_download_chunks_v4` | sync metadata | ignore (see `sync.md`) |
| `attachment_sweep_marks` | attachment GC | **cut** |

The synced tables in dependency order, as the server applies them (`apps/api/src/db/configs.ts:52-73`): `project_folders`, `projects`, `project_sections`, `daily_lists`, `mindmaps`, `tasks`, `task_templates`, `notes`, `attachments`, `item_attachments`, `checklist_items`, `comments`, `daily_entries`, `stash_entries`, `mindmap_nodes`, `trashed_tasks`, `external_calendars`, `external_events`, `member_profiles`, `agent_profiles`. The importer can read in the same order.

User DB (`apps/api/src/db/configs.ts:20-33`): `spaces` (the only user-syncable table, `apps/slices/src/user/spaces.ts:138`), `changes`, `syncState`, the `server_*_v4` tables.

Main DB (`apps/api/src/db/db.ts:174-189`): `account_email_challenges`, `account_email_outbox` (`apps/api/src/email/tables.ts:8,25`), `google_auth_flows` (`apps/api/src/google/tables.ts:3`), `calendar_sources` (`apps/api/src/calendars/tables.ts:14`), `users`, `tokens`, `agents`, `dbs` (`apps/api/src/slices/tables.ts`), `space_members`, `space_invites`, `space_public_links` (`apps/api/src/sharing/tables.ts:58`), `backup_state`, `backup_tier_state`, `backup_file`, `daily_background` (`apps/api/src/dailyBackground/tables.ts:4`).

### 1.4 Legacy shapes and open-time migrations

Opening a space DB runs storage migrations first (`apps/api/src/db/db.ts:156-159` → `migrateLegacySpaceStorage`, `apps/slices/src/space/spaceStorageMigrations.ts:38-46`), then derived-table rebuilds, `createInboxIfNotExists` and creator backfill (`apps/api/src/db/db.ts:388-401`). A space file the 0.17 server has never opened may still hold:

- `project_categories` (type `"projectCategory"`) instead of `project_sections`, and `projectCategoryId` on tasks/templates (`apps/slices/src/space/projectSectionStorageMigration.ts:18-20,30-43,98-108`). Migration id `project-section-storage-v1`.
- `task_projections` (type `"projection"`) / `stash_projections` (type `"stashProjection"`) instead of `daily_entries` / `stash_entries`, where the entry's `id` **was** the task id (`apps/slices/src/space/entryStorageMigration.ts:20-46`). Migration id `entry-storage-v1`.
- Entries without `taskId`. The identity migration (`entry-identity-v2`) rewrites each to `id = uuidv5("<dailyEntry|stashEntry>-identity-v2/<oldId>", spaceId)`, `taskId = <oldId>` (`apps/slices/src/space/entryStorageMigration.ts:199-300`, the uuidv5 at `:227-228`).

The importer should either require every space file to have been opened by the fork server (all three ids present in `space_migrations`) or apply the same three rewrites itself.

## 2. Conventions shared by domain rows

- **Creator attribution.** `createdBy` (user id) and `createdByAgent` (agent id) come from the `currentUser` trait set per request (`apps/slices/src/traits/currentUser.ts:12-17,37-45`); absent in migrations, server merges and demo mode (`:25`). Conversions keep the source's creator (`keepCreatedBy`, `:47-54`); copies drop it (`withoutCreator`, `:56-61`). Tables with these fields: tasks, task_templates, projects, project_sections, checklist_items (and the cut notes, mindmaps, mindmap_nodes, attachments, comments). **Folders have none** (`apps/slices/src/space/tables.ts:159-166`). Rows written before attribution get backfilled with the space owner on open (`apps/api/src/db/db.ts:399`; tables listed at `apps/slices/src/space/creatorBackfill.ts:25-35`, missing `createdBy` set to the owner at `:50-58`).
- **Rich-text pairs.** `title`/`content` on tasks and templates, and `content` on checklist items, are stored twice: a Markdown string and a base64 Yjs doc (`titleDoc`, `contentDoc`) (`apps/slices/src/space/tables.ts:12-15,63,100,324-326`). "The doc is the source of truth once it exists. The text is always re-derived from it" (`docs/rich-text.md:14-16`), so **the Markdown text fields are always current and the importer reads them, dropping the docs**. Titles are the `title` kind: one inline Markdown line, so a title can carry inline marks such as `**bold**` or links (`docs/rich-text.md:76-78`). Text may embed attachments as `![name](wbd-attachment:<id>)` (`docs/rich-text.md:89-91`).
- **Undo-ignored fields** (`.with(undoIgnore())`): `title`, `content`, the docs, `coverAttachmentId` on items; `content`/`contentDoc` on checklist items (`apps/slices/src/space/tables.ts:23-27,73-76,314-315`). See `trash-search-undo.md`.
- **Order tokens** are `orderToken: string` fractional-index keys from `fractional-indexing-jittered@1.0.0` (`generateJitteredKeyBetween`, imported e.g. at `apps/slices/src/space/projectTree.ts:11-14`); `""` in the `default*` placeholder rows. Scheme and tie-breaking: `ordering-and-moves.md`.

## 3. IDs

| What | Scheme | Source |
|---|---|---|
| Domain rows (tasks, templates, projects, sections, folders, checklist items, entries) | `uuidv7()` from `uuidv7@1.2.1`, unless the caller passes an id | `apps/slices/src/space/` + `tasks.ts:301`, `taskTemplates.ts:517`, `projects.ts:340`, `projectSections.ts:331`, `projectTree.ts:457`, `checklistItems.ts:160`, `dailyEntries.ts:541`, `stashEntries.ts:468` |
| Spaces | `uuidv7()`, created client-side in the user DB, registered on the server at first access | `apps/slices/src/user/spaces.ts:50`; `apps/api/src/services/databaseAccess.ts:53-72` |
| Users | `uuidv7()` | `apps/api/src/slices/authSlice.ts:107` |
| Agents | `uuidv7()` | `apps/api/src/slices/agentsSlice.ts:70` |
| User API tokens | `uuidv7()`; **the token row's `id` is the bearer secret itself** | `apps/api/src/slices/authSlice.ts:120,155` |
| Agent tokens | `crypto.randomUUID()` (v4), deliberately not v7; also the bearer secret | `apps/api/src/slices/agentsSlice.ts:71-78` |
| Space members | `` `${spaceId}:${userId}` `` | `apps/api/src/sharing/actions.ts:45`, `apps/api/src/sharing/tables.ts:13` |
| Member/agent profiles | the user id / the agent id | `apps/slices/src/space/tables.ts:626-627,645-646` |
| Derived rows | stats: section id; scheduled todo: task id; daily counts: `yyyy-MM-dd` | `apps/slices/src/space/tables.ts:247-278` |

**Deterministic ids** use uuidv5 (`uuid@13.0.2`) with **the space id as the namespace** and `"<objectType>/<identifier>"` as the name (`apps/slices/src/traits/dbId.ts:24-40`, the call at `:38`). The namespace comes from the `dbIdType` trait the server sets on every DB (`apps/api/src/db/db.ts:118-121`).

| Row | Name string | Source |
|---|---|---|
| Inbox project | `"project/inbox"` | `apps/slices/src/space/projects.ts:151-157` |
| Inbox section | `"projectCategory/inbox"` (historical namespace kept after the rename) | `apps/slices/src/space/projectSections.ts:95-103` |
| Daily list of a date | `"dailyList/<yyyy-MM-dd>"` | `apps/slices/src/space/dailyLists.ts:272-286` |
| Recurring instance | `"task/<templateId>_<epoch>"`, `epoch` the occurrence's millisecond epoch in decimal, also stored as `templateDate`; for daily-or-coarser rules `Date.UTC(y, m-1, d)` of the local occurrence date, e.g. `"task/<tid>_1772582400000"` for 2026-03-04 (`recurrence.md` §4.1) | `apps/slices/src/space/taskTemplates.ts:75-84,92-109` |
| Migrated entries | `"<dailyEntry|stashEntry>-identity-v2/<oldId>"` | `apps/slices/src/space/entryStorageMigration.ts:227` |

Example: the inbox project of space `S` is `uuidv5("project/inbox", S)`. Daily **entries** and stash entries are *not* deterministic (uuidv7, `apps/slices/src/space/dailyEntries.ts:541`, `stashEntries.ts:468`); uniqueness per task is an index invariant instead ([§4.9](#49-daily-entries-daily_entries-type-dailyentry)).

## 4. Kept entities

Field tables: **Type** is the HyperDB validator; **New row** is the value the creating action writes when the caller gives none.

### 4.1 Spaces (user DB `spaces`, type `"space"`) and the registry (main DB `dbs`)

A space has no row of its own in its space DB. It is a row in **each member's** user DB plus a registry row in the main DB.

`spaces` (`apps/slices/src/user/tables.ts:6-22`):

| Field | Type | Notes |
|---|---|---|
| `id` | string | the space id = the space DB's `dbId` |
| `type` | `"space"` | |
| `name` | string | per member: "Members name a space in their own list; the owner's name is the one shown to people who have not joined yet" (`apps/api/src/sharing/service.ts:55-74`, fallback `"Shared space"` at `:73`). New members get the owner's name (`putSpaceInList`, `:79-94`). |
| `role` | optional `"owner"\|"admin"\|"editor"\|"viewer"` | "Absent on spaces created before sharing, which their creator owns. The server writes it" (`apps/slices/src/user/tables.ts:10-19`); `spaceRoleOf` defaults absent to `"owner"` (`apps/slices/src/user/tables.ts:27-28`) |
| `createdAt`, `updatedAt` | ISO string | |

Role predicates: `canWrite = role !== "viewer"`, `canManage = owner || admin` (`apps/slices/src/user/tables.ts:29-31`).

`dbs` (`apps/api/src/slices/tables.ts:47-54`): `id` (space or user id), `type` `"user"|"space"`, `userId` (for a space: its **creator/owner**), `deletedAt?: number` ("Set when a space is deleted; the row stays so no one can register it again"). A space is registered, and its owner's `space_members` row inserted, lazily on first server access (`resolveSpaceRole`, `apps/api/src/sharing/actions.ts:181-210`; `getSpaceRole`, `apps/api/src/services/databaseAccess.ts:33-75`). So a legacy space may have a `dbs` row but no `space_members` row until it is next opened: the importer should treat `dbs.userId` as the owner when no owner member exists.

### 4.2 Members, invites (main DB)

`space_members` (`apps/api/src/sharing/tables.ts:12-21`): `id` = `` `${spaceId}:${userId}` ``, `spaceId`, `userId`, `role` (`"owner"|"admin"|"editor"|"viewer"`, `apps/api/src/sharing/tables.ts:3-8`), `createdAt: number`. Indexes `bySpaceId [spaceId, createdAt]`, `byUserId`.

`space_invites` (`apps/api/src/sharing/tables.ts:24-43`): `id`, `spaceId`, `email` (normalized), `role` (`"admin"|"editor"|"viewer"`), `tokenHash`, `token?` (kept in clear "so managers can copy the link again"), `invitedBy`, `createdAt: number`, `expiresAt: number` (`createdAt + INVITE_TTL_MS`, `INVITE_TTL_MS = 7 * 24 * 3_600_000`, `apps/api/src/sharing/actions.ts:29,272`), `acceptedBy?`. Behaviour: `assignees-and-members.md`.

IWillDo: PLAN §3 keeps members with roles `owner`/`member`; admin, editor and viewer all become `member` (PLAN §3 Migration). Pending fork invites are email/token based; PLAN §4 invites by Authentik username, so open fork invites likely don't carry over (open question).

### 4.3 Users, tokens, agents (main DB)

`users` (`apps/api/src/slices/tables.ts:3-22`):

| Field | Type | Kept? |
|---|---|---|
| `id` | string (uuidv7) | kept |
| `email` | string | kept (identity fallback) |
| `normalizedEmail` | optional string, `email.trim().toLowerCase()` (`apps/api/src/slices/authSlice.ts:26`) | kept for matching |
| `googleSubject` | optional string: **the OIDC `sub`** (validated `z.string().min(1).max(255)`, `apps/api/src/google/oidcProvider.ts:17`; stored at `apps/api/src/google/actions.ts:151,280,298`) | kept: maps users by subject (PLAN §3) |
| `googleEmail` | optional string | ignore |
| `displayName` | optional string: "The name … other space members see on assigned tasks; absent until set, when the name is the email's local part" (`apps/api/src/slices/tables.ts:13-15`) | kept |
| `color` | optional string, a `projectColors` key (`apps/api/src/slices/tables.ts:16`) | kept |
| `password`, `emailVerifiedAt` | optional | **cut** |
| `createdAt`, `updatedAt` | ISO string | |

`tokens` (`apps/api/src/slices/tables.ts:24-34`): `id` (**the bearer token in clear**; looked up by `id` from `Authorization: Bearer <token>`, `apps/api/src/services/authentication.ts:39-60`, `apps/api/src/slices/authSlice.ts:72-81,172-209`), `userId`, `createdAt`, `lastUsedAt?`, `lastUsedIp?`, `lastUsedUserAgent?` (written at most every `TOKEN_USAGE_WRITE_INTERVAL_MS = 5 * 60 * 1000`, `authSlice.ts:170`), `agentId?` ("Set on an AI assistant's token; its MCP writes record the agent"). IWillDo: PLAN §3 carries agent tokens over hashed: the importer computes SHA-256 of `tokens.id` for rows with `agentId`. Plain user API tokens (no `agentId`) are web/API session tokens; whether they carry over is an open question (PLAN §4 accepts only agent tokens for MCP/REST).

`agents` (`apps/api/src/slices/tables.ts:36-45`): `id` (uuidv7), `userId` (the user it acts for), `name`, `createdAt`, `deletedAt?` ("Deleting one revokes its tokens but keeps the row, so what it created stays named"; `deleteAgent`, `apps/api/src/slices/agentsSlice.ts:85-107`). An agent is "connected" only while it has a token (`apps/api/src/slices/agentsSlice.ts:34-37`).

### 4.4 Member and agent profiles (space DB, server-owned)

Both registered with `{ serverOwned: true }`: "Synced to clients but written only by the server; backups skip them" (`apps/slices/src/space/syncMap.ts:8,11-20`).

`member_profiles` (type `"memberProfile"`, `apps/slices/src/space/tables.ts:620-637`): `id` = user id, `email`, `name?` ("Absent on rows written before names; clients fall back to the email"), `color?` (a `projectColors` key). Written on every sync session and v1 request when changed, with `name = user.displayName ?? defaultMemberName(email)` (`apps/api/src/sharing/memberProfiles.ts:14-38`), where `defaultMemberName = email.split("@")[0] || email` (`apps/slices/src/space/memberProfiles.ts:13-14`); also pushed to every live space on a profile change (`apps/api/src/services/profile.ts:61-84`). So a profile exists only for users who have synced or used the API in that space.

`agent_profiles` (type `"agentProfile"`, `apps/slices/src/space/tables.ts:639-654`): `id` = agent id, `userId`, `name`. Upserted on every MCP call when changed (`apps/slices/src/space/memberProfiles.ts:86-97`).

IWillDo: PLAN §3's MemberProfile has no email; the fork's carries one (used as the name fallback).

### 4.5 Project folders (`project_folders`, type `"projectFolder"`)

`apps/slices/src/space/tables.ts:156-171`. "A sidebar group of projects and folders. It shares one order space with projects under the same parent; projectTree repairs cycles on read."

| Field | Type | New row (`createProjectFolder`, `apps/slices/src/space/projectTree.ts:444-467`) |
|---|---|---|
| `id` | string | uuidv7 |
| `title` | string | `"New folder"` |
| `parentId` | `string \| null` (required, nullable) | `null` |
| `orderToken` | string | `projectTreeEdgeToken(position)`, position `"first"\|"last"`, default last |
| `createdAt` | number | `Date.now()` |

No `createdBy`. Indexes `byIds`, `byOrderToken`.

### 4.6 Projects (`projects`, type `"project"`)

`apps/slices/src/space/tables.ts:128-154`.

| Field | Type | New row (`createProject`, `apps/slices/src/space/projects.ts:317-382`) | Notes |
|---|---|---|---|
| `id` | string | uuidv7; the inbox's is deterministic (§3) | |
| `title` | string | `"New project"` | API trims and requires ≥1 char (`apps/api/src/http/schemas.ts:157`) |
| `icon` | string | `""` | an emoji, `""` for none |
| `color` | optional `string \| null` | absent | "A projectColors key or a "#rrggbb" color; null or absent for none" (`apps/slices/src/space/tables.ts:134-137`). Presets `red, orange, yellow, green, teal, blue, purple, pink` (`apps/slices/src/space/tables.ts:173-182`); custom `/^#[0-9a-fA-F]{6}$/` (`apps/slices/src/space/tables.ts:188`) |
| `isInbox` | boolean | `false` | exactly one inbox, id `uuidv5("project/inbox", space)` |
| `parentId` | optional `string \| null` | absent (root) | "The parent folder or project in the sidebar tree; null or absent at the root" (`apps/slices/src/space/tables.ts:139-141`). Either a folder or a non-inbox project; a missing parent, an inbox parent, or a cycle puts the node at the root on read (`apps/slices/src/space/projectTree.ts:48-87`). "Always null for the inbox" (`apps/api/src/http/schemas.ts:91-96`) |
| `defaultAssignee` | optional `string \| null` | absent | "The member its tasks are assigned to when first scheduled; null or absent for a shared project" (`apps/slices/src/space/tables.ts:142-144`) |
| `orderToken` | string | edge token for `append`/`prepend` (`projectTreeEdgeToken`), else positioned among all projects (`apps/slices/src/space/projects.ts:327-338`) | shares the order space with folders under the same parent |
| `createdAt` | number | `Date.now()` | |
| `createdBy`, `createdByAgent` | optional string | from the trait | |

**Default sections on create:** the inbox gets one section `"Inbox"` with the deterministic inbox section id; any other project gets three sections **`"Week"`, `"Month"`, `"Ideas"`**, appended in that order (`apps/slices/src/space/projects.ts:353-378`).

**Inbox:** `createInboxIfNotExists` (`apps/slices/src/space/projects.ts:384-405`) creates it with title `"Inbox"`, `icon ""`, `isInbox: true`; it runs every time the server opens a space DB (`apps/api/src/db/db.ts:393`). Deletion guards (inbox, projects holding templates): `trash-search-undo.md`, `recurrence.md`.

Cut: `backgroundAttachmentId` in the API's project shape is not a column; it's derived from `item_attachments` with `parentType "background"` and `parentId "project:<id>"` (`apps/slices/src/space/tables.ts:490-493`, `apps/api/src/http/schemas.ts:120-125`).

### 4.7 Sections (`project_sections`, type `"projectSection"`)

`apps/slices/src/space/tables.ts:228-245`; persisted discriminator `projectSection` (`AGENTS.md:11`).

| Field | Type | New row (`createProjectSection`, `apps/slices/src/space/projectSections.ts:309-347`) |
|---|---|---|
| `id` | string | uuidv7; the inbox's is `uuidv5("projectCategory/inbox", space)` |
| `orderToken` | string | positioned within the project (`apps/slices/src/space/projectSections.ts:322-329`) |
| `title` | string | required by the action |
| `projectId` | string | required |
| `createdAt` | number | `Date.now()` |
| `createdBy`, `createdByAgent` | optional | from the trait |

Index `byProjectIdOrderToken [projectId, orderToken]`.

### 4.8 Tasks (`tasks`, type `"task"`)

`apps/slices/src/space/tables.ts:17-67`.

| Field | Type | New row (`createTask`, `apps/slices/src/space/tasks.ts:292-322`) | Notes / kept? |
|---|---|---|---|
| `id` | string | uuidv7; recurring instances deterministic (§3) | kept |
| `title` | string | `""` | Markdown inline line; kept |
| `content` | optional string | absent | the description, Markdown; kept (PLAN: description) |
| `titleDoc`, `contentDoc` | optional base64 Yjs | absent | **cut** (Yjs) |
| `state` | `"todo" \| "done"` | `"todo"` | kept |
| `projectSectionId` | string | required by the action | the home section; kept (PLAN `home.section`) |
| `orderToken` | string | required by the action | order inside the section; kept (PLAN `home.order`) |
| `lastToggledAt` | number | `Date.now()` | set on every toggle (`toggleTaskState`, `apps/slices/src/space/tasks.ts:475-490`; bulk at `apps/slices/src/space/selection.ts:127-130`). Done tasks sort by it, newest first (`ordering-and-moves.md`). PLAN `done_at` ← this when `state = "done"` |
| `nature` | optional `"red" \| "green" \| "unknown"` | `task.nature ?? "unknown"` (`apps/slices/src/space/tasks.ts:314`) | red = must do, green = nice to do (`apps/api/src/mcp/server.ts:64`). Absent on some rows (e.g. instances of a template without nature, `apps/slices/src/space/taskTemplates.ts:105`); treat absent as `unknown` |
| `createdAt` | number | `Date.now()` | kept |
| `templateId` | `string \| null` (required) | `null` | the template that generated it; kept (PLAN `template`) |
| `templateDate` | `number \| null` (required) | `null` | the occurrence epoch (ms) it was generated for; kept (PLAN `template.date`) |
| `durationMinutes` | optional `number \| null` | absent | **cut** ("Estimated length in whole minutes") |
| `coverAttachmentId` | optional `string \| null` | auto-set by `withAutoCoverAttachment` | **cut** |
| `assignee` | optional `string \| null` | absent | "Absent: never set, so the project's default owner applies when it is first scheduled. null: explicitly anyone" (`apps/slices/src/space/tables.ts:43-45`); kept (PLAN `unset`/`anyone`/user) |
| `createdBy`, `createdByAgent` | optional string | from the trait | kept |

Indexes: `byProjectSectionIdOrderStates [projectSectionId, state, orderToken]`, `byProjectSectionIdStatesToggledAt [projectSectionId, state, lastToggledAt]`, `byCreatedAtId`, `byTemplateId` (`apps/slices/src/space/tables.ts:49-61`).

Not on the task row: the day and the stash. They are separate rows (§4.9, §4.10). Trash is a separate table (§4.13), not a field.

### 4.9 Daily lists and daily entries

`daily_lists` (type `"dailyList"`, `apps/slices/src/space/tables.ts:194-206`): `id` = `uuidv5("dailyList/<date>", space)`, `date: string` in `yyyy-MM-dd` (`dailyDateFormat`, `apps/slices/src/space/utils.ts:49`). Unique by date (`byDate` `uniqhash`, `apps/slices/src/space/tables.ts:202`). "DailyLists are deterministic date scaffolding"; their registered delete is a no-op "so generic deletion cannot create tombstones" (`apps/slices/src/space/dailyLists.ts:334-341`). Created on demand (`createDailyList`, `createDailyListIfNotPresent`, `createManyDailyListsIfNotPresent`, `apps/slices/src/space/dailyLists.ts:288-341`).

`daily_entries` (type `"dailyEntry"`, `apps/slices/src/space/tables.ts:208-226`): "a scheduled appearance of a Task in a DailyList. It has its own `id`, references the Task through `taskId`" (`AGENTS.md:13`).

| Field | Type | New row (`createDailyEntry`, `apps/slices/src/space/dailyEntries.ts:528-553`) | Kept? |
|---|---|---|---|
| `id` | string | uuidv7 (or the identity-v2 uuidv5 for migrated rows) | not needed (PLAN folds the day into the task) |
| `taskId` | string | required; immutable: `"Cannot change a daily entry taskId"` (`apps/slices/src/space/dailyEntries.ts:564-566`) | kept |
| `orderToken` | string | required | kept (PLAN `day.order`) |
| `dailyListId` | string | required | kept → its `date` (PLAN `day.date`) |
| `createdAt` | number | `Date.now()` | |
| `time` | optional `string \| null` | set only when given | **cut** ("Floating wall-clock "HH:mm" …", `apps/slices/src/space/tables.ts:216-218`) |

**Invariant: at most one daily entry per task** — index `byTaskId` is `uniqhash` (`apps/slices/src/space/tables.ts:221`); `upsertDailyEntry` moves the existing entry instead of adding one (`apps/slices/src/space/dailyEntries.ts:580-605`); concurrent duplicates are resolved by `entryMerge.ts` (`ordering-and-moves.md`). Creating an entry applies the project's default assignee (`assignProjectDefaultOwner`, `apps/slices/src/space/dailyEntries.ts:550`; `assignees-and-members.md`).

### 4.10 Stash entries (`stash_entries`, type `"stashEntry"`)

`apps/slices/src/space/tables.ts:286-300`. Fields: `id` (uuidv7, `apps/slices/src/space/stashEntries.ts:468`), `taskId` (immutable: `"Cannot change a stash entry taskId"`, `apps/slices/src/space/stashEntries.ts:488-490`), `orderToken` (stash order), `createdAt`. **At most one per task** (`byTaskId` `uniqhash`, `apps/slices/src/space/tables.ts:295`). Index `byTokenOrdered [orderToken]`. Independent of the daily entry: a task can have both. IWillDo: PLAN `stash: Option<order key>`.

### 4.11 Checklist items (`checklist_items`, type `"checklistItem"`)

`apps/slices/src/space/tables.ts:302-335`.

| Field | Type | New row (`createItem`, `apps/slices/src/space/checklistItems.ts:151-191`) | Notes |
|---|---|---|---|
| `id` | string | uuidv7 | |
| `parentId` | string | required | a task or a template |
| `parentType` | `"task" \| "template"` | required | `checklistParentType` (`apps/slices/src/space/tables.ts:303-306`) |
| `orderToken` | string | after the last sibling (`apps/slices/src/space/checklistItems.ts:163-173`) | |
| `state` | `"todo" \| "done"` | `"todo"` | PLAN `done: bool` |
| `content` | string | `""` | Markdown, title kind (one line) |
| `contentDoc` | optional base64 Yjs | absent | **cut** |
| `createdAt` | number | `Date.now()` | |
| `checkedAt` | `number \| null` | `null` | set to `Date.now()` when checked, `null` when unchecked (`apps/slices/src/space/checklistItems.ts:288`) |
| `createdBy`, `createdByAgent` | optional | from the trait | |

Index `byParentOrder [parentType, parentId, orderToken]`.

### 4.12 Task templates (`task_templates`, type `"template"`)

`apps/slices/src/space/tables.ts:69-102`. Semantics in `recurrence.md`.

| Field | Type | New row (`createTaskTemplate`, `apps/slices/src/space/taskTemplates.ts:507-537`) | Kept? |
|---|---|---|---|
| `id` | string | uuidv7 | kept |
| `title`, `content` | string, optional string | `"New template"`, absent | kept (Markdown) |
| `titleDoc`, `contentDoc` | optional | absent | **cut** |
| `orderToken` | string | required | kept (PLAN `home.order`) |
| `repeatRule` | string | `"FREQ=DAILY;INTERVAL=1"` (`defaultRule`, `apps/slices/src/space/taskTemplates.ts:132`) | kept |
| `repeatRuleDtStart` | number | `now` (an action arg) | kept (PLAN start date) |
| `createdAt` | number | `now` | |
| `lastGeneratedAt` | number | `now` | PLAN `generated_until` |
| `projectSectionId` | string | required | kept (PLAN `home.section`) |
| `nature` | optional `"red"\|"green"\|"unknown"` | absent | kept |
| `time` | optional `string \| null` | absent | **cut** ("Floating "HH:mm" given to each generated task's DailyEntry") |
| `durationMinutes` | optional `number \| null` | absent | **cut** |
| `coverAttachmentId` | optional `string \| null` | auto | **cut** |
| `assignee` | optional `string \| null` | absent | kept; "Copied to each generated task" (`apps/slices/src/space/tables.ts:92-93`) |
| `createdBy`, `createdByAgent` | optional | from the trait | kept |

Index `byProjectSectionIdOrderStates [projectSectionId, orderToken]` (`apps/slices/src/space/tables.ts:98`). Templates live in sections next to tasks and share the section's order space (`AGENTS.md:10-11`).

### 4.13 Trash (`trashed_tasks`, type `"trashedTask"`)

`apps/slices/src/space/tables.ts:556-570,656-672`: "A deleted Task's or Note's snapshot, keyed by its ID. Restoring re-inserts the snapshot rows, which revives their tombstoned IDs."

| Field | Type | Notes |
|---|---|---|
| `id` | string | the trashed task's (or note's) id |
| `trashedAt` | number | `Date.now()` at trash time (`apps/slices/src/space/tasks.ts:248`) |
| `snapshot` | string | JSON of `TaskTrashSnapshot` or `NoteTrashSnapshot` ("synced rows carry only primitive values") |

```ts
// apps/slices/src/space/tables.ts:656-672
taskTrashSnapshot = { task: Task, checklistItems: ChecklistItem[],
  dailyEntry: DailyEntry | null, stashEntry: StashEntry | null,
  mindmapNodes?: MindmapNode[] }            // absent in pre-mindmap snapshots
noteTrashSnapshot = { note: Note, mindmapNodes?: MindmapNode[] }
```

Trashing (`trashTasks`, `apps/slices/src/space/tasks.ts:227-270`) builds the snapshot, **deletes** the task and its checklist items and entries (`deleteTasks`), then inserts the `trashed_tasks` row. IWillDo: PLAN §3 models trash as `trashed_at` on the live task; the importer turns each task snapshot into a task with `trashed_at = trashedAt` (and its checklist, day and stash from the snapshot), and archives note snapshots. Purge and restore rules: `trash-search-undo.md`.

## 5. Derived tables (never synced, rebuilt per replica)

| Table | Fields | Meaning |
|---|---|---|
| `project_section_task_stats` | `id` (section), `total`, `todo`, `done` | per-section counts (`apps/slices/src/space/tables.ts:247-258`) |
| `scheduled_todo_tasks` | `id` (task), `scheduledAt`, `projectSectionId` | todo tasks with a daily entry (`apps/slices/src/space/tables.ts:260-268`) |
| `daily_task_counts` | `id` (`yyyy-MM-dd`), `todo`, `done` | "Days without Tasks have no row. Derived per replica and never synced" (`apps/slices/src/space/tables.ts:270-278`) |
| `search_tokens`, `search_docs`, `search_stats` | BM25 index | "derived per replica and never synced" (`apps/slices/src/space/tables.ts:401-443`); `trash-search-undo.md` |
| `search_queue` | `id`, `docId`, `docType` | web runtimes only (`apps/slices/src/space/tables.ts:445-453`) |
| `space_migrations` | `id`, `appliedAt` | applied migration ids (`apps/slices/src/space/tables.ts:280-284`) |

IWillDo: PLAN §3 "Never synced: search indexes and derived counts". The importer ignores all of these.

## 6. Unions and virtual types

- `Item` = Task | TaskTemplate | Note (`apps/slices/src/space/tables.ts:674-686`); `Entry` = DailyEntry | StashEntry (`apps/slices/src/space/tables.ts:688-695`); `ListItem` = Item | Entry (`apps/slices/src/space/tables.ts:697-713`).
- `possibleModelType` adds the virtual `"stash"` (`apps/slices/src/space/tables.ts:751-762`), used as a drop target type, not a table.
- Model slices are registered per type with `byId`, `delete`, `canDrop`, `handleDrop` (`apps/slices/src/space/maps.ts`, the user-side copy at `apps/slices/src/user/maps.ts`; tasks register `delete: trashTasks`, `apps/slices/src/space/tasks.ts:563-569`), which is how generic drops and deletes dispatch (`ordering-and-moves.md`).

## 7. Cut features: what the importer archives

Whole tables (space DB unless noted):

| Table | Feature | Archive per PLAN §3 |
|---|---|---|
| `notes` (type `"note"`; `title`, `content`, docs, `projectSectionId`, `orderToken`, `createdAt`, `coverAttachmentId`, creator; `apps/slices/src/space/tables.ts:104-126`) | notes | Markdown per project (title + content) |
| `trashed_tasks` rows whose snapshot is a `noteTrashSnapshot` | trashed notes | with the notes |
| `comments` (`parentType`, `parentId`, `content`, `contentDoc`, `createdAt`, `replyToId?` one level, `editedAt?`, creator; `apps/slices/src/space/tables.ts:526-554`) | comments | Markdown per task (parent may be a task, template, note or mindmap topic) |
| `attachments` (`name`, `mimeType`, `size`, `sha256` hex, `createdAt`, `width?`, `height?`, creator; `apps/slices/src/space/tables.ts:455-479`) + bytes in the server's attachment storage | attachments | files + index |
| `item_attachments` (`attachmentId`, `parentId`, `parentType` ∈ task/template/note/mindmapNode/`"background"`/`"comment"`, `orderToken`, `createdAt`, `panelOpacity?`; `apps/slices/src/space/tables.ts:481-524`) | attachments, backgrounds | in the attachment index |
| `mindmaps`, `mindmap_nodes` (`apps/slices/src/space/tables.ts:337-399`) | mindmaps | OPML (nodes may link a `taskId` or `noteId`) |
| `external_calendars`, `external_events` (server-owned; `apps/slices/src/space/tables.ts:572-618`) | calendars | none (mirrored from outside) |
| `attachment_sweep_marks` | attachment GC | none |
| main: `space_public_links` (`apps/api/src/sharing/tables.ts:46-55`) | public links | none |
| main: `account_email_challenges`, `account_email_outbox`, `google_auth_flows`, `calendar_sources`, `daily_background`, `backup_state`, `backup_tier_state`, `backup_file` | email, OAuth flows, calendars, backgrounds, S3 backups | none |

Fields on kept tables:

| Field | Table(s) | Archive |
|---|---|---|
| `time` | `daily_entries`, `task_templates` | CSV (PLAN §3) |
| `durationMinutes` | `tasks`, `task_templates` | CSV |
| `coverAttachmentId` | `tasks`, `task_templates` | attachment index |
| `titleDoc`, `contentDoc` | `tasks`, `task_templates`; `contentDoc` on `checklist_items` | dropped (text fields are current) |
| `![name](wbd-attachment:<id>)` inside `title`/`content` | tasks, templates, checklist items | attachment index; the text itself is kept or rewritten (open question) |
| `password`, `emailVerifiedAt`, `googleEmail` | `users` | none |
| role `"viewer"` (and `"admin"`, `"editor"`) | `space_members`, `spaces.role` | mapped to `member` |

## 8. PLAN §3 entity ← fork source

| PLAN field | Fork source |
|---|---|
| Space.id / name | `dbs.id` (not `deletedAt`) / the owner's `spaces.name` in `user-<owner>.sqlite` |
| Space.members | `space_members` (fallback: `dbs.userId` as owner); `owner` → owner, others → member |
| MemberProfile (user, name, colour) | `member_profiles` (`name ?? email local part`, `color`), else `users.displayName`/`color` |
| AgentProfile | `agent_profiles` / `agents` (`id`, `userId`, `name`) |
| Folder (title, parent, order) | `project_folders` (`title`, `parentId`, `orderToken`) |
| Project (title, icon, colour, inbox, parent, default assignee, order, created_by) | `projects` (`title`, `icon`, `color`, `isInbox`, `parentId`, `defaultAssignee`, `orderToken`, `createdBy`) |
| Section | `project_sections` (`projectId`, `title`, `orderToken`) |
| Task.title / description / state / nature | `tasks.title` / `content` / `state` / `nature ?? "unknown"` |
| Task.home | `(tasks.projectSectionId, tasks.orderToken)` |
| Task.day | the `daily_entries` row with this `taskId` → `(daily_lists.date, orderToken)` |
| Task.stash | the `stash_entries` row with this `taskId` → `orderToken` |
| Task.assignee | absent → `unset`, `null` → `anyone`, string → user |
| Task.done_at | `lastToggledAt` when `state = "done"` |
| Task.template | `(templateId, templateDate)` (epoch ms → a date; see `recurrence.md`) |
| Task.created_by / created_by_agent | `createdBy` / `createdByAgent` |
| Task.trashed_at | `trashed_tasks.trashedAt` (task rebuilt from the snapshot) |
| ChecklistItem | `checklist_items` (`parentId`+`parentType`, `content`, `state = "done"`, `orderToken`) |
| Template | `task_templates` (`title`, `content`, `repeatRule` + `repeatRuleDtStart`, `(projectSectionId, orderToken)`, `nature`, `assignee`, `lastGeneratedAt`) |

## Differences from PLAN.md

1. **Day and stash are separate rows with their own ids**, not fields of the task: `daily_entries` (with a deterministic `daily_lists` row per date) and `stash_entries`, each unique per task by index (§4.9, §4.10). PLAN's composite `day`/`stash` registers fold them into the task. Consequence: the fork's "at most one day" is an index invariant repaired by `entryMerge` after concurrent syncs, where PLAN's is structural.
2. **Trash is a snapshot table, not a field.** The fork deletes the task (tombstoning its id) and stores a JSON snapshot in `trashed_tasks`; restore re-inserts it (§4.13). PLAN uses `trashed_at` on the live task.
3. **The space name is per member.** Each member's user DB holds its own `spaces.name`; there is no space-level name row (§4.1). PLAN's Space has one `name`.
4. **MemberProfile carries `email`** and falls back to the email's local part for the name (§4.4).
5. **Roles**: the fork has four (`owner`, `admin`, `editor`, `viewer`); `admin` can manage members (`canManage`). PLAN collapses to `owner`/`member`, so a fork admin loses member management.
6. **Folders have no `createdBy`**; PLAN lists `created_by` only on projects, so this matches, but note tasks/sections/templates/checklist items in the fork also carry `createdBy`/`createdByAgent` and PLAN lists it only on Task and Project.
7. **Nesting**: a folder's or project's `parentId` may be a folder **or a non-inbox project** (§4.6, `projectTree.ts:48-87`). PLAN's Folder has "parent folder" only, and Project "parent (folder or project)", so folders under projects need a decision.
8. **Recurring instance ids** are `uuidv5("task/<templateId>_<epochMs>", spaceId)` (§3), keyed by a millisecond epoch, not by a date string. If IWillDo generates instances for dates that the fork already generated, it must reproduce this exact name (and the fork's epoch for a date) or it will create duplicates of imported instances. PLAN §3 says "template id + date".
9. **Titles are Markdown inline text** (from the Yjs title doc), not plain text, and can contain attachment image references (§2).
10. **New projects get three default sections** `Week`, `Month`, `Ideas` (§4.6); PLAN does not mention default sections.
11. **Tokens are stored in clear** (`tokens.id` is the secret); PLAN's "carry over, hashed" means the importer hashes them.

## Open questions

1. Should the importer apply the three legacy space-storage migrations itself (§1.4), or refuse a space file whose `space_migrations` lacks `project-section-storage-v1`, `entry-storage-v1` and `entry-identity-v2`?
2. Do plain user API tokens (`tokens` rows without `agentId`) carry over? PLAN §4 accepts only agent tokens on `/api/mcp` and REST; the fork accepts both on REST (see `rest.md`), and `ido-api` uses the agent token.
3. Pending `space_invites` are email/token based; PLAN's invites are by Authentik username. Drop them at import?
4. Which space name wins at import when members renamed the space differently in their own lists? (Proposed: the owner's.)
5. `nature` absent vs `"unknown"`: both exist in data (§4.8); the importer should normalise absent to `unknown`, but is there any reader that distinguishes them? (MCP output: see `mcp.md`.)
6. ~~How `templateDate` maps to a date.~~ Resolved in `recurrence.md` §3–§4.1: for daily-or-coarser rules the epoch is `Date.UTC(y, m-1, d)` of the occurrence's **local** date, independent of the device's timezone (`apps/slices/src/space/taskTemplates.ts:153-158,221`), so `templateDate` → date is `format(new Date(templateDate), "yyyy-MM-dd")` in UTC. Sub-daily rules (HOURLY/MINUTELY, creatable through REST) use real instants and need a decision, since times are cut.
7. Attachment references inside kept Markdown (`![x](wbd-attachment:<id>)`): keep as-is, rewrite to a link into the legacy archive, or strip?
