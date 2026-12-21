# M3 · C2: the desktop GUI (`iwilldo-desktop`)

Read `docs/briefs/m3-common.md` first (and everything it lists), then `docs/runtime.md`, `docs/spikes/s2-desktop.md` (gpui gotchas), and `crates/desktop` as B4 left it.

## Goal

The GUI's full column of PLAN §5's matrix on gpui `=0.3.0` + gpui-component `=1.0.0`: the TUI's layout with the mouse and drag-and-drop, the `--quick-add` popup, `test-support` interaction suites of every screen, and headless screenshots compared with goldens.

## You own

`crates/desktop/`, `nix/desktop.nix`, `docs/desktop.md`. (`crates/config` is C1's: request GUI-specific config there.)

## Requirements

- **Layout and look** (PLAN §5): sources | plan (two weeks / Today) | detail; dense, calm, dark and light themes (follow the system; config override); nature markers, member-coloured chips; gpui-component's text input, list, tree and Markdown view.
- **Every row of the matrix**, with **drag + keys** for moves: drag rows within and between lists, across days, onto the stash, onto sections and sidebar projects, with drop indicators from the view model (`accepts_drops`) and one `Pointer::Drop` per gesture; multi-select (Shift/Ctrl-click, `J`/`K`) and dragging a selection; Ctrl-Z / Ctrl-Shift-Z; `/` + a search box; settings with sign-in through the loopback flow; trash; help.
- **Dialogs**: every `DialogVm` kind, as gpui-component popovers/modals.
- **`--quick-add`**: a small always-on-top window with the capture editor and its live preview; Enter captures and closes (`Platform::CloseWindow`), Esc closes. Document the niri/sway keybinding in `docs/desktop.md` (and tell C1 for `hm-module.nix`).
- **Tests**: gpui `test-support` interaction tests of every screen: keyboard and drag between lists and days, asserted on core state and on element bounds. A `--fixture <file.json>` debug mode that renders a fixed `ViewModel` (no core) for screenshots.
- **Screenshots**: `desktop-shot` extended to render every `fixtures/viewmodels/` file in both themes under the headless compositor, compared with committed goldens (a tolerance you choose and document); `UPDATE_GOLDENS=1` rewrites; a golden updates only with a viewed diff. The T2 step runs the comparison; the T5 step writes the set under `target/ux-shots/gui/`.

## Verify

T1, T2, and your T5 step, on your branch rebased on `main`.

## Done when

Your column's checklist in `docs/desktop.md` is complete with a test per row; T1/T2 green with the screenshot comparison; T5 shots produced; core requests listed.
