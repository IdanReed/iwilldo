# Brief: the desktop layout (docs/layout.md)

Three tracks build `docs/layout.md` at once, each from the branch `layout` (not `main`). Read `docs/briefs/README.md` first; this brief overrides it where they differ. The user is waiting to try this today, so commit working states early and keep to the spec.

The contract types are already committed (`event.rs`, `view_model.rs`), with stubs behind them. If a contract type is wrong, say so in a message to the orchestrator instead of changing it, unless you are the core track.

| Track | Branch | Owns |
|---|---|---|
| core | `layout-core` | `crates/core`, `crates/config`, `crates/runtime`, `crates/testkit`, `fixtures/viewmodels`, `docs/core.md`, `docs/deviations.md` |
| tui | `layout-tui` | `crates/tui`, `docs/tui.md` |
| gui | `layout-gui` | `crates/desktop` and its goldens, `docs/desktop.md` |

`docs/layout.md` belongs to the orchestrator: report contradictions and gaps, with the reading you chose. Android, iOS and the mobile goldens are out of scope and will not compile until a later track; don't touch them.

## core

Everything in `docs/layout.md` that isn't rendering: sources and the stash column, the four plan modes and their periods, overdue in the plan, the split preferences, focus geometry, moves, commands, menu and palette labels, help, config. Remove what the old layout leaves unused (the stub underscores, `previous_source` if nothing needs it).

Tests: change the ones whose expectations the new layout changes, and only those, each in line with the spec; add tests for every rule in "Focus geometry", "Moving" and "The split". Where the fork behaved differently, add the `docs/deviations.md` entry.

Fixtures: regenerate `fixtures/viewmodels` (`INSTA_UPDATE=always cargo nextest run -p iwilldo-core --test ui_fixtures viewmodel`, then `UPDATE_VIEWMODEL_FIXTURES=1 cargo nextest run -p iwilldo-core --test ui_fixtures exported`) and read the diff. Existing fixture names stay where the screen still exists. Add: week, two weeks and month plans with a project selected; a project with the stash open beside it; the same project stacked; a project with many sections (stacked and side by side); overdue in Today mode and as a label in Week.

**The other two tracks wait on your fixtures.** Get the view model right first (sources, plan, layout), commit it with the fixtures, and report that commit as an interim message to the orchestrator; then do focus, moves and the rest.

Verify: `cargo nextest run -p iwilldo-core -p iwilldo-config -p iwilldo-runtime -p iwilldo-testkit`, clippy `-D warnings` on those crates, `cargo fmt --check`.

## tui and gui

Render the spec: tree, lists, stash column, the four plan modes with the segmented header, overdue, the draggable divider in both directions, stacked mode with sections as columns. Until the core's fixtures land, build against `crates/tui/src/sample.rs` or your own hand-made view models. When the orchestrator tells you the core is ready, merge `layout-core` into your branch (allowed here), then finish against the real core and its fixtures.

Extra rules:

- Long titles matter more than chrome: at the default share, a task title in the Week plan and in the project column should be readable. Look at your own renders at the sizes below and fix what looks wrong.
- The TUI must work at 80×24, 120×40 and 200×50; below `narrow_below` it shows one pane at a time as today. Mouse drag on the divider works there too.
- The GUI must work at 1024×700, 1440×900 and 2560×1440, light and dark. The divider has a hover state, a resize cursor and a grab area of at least 8 px.
- Snapshots and goldens: regenerate, **view every changed image or snapshot**, and say so in the report. Several of the GUI's goldens on this branch are already stale from the polish merge.

Verify: `cargo nextest run -p <your crate>`, clippy `-D warnings`, `cargo fmt --check`, and your part of T5 (`nix run .#tui-shots` or `.#ux-shots`).
