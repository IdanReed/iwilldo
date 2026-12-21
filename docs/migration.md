# Migration from Ido

How the fork's data becomes IWillDo's (PLAN.md §3 "Migration from the live Ido", §9 M4–M5). The code is `crates/migrate` (`iwilldo-migrate`); the behavioural reference is the fork survey (`docs/fork/data-model.md` §4, §7, §8) and the fork itself at `251ba447`.

- **Library:** `iwilldo_migrate::migrate(&WbdDump, &ImportOptions) -> Migration { data: ImportData, archive, report }`. `iwilldo-server import-wbd <dir> --archive <dir>` (M2 B2) calls it, hands `data` to `ServerStore::import_dataset` (a new dataset id) and writes the archive.
- **Dry run:** `nix run .#wbd-import -- <dump-dir> [--archive DIR] [--json FILE] [--report FILE] [--tz ZONE] [--now TIME] [--node HEX]` prints the report and writes nothing to any IWillDo database (§Dry run).
- **Tests:** goldens on dumps the pinned fork wrote (`fixtures/wbd/`, §Goldens), semantic tests per fixture, and hand-made dumps for the shapes the fork can't be made to write on demand.

## 1. Input

The fork's storage directory, or its `db/` alone: `main-main.sqlite`, `user-<id>.sqlite` per user, `space-<id>.sqlite` per space (`docs/spikes/s4-old-ido.md` §3), plus `attachments/<space>/<attachment>` for the archive. The reader refuses a file with a non-empty `-wal` next to it: copy the files with SQLite's backup API or stop the server first (`old-ido dump` does both).

Every kept table and every archived table is decoded strictly: a field the reader doesn't know is an error naming the file, table and row, so nothing is dropped silently. Other tables (sync bookkeeping, derived indexes) are kept raw and ignored.

**Legacy storage (`docs/fork/data-model.md` §1.4).** Decision: the reader replays the fork's three open-time storage migrations itself, each exactly when the fork would, i.e. only when its id is missing from the space's `space_migrations`:

| Migration | Rewrite |
|---|---|
| `project-section-storage-v1` | `project_categories` rows not already in `project_sections` become sections (type `projectSection`); tasks and templates move `projectCategoryId` to `projectSectionId` |
| `entry-storage-v1` | `task_projections` / `stash_projections` rows not already entries become `daily_entries` / `stash_entries` |
| `entry-identity-v2` | entries without `taskId` get `id = uuidv5("<dailyEntry\|stashEntry>-identity-v2/<old id>", space)` and `taskId = <old id>` |

Replaying a rewrite whose marker exists would be wrong: the fork leaves the legacy tables in place, so their rows would bring back sections and entries deleted since. Trash snapshots, which the fork never migrates, get the same field moves (`projectCategoryId`, an entry's missing `taskId` = the snapshot's task). The report lists every space where a migration was replayed. The alternative, refusing such a space, would need the live server to open it first, which is an action on live Ido.

## 2. Options

| Option | Meaning | `import-wbd` / `wbd-import` default |
|---|---|---|
| `now_ms` | The import time: the wall clock of the one import stamp, and "today" for the recurring window | now |
| `node` | The import stamp's node (non-zero; node 0 is reserved for generated stamps) | the server's node / `0069646f2d776264` |
| `tz` | The users' IANA time zone: the fork stores template DTSTARTs and checkpoints as real instants, IWillDo as local dates | `IWILLDO_TZ`, else UTC |

**Every register gets the same stamp** `Hlc { wall_ms: now_ms, counter: 0, node }` (PLAN §3: Ido's clients retire at the migration, so their clocks don't matter). Devices observe it on their first pull, so every later edit is newer. Order keys are kept verbatim: the domain accepts the fork's keys (ADR 0002).

## 3. Mapping

### Users, spaces, members, agents

