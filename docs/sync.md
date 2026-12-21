# Sync and storage: developer guide

How replicas, the `/api/v1/sync` protocol and the two SQLite stores work. The contract is ADR 0002 (§Registers, §Sync protocol, §Store signatures); this guide describes the implementation in `crates/sync` (`iwilldo-sync`) and `crates/store` (`iwilldo-store`). The model generalises Idid's `habits-sync`/`habits-store` (its ADR 0004 and Amendment 1) from one user's habits to shared spaces and six entity kinds.

## Registers and the merge rule (`iwilldo-sync`)

- **A replica is a set of registers per space.** A register is one field of one entity: `(id, FieldKey)` → `Register { field, hlc }`, where `field` is the domain's `Field` (kind × that kind's field enum, holding the value) and `hlc` its stamp. `home`, `day` and `stash` are single composite registers, so a move (list and position) is one write and can't be split.
- **A `Change` is a stamped write**: `{id, field, hlc}`. It is the unit of the outbox, the server log, the wire and the local feed.
- **`wins(new, old)`** (`replica.rs`) is a total order, so merging is commutative, associative and idempotent:
  - `deleted` registers: `true` beats `false` whatever the stamps; between equal booleans, the newer stamp;
  - every other register: the newer HLC (`wall_ms`, then `counter`, then `node`); equal HLCs break by value, the larger canonical JSON (`serde_json::to_string(&field)`) winning.
- **`SpaceReplica::apply`** adds the entity rules on top:
  - **One kind per id.** A change whose kind differs from the id's is `Rejected`. Ids are uuidv7 (or the fork's per-kind uuidv5), so only a bug or a forged request produces one; the server refuses such requests (400) and devices never queue such changes.
  - **Tombstones are final.** When an id's `Deleted(true)` wins, its other registers are dropped and every later change to them is `Rejected`; only a newer `Deleted(true)` still replaces the tombstone's stamp. Edits arriving before or after a tombstone therefore end in the same state.
  - It returns `Won` (the register changed), `Lost` (the register already held a winner, or this very value) or `Rejected`.
