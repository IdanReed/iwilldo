# ADR 0002: Domain, sync and storage contract (M1)

Status: accepted (2026-12-20). Written from the R0 fork survey (`docs/fork/*.md`) and the S4 harness. The orchestrator owns this contract: tracks implement the bodies and add private code and tests, and request changes to public types or signatures in their reports.

## Crates

| Crate | Track | Role |
|---|---|---|
| `iwilldo-domain` | A-domain | Pure logic: ids, dates, entities, register fields, `SpaceData`, operations, drop rules, queries, recurrence, quick capture, search. No Crux, I/O, clock or randomness. |
| `iwilldo-sync` | A-sync | HLC, `Change` (a stamped `Write`), `SpaceReplica` (LWW registers per space), merge, validation, the `/api/v1/sync` wire types. |
| `iwilldo-store` | A-sync | rusqlite: `DeviceStore` (outbox, cursors, `local_seq` change feed, prefs) and `ServerStore` (users, spaces, members, invites, profiles, agents and token hashes, per-space logs, server and dataset ids). |
| `iwilldo-migrate` | A-migrate | The fork's HyperDB dump → `ImportData` (users, spaces, members, profiles, agents, token hashes, changes) + the legacy archive. |

Dependencies: `sync → domain`, `store → sync, domain`, `migrate → store, sync, domain`. The core (M2) depends on domain and sync, never on store.

## Ids

UUIDs everywhere (`Id`), hyphenated lowercase on the wire. New rows are uuidv7 from an `IdSource`. Deterministic ids reproduce the fork's uuidv5 scheme (namespace = space id, name = `"<objectType>/<identifier>"`): the inbox project `project/inbox`, its section `projectCategory/inbox`, recurring instances `task/<template>_<Date.UTC(y,m-1,d)>`. Generated checklist copies use `checklistItem/<instance>_<item>` (deviation rec-2).

## Dates

`LocalDate` (days since 1970-01-01, `"YYYY-MM-DD"`, 1900-01-01..=2199-12-31). Domain functions take "today" as input: devices use the shell's zone, the server `IWILLDO_TZ` (default UTC, the fork's effective behaviour; the deployment sets the users' zone).

## Registers

