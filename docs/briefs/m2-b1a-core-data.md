# M2 · B1a: core data half (lifecycle, batches, undo, generation, auth, sync, settings)

Read `docs/briefs/README.md` first. Then PLAN.md §1–6; `docs/adr/0003-core-contract.md` (the contract: §Effects, §Model, §Behaviour, §Server); ADR 0002; `crates/core/src/{lib,data,effects,event,view_model}.rs`; and the plumbing reference, Idid's core (`~/local/projects/uhabits-clone/crates/core`: `app.rs`, `sync.rs`, `cmd.rs`, `prefs.rs`, `tests/harness.rs`) and its ADR 0005, whose sync/auth/timer patterns you adapt.

## Goal

Implement `crates/core/src/data.rs` (and private modules under `crates/core/src/data/`): everything ADR 0003 §Behaviour assigns to the data half, behind the seam `data.rs` declares. **B1b** implements `ui.rs` in parallel and uses only your seam; coordinate through the orchestrator if the seam must change (additions are fine: add and document them).

## You own

- `crates/core/src/data.rs`, `crates/core/src/data/**`, `crates/core/tests/data_*.rs`, and `crates/core/src/testing.rs` (a `#[cfg(any(test, feature = "testing"))]` fake shell like Idid's `harness.rs`: an in-memory `DeviceStore` stand-in, a fixed clock, scripted auth, parked HTTP; B1b's tests use it too, so build it first and commit it early).
- `crates/core/Cargo.toml` (features, dev-deps).
- `docs/core.md` (the developer guide for shell authors; B1b adds its sections).

## Requirements (ADR 0003)

- Start/load/foreground; ensure inbox; Welcome vs Ready; the first-space creation.
- `commit`: one HLC tick per batch, validate, apply to replica + `SpaceData` + `SearchIndex`, `Store::ApplyLocal`, undo entry, debounce sync, toast with Undo. `undo`/`redo` per ADR (100 steps; creations; text edits undoable).
- Recurring generation triggers (load, midnight, foreground, after sync) with `Hlc::generated` stamps.
- Auth (load, sign in, refresh 60 s early, 401 → refresh → retry once → signed out, sign out = `Store::Reset`).
- Sync orchestration with round tags (Idid's F2 lessons: stale responses never merge into a replaced replica), backoff, the server-id and dataset-id outcomes (dataset → reload + toast naming the export file), forbidden spaces, `ListenEvents` after sign-in and every refresh, `ServerHint`, `ReplicaChanged` → `ChangesSince`.
- Settings and the management API (`crates/sync/src/api.rs`): every `SettingsEvent`, with errors in `SettingsVm::error`; new tokens shown once.
- Widgets: `Widgets::Update` when `TodayWidgetVm` changes; `WidgetEvent::ToggleDone` queued before load.
- The view-model parts the seam lists (`phase`, `theme_vm`, `space_vm`, `sync_vm`, `settings_vm`, `toast_vm`, `widget_vm`) and prefs persistence.
- Tests: Idid-style end-to-end core tests through the fake shell for every flow above (sync rounds incl. 401/400/5xx/lost responses, dataset change, forbidden space, refresh races, undo/redo of each operation kind incl. creations, generation at midnight, widget toggle before load). Insta snapshots of the data-owned VM parts.

## Verify

T0 `cargo nextest run -p iwilldo-core` (your tests), clippy, fmt; T1 `nix flake check -L` on your branch rebased on `main`.

## Done when

No `todo!()` in your files; T1 green with pass counts; `docs/core.md` covers effects, the seam, sync and auth for shell authors.
