# M3 · P4: TUI polish from the T5 review

Read `docs/briefs/README.md`, `docs/briefs/m3-common.md`, `docs/tui.md`, and `docs/reviews/m3-ux.md` (the TUI section D1–D14 and the cross-shell items).

## Goal

Fix every TUI defect in `docs/reviews/m3-ux.md`, the major first (D1: plan titles cut to 6–9 cells — switch to the days-list layout below a readable column width, or wrap titles; decide, justify in `docs/tui.md`, and test at 160×45 with each side pane, and at 80×30), then minors and polish, each with a test (a buffer snapshot with a viewed diff, or a flow test). D6/D12 are T5 tooling (`iwilldo dev render`, `nix/tui.nix`): emoji take two cells in the SVG; shots that need typed text get it.

Shells report gestures; the core decides. If a fix needs a core change (an event, a field, a label), don't make it: list it under "Requests to the core" and render what the core gives you today. Cross-shell X1–X13 are core text and belong to the core batch K1 (coming next).

## You own

`crates/tui/`, `crates/config/` (if a TUI option needs it), `nix/tui.nix`, `hm-module.nix`, `docs/tui.md`.

## Verify

T1, T2 and the TUI step of T5 (`nix run .#tui-shots`; list every changed snapshot with "viewed"), on your branch rebased on `main`.