| IWillDo | Fork source | Notes |
|---|---|---|
| `UserRecord.id` | `users.id` | kept |
| `.sub` | `users.googleSubject` (the fork's OIDC reuses the Google fields) | absent → `None`: the user binds by verified email at first sign-in (§Binding at first sign-in). Two accounts with one subject: the second gets `None` (warning) |
| `.email` | `users.email` | |
| `.name` / `.color` | `users.displayName` (else the email's local part) / `users.color` | not `member_profiles`, which every MCP call resets (deviation profile-1); an invalid colour is dropped (warning) |
| `.username` | the email's local part, made unique: in user-id order the first holder keeps it, later ones get the first free `<name>-2`, `<name>-3`, … that isn't another user's local part | a placeholder: the fork has no Authentik username; `upsert_user` replaces it at first sign-in. `user_by_username` refuses an ambiguous name (a placeholder equal to someone's real username) rather than pick one |
| `SpaceInfo.id` | the `space-<id>.sqlite` file / `dbs.id` | spaces with `dbs.deletedAt` are skipped (their files stay in the fork) |
| `.name` | the owner's `spaces.name` in `user-<owner>.sqlite` | members name a space in their own lists; the owner's wins (fork open question 4), other names are listed as a warning. None: another member's, else `Shared space` |
| `.members` | `space_members` | `owner` → Owner; `admin`, `editor`, `viewer` → Member (roles-1, counted in the report). No owner row: `dbs.userId`, else a user DB listing the space without a role. Members who left are not members but stay users, so their names still resolve |
| `AgentRecord` | `agents` (`id`, `userId`, `name`, `createdAt` → ms) | `deletedAt` → `revoked: true` (kept so what it created stays named) |
| token hashes | SHA-256 of `tokens.id` for rows with `agentId` | the existing Claude Code token keeps working. Tokens left on revoked agents are skipped (counted) |

**Not carried over** (listed in the report): plain user API tokens (no `agentId`: sessions and `createToken`; PLAN §4 accepts only agent tokens), pending or accepted invites (fork invites are by email and token, IWillDo's by username), public links, and the main database's other cut tables (email, OAuth flows, calendars, backups, daily backgrounds).

**Binding at first sign-in** (`ServerStore::upsert_user`, every authenticated request):

- A user is found by the token's subject first. The fork's `googleSubject` is imported as the subject, so it matches only if Authentik issues the same subject to the `iwilldo` provider (its *Subject mode*).
- An imported user without a subject binds to the first sign-in whose email matches (ignoring case) **and** whose `email_verified` claim is true. A matching but unverified email is refused (403) instead of getting a new account: nobody takes an imported account with an address they haven't proven, and its owner isn't left with a second, empty one.
- **A changed subject isn't repaired automatically.** If an imported user *has* a subject and Authentik issues a different one, the email fallback doesn't apply (the subject is the identity; an email match alone isn't proof), so that person gets a new, empty account at first sign-in (and a fresh "Personal" space, sync-3) and sees none of the imported data. Check at the dry run (§7) that every imported subject equals the one Authentik issues to `iwilldo`. If one slipped through, the operator binds by hand, with the server stopped and a backup taken, in `iwilldo.db`:
  1. Find both rows: `SELECT id, sub, username, email FROM users WHERE email = '<email>' COLLATE NOCASE;` (the new account has the new subject; the imported one has the old subject).
  2. Delete what the new account owns, if nothing was entered there (with `PRAGMA foreign_keys = ON;`, so a space's members, registers and an agent's token hashes go with it): `DELETE FROM spaces WHERE id IN (SELECT space FROM members WHERE user_id = '<new id>' AND role = 'owner');`, then `DELETE FROM members WHERE user_id = '<new id>'; DELETE FROM agents WHERE user_id = '<new id>'; DELETE FROM users WHERE id = '<new id>';`
  3. Give the imported user the new subject: `UPDATE users SET sub = '<new subject>' WHERE id = '<imported id>';`
  4. Start the server and rotate its id (`iwilldo-server rotate-server-id`), so the person's devices re-send and re-pull.

### Space entities

Every field of every entity is written, `CreatedAt` included; `deleted` only for the tombstones below.

| Entity | Fields ← fork |
|---|---|
| Folder | `title`, `parent` ← `parentId`, `key` ← `orderToken`, `created_at` |
| Project | `title`, `icon`, `color` (preset or `#rrggbb`, else none + warning), `inbox` ← `isInbox`, `parent` (none for the inbox), `default_assignee` ← `defaultAssignee` (absent and `null` alike), `key`, `created_at`, `created_by` ← (`createdBy`, `createdByAgent`) |
| Section | `project` ← `projectId`, `title`, `key`, `created_at`, `created_by` |
| Task | `title`, `description` ← `content` (Markdown; the Yjs docs are dropped, the text is current), `state`, `nature` (absent → unknown), `home` ← (`projectSectionId`, `orderToken`), `day` ← its `daily_entries` row → (`daily_lists.date`, entry `orderToken`), `stash` ← its `stash_entries` `orderToken`, `assignee` (absent → Unset, `null` → Anyone, id → User), `toggled_at` ← `lastToggledAt`, `template` ← (`templateId`, `templateDate` → date), `created_at`, `created_by`, `trashed_at` |
| Trashed task | each `trashed_tasks` task snapshot: the task as above with `trashed_at` ← `trashedAt`, its day, stash and checklist from the snapshot |
| Checklist item | `parent` ← (`parentType`, `parentId`), `text` ← `content`, `done` ← `state == done`, `checked_at` ← `checkedAt`, `key`, `created_at`, `created_by` |
| Template | `title`, `description`, `rule` (§Rules), `start` ← local date of `repeatRuleDtStart` (0 → `createdAt`), `home`, `nature`, `assignee`, `checkpoint` ← local date of `lastGeneratedAt`, `created_at`, `created_by` |

**Ids** are kept, so the inbox (`uuidv5("project/inbox")`), its section and recurring instances (`uuidv5("task/<template>_<Date.UTC>")`) stay deterministic and IWillDo's generation never duplicates an imported instance.

**Occurrence dates.** For daily-or-coarser rules the fork's `templateDate` is an abstract UTC day (`docs/fork/recurrence.md` §3), so the date is its UTC date in any zone. For sub-daily rules it is a real instant, so the date is its local date in `tz`.

**Rules** (rec-4, PLAN §0 "times are cut"):

| Fork rule | Imported as |
|---|---|
| daily, weekly, monthly, yearly; `RRULE:` prefix or not; `UNTIL`, `COUNT`, `BY…` | kept as written |
| HOURLY, MINUTELY, SECONDLY, or no `FREQ` (the fork's sub-daily test) | `FREQ=DAILY;INTERVAL=1`. If the template has an instance on its checkpoint's day, the checkpoint moves one day later: that instance has the fork's sub-daily id, so the first daily run would add a second. Without one, the first run generates that day's occurrence, as the fork would have later that day |
| daily or coarser with `BYHOUR`/`BYMINUTE`/`BYSECOND` | those parts dropped |
| a `DTSTART` line next to the rule | dropped (the fork uses the template's start too) |
| several lines | read as rrule.js's `parseString` (the fork's `isDailyOrCoarser` and expansion) reads them: every line is parsed, the options of the first two are merged (the second overriding the first key by key; a `DTSTART` line takes a place but sets no rule option) and the rest are ignored. Two rule lines (`RRULE`, `EXRULE` or bare) become their merge as one line, `FREQ` first, and the merged `FREQ` decides sub-daily. A line rrule.js can't read (`EXDATE`, `RDATE`, …) made the fork throw: `FREQ=DAILY;INTERVAL=1`, not sub-daily (its instances' dates are abstract UTC days) |
| anything else `recurrence::validate_rule` rejects (rec-4b: `INTERVAL=0`, `BYEASTER`, loose `BY…` combinations) | `FREQ=DAILY;INTERVAL=1` |

Each change is listed in the report with the old and new rule.

**Deleted instances.** The fork tombstones an instance converted to a note or deleted from the trash, and regenerates it on its next run (rec-1). IWillDo's first run after the import scans from each template's checkpoint, at most 14 days back; an instance deleted for good inside that window gets a `deleted` tombstone (found in the space's `changes` log) so generation can't bring it back. Instances the fork already regenerated are live rows and import as such.

### Repairs (warnings in the report)

| Found | Import |
|---|---|
| A trash row whose task is live again (the fork regenerated a trashed instance) | the live task; the trash row is listed under skipped |
| A task or template whose section is gone (a deleted project's trashed tasks keep their old section) | home in the inbox section, where the fork restores it; listed under converted (a warning only for live ones) |
| A folder or project whose parent is missing or the inbox | the top level, where the fork shows it |
| A section whose project is missing | kept as is (the fork doesn't show it either) |
| A day or stash entry of a missing task; two entries for one task | skipped; the later-created entry wins, as the fork's entry merge |
| A day entry whose `daily_lists` row is gone | the date whose deterministic list id it is |
| A checklist item whose task or template is missing | skipped |
| An assignee or default assignee who isn't a user | Anyone / none |
| A title with line breaks; a title over 1 KiB or a text over 16 KiB (the sync bounds) | joined into one line; cut on a character boundary, the full text in the archive's `truncated/` |

### Refusals

`migrate` fails, listing every problem and writing nothing, when an id is not a UUID, an order key is not 1–128 base-62 characters, a date or instant is outside 1900–2199, or a snapshot doesn't decode. Each of these means the dump isn't what the fork at `251ba447` writes, so the fix is a conscious one rather than a silent repair.

## 4. Legacy archive

Everything IWillDo cuts (PLAN §0), written once by `--archive <dir>` (absent or empty). Only imported spaces are archived; a deleted space's file stays in Ido's data.

| Path | Holds |
|---|---|
| `README.md` | what this is, the spaces, the report |
| `report.json` | the import report |
| `spaces/<space>/notes/<project>.md` | each project's notes by section (title, Markdown content, creator, cover, `trashed` for trashed notes); `_unfiled.md` for notes whose project is gone |
| `spaces/<space>/comments/<item>.md` | the comments on each task (live or trashed), template, note or mindmap topic: author, agent, time, edits, replies under their comment |
| `spaces/<space>/attachments/index.csv` | one row per file and place it is used: `attachment_id, name, mime_type, size, sha256, created_at, created_by, link, parent_type, parent_id, parent_title, file, file_status`. `link` is `item` (an `item_attachments` row), `cover`, `background`, `comment`, `markdown` (a `wbd-attachment:<id>` reference in a text) or `none` (an unlinked library file). `file_status` is `ok`, `missing` or `sha256 mismatch` |
| `spaces/<space>/attachments/files/<id>/<name>` | the bytes (names made safe for any file system) |
| `spaces/<space>/mindmaps/<mindmap>.opml` | OPML 2.0: the centre topic with its branches, floating topics, nodes whose parent is gone, nodes removed with trashed items; `_kind` (`centre`, `topic`, `task`, `note`), `_taskId`/`_noteId`, `_note` (the topic's Markdown), `_side`, `_collapsed`, `_x`/`_y`, `_cover` |
| `spaces/<space>/times.csv` | the dropped times and durations: `kind` (task, trashed task, template), `id, title, project, section, date, time, duration_minutes, rule` |
| `truncated/<space>/<id>.<field>.md` | full texts of fields cut to fit |

Built-in background photos (`preset:` links) are not files and are only counted. **Attachment references in kept Markdown stay as written** (`![x](wbd-attachment:<id>)`): the index maps each id to its file (fork open question 7). Times are written in `tz`.

**Paths from dump ids.** The fork keeps ids as free strings, and the archive reads a live multi-user database, so an id becomes a path component only when it is a UUID written with hex digits and hyphens (as the fork writes them). Any other id (a comment's `parentId`, a mindmap, an attachment, a space or a project) is named `_id-<12 hex of its SHA-256>-<the id, every character outside [A-Za-z0-9_-] replaced by _>` and listed in the report's warnings. `Archive::write_to` also refuses, before writing anything, any path that isn't made of plain components (no `..`, root or prefix).

## 5. Report

`report.json` (and the Markdown `wbd-import` prints):

- `import`: time, time zone, stamp node.
- `imported`: users (with a subject), spaces, memberships, agents (revoked), token hashes, registers; folders, projects, sections, tasks (done, trashed, scheduled, stashed, instances), checklist items (of trashed tasks), templates, instance tombstones, orphan entries and checklist items skipped. `spaces`: the same per space.
- `archived`: notes (trashed), comments, attachments (bytes, index rows, problems), mindmaps and nodes, time rows.
- `converted`: roles → member, changed rules, re-homed items, truncated fields, replayed legacy migrations.
- `skipped`: deleted spaces (name, owner, tasks), plain tokens per user, revoked agents' tokens, invites (pending, accepted, expired), stale trash rows, preset backgrounds; `dropped`: data of kept rows that neither IWillDo nor the archive needs, counted by reason (password hashes, `googleEmail`, `emailVerifiedAt`, Yjs documents whose Markdown is kept, the fork's member and agent profile copies, its sync logs and state, derived indexes, migration markers, migrated legacy tables); `tables`: every other non-empty table by `<database>.<table>` (public links, calendars, backups, email, and any table the importer doesn't know). The fixtures' tests require every table to be imported, archived, dropped for a stated reason or a known cut table, and no warnings.
- `warnings`: every repair above, with ids.

## 6. Goldens

`crates/migrate/tests/goldens.rs` imports every `fixtures/wbd/<case>/` (any directory with `db/`) with fixed options (09:00 UTC the day after the case was recorded, UTC, the default node) and compares:

- `fixtures/wbd/<case>/import/import.json`: `ImportData` as normalised JSON (`iwilldo_migrate::golden::import_json`): users and agents by id (token hashes in hex), each space's changes grouped into entities (`id → {kind, fields}`) with the stamp stated once. It is lossless: a register written twice or a different stamp would show up under `rewrites` / `stamps`.
- `fixtures/wbd/<case>/import/archive/`: the archive, file by file.

`UPDATE_GOLDENS=1 cargo nextest run -p iwilldo-migrate` rewrites them; commit only with a reviewed diff. The cases (`fixtures/wbd/README.md`): `m0-first` (S4), `m1-nesting` (deep tree, trash, every kind of rule, a deleted space) and `m1-shared` (members, agents, tokens, invites, a leaver, an ownership transfer, attachments, mindmaps, comments). `tests/import_cases.rs` states what each must import to and the invariants every import holds (one stamp, one value per register, one kind per id, required registers, resolving references, valid keys, one owner); it passes unchanged on a regenerated fixture.

**Regenerating:** `nix run .#wbd-fixtures -- [case…]` re-runs each case's script on a fresh throwaway container (Docker) and overwrites `fixtures/wbd/<case>/`; every id and date changes, so the goldens need `UPDATE_GOLDENS=1` and a review. A new case is a new `tools/old-ido/scripts/<case>.json` using the cast's identities.

## 7. Dry run (M4)

Only after the user approves pulling a copy of the live data (PLAN §9 M4, §11.4); nothing from it is committed, and no live token is read: the copy is opened read-only and agent tokens leave it only as SHA-256 hashes.

1. Get a consistent copy of Ido's storage directory (`db/` and `attachments/`) into a local scratch directory outside the repository: SQLite's backup API per file, or a copy taken while `stacks/ido` is stopped. No `-wal` files.
2. `nix run .#wbd-inspect -- <copy>`: every row decodes, counts per table.
3. `nix run .#wbd-import -- <copy> --tz <the users' zone> --archive <scratch>/archive --json <scratch>/import.json --report <scratch>/report.json`. A refusal lists every problem; fix the importer (with a hand-made test of the shape) rather than the data.
4. Review the report: the counts against Ido's UI, every converted rule, every warning, the skipped tokens and invites (re-invite by username, mint nothing: the agent token carries over).
5. Check the archive by hand: notes, comments, files (`file_status` all `ok`), mindmaps, times.
6. With M2's server: import into a local `ServerStore`, then T4's comparison of IWillDo's MCP outputs against Ido's on the same copy.
7. Delete the scratch directory.

## 8. Round trip

`crates/migrate/tests/roundtrip.rs` applies every imported space's changes to a `SpaceData` (the domain's materialisation) and checks it against the dump: every entity materialises; folders, projects, sections, templates, live and trashed tasks and checklist items one for one; each live task's title, description, state, nature, home, day, stash, assignee, template and times as the fork had them; trashed tasks in the trash with their day, stash and checklist; tombstones. It then runs recurring generation at the import day: every rule expands, and no occurrence the fork generated is generated again.

The same file then sends each case through the server's store: every change passes `Change::validate_shape` and `validate(now)`, `ServerStore::open_in_memory().import_dataset(…)` takes the dataset (a new dataset id; the report's counts match), and each space's `space_replica().materialize()` equals the domain's materialisation entity for entity, tombstones included. Members have their roles and see the space under its name, users read back as imported, live agents answer to their carried token hashes, and revoked agents stay revoked.
