# M3 · shells: what every shell track shares

Read `docs/briefs/README.md` first, then PLAN.md §5 (all of it: the matrix, layout, keyboard, mobile, quick capture, look), §6 (T2, T3, T5), §7 (iOS), §9 M3; `docs/core.md` (the shell authors' guide: effects, commands, focus geometry, view models); ADR 0003; `docs/deviations.md`; `fixtures/viewmodels/` (56 view models from the real core).

- **The shell renders the `ViewModel` and performs effects; nothing else.** Every behaviour (what a key, tap or drop means; what a list shows; what a dialog offers) is the core's. If the core lacks something your column of the PLAN §5 matrix needs (a command, a VM field, an effect), don't work around it in the shell: put the exact request in your report (or message the orchestrator if you're blocked), and build the rest meanwhile. Core changes during M3 go through the orchestrator.
- **Your column of the matrix is the definition of done.** Every row of PLAN §5's table, for your shell. Track it in your doc as a checklist with the test that proves each row.
- **Fixtures:** your screenshot/snapshot tests render `fixtures/viewmodels/*.json`, so a ViewModel change shows up as a reviewed diff in every shell. Goldens update only with a viewed diff (say which, and why, in your report).
- **T5 (`nix run .#ux-shots`):** add a `verify.t5` step to your nix module that writes your shell's screenshot set (one image per fixture or screen, both themes where your shell has them) under `target/ux-shots/<shell>/` and prints the count. A reviewer agent judges them against PLAN §5 at the milestone end.
- **Look** (PLAN §5): dense and calm; no backgrounds or decorative animation; dark and light; nature as a small coloured marker; member colours on assignee chips.
