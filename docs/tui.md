# The TUI and command line (`iwilldo`)

`iwilldo` is IWillDo's terminal client: a dense, keyboard-first ratatui screen (PLAN §5), plus the command line (`add`, `sync`, `login`, `logout`, `status`, `keys`). It runs the core in process on `iwilldo-runtime` (`docs/runtime.md`), on the profile's shared replica, next to the GUI and `iwilldo add`. Like every shell, it renders the core's `ViewModel` and turns keys into the core's events; what a key, a row or a dialog means is the core's (`docs/core.md`).

Code: `crates/tui` (the shell and CLI) and `crates/config` (`config.toml`, shared with the GUI). Nix: `nix/tui.nix` (the T5 shots and the home-manager check); the `iwilldo` package itself is built in `nix/desktop.nix` with the GUI. Home-manager: `hm-module.nix`.

Contents: [The screen](#the-screen) · [Keys](#keys) · [Dialogs and forms](#dialogs-and-forms) · [Settings](#settings) · [Command line](#command-line) · [config.toml](#configtoml) · [Home-manager](#home-manager) · [The matrix column](#the-matrix-column-plan-5) · [Tests and tiers](#tests-and-tiers) · [Gaps and gotchas](#gaps-and-gotchas)

## The screen

```
 Personal            │ 🏠 Home                          6 left┃ Today [Week] 2 weeks Month        ‹ [  .  ] ›
  Inbox             1│ Week ─────────────────────────── 3 left┃ 21 – 27 Dec 2026       1 overdue R: to today
  Stash             2│▍○ Fix the sink               overdue 3d┃ Mon 21 • ───────────────────────────── 2 left
   🏠 Home          6│ ○ Paint the hallway before the guests  ┃▍○ Call the plumber                       1/3
   🌱 Garden    12 !1│   arrive                               ┃ ○ Collect the receipts for the tax return
                     │                                        ┃ Tue 22 ──────────────────────────────────────
                     │ Month ────────────────────────── 1 left┃
                     │ ○ Replace the smoke alarm batteries    ┃ Wed 23 ─────────────────────────────── 4 left
                     │                                        ┃ ○ Wrap the presents
Unscheduled 1 task  u: undo                                     Synced just now · All · ? help · q quit
```

The left side is where tasks live, the plan is when they happen, and tasks move from left to right (`docs/layout.md`, the contract for both desktop shells). `ui/geometry.rs` places the panes for drawing and for the mouse.

- **Tree** (far left): Inbox, Stash, then folders (▾/▸) and projects with their icon or colour dot, each with its open count and overdue count (`!1`). The title is the space, with **All** or **Yours** in a shared space.
- **Lists**: the selected source's. Side by side they are one scrolling column, a section under the other. Stacked, each section is a column with its own scroll; columns are at least 28 cells, and `2›` or `‹1` in a header counts the ones off screen. The project's title isn't repeated over section columns; the tree shows it in bold.
- **Stash column** (`\`): beside the lists, whatever is selected. Not shown while the Stash is the selected source.
- **Divider** (`┃`, or `━` stacked): between the left side and the plan. Drag it, or `<` and `>` step it by 5%; `=` or a double-click resets it. `|` turns the split. The core keeps a size per plan mode and direction.
- **Plan** (right): the mode switch, the period, the overdue count with its roll-to-today key, and the keys that page. `w` cycles the modes; today's label is bold with a dot, past days are muted.
  - **Today**: the overdue group, then today.
  - **Week**: Monday at the top, Sunday at the bottom. The days share the height: each takes what its rows need, days with room to spare give it to the full ones, a day that is still cut ends in "+3 more", and when every day is down to its header and one row the column scrolls ("+2 days").
  - **2 weeks**: two such columns, the first week on the left. Each shares its own height, so the same weekday can sit at different heights.
  - **Month**: Monday to Sunday across, a row per week; weeks share the height as days do. Cells clip with "+N more", and the focused cell scrolls. Cells too narrow for it drop the `○` (done and template marks stay), and empty days show "·".
- **Titles wrap** under their first letter, up to three lines where there is room (the last is cut with "…"); the chips that fit follow the last line.
- **Detail** (right, `v`): the focused task, template or occurrence: title, home, day, stash, rule in words, nature, assignee, the description (Markdown, lightly styled), the checklist, who created it, and the keys of its actions in this keymap.
- **Rows**: a nature marker (`▍` in the must or nice colour), `○` todo / `✓` done / `↻` template or upcoming occurrence, the title (inline Markdown: bold, italic, code, strike, links), then chips as room allows: the assignee's initial in the member's colour, the checklist count, the day ("overdue 2d" in red), "stash", the home ("💼 Work › Week" in the project's colour), `≡` for a description, `↻` for a recurring instance. Done rows are muted and struck through; a pending cut is dim and italic; selected rows are bold and underlined; the focused row is reversed.
- **Sizes.** On top of the core's share: the tree is at least 16 cells wide, the lists 22 and the stash 20; the plan is at least 26 wide (Today, Week), 41 (2 weeks) or 62 (Month); stacked, the left side is at least 6 rows high and the plan 8. The tree takes `sources_width` of the window but leaves the other left columns three fifths of the left side. When the left side is too narrow for all of its columns, the tree goes first, then the stash, never the one with the focus. The detail pane is outside the split: `detail_width` of the window, down to 32 cells. Every pane scrolls to keep its focused row in view.
- **Narrow terminals** (below `layout.narrow_below`, 100 columns by default) show one side at a time, the one holding the focus (`h`/`l` move between them): the left side's columns, or the plan. There is no divider to drag. The open detail pane sits below when there are 24 rows. The status line names the pane.
- **Zen** (`z`) hides the left side and the detail pane; `P` toggles the left side.
- **The open editor** types on the bottom line, and the panes show where the text goes: ✎ on the row, tree entry or section header being renamed; for a new task, checklist item, project, folder or section, a ghost line with ✎ and the core's placeholder ("✎ New task") where it will appear: after its row, or before it for `O` (`EditingVm.above`); in place of an empty list's placeholder; after a tree entry's subtree.
- **Overlays** cover the panes: search (`/`), the trash (`g t`), the keys (`?`), settings (`g s`). **Dialogs** sit over everything.
- **The bottom lines**: config problems and notices (red), the toast with its undo key, then either the open text field or the status line (pending key sequence, selection, clipboard, the sync label coloured by state, All/Yours, the help and quit keys).
- **Look**: no backgrounds; every default colour is the terminal's own palette, so the terminal's light or dark theme carries over. `[theme]` overrides any role.

## Keys

Every key outside a text field goes through the keymap (`config.toml`'s `[keymap]` over the core's defaults, PLAN §5): it becomes `Event::Command`. `iwilldo keys` and `?` list every command with its keys in your keymap and what it does. The defaults, by group:

| Group | Keys |
|---|---|
| Focus and selection | `j`/`k`/`h`/`l` and arrows; `J`/`K` extend; `Ctrl-Space` toggle; `Esc` clears; `Enter` opens/edits |
| Move | `Ctrl-j`/`Ctrl-k` reorder, or into the next list or day; `Ctrl-l` on the left schedules (today, else the first shown day), in the plan a week later (Month: a day later); `Ctrl-h` the way back, and off the plan from its first column (tree: nest/unnest) |
| Create and edit | `o`/`O` new below/above; `i` title; `e` description (`$EDITOR`); `c` checklist item; `Ctrl-a` quick add |
| Task | `Space` done; `1`/`2`/`3` must, nice, clear |
| Plan | `s` date; `t` today; `r` unschedule; `S` stash; `m` move to a project; `T` template; `@` assign; `R` roll overdue to today |
| Remove | `d`/`x`/`Backspace` remove from this list; `Ctrl-Backspace` trash; `U` restore |
| Clipboard and history | `y`/`Ctrl-c` copy; `Ctrl-x` cut; `p`/`Ctrl-v` paste; `u`/`Ctrl-z` undo; `Ctrl-r`/`Ctrl-Shift-z` redo |
| Views | `/` search; `a` action menu; `?` keys; `\` stash column; `v` detail; `P` left side; `z` zen; `w` next plan mode; `g d` today, `g w` week, `g 2` 2 weeks, `g m` month; `[` `]` `.` previous, next, this period; `\|` turns the split; `<` `>` `=` grow, shrink, reset the plan; `Y` Yours/All; `D` fold done; `g t` trash; `g s` settings; `Ctrl-s` sync |

`q` and `Ctrl-q` quit unless your keymap binds them. Key sequences (`g t`) wait for their next key, shown on the status line; a key that doesn't continue the sequence acts on its own. Where the terminal supports it, the TUI asks for disambiguated keys (the kitty protocol), so `Ctrl-h`/`Ctrl-j` never read as Backspace/Enter.

**The mouse** works the divider: drag it, or double-click it to reset. The wheel moves the focus like Up and Down. Because the TUI takes the mouse, hold Shift while dragging to select text in the terminal.

**Text fields** take every key: the editor (titles, new tasks, checklist items, tree titles, quick add), the search box, a list dialog's filter, a typed date and settings prompts. Readline keys work: Left/Right, Home/End, `Ctrl-a`/`Ctrl-e`, `Ctrl-b`/`Ctrl-f`, `Alt-b`/`Alt-f` and `Ctrl`-arrows by word, Backspace/Delete, `Ctrl-w`/`Alt-Backspace` (word), `Ctrl-u`/`Ctrl-k` (to the start/end); bracketed paste inserts. Enter submits (in a checklist item it saves and opens the next one; `Esc` stops), Esc cancels. The search box: Enter hands the keys to the results, `/` goes back to the box. Only the search query, filters and the quick-add line reach the core on every keystroke; the rest on Enter.

**Descriptions** open in `$EDITOR`: `[defaults] editor`, else `$VISUAL`, else `$EDITOR`, else `vi`, on a temporary `.md` file. A changed file is saved; an unchanged one, or an editor that exits with an error, cancels. If no editor starts, the bottom line edits it instead (Alt-Enter for a new line).

## Dialogs and forms

- **Lists** (the action menu `a`, the project picker `m` with its filter, assignees `@`, "Move to…" for tree rows, the schedule sheet): `j`/`k` or arrows, Enter picks, Esc closes; in the action menu any other command closes it and runs on its rows. Entries show their key in your keymap (`ChoiceVm.command`), or their path, email or date; disabled entries are struck through; ✓ marks the current one.
- **Confirmations**: Enter or `y` confirms, Esc or `n` cancels; destructive ones are red.
- **Date picker** (`s`): `1`–`9` pick a shortcut (Today, Tomorrow, the rest of the week, Next Monday), or `j`/`k` and Enter; Tab (or `/`) types a date as `YYYY-MM-DD`, Enter sends it, and a date the core can't read keeps the picker open with its message; `x` clears the date; Esc cancels.
- **Repeat rule** (`T`; `T` on a template edits its rule; the action menu converts a template back to a task): fields Repeats (daily, weekly, monthly, yearly), Every N, On (weekdays: Space or `1`–`7`), Month and Day of month, Ends (never, after N times, on a date). Up/Down/Tab move between fields, Left/Right (or `h`/`l`, `+`/`-`) change one, digits type numbers. The core's words for the rule, or its error, show under the form; Enter saves, Esc cancels.
- **Project form** (action menu → Edit project…, or a new project): Title, Icon (an emoji), Colour (none, the eight presets, or a custom `#rrggbb`), Default assignee (nobody, or any member). Up/Down move, Left/Right choose, Enter saves.
- **Quick add** (`Ctrl-a`): the capture line (`title @today|@tomorrow|@mon|@2026-12-24 #project[/section] !r|!g +stash`) with the core's live preview of where it goes and what it sets; Enter adds.

The dialogs' working copies (typed text, a form's fields, the picker's highlight) are the shell's, as a GUI widget's would be; the core gets the whole answer (`DialogEvent::Date`, `Rule`, `Project`) and checks it.

## Settings

`g s` opens settings; `j`/`k` move between the lines that do something, Enter does it (the status line says what), Esc closes. Lines that need text ask for it on the bottom line.

- **Account**: signed out → Sign in (the browser opens Authentik on a loopback redirect; the URL is also shown in case no browser opens). Signed in → your name and colour (Enter: change them), Sign out… (the core's confirmation counts unsynced changes that would be lost).
- **Sync**: the sync label (coloured by state, with the count waiting), Sync now; the server (debug builds: Enter changes the server and the OIDC issuer).
- **Space** (when there is one): Rename… (owner); the members with their colour chips (owner: Enter removes one, after a confirmation); pending invites (owner: Enter cancels one); Invite by username…; Delete this space… (owner, confirmed).
- **Spaces**: switch to another; Create a space….
- **Agent tokens**: Create a token… shows the new token once, with Copy it (the core's `CopyToken`) and Done (hide it); each token: Enter revokes it.
- **Appearance**: the theme choice the GUI uses (the TUI follows the terminal).

The **welcome screen** (no account and no data) offers Sign in and, in debug builds, Server and issuer….

## Command line

```
iwilldo [--profile NAME | --replica PATH] [--config PATH] [COMMAND]
```

| Command | What it does |
|---|---|
| (none) | The TUI. |
| `add <capture…>` | Captures one task (the syntax above) in a capture-only process and exits once it is in the replica (a running TUI or GUI shows it at once, offline too); fails with the core's message. |
| `add` | The quick-add line with its live preview in the terminal (for a hotkey terminal); Esc cancels (exit 1). |
| `sync` | Syncs now and prints the result; fails when signed out, offline or refused. |
| `login` | Signs in through the browser (loopback redirect) and syncs; "Already signed in as …" otherwise. Debug builds (or `IWILLDO_DEBUG=1`): `--server URL --issuer URL` first. |
| `logout [-y]` | Signs out and wipes this profile's replica; asks first (the core's message counts unsynced changes) unless `--yes`. |
| `status` | Account, server, space, changes waiting to sync, the sync label (after the round a start runs), the replica's path. |
| `keys` | Every command, its keys in your keymap, what it does. |

All of them run the same core on the profile's shared replica and session (`docs/runtime.md`): the profile is `--profile`, else `$IWILLDO_PROFILE`, else `[defaults] profile`, else `default`. Config problems print on stderr. Hidden, for scripts and tests: `dev seed-space`, `dev tasks`, `dev render FILE --width --height --format text|ansi|svg --scheme dark|light` (a view model drawn by the TUI), `login --headless USER` (debug builds: dev-oidc without a browser).

## config.toml

`~/.config/iwilldo/config.toml` (`$XDG_CONFIG_HOME`, or `--config`), read by the TUI and the GUI. Anything wrong is reported at start (TUI: the notice lines; CLI: stderr) and the rest applies.

```toml
[keymap]                 # keys or sequences → commands (`iwilldo keys` lists them)
x = "toggle_done"        # bind x too
space = "none"           # unbind a default
"g i" = "open_trash"     # sequences: up to four chords
"ctrl-n" = "focus_down"  # modifiers: ctrl, alt, shift, super; "O" is shift-o

[layout]
sources_width = 25       # the tree: percent of the window, 10–60
detail_width = 30
sources = true           # the left side open (true) or closed (false) at start; unset: as you left it
detail = false
plan = "today"           # "today", "week", "two_weeks" or "month" at start; unset: as you left it
split = "side_by_side"   # or "stacked" at start; unset: as you left it
narrow_below = 100       # columns below which the TUI shows one side at a time
# The week always starts on Monday.

[theme]                  # "default" (the terminal's), a colour name or "#rrggbb"
accent = "default"       # headings, today
muted = "default"        # secondary text (default: dim)
danger = "red"           # errors, overdue
must = "red"             # the must nature marker
nice = "green"           # the nice nature marker
focus = "default"        # the focused row's background (default: reversed)
selection = "default"    # selected rows' background (default: bold underline)
chip = "default"         # chips without a colour of their own

[theme.colors]           # the app's colour presets (projects, members)
red = "red"
orange = "bright_red"
yellow = "yellow"
green = "green"
teal = "cyan"
blue = "blue"
purple = "magenta"
pink = "bright_magenta"

[defaults]
profile = "default"      # unless --profile or IWILLDO_PROFILE says otherwise
editor = "nvim"          # descriptions (else $VISUAL, $EDITOR, vi)
server_url = "http://127.0.0.1:10312"   # debug builds only, with issuer
issuer = "http://127.0.0.1:9000"
```

Colour names: `black red green yellow blue magenta cyan white` and their `bright_` forms (`grey` is bright black). The start layout is sent to the core once, after the first load, as `ToggleSources`, `ToggleDetail`, `SetPlanMode` and `SetSplit`.

## Home-manager

`hm-module.nix` is `programs.iwilldo`:

```nix
{ inputs, pkgs, ... }:
let iwilldo = inputs.iwilldo.packages.${pkgs.stdenv.hostPlatform.system}; in
{
  imports = [ "${inputs.iwilldo}/hm-module.nix" ];
  programs.iwilldo = {
    enable = true;
    package = iwilldo.iwilldo;
    desktopPackage = iwilldo.iwilldo-desktop;   # optional: installs the GUI
    settings = {                                # config.toml, as above
      keymap."g i" = "open_trash";
      layout = { sources_width = 28; plan = "today"; };
      theme.must = "#d14d41";
      defaults.editor = "nvim";
    };
    quickAdd.enable = true;                     # iwilldo-quick-add on Mod+Shift+A
  };
}
```

| Option | Default | |
|---|---|---|
| `enable` | false | installs `package` (and `desktopPackage`) |
| `package` | — | `iwilldo` |
| `desktopPackage` | null | `iwilldo-desktop`; quick add then uses its popup |
| `profile` | null | the profile quick add captures into (`--profile`) |
| `settings` | `{}` | written as `~/.config/iwilldo/config.toml` when not empty |
| `quickAdd.enable` | false | adds `iwilldo-quick-add` |
| `quickAdd.key` | `"Mod+Shift+A"` | niri's spelling (sway gets `$mod+Shift+a`); null binds nothing |
| `quickAdd.terminal` | foot, app id `iwilldo-quick-add`, 80×12 | the terminal for the GUI-less quick add |
| `quickAdd.command` | the GUI's `iwilldo-desktop --quick-add`, else `<terminal> iwilldo add` | what the helper runs |

**The key.** With home-manager's sway module enabled, the binding and a floating rule go into `wayland.windowManager.sway.config`; with niri-flake's `programs.niri.settings`, into its `binds` and `window-rules`. Either way the snippets are also written to `~/.config/iwilldo/quick-add/sway.conf` and `niri.kdl` to `include` by hand. With the GUI, Wayland gets a layer-shell overlay that needs no rule (namespace `com.idanreed.iwilldo.quickadd`); on X11 it is a popup window with that app id, which the snippets float. Without the GUI, the terminal window (app id `iwilldo-quick-add`) runs `iwilldo add`, the quick-add line with its preview.

## The matrix column (PLAN §5)

Every row of the TUI column, and the tests that prove it (`crates/tui/tests/*.rs`, `crates/tui/src/**/tests`). `flows` drives the TUI's `App` by keys on the real core and store (`InlineRuntime`) and checks the core and the drawn screen; `live` does the same on the threaded runtime against testkit's server and dev-oidc; `cli` runs the real binary against them.

- [x] **Sources: Inbox, Stash, Projects tree; the stash column** — `flows::sources_are_picked_from_the_tree_by_keys`; snapshots `std__app__{inbox,stash,stash_column,project,project_stash,tree_collapsed,loaded}`.
- [x] **Plan: Today, Week, 2 weeks (Monday start), Month; previous/next period** — `flows::the_plan_cycles_its_modes_and_pages`; `std__app__plan_*`; `ui::tests::the_layout_at_three_sizes` (every mode in both directions), `ui::tests::plan_titles_stay_whole_beside_the_side_panes`, `ui::tests::day_columns_wrap_titles`, `ui::tests::clipping_counts_what_is_cut_and_keeps_the_focus_in_view`.
- [x] **Create, edit, complete, nature, assignee, checklists** — `flows::create_edit_complete_and_nature`, `flows::checklist_items_from_the_keys`, `flows::descriptions_are_edited_externally`, `external::tests`, `live::settings_sharing_and_live_updates_against_the_server` (assign from the member list); `std__app__editing_*`, `std__dialog__assignee`.
- [x] **Move by keys: reorder, schedule to a day, stash, move to a section, unschedule** — `flows::tasks_move_from_the_left_to_the_plan` (`Ctrl-l` `j` `Ctrl-l`, and `Ctrl-h` off the plan), `flows::moves_by_keys` (Ctrl-j/k, `t`, `s` by shortcut and typed date, Ctrl-h/l across days, `r`, `S`, `m` with the filter); `std__dialog__{date,projects,projects_filtered}`.
- [x] **Multi-select with bulk actions; copy, cut and paste** — `flows::selection_clipboard_and_undo`; `std__app__{selection,clipboard_cut}`, `std__dialog__actions_bulk`.
- [x] **Undo `u` / redo `Ctrl-r`** — `flows::selection_clipboard_and_undo`; the toast's undo key, `ui::tests::key_hints_follow_a_remapped_keymap`.
- [x] **Recurring templates: create, edit the RRULE, convert task ⇄ template** — `flows::templates_convert_edit_and_convert_back`, `flows::the_rule_editor_shows_the_cores_error`, `forms::tests::the_rule_form_edits_every_part_of_a_rule`; `std__dialog__{rule,rule_error}`, `std__app__detail_{template,upcoming}`.
- [x] **Projects and folders: create, rename, icon, colour, nest, reorder, delete** — `flows::projects_and_folders` (with the confirmation), `forms::tests::the_project_form_edits_title_icon_colour_and_the_default_assignee`, `live` (a default assignee from the member list); `std__dialog__{project_form,confirm_delete,tree_parent,actions_project}`, `std__app__editing_new_project`.
- [x] **Search `/`** — `flows::search_from_the_keys`; `std__overlay__search*`.
- [x] **Yours/All, assignee chips, member colours** — `live` (a shared space: Yours hides the partner's task, the filter on screen), `ui::tests::styles_follow_the_view_model_and_the_theme` (chip colours from the presets); `std__app__{shared,shared_yours,detail_shared}`.
- [x] **Trash: list, restore, purge** — `flows::trash_list_restore_and_purge`; `std__overlay__trash*`.
- [x] **Settings: account, server URL, members and invites, agent tokens, spaces** — `live` (sign-in from the welcome screen with the debug server, profile, a token shown once, copied and revoked, invites, rename, the partner joining and being removed, a second space, switching, sign-out), `flows::settings_signed_out_offers_sign_in`, `cli` (`login`, `logout`); `std__overlay__settings`, `std__dialog__confirm_sign_out`, `std__app__welcome`.
- [x] **Sync status, offline queue, live updates** — `cli::login_add_status_sync_and_logout_against_the_server` (status and the count waiting, offline then synced), `live` (the partner's capture arrives over the event stream with no key pressed); the status line in every `std__` snapshot.
- [x] **Quick capture: `iwilldo add`** — `shared_replica` (`iwilldo add` reaches a running TUI in a pty within a second, concurrent writers lose nothing), `cli` (`add` offline), `flows::quick_capture_with_its_live_preview` (`Ctrl-a`); `std__dialog__capture`, `std__capture__{empty,preview}`.
- [x] **Today widget** — not in the TUI column (—).
- [x] **Configurable keymap, layout and theme (TOML)** — `app::tests::every_default_binding_dispatches_its_command`, `app::tests::remaps_and_sequences_from_the_config`, `keys::tests`, `iwilldo-config`'s tests, `flows::the_config_sets_the_start_layout`, `ui::tests::{key_hints_follow_a_remapped_keymap,styles_follow_the_view_model_and_the_theme,the_help_overlay_shows_this_keymaps_keys}`, `checks.tui-hm-module`.

The split: `flows::the_split_turns_and_resizes_by_keys`, `flows::the_divider_is_dragged_with_the_mouse`, `ui::tests::the_mouse_grabs_only_the_divider`. Zen and help: `flows::panes_zen_and_help`. The narrow fallback: `ui::tests::narrow_terminals_show_one_pane` (`narrow__*` snapshots).

## Tests and tiers

- **T0**: `cargo nextest run -p iwilldo-tui -p iwilldo-config` (unit, snapshot, `flows`, `live`, `cli`, `shared_replica`); clippy and fmt on the workspace.
- **Snapshots**: `ui::tests::every_fixture_at_the_standard_size` draws every `fixtures/viewmodels/*.json` at 160×45 (`std__*`), and `narrow_terminals_show_one_pane` ten of them at 80×30 plus one at 60×30 (`narrow*__*`), and `the_layout_at_three_sizes` a hand-made project in every plan mode and split direction at 80×24, 120×40 and 200×50 (`layout__*`), into `crates/tui/src/ui/snapshots/`. A new or changed fixture fails T1 until its snapshot is reviewed: `INSTA_UPDATE=always cargo nextest run -p iwilldo-tui --lib`, view the diff, commit. Styles (colours, reverse video) are asserted by `styles_follow_the_view_model_and_the_theme` and shown by T5.
- **T1** (`nix flake check`): all of the above (the CLI tests set `IWILLDO_DEBUG=1`, as T1 builds release), plus `checks.tui-hm-module`: `hm-module.nix` evaluated under a stub home-manager twice (TUI-only under sway's options, with the GUI and a profile under niri-flake's), checking the generated `config.toml` loads with no issues (`iwilldo keys`), the helper's command, the bindings and window rules, and the snippets.
- **T5** (`nix run .#ux-shots`, or `nix run .#tui-shots` alone): every fixture drawn by the real `ui::draw` (`iwilldo dev render --format svg`) on a dark and a light terminal palette at 160×45, plus five at 80×30, rasterised by resvg with pinned fonts (DejaVu Sans Mono, Noto Color Emoji; box lines as strokes) into `$UX_SHOTS_DIR/tui` (default `target/ux-shots/tui`): 135 PNGs.

## Gaps and gotchas

- **The mouse only works the divider and the wheel.** Clicking and dragging tasks is the GUI's; the matrix asks keys of the TUI.
- **`status` and `login` read the account from the Settings overlay** (opening it also loads the tokens and invites). They move to `ViewModel.account` when the core gains it (K1).
- **The external editor hand-off** (pausing the input thread, leaving and re-entering the alternate screen) is exercised by hand; the tests cover the editor call and the App's side.
- **Settings and the help overlay keep a cursor and a scroll offset in the shell**: the core's `SettingsVm` has no focus. The theme choice there is the GUI's; the TUI follows the terminal.
- The T5 palettes are fixed (a VS Code-like dark and light set); a real terminal shows its own colours.
- crossterm: the input thread polls (never blocks in `read`), so it can be paused while `$EDITOR` owns the terminal; `supports_keyboard_enhancement` reads the terminal and must run before the thread starts.
- insta inside a loop panics at the first mismatch; `snapshot_all` catches each so one run lists every changed snapshot.
