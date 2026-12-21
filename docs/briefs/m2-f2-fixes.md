# M2 · F2: fix round for the M2 review, M1 finding 2, and the integration follow-ups

Read `docs/briefs/README.md` first. Then `docs/reviews/m2.md` (findings 1–8), `docs/reviews/m1.md` finding 2, ADR 0002/0003, `docs/core.md`, `docs/server.md`, `docs/runtime.md`, `docs/sync.md`, `docs/mcp.md`, `docs/deviations.md`. The reviewer's scratch tests are in the scratchpad under `scratch-tests/` (`core_review_scratch.rs`, `server_review_scratch.rs`, `testkit_review_scratch.rs`): turn the relevant ones into committed regression tests.

## You own

`crates/core/` (data half and ui where a fix needs it), `crates/server/`, `crates/runtime/`, `crates/testkit/`, `crates/domain/`, `crates/store/`, `crates/sync/`, `crates/wbd-diff/` (only to keep T4 passing), `docs/{core,server,runtime,sync,mcp,rest}.md`. Not the shells (`crates/tui`, `crates/desktop`, `crates/config`, `shells/*`, `crates/ffi`): M3 tracks own those right now. If a fix changes a type the shells use, keep it additive and say so.

## Fix (each with a fail-before/pass-after test)

**M2 review**
1. **Shared desktop session (high).** Processes of one profile share one session: a cross-process lock around refresh (the runtime's state dir), re-read the stored session before refreshing and after a lock wait, and clear only the exact refresh token the issuer refused. Capture-only processes (`iwilldo add`, `--quick-add`) never start a sync or a refresh: they write the replica and exit (the running app or the next start syncs). A testkit scenario with rotating refresh tokens and two processes proves it.
2. **SSE after expiry.** The core refreshes the access token ahead of expiry on a timer while signed in (not only when a sync needs it) and re-issues `ListenEvents` with the fresh token; the runtime reports a refused stream (401) to the core (add an `AppEvent` or a Platform result, additively), which refreshes and re-listens. Test: an edit made 10 minutes after the last refresh still arrives live.
3. **Undo/redo and the delete rules.** Undoing a creation / redoing a deletion of a project, section or folder goes through the same rules as `delete_projects`/`delete_sections`/`delete_folders` (tasks to the trash, templates refuse, children lift); a refused undo shows a toast and keeps the step.
4. **No current space**: every ui path that needs a space no-ops instead of panicking (fuzz the commands and pointer events with no space).
5. **+ M1 #2, clock skew both ways.** The server's 400 for drift answers `{"code":"clock_drift","server_time":…}`; the core then re-stamps its unsynced changes (a new `Store` operation backed by a `DeviceStore` method that rewrites the outbox's changes and the local registers they wrote with fresh stamps from a clock reset to the server time, in one transaction) and retries once; a device clock more than a day *slow* is handled by observing server stamps (the HLC already moves forward) and by a clear toast ("This device's clock is N hours behind"). Testkit scenarios for both directions.
6. **401 after a successful refresh**: keep the refresh token (only the access path failed); show "Server refused the session" with a retry, sign out only when the issuer itself refuses the refresh token. Update the existing test's expectation and add a deviation-free note in `docs/core.md` (this is a fix of our own ADR text, not a fork behaviour).
7. **Upkeep hints**: when the server's upkeep writes (generation, purge) succeed and the caller's write then fails, still send the SSE hint for the upkeep's writes.
8. **`sync.lock`** covers building the request through applying the response, as `docs/runtime.md` claims (or fix the doc and accept duplicate traffic — choose and justify).

**Integration follow-ups**
- **Orphans in the ui (from F1):** core ui code reads `task.home.section` raw, so an orphan shown in the inbox gets the dead section's chip and list key. Use `SpaceData::home_section`/`shown_home` in `ui/rows.rs`, `ui/view.rs`, `ui/screen.rs`, `ui/dialogs.rs`, `ui/edit.rs`, `ui/commands.rs` (F1's report lists the lines); `data/undo.rs::rewrite_refs` keeps the raw value. Regenerate any fixture this changes (viewed diff).
- **The inbox's other registers**: also refuse a change that would un-inbox the inbox project (`Project(Inbox(false))`) or move its section to another project, and run the inbox check in `import_dataset`.
- **sched-1 revisited**: explicit `First`/`Last` on the task's current day moves it (the fork's REST behaviour; also what `t` on a task already today does in the fork); MCP and REST without a placement on the current day leave it in place (handled in the MCP/REST layer). Update deviation `sched-1` (or remove it if nothing differs from the fork any more) and keep T4 at 0 diffs.
- `ops::create_project` gains a way to skip the default sections (MCP's `create_project` with sections uses it; drop B3's workaround).
- `ServerIds`: uuidv7s that rise within a millisecond on the server (drop B3's `Monotonic` wrapper).
- `spaces_of` returns `Vec<SpaceInfo>` (update MCP/REST's uses).
- Purge job over every space (`ServerStore::space_ids`); `reset-dataset` restores every inbox immediately; `agent create|list` take a username (`user_by_username`).
- The local feed (`Feed`/`ChangesSince`) carries the replica's outbox length, so `SyncVm.pending` is right with several processes on one replica.

## Verify

T0 per crate; T1; T2 (`nix run .#verify`); T4 `nix run .#wbd-diff -- --cases 2000` (0 diffs; report the seed); `PROPTEST_CASES=10000` for sync/store if you touch them; on your branch rebased on `main`.

## Done when

Every item fixed with its test; T1, T2 and T4 green; report per item.
