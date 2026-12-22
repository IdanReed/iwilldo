# M3 · P2: GUI polish from the T5 review

Read `docs/briefs/README.md`, `docs/briefs/m3-common.md`, `docs/desktop.md`, and `docs/reviews/m3-ux.md` (the GUI section D1–D23 and the cross-shell items).

## Goal

Fix every GUI defect in `docs/reviews/m3-ux.md`, majors first (D1 plan titles wrap and chips go to a second line; D2 the in-window capture preview paints above the panes and is opaque; D3 a mouse path to the action menu by right-click on rows and tree entries, and a visible "+ New project/folder" in the tree and on the empty space), then minors and polish, each with a test (a golden with a viewed diff, or a Wayland e2e step for gestures). D13/D14/D18 are tooling in the ux-shots/golden harness: add the drag-in-flight shots and hide the pointer.

Shells report gestures; the core decides. If a fix needs a core change (an event, a field, a label), don't make it: list it in your report under "Requests to the core" and render what the core gives you today. Cross-shell X1–X10 are core text and belong to the core batch K1 (coming), except where only the GUI's own rendering is wrong (X3's "Shared" in the project form, if the GUI hard-codes it; X8's button if the GUI picks the text).

## You own

`crates/desktop/`, `nix/desktop.nix`, `docs/desktop.md`.

## Verify

T1, T2 (desktop goldens and Wayland e2e; list every changed golden with "viewed" in your report) and the GUI half of T5 (`nix run .#ux-shots`), on your branch rebased on `main`.