- One LWW register per `(id, FieldKey)`; `Field` = `Folder|Project|Section|Task|Checklist|Template` × that kind's field enum (`crates/domain/src/fields.rs`). `home`, `day` and `stash` are single composite registers (PLAN §3).
- An id has one kind. A change of another kind for a known id is invalid (the server rejects the request; devices drop it).
- Merge: the newer HLC wins; **equal HLCs are broken by the value** (the larger canonical JSON wins), so every replica converges even when two replicas stamp the same HLC (deterministic generation).
- `Deleted` registers merge as **true wins**, whatever the HLCs: a tombstone is final, and later writes to that id are ignored. When a tombstone wins, every replica drops the entity's other registers, so edits arriving before or after it end in the same state.
- HLCs: an exhausted counter carries into the wall clock (+1 ms), as the fork does, so a skewed peer can't block a node's writes. Stores refuse invalid changes with `StoreError::Invalid`, all or nothing.
- An entity materialises once its `CreatedAt` and its kind's required registers exist (`Kind::required`); missing optional registers take the fork's new-row defaults.
- **Read repair (review M1 #1):** a task or template whose home section, or that section's project, is missing or tombstoned shows in the inbox section (`SpaceData::home_section`/`shown_home`) in every query, drop, operation and generation; its `home` register is unchanged until an operation moves it.
- The inbox project and its section can't be tombstoned: stores refuse such a change (`StoreError::Invalid`; 400 on sync). `apply_local` is all or nothing, kind conflicts included. `Hlc::generated` never reaches `Hlc::ZERO` (dates up to 1970-01-03 clamp to `wall_ms = 1`).
- Text bounds live in `iwilldo_domain::text` (`MAX_TITLE_LEN` 1 KiB one line, `MAX_TEXT_LEN` 16 KiB); operations normalise and refuse with readable messages before anything is stamped.

## Behaviour decisions (from the survey)

- **Recurrence** follows the fork: an occurrence is generated once its local day has started, never ahead; the scan starts at the checkpoint day, at most 14 days back; the checkpoint moves only when a run generates. Future occurrences are read-only projections in plan views (`query::upcoming`), never rows and never in MCP/REST. Rules are daily or coarser (rec-4). Generated values are deterministic and stamped `Hlc::generated(date)`, older than any real edit (rec-2); ids the space knows are never regenerated (rec-1). Generated tasks get an empty description, as in the fork.
- **Generation runs** on devices (start, foreground, day change) and on the server before MCP/REST reads of a space, throttled to once a minute per space, as in the fork.
- **Deleting** projects and sections trashes their tasks and refuses templates and the inbox, everywhere (del-1). Folders lift their children. Templates are never trashed.
- **Moves**: the fork's drop rules (`drop.rs`), including stash⇄day transfers on drag and `S` on a day row, while schedule/stash commands leave the other side alone. Done tasks: drag rules as the fork; MCP/REST moves refuse them; scheduling is allowed.
- **Today** (today + overdue) and **roll overdue to today** are new (PLAN §5).
- **Assignees**: the project default fills an `Unset` assignee whenever a task gets a day while having none, on every path (including generation, after the template's own assignee).
- **Member profiles** carry `email` (MCP matches assignees by email) and come from the user account (profile-1).

## Sync protocol (`POST /api/v1/sync`)

- **Request:** `{api_version: 1, node, server_id, dataset_id, spaces: [{space, cursor, changes}]}`. `server_id`/`dataset_id` are the ones the device's cursors belong to (empty before the first response).
- **Response:** `{server_id, dataset_id, spaces: [{space, cursor, changes} | {space, forbidden: true}], memberships: [SpaceInfo], profiles: [MemberProfile], agents: [AgentProfile]}`. The response covers every space the caller is a member of (unknown ones from cursor 0) and marks requested spaces it isn't a member of as `forbidden` (the device drops that space's outbox and replica) instead of failing the whole request (refines PLAN's "403", so one revoked space can't block the rest).
- **The server, per space, in one transaction:** validate (any invalid change → 400 for the whole request, nothing applied), merge by the register rules, append the winning changes to the space's log with a monotonic `seq`, keep only the newest winning change per register (so a pull from 0 is the state).
- **Server id** (one per database, at the top level rather than per space, since the whole file is restored at once): Idid ADR 0004 Amendment 1's rules (crash/restore marker, cursor past the log's end, `rotate-server-id`). On a new server id the device re-queues its full state.
- **Dataset id**: changes only on `import-wbd` / `reset-dataset`. The server doesn't merge a request that names an old dataset id; it serves it from 0 (A-sync). On a new dataset id the device exports its unacknowledged outbox to a file (reported in the sync status), discards its replica and pulls from 0, without re-sending.
- **Validation** (`Change::validate(now)`, `validate_shape()`): titles ≤ 1 KiB, descriptions and other text ≤ 16 KiB, dates within `LocalDate` bounds, RRULEs parse and are daily or coarser, order keys valid (fork keys accepted), colours preset or `#rrggbb`, HLC with a node, ≤ 1 day ahead (`validate` only), counter not exhausted; ids are UUIDs. Server-owned data never arrives as changes.

## Store signatures

`crates/store/src/lib.rs` holds the signatures (A-sync implements them). Device: `open`, `load → DeviceSnapshot`, `apply_local`, `outbox`, `ack`, `apply_response`, `changes_since(local_seq)` (the shared desktop replica's feed), `set_pref`/`prefs`, `reset`, `export_unsynced`. Server: users by OIDC `sub` (`upsert_user(sub, username, email, email_verified)`: an imported user binds by verified email only; `user_by_username` errors on an ambiguous match), spaces, members and invites by Authentik username, profiles, agents with SHA-256 token hashes, `sync`, `apply_server_changes` (MCP, REST, jobs), `space_replica`, `log_since`, server/dataset ids, `import_dataset(ImportData)`.

## Consequences

- MCP, REST, recurring generation and the trash purge on the server call the same domain operations with the server's node id, so devices receive their writes like any other change.
- T4 compares the fork's outputs with ours through MCP/REST; the decisions above that change MCP-visible behaviour are in `docs/deviations.md`, and `wbd-diff` normalises them.
