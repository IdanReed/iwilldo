# M1 · F1: fix round for the M1 review

Read `docs/briefs/README.md` first. Then `docs/reviews/m1.md` (every finding, with file:line and a failure scenario), ADR 0002, `docs/deviations.md`, `docs/sync.md`, `docs/migration.md`.

## Goal

Fix findings 1 and 3–11 of `docs/reviews/m1.md` in the M1 crates, each with a regression test that fails before the fix and passes after (say so per finding in your report). Finding 2 (clock skew) crosses the core and the server and is a later track; leave it.

## You own

`crates/domain/`, `crates/sync/`, `crates/store/`, `crates/migrate/` (sources and tests), `fixtures/wbd/**/import/` goldens if a fix changes them (with the diff explained). Other crates are read-only; the core and the server call into yours, so keep public signatures stable unless a fix needs a change — then put it in your report.

## Decisions (the orchestrator's; follow them)

1. **Orphans (high).** Read-time repair, deterministic on every replica: a task or template whose home section is missing or tombstoned, or whose section's project is missing or tombstoned, belongs to the inbox section in every query, drop, operation and generation (its `home` register is not rewritten until an operation moves it). An orphaned template keeps generating, into the inbox. Section, project and folder deletes keep their current semantics. Add a property test: random concurrent deletes and edits on two replicas never leave a live task outside every list or the trash, and never leave an unreachable template.
3. **Re-keying.** (a) Generated day keys get a per-template tag so two templates with equal keys never tie (e.g. `"00"` + template key + a short base-62 tag derived from the template id, never ending in `'0'`); home keys likewise if they can tie. (b) When no key fits, re-key only the smallest run of tied or exhausted rows around the insertion point, widening only as far as needed, instead of the whole list. Property test: a move never rewrites the position register of a row that didn't need a new key.
4. **Deep nesting.** Make every tree walk iterative (`flatten`, `ancestors`, lifting children, cycle repair). Test with 100 000 nested folders in a release-like build of the test (or a thread with a small stack).
5. **Text bounds in operations.** Titles (task, template, checklist, project, folder, section): line breaks become spaces (as the importer does, mig-5); over 1 KiB, or a description over 16 KiB, is `Invalid` with a readable message ("Title is too long (max 1024 bytes)"). Same in `update_*`, `create_*`, conversions, quick capture.
6. **The inbox is permanent.** `ServerStore::sync` and `apply_server_changes` reject (400 invalid change) a `Deleted(true)` for the space's inbox project or inbox section ids; `DeviceStore::apply_local` refuses it too; `SpaceReplica::apply` stays generic. Any member may still tombstone tasks (no permission model; note it in `docs/sync.md`).
7. **User binding.** `ServerStore::upsert_user` gains an `email_verified: bool` argument (the server passes the JWT's `email_verified` claim): an imported user is bound by email only when it's verified. The importer makes placeholder usernames unique (`name`, `name-2`, …) and `user_by_username` errors on an ambiguous match instead of picking one. Document what happens when a subject changed (a new account; the operator binds by hand: note it in `docs/migration.md`).
8. **Importer multi-line rules**: parse them as the fork does (rrule.js splits lines); don't misreport them as sub-daily; dates must not shift west of UTC.
9. **Archive paths**: never build a path from a dump id unless it's a valid UUID; anything else is sanitised and listed in the report. Test with a crafted id (`../../x`).
10. **`Hlc::generated` floor**: never `Hlc::ZERO`; stamps for dates at or before 1970-01-03 clamp to `wall_ms = 1`.
11. **`apply_local` kind conflicts**: refuse the whole batch with `StoreError::Invalid` (nothing written), as documented.

Propose `docs/deviations.md` entries for behaviour that changes against the fork (e.g. orphans to the inbox on read; titles joined).

## Verify

T0 per crate; `PROPTEST_CASES=10000 cargo nextest run -p iwilldo-sync -p iwilldo-store -p iwilldo-domain` (report counts and times); T1 `nix flake check -L` on your branch rebased on `main`.

## Done when

Every listed finding fixed with a fail-before/pass-after test; T1 and the 10k run green; report per finding.