- **Stamps.** `HlcClock::tick` once per local batch; `observe` every received stamp. `Hlc::generated(date)` (node 0, two days before the date's UTC midnight, never below 1 ms: dates up to 1970-01-03 share `wall_ms = 1`) stamps recurring instances, so replicas that generate the same instance write identical registers and any real edit wins.
- **`materialize`** feeds every register through `SpaceData::apply` (the domain's materialisation rules); server-owned data (name, members, profiles, agents) is the caller's to fill in.

### Validation (`validate.rs`)

`Change::validate(now_ms)` = `validate_shape()` + the stamp is at most `MAX_CLOCK_DRIFT_MS` (1 day) ahead of `now_ms`. `validate_shape()`:

| Field | Bound |
|---|---|
| titles, section/folder/project titles, checklist text, project icon | ≤ `MAX_TITLE_LEN` (1 KiB) bytes, one line (no `\n`/`\r`) |
| descriptions | ≤ `MAX_TEXT_LEN` (16 KiB) bytes |
| template rule | ≤ 16 KiB and `recurrence::validate_rule` (parses, daily or coarser) |
| project colour | a preset (`COLOR_PRESETS`) or `#rrggbb` (either case), or none |
| every order key (`key`, `home.key`, `day.key`, `stash`) | `order_key::is_valid_key` (fork keys accepted) |
| dates (`day.date`, `start`, `checkpoint`, template link) | 1900-01-01..=2199-12-31 (also enforced by `LocalDate`'s decoder) |
| Unix-ms timestamps (`created_at`, `toggled_at`, `trashed_at`, `checked_at`) | within 1900..=2199 |
| HLC | a node, positive wall clock, counter < `u32::MAX`; or an `Hlc::is_generated` stamp |
| id | a UUID (by type), not nil |

The bounds live in the domain (`iwilldo_domain::text`, re-exported here), and the domain's operations apply them too: one-line texts have their line breaks joined with spaces and over-long texts are the operation's own `Invalid` ("Title is too long (max 1024 bytes)"), so what an operation writes always passes `validate_shape`.

The server checks every change of a request before reading anything, and rejects the whole request (400) on the first invalid one. Devices drop remote changes that fail `validate_shape` (their own clock may be the skewed one). `DeviceStore::apply_local` and `ServerStore::apply_server_changes` refuse invalid batches too, so nothing invalid is ever queued or logged (an invalid queued change would block a device's sync forever).

## The protocol (`POST /api/v1/sync`)

Request `{api_version, node, server_id, dataset_id, spaces: [{space, cursor, changes}]}`; response `{server_id, dataset_id, spaces: [{space, cursor, changes, forbidden?}], memberships, profiles, agents}`. `DeviceStore::sync_request(limit)` builds the request from the database (every known space with its cursor, the stored ids, the oldest `limit` outbox entries) and returns the last outbox id included.

The server (`server::sync`), for user `u`:

1. `api_version` must be 1 (`SyncError::ApiVersion`); every change passes `validate(now)` and none tombstones the space's inbox project or inbox section (`SyncError::Invalid`, see below). Nothing has been read or written yet.
2. In one `IMMEDIATE` transaction:
   - **Kind check** of every change to a member space, against the stored kinds and within the request (`SyncError::Invalid`, the transaction rolls back).
   - **Identities:**
     - *foreign server*: the request names a non-empty `server_id` that isn't this database's: it is served from 0, without rotating (that device already knows; it re-sends itself).
     - *cursor past the end*: a requested member space's cursor is beyond its log end (taken before this request's pushes): the log went back, so the server id **rotates** in this transaction and the request is served from 0.
     - *foreign dataset*: the request names a non-empty `dataset_id` that isn't the current one: its changes are **not merged** (they belong to replaced data) and it is served from 0.
   - **Per requested space**: a non-member (or a deleted space) gets `{space, forbidden: true}` and nothing of its changes is applied; for member spaces the changes are merged and each winner appended to the log under the next `seq`.
   - **Answer**: every member space (requested or not) with its log after the cursor (or from 0) and the new cursor (`spaces.seq`), plus `memberships`, `profiles` and `agents` for `u`.
3. Commit (`synchronous = FULL`), then answer. A 2xx means every pushed change is durable.

The device (`DeviceStore::apply_response`), in one transaction:

1. **Dataset check** (`dataset_changed(stored, seen)`: both non-empty and different): export the outbox to a file, clear registers, kinds, outbox and cursors, mark a reload point. The response is a full pull (rule above), applied as such. The node, clock and preferences stay.
2. **Server-id check** (`server_changed`, skipped after a dataset change): the response's cursors are untrusted; after merging, every cursor goes to 0 and every register of every space is re-queued (`requeued`). The next round sends everything and pulls from 0; LWW makes the re-send harmless.
3. Per response space: `forbidden` drops the space (registers, kinds, cursor, its outbox entries; `dropped`, a reload point); otherwise the changes that pass `validate_shape` are merged and the cursor stored.
4. The ids (when non-empty), the server-owned data (a change is a reload point), `last_hlc` (never backwards), `local_seq`.

Then the caller acks the outbox up to the id `sync_request` returned. Outbox ids are `AUTOINCREMENT` (never reused), so re-queued or newer entries survive the ack. If the response is lost, nothing was acked: the next round re-sends the same changes, and the server merges them as `Lost` (no new `seq`, nothing re-broadcast).

### When the server id changes

A copy of the database carries its id, so restores need their own triggers (Idid ADR 0004 Amendment 1):

| Trigger | Where |
|---|---|
| A new database | `ServerStore::open` creates a random 32-hex id |
| Start after a crash, or on a restored online backup (the file is still marked as served) | `begin_serving()` at start, `end_serving()` at clean shutdown |
| A cursor past a space's log end | `sync`, in the request's transaction |
| By hand, after restoring any other copy | `rotate_server_id()` (`iwilldo-server rotate-server-id`) |

### When the dataset id changes

Only when the data is replaced: `reset_dataset()` (empties every space's registers and resets its `seq`; users, spaces, members, invites and agents stay; the caller then re-creates each space's inbox through `apply_server_changes`) and `import_dataset()` (replaces everything). Devices then export their unsynced changes, discard their replica and pull from 0, and the server never merges a request that still names the old dataset, so review-period data can't come back.

## Device store (`DeviceStore`)

Schema v1: `crates/store/src/sql/device_v1.sql` (`application_id` "IWDV", migrations by `user_version`, WAL, `busy_timeout` 5 s, `synchronous = NORMAL`).

| Table | Holds |
|---|---|
| `meta` (one row) | node (random, < 2^63), `last_hlc` (wall, counter), `server_id`, `dataset_id`, `local_seq`, `reload_seq`, the last response's memberships/profiles/agents (JSON) |
| `spaces` | each known space's cursor |
| `entities` | `(space, id)` → kind, tombstoned |
| `registers` | `(space, id, field)` → value (the `Field` as JSON), HLC, `seq` (the `local_seq` of the write) |
| `outbox` | `AUTOINCREMENT` id, space, change JSON |
| `prefs` | per-device preferences (never synced) |

- **Writes** take an `IMMEDIATE` transaction. `apply_local(space, changes, last_hlc)` validates the shape and the kinds (a kind conflict, against the stored kinds or within the batch, is `StoreError::Invalid` and nothing is written, as on the server), merges, queues everything but writes to tombstoned ids (they lose to the tombstone in silence, as in `SpaceReplica::apply`), and returns the new `local_seq`. Each winning register write takes the next `local_seq`.
- **`load()`** reads everything in one read transaction. Its `last_hlc` is at least every stored stamp (`(wall, counter)` of the newest register, with this node), so a clock restored from it never re-issues a stamp another process or a response already stored.
- **`reset()`** (sign-out) forgets spaces, outbox, cursors, both ids and the server-owned data; keeps the node, the clock and the preferences; marks a reload point.
- **`restamp(server_now_ms)`** (review M1 #2): after the server answered `clock_drift` (stamps more than a day ahead of its clock, with its `server_time`), every stamp it would refuse — outbox entries and the registers they wrote — gets a fresh one from a clock reset to the server's time (just after the newest stamp that stays), oldest first, so batches keep their order and each change still equals its register; the stored clock goes back to the last of them and other processes reload. Lowering stamps is safe: the server never accepted them. The core then also adds the server's offset to its HLC's wall clock, so later edits aren't stamped ahead again (`docs/core.md`).
- **`export_unsynced(dir)`** and the dataset change write the outbox as JSON lines (`ExportedChange {space, change}`) to `iwilldo-unsynced-<dataset>-<first id>-<last id>.jsonl` (a suffix if it exists), synced to disk before anything is discarded.

### The local feed (shared desktop replica)

Every process of a desktop profile opens the same file (PLAN §1). `changes_since(local_seq)` returns, in write order, the current value of every register written after `local_seq` by any process (local edits and applied responses) and the new `local_seq`. A process replays them into its in-memory replicas with `SpaceReplica::apply`; a tombstone in the feed drops its entity's registers there too. When `reload_seq > local_seq` (a reset, a dataset replacement, a dropped space, new server-owned data, a re-stamp) the feed says `reload: true` and carries no changes: reload with `load()`. Every feed (and every snapshot) also carries `outbox_items`, the number of entities with changes in the outbox, which is the pending count every process shows. Both connections run in WAL mode, so readers never block the writer; `busy_timeout` covers two writers. All processes share the node id; two of them stamping the same register in the same millisecond is resolved by the value tie-break.

## Server store (`ServerStore`)

Schema v1: `crates/store/src/sql/server_v1.sql` (`application_id` "IWSV", `synchronous = FULL`, foreign keys on).

| Table | Holds |
|---|---|
| `meta` | `server_id`, `dataset_id`, the serving mark |
| `users` | uuidv7 id, OIDC `sub` (NULL for an imported user until bound), username, email, display name, colour |
| `spaces` | id, name, `seq` (the log end) |
| `members` | `(space, user)` → role, `active` (removed members keep their row so their chips resolve) |
| `invites` | `(space, username)` → inviter, time |
| `agents`, `agent_tokens` | agents (revoked ones kept) and the SHA-256 hashes of their tokens (never the tokens) |
| `entities`, `registers` | as on the device; `registers.seq` is the space's log position |

- **The registers are the log.** Each row is the newest winning change of one register under the `seq` it was appended with, so a pull from 0 is exactly the state, and a tombstone's other registers leave the log. `log_since(space, cursor)` is `WHERE space = ? AND seq > ? ORDER BY seq`.
- **Users**: `upsert_user(sub, username, email, email_verified)` on every authenticated request finds the user by `sub`, else binds an imported user (no `sub` yet) with that email (case-insensitive) if `email_verified` (an unverified match is a `Conflict`, answered 403; `docs/migration.md` §Binding at first sign-in), else creates one (display name: the email's local part); then binds every pending invite for the username. `user_by_username` (exact) is a `Conflict` when the name matches more than one user.
- **Members**: the owner can't be removed. Authorisation (owner-only actions) is the HTTP layer's; the store enforces only integrity.
- **Agents**: `create_agent` stores the caller's hash (a reused hash is a `Conflict`); `agent_by_token` finds live agents only; `revoke_agent` keeps the row and deletes its hashes.
- **Profiles**: `profiles_for(u)` and `agent_profiles_for(u)` cover everyone sharing an active space with `u` (former members of those spaces included) and `u`.
- **Server-side writes** (MCP, REST, generation, purge): `apply_server_changes(space, changes)` validates the shape, the kinds and the inbox rule (all or nothing), merges and logs like a push, and returns the new `seq` (the SSE hint).
- **The inbox is permanent.** A `Deleted(true)` for a space's deterministic inbox project or inbox section id, an `inbox = false` for that project and a move of that section to another project are invalid changes on every write path (and in `import_dataset`): `sync` (400 for the whole request), `apply_server_changes` and a device's own `apply_local` (`StoreError::Invalid`). A tombstone is final, so accepting one would remove the Inbox for every member for good. `SpaceReplica::apply` stays generic. **There is no permission model beyond membership:** any member (or their agent) may tombstone any other entity, a task included, without it going through the 30-day trash; the domain's operations tombstone a task only when it is purged from the trash or converted to a template, but the server doesn't check which operation a change came from.
- **Import**: `import_dataset` replaces every table's rows in one transaction; every change must validate and keep its kind, or nothing is replaced. The report counts the input changes.
- **Backups**: `backup_to(path)` (`VACUUM INTO`) writes a consistent copy that keeps the serving mark, so a server started on it rotates its id.

## Tests

- `crates/sync/tests/replica_props.rs`: merge properties (order, batches, replays, winners, gossip, commutativity/associativity/idempotence, snapshots, tombstones, trash, composite moves, generated stamps, wire round trips).
- `crates/sync/tests/materialize.rs`: materialisation through `SpaceData::apply` (defaults, incomplete entities, tombstones, order independence) and fork order keys.
- `crates/sync/tests/validation.rs`: one test per bound. `crates/sync/tests/fork_port.rs`: the fork's merge, entry-merge and HLC tests, adapted.
- `crates/store/tests/device.rs`, `server.rs`, `isolation.rs`, `two_devices.rs`: the stores' contracts, per-space isolation, two devices across a dataset reset and a server restore.
- `crates/store/tests/convergence.rs` (`tests/common/sim.rs`): devices of two users sharing spaces, random edits of all six kinds, generated instances, server-side writes, forged requests, lost requests and responses, restarts, sign-outs, skewed clocks; variants with server restores and with dataset resets. After a final round the server, every device in memory and on disk, a full pull and the merge of every write (made against the current dataset) agree per space.
- Case count: `PROPTEST_CASES` (default 256 in `nix flake check`; the M1 gate runs `PROPTEST_CASES=10000 cargo nextest run -p iwilldo-sync -p iwilldo-store`).
