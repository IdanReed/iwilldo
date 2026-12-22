# Brief: the first round of feedback

The user tried 0.2.0 and wants the changes in `docs/layout.md`: §Arrangements, §Pane sizes, §Themes, §Quick add, and what they change in the other sections. Three tracks build it at once from the branch `feedback` (not `main`). Read `docs/briefs/README.md` first; this brief overrides it where they differ. The user is waiting for it, so commit working states early and keep to the spec.

In the user's words:

> * I'm not yet sure which direction I like things to run for either the sources/plan, add setting for the direction. Make the direction/pane % configurable in the settings page for each combination, initially I think sources should be horizontal in all modes and week should be vertical when on right and run horizontal when on bottom
> * Allow dragging all pane dividers
> * Use monospace font (consolas)
> * Dark (and light) mode is a little hard to read, maybe use this claude web UI colors and make panels different. Actually lets expand this to different "themes" that have different accent/background/texts/etc.
> * Tasks could feel a bit "heavier", I think shading the task differently so it's it's own "block" will help
> * Quick add bar is clunky, having to type out everything is not great. I think model popup that takes the name, then actually highlights a section that you can move around with arrows and confirm with enter would be great. E.g. ctrl+a -> type name in popup -> highlighted section (by default left most section in current source) -> arrows move between sections or go left into sources side bar/can navigate to other projects/hit enter to drop. Also in the highlight state pressing t drops the task onto Today. Added task is always focused

The contract types are committed (`event.rs`, `view_model.rs`, `palette.rs`), with stubs behind them, and the fixtures already carry the new fields. If a contract type is wrong, tell the orchestrator instead of changing it, unless you are the core track.

| Track | Branch | Owns |
|---|---|---|
| core | `fb-core` | `crates/core`, `crates/config`, `crates/runtime`, `crates/testkit`, `crates/ffi`, `fixtures/viewmodels`, `docs/core.md`, `docs/deviations.md` |
| gui | `fb-gui` | `crates/desktop` and its goldens, `docs/desktop.md`, `crates/config`'s `font`/`font_size` keys only |
| tui | `fb-tui` | `crates/tui`, `docs/tui.md` |

`docs/layout.md` belongs to the orchestrator: report contradictions and gaps with the reading you chose. Android and iOS are out of scope and may not compile until a later step; don't touch them.

## core

Everything in the spec that isn't rendering, in this order, because the others wait on the first two: (1) prefs, arrangements, sizes, themes and their view models and events; (2) quick add's placing state; commit each with fixtures and tell the orchestrator the commit. Then (3) focus geometry and moves in both flows; (4) help, menu and palette labels, config, docs.

(5) A bug to fix in its own commit: `Clock::stamp_now` (`crates/core/src/data/lifecycle.rs`) stamps an edit with the last clock reading, which can be 20 s old (seen on the live server: tasks created 5–20 s after the time they carry). Find where the reading is refreshed, and make every edit carry the time it was made, without a visible delay and without breaking the HLC's monotonic order. Add a test that lets time pass between the last sync and an edit.

Fixtures to add: the four plan modes in both splits with the default arrangements; a project with its lists `Down`; Week `Across` side by side; placing on a section, on the tree, on a folder and with the stash open; settings with all arrangements and themes.

Tests: change only the ones whose expectations the spec changes, each in line with it; add tests for every rule in the new sections. Deviations from the fork go in `docs/deviations.md`.

Verify: `cargo nextest run -p iwilldo-core -p iwilldo-config -p iwilldo-runtime -p iwilldo-testkit -p iwilldo-ffi`, clippy `-D warnings` on those crates, `cargo fmt --check`.

## gui and tui

Start against the stubs with hand-made view models (set the new fields yourself). When the orchestrator says the core is ready, merge `fb-core` into your branch (allowed here) and finish against it and its fixtures.

- The user's complaints are about how it looks and feels, so judge your own renders: open the images, compare the panes, the blocks and the text, and fix what looks wrong before you report.
- The highlight while placing must be unmistakable: the target list gets an accent outline and a ghost block with the task's name where it will land, the rest of the window dims slightly, and a line at the bottom shows `placing.destination` and the keys (Enter, t, Esc, arrows) from the user's keymap.
- Settings: a Layout section with a compact table of the eight arrangements (a two-way switch for each direction, the share with −/+ and typed), the current one marked, and one reset button; an Appearance section with the eight themes as small swatches drawn in their own colours, and System.
- Existing quick-add tests change to the new flow; nothing else is loosened.

GUI only:

- Consolas: use the system's font when it is installed; otherwise a bundled open-licensed lookalike (Inconsolata; its licence file goes beside it and the package includes it). Goldens always use the bundled one, so they don't depend on the machine. Consolas runs small: pick the base size by eye against the old one. Check that dates, chips and buttons still fit now that every glyph has the same width.
- Check 1024×700, 1440×900 and 2560×1440. Goldens: one full screen per theme, the four modes in both splits in Claude Dark, the rest as before in Claude Dark and Claude Light. View every changed image.
- The spare pane edges need the same hover, cursor and grab area (at least 8 px) as the plan's divider.

TUI only:

- With a truecolor terminal (`COLORTERM`) use the palette, blocks included: a task's row in `card` with an edge mark, no blank line between tasks unless there is room. Otherwise keep today's 16 colours. `config.toml` `[theme]` `terminal_colors = true` keeps the terminal's own.
- The dividers drag with the mouse. 80×24 must still work.

Verify: `cargo nextest run -p <your crate>`, clippy `-D warnings`, `cargo fmt --check`, and your part of T5 (`nix run .#ux-shots` or `.#tui-shots`).
