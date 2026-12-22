# M3 · K1: core text and view-model batch (cross-shell review items)

Read `docs/briefs/README.md`, `docs/core.md`, ADR 0003, and `docs/reviews/m3-ux.md` (cross-shell X1–X13, and each shell's "Requests to the core" from P2/P3/P4 in `docs/status.md` once they report).

## Goal

The core owns text; make every shell say the same thing.

1. **X1–X13** in the core: per-list labels for `RemoveFromList` ("Remove from day", "Unstash", "Delete", "Delete forever" — the fork's wording where it has one); the capture preview says an unmatched `#token` stays in the title; one name for unassigned ("Anyone") everywhere, including the project form's default assignee; "Nothing planned" only when nothing at all is shown for that day; one set of nature names; a sync label that doesn't contradict itself; one Welcome text; "Delete forever" on the trash row; one project-form title; the home chip on trash rows; date-picker shortcuts with the short label ("Wed 16 Dec") and the ISO date as detail; a list dialog's initial highlight on the first enabled entry; a folder icon on folders in "Move to…". Where the fork has text for the same thing, use the fork's; record any divergence in `docs/deviations.md`.
2. **`ViewModel.account`** (C1 #5): the signed-in account summary (user, server, profile, sync state) without opening Settings.
3. **`ViewModel.commands`** (C4 (b)): the commands available in the current context with their labels and default key hints, for shells that show a command list or menu bar.
4. **Drop the key hint from `ChoiceVm.detail`** now that `ChoiceVm.hint` carries it (shells that showed `detail` keep showing it; touch shells hide `hint`).
5. The shells' core requests from P2/P3/P4 (the orchestrator appends them here when they report).

Additive where possible; where a field's content changes (labels, `detail`), regenerate `fixtures/viewmodels/` and update **every** shell's goldens/snapshots/digests that change (desktop goldens, Roborazzi, TUI snapshots, iOS screen digests) — each with a viewed diff listed in your report. That is the one exception to path ownership for this track: golden files and snapshot files only, never shell code; if a shell's code must change to render a new field, list it.

## You own

`crates/core/src/ui.rs`, `crates/core/src/ui/`, `crates/core/src/view_model.rs` (additive), `fixtures/viewmodels/`, `docs/core.md` (ui sections), plus golden/snapshot files as above. Not the core's data half (H1), not the server (F3).

## Verify

T1, T2, and T5 (`nix run .#ux-shots`) on your branch rebased on `main`.
