# M2 · B1b: core UI half (navigation, commands, focus, edits, dialogs, drops, view models)

Read `docs/briefs/README.md` first. Then PLAN.md §5 (all of it); `docs/adr/0003-core-contract.md` (§Behaviour: commands by row, focus geometry, pointer drops, mobile, quick capture); `crates/core/src/{lib,ui,data,event,view_model}.rs`; `docs/fork/ui-commands.md` and `ordering-and-moves.md` (the fork's keyboard and drop semantics); `docs/deviations.md`.

## Goal

Implement `crates/core/src/ui.rs` (and private modules under `crates/core/src/ui/`): every `Command`, `Pointer`, `Edit`, `Nav`, `Dialog` and `Capture` event, and the whole `ViewModel`, using the domain's operations, drop rules and queries, and changing data only through `crate::data::commit`/`undo`/`redo`. **B1a** implements `data.rs` in parallel; use its seam (and its fake shell in `crates/core/src/testing.rs` once committed — until then, unit-test your pure helpers).

## You own

- `crates/core/src/ui.rs`, `crates/core/src/ui/**`, `crates/core/tests/ui_*.rs`, the insta snapshots under `crates/core/src/ui/**/snapshots/` or `crates/core/tests/snapshots/`, and `fixtures/viewmodels/`.
- Your sections of `docs/core.md` (commands, focus geometry, view models).

## Requirements (ADR 0003)

- Every `CommandId` per the commands-by-row table, on single rows and on selections (the fork's bulk semantics, `ui-commands.md` §5), with the fork's focus-follow rules (`Space` moves focus to the neighbour, deletes move focus down then up).
- Focus geometry and `Move*` as drops; extend/toggle selection; the Escape chain; select mode; clipboard copy/cut/paste (`Platform::CopyText` with the titles).
- Editing (titles, descriptions, new tasks/sections/folders/projects, checklist items with SubmitAndNext), with validation errors in `EditingVm::error`.
- Dialogs: date picker (quick dates), project picker with filter (path + title substring), action menu (the fork's list with enabled flags, `ui-commands.md` §6), assignee list, repeat-rule editor (RuleSpec ⇄ RRULE, validated by the domain), project form, confirmations, the mobile schedule sheet.
- Pointer drops → `drop::drop`; one undo entry per drop.
- Sources pane (Today = overdue + today, Inbox, Stash, the tree with counts and expansion), plan (two weeks Monday-first / Today; prev/next/this week; upcoming projections), detail pane, search overlay (every keystroke, the fork's ranking via the domain), trash overlay, help overlay (`CommandId::ALL` grouped), Yours/All, zen.
- Quick capture with a live preview; `capture_only` platforms.
- **View-model fixtures**: insta snapshots for every screen, pane, dialog and overlay, including empty, loaded, shared-space and error states, exported to `fixtures/viewmodels/<screen>__<case>.json` (a stale export fails; `UPDATE_VIEWMODEL_FIXTURES=1` rewrites). These are what the GUI, Android and iOS screenshot tests render, so cover what PLAN §5's matrix shows.

## Verify

T0 `cargo nextest run -p iwilldo-core`, clippy, fmt; T1 `nix flake check -L` on your branch rebased on `main`.

## Done when

No `todo!()` in your files; T1 green with pass counts; the fixture list in your report.
