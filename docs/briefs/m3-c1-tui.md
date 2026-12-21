# M3 · C1: the TUI (`iwilldo`)

Read `docs/briefs/m3-common.md` first (and everything it lists), then `docs/runtime.md`, `docs/spikes/s2-desktop.md`, and `crates/tui`, `crates/config` as B4 left them.

## Goal

The TUI's full column of PLAN §5's matrix: dense and keyboard-first, on `iwilldo-runtime`, with every screen rendered from the `ViewModel`, the keymap/layout/theme from `config.toml`, the CLI subcommands, and buffer snapshots of every screen.

## You own

`crates/tui/`, `crates/config/` (TUI-facing keymap, layout and theme), `nix/tui.nix` (new: the `iwilldo` package moves here from `nix/desktop.nix` only if C2 agrees through the orchestrator — otherwise keep using desktop.nix's package and put only your T5 step and apps in tui.nix), `hm-module.nix` (home-manager `programs.iwilldo`: `config.toml` and a quick-add keybind helper), `docs/tui.md`.

## Requirements

- **Layout** (PLAN §5): sources pane | plan pane (two rows of seven day columns, Monday first; Today mode one column) | detail pane (`v`); zen; the Today source = overdue + today; prev/next/this week; panes sized to the terminal, with a narrow-terminal fallback (one pane at a time).
- **Every row of the matrix**: create/edit (one-line editor; descriptions in `$EDITOR`), complete, nature, assignee, checklists; moves by keys (the core's Move*); multi-select with bulk actions; copy/cut/paste; undo `u` / redo `Ctrl-r`; templates (create via convert, the rule editor, convert back); projects/folders (create, rename, icon, colour, nest, reorder, delete with confirmation); search `/`; Yours/All, assignee chips, member colours; trash (list, restore, purge); settings (account with `iwilldo login`'s loopback flow, server URL in debug, members and invites, agent tokens shown once with copy, spaces); sync status, offline queue count, live updates (SSE); help `?` from the core's command docs and the actual keymap.
- **Dialogs**: date picker (quick dates + typing a date), project picker with filter, action menu, assignee list, rule editor (frequency, interval, weekdays, end), project form (title, emoji icon, colour presets, default assignee), confirmations, quick capture with the live preview.
- **CLI**: `iwilldo add <text>` (capture syntax), `iwilldo sync`, `iwilldo login`, `iwilldo logout`, `iwilldo status` (account, server, pending count, last sync), all on the shared replica.
- **Config**: keymap (including sequences), layout (pane widths, which panes start open, week start is fixed Monday), theme (follows the terminal palette by default; named colours or hex for nature, chips, focus, selection), defaults (profile, server URL in debug). Unknown keys reported at start.
- **Tests**: `TestBackend` buffer snapshots (insta) of every fixture in `fixtures/viewmodels/` at a standard size (and a narrow one for a few), plus keymap tests (every default binding dispatches its `CommandId`; remaps; sequences); the CLI subcommands against testkit's server; the shared-replica test stays.
- **T5**: `verify.t5` writes each fixture's rendered buffer as an image (or ANSI-coloured HTML rendered to PNG) under `target/ux-shots/tui/`.

## Verify

T1, T2 (`nix run .#verify`), and your T5 step, on your branch rebased on `main`.

## Done when

Your column's checklist in `docs/tui.md` is complete with a test per row; T1/T2 green; T5 shots produced; core requests listed.
