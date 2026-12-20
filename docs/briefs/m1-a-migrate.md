# M1 · A-migrate: the importer and the legacy archive

Read `docs/briefs/README.md` first. Then PLAN.md §3 ("Migration from the live Ido"); `docs/adr/0002-domain-sync-contract.md`; `docs/deviations.md`; `docs/fork/data-model.md` (§1.4 legacy shapes, §4 entities, §7 cut features, §8 the PLAN ← fork mapping), `recurrence.md` (§3–4: instance ids and dates), `ordering-and-moves.md` (§1, order keys); and `docs/spikes/s4-old-ido.md` (the harness and the reader you build on).

## Goal

Turn a fork dump (the HyperDB SQLite files S4's reader opens) into `iwilldo_store::ImportData` — users, spaces, members, profiles, agents with hashed tokens, and every register as a `Change` with one import stamp — plus the legacy archive of cut data. Prove it with goldens on synthetic dumps made by the real fork (`fixtures/wbd/`). `iwilldo-server import-wbd` (M2 B2) calls this.

## You own

- `crates/migrate/` (extend S4's reader: mapping, archive, report, goldens) and its binary(ies).
- `fixtures/wbd/` (new cases) and `tools/old-ido/scripts/` (new op scripts to generate them); `nix/wbd.nix` only to add fixture-generation helpers.
- `docs/migration.md` (new): what maps where, what goes to the archive, the import report, and how to run a dry run.

## Requirements

- **Mapping** per `data-model.md` §8 and the deviations: users by OIDC `sub` (`googleSubject`) else email; spaces not deleted (`dbs.deletedAt`), owner from `space_members` or `dbs.userId`, name from the owner's `user-<id>.sqlite`; roles → owner/member; member profiles from `users.displayName`/`color` (profile-1); agents with SHA-256 of every agent token (`tokens.id` with `agentId`), revoked agents kept as revoked; folders, projects (inbox included, deterministic ids kept), sections, tasks with `home`/`day` (via `daily_lists.date`)/`stash`/assignee (absent → Unset, null → Anyone)/`toggled_at`/`template` (epoch → date)/creators, `trashed_tasks` snapshots → tasks with `trashed_at` (and their checklist, day, stash), checklist items, templates (`repeatRuleDtStart` and `lastGeneratedAt` → local dates in a given time zone; sub-daily rules → `FREQ=DAILY;INTERVAL=1`, listed in the report, rec-4). Order keys kept verbatim (the domain accepts fork keys). Legacy shapes (§1.4): apply the three storage migrations' rewrites, or refuse with a clear message; choose, and document it.
- **One import stamp** for every register (`Hlc { wall_ms: import time, counter: 0, node: <import node> }`); every change passes `Change::validate_shape`.
- **Plain user API tokens** (no `agentId`): not carried over (PLAN §4 accepts only agent tokens); listed in the report. Pending invites: dropped, listed.
- **Legacy archive** (`--archive <dir>`): notes as Markdown per project (trashed notes included), comments as Markdown per task, attachment files with an index (CSV or Markdown: id, name, mime, size, sha256, parent), mindmaps as OPML, times and durations as CSV (task/template id, title, date, time, duration). Attachment references inside kept Markdown stay as written; the archive index maps their ids.
- **Report**: counts per entity imported, per kind archived, skipped (deleted spaces, plain tokens, invites, sub-daily rules), and warnings.
- **Goldens** (in T1, no Docker): for each `fixtures/wbd/<case>/`, the `ImportData` (as normalised JSON) and the archive tree are compared with committed goldens; `UPDATE_GOLDENS=1` rewrites them. Add at least two new cases generated with the S4 harness: deep folder/project nesting with trash and recurring templates (incl. a sub-daily one if the fork's REST accepts it); a shared space with several members and agents.
- When `iwilldo-domain`/`iwilldo-store` bodies merge (A-domain-*, A-sync, in parallel), add a round-trip test: `ImportData` → `ServerStore::import_dataset` → `space_replica().materialize()` gives the entity counts and placements the fork's dump has. Until then, golden the `ImportData` alone.

## Verify

- T0 for `iwilldo-migrate`; T1 `nix flake check -L` green on your branch rebased on `main`; the harness commands you use to make new fixtures, green.

## Done when

- T1 green with pass counts; goldens for every case; `docs/migration.md` written; the report lists anything in the fixtures that doesn't map.
