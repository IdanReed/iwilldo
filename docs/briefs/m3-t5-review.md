# M3 · T5: UX review of the shells' screenshot sets (read-only)

Read CLAUDE.md, PLAN.md §5 (all of it: the matrix, layout, keyboard, mobile, quick capture, look) and §6 (T5), `docs/core.md` (what each view model means), `docs/desktop.md`, `docs/android.md`, `docs/tui.md` (when it exists), and the fork's UX for comparison where useful (`docs/fork/ui-commands.md`).

## Do

1. Produce the sets: `nix run .#ux-shots` on current `main` (GUI: `target/ux-shots/gui/`, Android: `target/ux-shots/android/`; TUI's set once its T5 step is on main).
2. Review every image against PLAN §5: the matrix (is each feature visibly reachable?), the layout (sources | plan | detail; two weeks Monday-first / Today; mobile Plan and Sources, sticky day headers), density, drag affordances (handles, drop indicators, the sheet), both themes (contrast, nature markers, member-coloured chips), dialogs and overlays, empty/error/loading states, truncation and overflow, text that reads oddly, inconsistencies between shells for the same fixture.
3. Write `docs/reviews/m3-ux.md`: per shell, a ranked list of defects (D1, D2, … with the fixture/image name, what's wrong, what PLAN §5 asks, a suggested fix, severity: blocker / major / minor / polish), and cross-shell inconsistencies. Note what's good too, briefly.

Commit only that file on a branch in a worktree of your own; leave it for the orchestrator. Don't edit code. Your final message: counts per severity per shell, and the blockers/majors.
