# Brief: after desktop 0.3.0

Desktop 0.3.0 is released and the user is trying it. This round finishes what it left: the phones get the look and quick add, the separate quick-add window stops needing typed syntax, and the open review findings close. Read `CLAUDE.md` and `docs/briefs/README.md` first; this brief overrides them where they differ. Commit working states early: feedback from the user can interrupt the round.

Not wanted: a "bold" or must-do emphasis for tasks. The user withdrew it; the red marker stays as it is.

| Track | Branch | Owns |
|---|---|---|
| core | `r2-core` | `crates/core`, `crates/config`, `crates/runtime`, `crates/testkit`, `crates/ffi`, `fixtures/viewmodels`, `docs/core.md`, `docs/deviations.md` |
| gui | `r2-gui` | `crates/desktop` and its goldens, `nix/desktop.nix`, `docs/desktop.md` |
| tui | `r2-tui` | `crates/tui`, `nix/tui.nix`, `docs/tui.md` |
| mobile | `r2-mobile` | `shells/android`, `shells/ios`, their nix modules, `docs/android.md`, `docs/ios.md` |

`docs/layout.md` belongs to the orchestrator: report contradictions with the reading you chose. When the orchestrator says so, merge `r2-core` into your branch (allowed here) and update your own goldens and snapshots for its text changes, each viewed. The core track does not touch other tracks' goldens. Only the mobile track starts emulators.

## core

1. **The capture sheet** (`docs/layout.md` §Quick add, "The capture sheet"): types, state, events, fixtures and tests. It applies when `PlatformInfo.capture_only` is set and on phones; the desktop's and the TUI's own quick add stays name-then-place. Additive to `DialogVm::Capture`; shell-visible enum variants are only appended. Commit the types first and tell the orchestrator, since two shells wait for them; then the behaviour. The widget and share-target captures that send `Event::Capture` with text keep working.
2. **`docs/briefs/m3-k1-core-text.md`**, items 1, 2 and 4, with the ownership rule above instead of its own. Leave out item 3 (`ViewModel.commands`): nothing would read it. Item 1's texts must fit 0.3.0 as it is now; skip what it already changed.
3. Detail actions carry the nature commands (review D14 and GUI D5), if they still don't.

## gui

1. The quick-add window as the capture sheet, once the core is ready. Its placeholder and preview no longer teach the syntax.
2. `docs/desktop.md`: quick add, placing, settings, arrangements, themes, and Wayland e2e step 3, as they are now.
3. Tests for the `font` and `font_size` keys' effect. Trash rows as blocks. The rename line without its "+". No "Add a task" button on the welcome and loading screens.
4. Look at placing and settings at 2560x1440 and fix what looks wrong.

## tui

1. The review's findings D3 to D14 (`docs/reviews/m3-ux.md`), as 0.3.0 left them: check each against today's render first, and report the ones already gone. D14 needs the core.
2. The settings table (arrangements and themes) works with the mouse.
3. A week across at 80x24 cuts titles in 10-cell days. Make it readable (fewer days on screen with a sideways scroll, as the GUI does) or show why it can't be.

## mobile

1. Android: the eight themes from `ThemeVm.palette` (no text colours of its own), panes in their shades, tasks as blocks, the theme choice in Settings, and the widget. Keep contrast and touch sizes. Then iOS the same way; its views can only be parsed here, so put what can be tested in the tested kits.
2. The capture sheet on both, once the core is ready.
3. Roborazzi goldens change across the board: view them all on contact sheets, and changed screens at full size where something looks off. One full screen per theme.
4. `nix run .#verify-e2e` at the end, on your branch.

## Verify

Your crates' or shells' tests, clippy `-D warnings`, `cargo fmt --check`, and your part of T2 and T5. Judge your own renders before reporting.
