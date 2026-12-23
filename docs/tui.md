# The TUI and command line (`iwilldo`)

`iwilldo` is IWillDo's terminal client: a dense, keyboard-first ratatui screen (PLAN §5), plus the command line (`add`, `sync`, `login`, `logout`, `status`, `keys`). It runs the core in process on `iwilldo-runtime` (`docs/runtime.md`), on the profile's shared replica, next to the GUI and `iwilldo add`. Like every shell, it renders the core's `ViewModel` and turns keys into the core's events; what a key, a row or a dialog means is the core's (`docs/core.md`).

Code: `crates/tui` (the shell and CLI) and `crates/config` (`config.toml`, shared with the GUI). Nix: `nix/tui.nix` (the T5 shots and the home-manager check); the `iwilldo` package itself is built in `nix/desktop.nix` with the GUI. Home-manager: `hm-module.nix`.

Contents: [The screen](#the-screen) · [Keys](#keys) · [Dialogs and forms](#dialogs-and-forms) · [Settings](#settings) · [Command line](#command-line) · [config.toml](#configtoml) · [Home-manager](#home-manager) · [The matrix column](#the-matrix-column-plan-5) · [Tests and tiers](#tests-and-tiers) · [Gaps and gotchas](#gaps-and-gotchas)

## The screen

```
 Personal               │ Week            3 left│ Month       1 left 1›┃ Today [Week] 2 weeks Month          ‹ [  .  ] ›
  Inbox                1│▍○ Fix the sink        │ ○ Replace the smoke  ┃ 21 – 27 Dec 2026          1 overdue R: to today
  Stash                2│▍○ Call the plumber 1/3│   alarm batteries    ┃ Mon 21 • ─────────────────────────────── 2 left
  🏠 Home              6│ ○ Paint the hallway   │                      ┃▍○ Call the plumber                          1/3
  🌱 Garden        12 !1│   before the guests   │                      ┃ ○ Collect the receipts for the tax return
                        │   arrive              │                      ┃ ✓ Buy milk
                        │                       │                      ┃ Tue 22 ────────────────────────────────────────
                        │                       │                      ┃ Wed 23 ───────────────────────────────── 4 left
                        │                       │                      ┃ ○ Wrap the presents
                        │                       │                      ┃ ○ Order the groceries for Christmas dinner
                        │                       │                      ┃ ○ Pick up Noa at the airport
                        │                       │                      ┃ ○ Clean the oven
                                                                                       Synced just now · ? help · q quit
```

The left side is where tasks live, the plan is when they happen, and tasks move from left to right (`docs/layout.md`, the contract for both desktop shells). `ui/geometry.rs` places the panes for drawing and for the mouse.

- **Tree** (far left): Inbox, Stash, then folders (▾/▸) and projects with their icon or colour dot, each with its open count and overdue count (`!1`). The title is the space, with **All** or **Yours** in a shared space.
- **Lists**: the selected source's. `sources_flow` says how a project's sections run, for each split and plan mode (`g l` turns it). *Across* (the default) gives each section a column with its own scroll; `2›` or `‹1` in a header counts the ones off screen, and the project's title isn't repeated (the tree shows it). *Down* is one scrolling column, a section under the other, below the project's title. The Inbox and the Stash are one list either way.
- **Stash column** (`\`): beside the lists, whatever is selected. Not shown while the Stash is the selected source.
- **Dividers**: every one drags, live, and tells the core its place on release: tree | lists, between the section columns (they share one width, so any of them sizes all), lists | stash, left side | plan (`┃`, or `━` stacked), and the detail pane's edge. A double-click puts one back to its default. `<` and `>` step the plan's by 5%, `=` resets it, and `|` turns the split. The core keeps the plan's share per plan mode and direction, and the other sizes for all of them.
- **Plan** (right, or below): the mode switch, the period, the overdue count with its roll-to-today key (Today mode shows the overdue tasks instead), and the keys that page. `w` cycles the modes; today's label is bold with a dot, past days are muted. `plan_flow` says how Today, Week and 2 weeks run, for each split and mode (`g p` turns it): by default *down* side by side and *across* stacked.
  - **Today**: the overdue group, then today: above it (down) or left of it (across). Today alone fills the width.
  - **Week, down**: Monday at the top, Sunday at the bottom. The days share the height: each takes what its rows need, days with room to spare give it to the full ones, a day that is still cut ends in "+3 more", and when every day is down to its header and one row the column scrolls ("+2 days").
  - **Week, across**: a column a day, Monday on the left, each with its own scroll. A column is at least 14 cells, so a title keeps whole words (it wraps over up to six lines here); a row with less room shows fewer days and scrolls to the focused one, and `3›` counts the days off screen (80 columns show five). Beside the left side a week that fits at 10 cells a day is shown whole: the divider gives it more.
  - **2 weeks**: two such columns with the first week on the left (down; each shares its own height, so the same weekday can sit at different heights), or two such rows with the first week on top (across).
  - **Month**: always a calendar, Monday to Sunday across, a row per week; weeks share the height as days do. Cells clip with "+N more", and the focused cell scrolls. Cells too narrow for it drop the `○` (done and template marks stay), and empty days show "·". In every mode a day that has only upcoming or done rows gives its empty slot no line, until the focus is on it.
- **Titles wrap** under their first letter, up to three lines where there is room (the last is cut with "…"); the chips that fit follow the last line.
- **Detail** (right, `v`): the focused task, template or occurrence: title, home, day, stash, rule in words, nature, assignee, the description (Markdown, lightly styled), the checklist, who created it, and the keys of its actions in this keymap (the nature it already has isn't offered). An upcoming occurrence is read-only: its one action, Enter, goes to its template.
- **Rows**: a nature marker (`▍` in the must or nice colour), `○` todo / `✓` done / `↻` template or upcoming occurrence, the title (inline Markdown: bold, italic, code, strike, links), then chips as room allows: the assignee's initial in the member's colour, the checklist count, the day ("overdue 2d" in red), "stash", the home ("💼 Work › Week" in the project's colour), `≡` for a description, `↻` for a recurring instance. Done rows are muted and struck through; in a section, a line "▾ 2 done" stands before them ("▸ 2 done" when `D` folded them); a pending cut is dim and italic; the look of the selected and the focused row is under **Look**.
- **Sizes.** Minimums on top of the core's sizes: the tree is at least 16 cells wide, the lists 22, a section's column and the stash 20. The plan is at least 26 wide (Today and Week down), 41 (2 weeks down), 37 (Today across), 44 (Week and 2 weeks across) or 62 (Month); stacked, the left side is at least 6 rows high and the plan 8. Until it is dragged, the tree takes `sources_width` of the window, and at least 24 cells while that is the default 16% (a project's name needs them); it leaves the lists 40 cells, the stash 30 and both together three fifths of the left side first. The detail pane, outside the split, takes `detail_width`, down to 32 cells. When the left side is too narrow for all of its columns, the tree goes first, then the stash, never the one with the focus. A squeezed size isn't stored. Every pane scrolls to keep its focused row in view.
- **Narrow terminals** (below `layout.narrow_below`, 100 columns by default) show one side at a time, the one holding the focus (`h`/`l` move between them): the left side's columns, or the plan. There is no divider between them to drag. The open detail pane sits below when there are 24 rows. The status line names the pane.
- **Zen** (`z`) hides the left side and the detail pane; `P` toggles the left side.
- **The open editor** types on the bottom line, and the panes show where the text goes: ✎ on the row, tree entry or section header being renamed; for a new task, checklist item, project, folder or section, a ghost line with ✎ and the core's placeholder ("✎ New task") where it will appear: after its row, or before it for `O` (`EditingVm.above`); in place of an empty list's placeholder; after a tree entry's subtree.
- **Overlays** cover the panes: search (`/`, at most 104 cells wide), the trash (`g t`, each task with the place it goes back to), the keys (`?`, every description whole; `j`/`k` and Page Up/Down scroll), settings (`g s`). **Dialogs** sit over everything.
- **The bottom lines**: config problems and notices (red), the toast with its undo key, then either the open text field or the status line (pending key sequence, selection, clipboard, the sync label coloured by state (signed out is muted: only a failure is red), All/Yours, the help and quit keys). Where nothing else says it, the status line has the next keys: `a` actions, paste and clear with a selection or a clipboard, `o` in the tree, and how to make the first project.
- **Look**, on a terminal with 24-bit colour (`COLORTERM` is `truecolor` or `24bit`, or it is Windows Terminal): the theme picked in Settings, one of the core's eight (`ThemeVm.palette`). The tree, the lists, the plan and the detail pane each have a shade, and a task is a block of its own: a lighter card with its nature on the left edge and a blank line to the next one where they all fit. The focused block has the selection's colour and accent edges; selected ones have the colour alone. Done tasks keep the block with muted text; upcoming occurrences have none. With the System theme, the terminal's background, asked for at start (OSC 11), picks the light or the dark theme; a terminal that doesn't answer counts as dark, and so does every one on Windows.
- **Look, in 16 colours**: on other terminals, and with `terminal_colors = true` under `[theme]`, every default colour is the terminal's own, with no backgrounds: the focused row is reversed and selected rows are bold and underlined. In both looks a role set under `[theme]` wins. How well green and yellow read on a light terminal is that terminal's palette: where `nice` is faint, set it (`nice = "#0f7a32"`).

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
| Views | `/` search; `a` action menu; `?` keys; `\` stash column; `v` detail; `P` left side; `z` zen; `w` next plan mode; `g d` today, `g w` week, `g 2` 2 weeks, `g m` month; `[` `]` `.` previous, next, this period; `\|` turns the split; `g l` turns the lists, `g p` the days (nothing in Month); `<` `>` `=` grow, shrink, reset the plan; `Y` Yours/All; `D` fold done; `g t` trash; `g s` settings; `Ctrl-s` sync |

`q` and `Ctrl-q` quit unless your keymap binds them. Key sequences (`g t`) wait for their next key, shown on the status line; a key that doesn't continue the sequence acts on its own. Where the terminal supports it, the TUI asks for disambiguated keys (the kitty protocol), so `Ctrl-h`/`Ctrl-j` never read as Backspace/Enter.

**The mouse** works the dividers and the settings. Drag a divider, or double-click it to reset. In the settings a click works the Layout table (each word of a switch sets that side, `−` and `+` step the share, the number asks for one) and picks a theme; on any other line it only moves the highlight, and Enter does the rest. While a new task is being placed, a click on a list, a task, a day or a tree entry puts it there. The wheel moves the focus like Up and Down. Because the TUI takes the mouse, hold Shift while dragging to select text in the terminal.

**Text fields** take every key: the editor (titles, new tasks, checklist items, tree titles, quick add), the search box, a list dialog's filter, a typed date and settings prompts. Readline keys work: Left/Right, Home/End, `Ctrl-a`/`Ctrl-e`, `Ctrl-b`/`Ctrl-f`, `Alt-b`/`Alt-f` and `Ctrl`-arrows by word, Backspace/Delete, `Ctrl-w`/`Alt-Backspace` (word), `Ctrl-u`/`Ctrl-k` (to the start/end); bracketed paste inserts. Enter submits (in a checklist item it saves and opens the next one; `Esc` stops), Esc cancels. The search box: Enter hands the keys to the results, `/` goes back to the box. Only the search query, filters and the quick-add line reach the core on every keystroke; the rest on Enter.

**Descriptions** open in `$EDITOR`: `[defaults] editor`, else `$VISUAL`, else `$EDITOR`, else `vi`, on a temporary `.md` file. A changed file is saved; an unchanged one, or an editor that exits with an error, cancels. If no editor starts, the bottom line edits it instead (Alt-Enter for a new line).

## Dialogs and forms

- **Lists** (the action menu `a`, the project picker `m` with its filter, assignees `@`, "Move to…" for tree rows, the schedule sheet): `j`/`k` or arrows, Enter picks, Esc closes; in the action menu any other command closes it and runs on its rows. Entries show their key in your keymap (`ChoiceVm.command`), or their path, email or date; disabled entries are struck through; ✓ marks the current one.
- **Confirmations**: Enter or `y` confirms, Esc or `n` cancels; destructive ones are red.
- **Date picker** (`s`): `1`–`9` pick a shortcut (Today, Tomorrow, the rest of the week, Next Monday), or `j`/`k` and Enter; Tab (or `/`) types a date as `YYYY-MM-DD`, Enter sends it, and a date the core can't read keeps the picker open with its message; `x` clears the date; Esc cancels.
- **Repeat rule** (`T`; `T` on a template edits its rule; the action menu converts a template back to a task): fields Repeats (daily, weekly, monthly, yearly), Every N, On (weekdays: Space or `1`–`7`), Month and Day of month, Ends (never, after N times, on a date). Up/Down/Tab move between fields, Left/Right (or `h`/`l`, `+`/`-`) change one, digits type numbers. The core's words for the rule, or its error, show under the form; Enter saves, Esc cancels.
- **Project form** (action menu → Edit project…, or a new project): Title, Icon (an emoji), Colour (none, the eight presets, or a custom `#rrggbb`), Default assignee (anyone, or one member). Up/Down move, Left/Right choose, Enter saves.
- **Quick add** (`Ctrl-a`) asks for a name, then a place:
  1. **The name**: one line in a popup. Enter goes on, Esc cancels, an empty name stays. The capture syntax (`title @today|@tomorrow|@mon|@2026-12-24 #project[/section] !r|!g +stash`) works but isn't needed; the core's live preview shows what it sets.
  2. **The place**: the target list is outlined with the task in it as a ghost (`+ Buy paint`), the rest is dimmed, and the bottom line names the destination and the keys. The arrows move the outline between the lists, into the stash column when it is open, and left into the tree, where up and down walk the projects and show their lists. Enter adds the task (on a folder it opens or closes it), `t` adds it on today, a click adds it there, and Esc goes back to the name with its text. The new task has the focus.

  The keys are the keymap's (`open`, `schedule_today`, `focus_*`, `escape`). `iwilldo add` has no panes to place in and stays a single line.

The dialogs' working copies (typed text, a form's fields, the picker's highlight) are the shell's, as a GUI widget's would be; the core gets the whole answer (`DialogEvent::Date`, `Rule`, `Project`) and checks it.

## Settings

`g s` opens settings; `j`/`k` move between the lines that do something, Enter does it (the status line says what), Esc closes. Lines that need text ask for it on the bottom line.

- **Account**: signed out → Sign in (the browser opens Authentik on a loopback redirect; the URL is also shown in case no browser opens). Signed in → your name and colour (Enter: change them), Sign out… (the core's confirmation counts unsynced changes that would be lost).
- **Sync**: the sync label (coloured by state, with the count waiting), Sync now; the server (debug builds: Enter changes the server and the OIDC issuer).
- **Space** (when there is one): Rename… (owner); the members with their colour chips (owner: Enter removes one, after a confirmation); pending invites (owner: Enter cancels one, at once); Invite by username…; Delete this space… (owner, confirmed).
- **Spaces**: switch to another; Create a space….
- **Agent tokens**: Create a token… shows the new token once, with Copy it (the core's `CopyToken`) and Done (hide it); each token: Enter revokes it, once the core's confirmation is answered.
- **Layout**: the eight arrangements (each split with each plan mode), the one on screen marked `●`: how the lists run, how the days run (Month is a calendar) and the plan's share. Left and Right (or `h`/`l`) pick the column; Enter turns a direction or asks for the share; `-` and `+` step the share by 5. Reset the layout forgets them all and the dragged pane sizes.
- **Appearance**: Theme cycles System, Light and Dark; below it the eight themes, each as a swatch in its own colours (names alone in 16 colours), the current one marked `●`. Enter uses one, for its side (dark or light), here and in the GUI.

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

All of them run the same core on the profile's shared replica and session (`docs/runtime.md`): the profile is `--profile`, else `$IWILLDO_PROFILE`, else `[defaults] profile`, else `default`. Config problems print on stderr. Hidden, for scripts and tests: `dev seed-space`, `dev tasks`, `dev render FILE --width --height --format text|ansi|svg --scheme dark|light --typed TEXT` (a view model drawn by the TUI, with text in its open field), `login --headless USER` (debug builds: dev-oidc without a browser).

`add`, with or without a text, needs a space to add to. On a profile without an account or data it stops before anything is drawn, with `sync`'s "not signed in (iwilldo login)" on stderr and exit 1. Offline, or signed out with the data still there, it adds as usual.

**Running a development build by hand:** give it an empty environment and scratch directories, or it uses your own data and looks for your session in the desktop keyring (reached over the session bus, `docs/runtime.md`):

```sh
d=$(mktemp -d)
env -i HOME=$d XDG_CONFIG_HOME=$d/config XDG_DATA_HOME=$d/data XDG_STATE_HOME=$d/state \
  XDG_CACHE_HOME=$d/cache XDG_RUNTIME_DIR=$d TERM=$TERM target/debug/iwilldo status
```

## config.toml

`~/.config/iwilldo/config.toml` (`$XDG_CONFIG_HOME`, or `--config`), read by the TUI and the GUI. Anything wrong is reported at start (TUI: the notice lines; CLI: stderr) and the rest applies.

```toml
[keymap]                 # keys or sequences → commands (`iwilldo keys` lists them)
x = "toggle_done"        # bind x too
space = "none"           # unbind a default
"g i" = "open_trash"     # sequences: up to four chords
"ctrl-n" = "focus_down"  # modifiers: ctrl, alt, shift, super; "O" is shift-o

[layout]
sources_width = 16       # the tree, until you drag it: percent of the window, 10–60
                         # (at 16, the default, at least 24 columns)
detail_width = 30        # the detail pane, likewise
sources = true           # the left side open (true) or closed (false) at start; unset: as you left it
detail = false
plan = "today"           # "today", "week", "two_weeks" or "month" at start; unset: as you left it
split = "side_by_side"   # or "stacked" at start; unset: as you left it
narrow_below = 100       # columns below which the TUI shows one side at a time
# The week always starts on Monday.

[theme]                  # "default" (the theme's, or in 16 colours the terminal's), a colour name or "#rrggbb"
terminal_colors = false  # true: the TUI keeps the terminal's 16 colours
accent = "default"       # headings, today
muted = "default"        # secondary text (16 colours: dim)
danger = "red"           # errors, overdue
must = "red"             # the must nature marker
nice = "green"           # the nice nature marker
focus = "default"        # the focused row's background (16 colours: reversed)
selection = "default"    # selected rows' background (16 colours: bold underline)
chip = "default"         # chips without a colour of their own

[theme.colors]           # the app's colour presets (projects, members); unset ones follow the theme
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

`[theme]` `font` and `font_size` are the GUI's (`docs/desktop.md`). Colour names: `black red green yellow blue magenta cyan white` and their `bright_` forms (`grey` is bright black). The start layout is sent to the core once, after the first load, as `ToggleSources`, `ToggleDetail`, `SetPlanMode` and `SetSplit`.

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
- [x] **Recurring templates: create, edit the RRULE, convert task ⇄ template** — `flows::templates_convert_edit_and_convert_back`, `flows::an_upcoming_occurrence_goes_to_its_template`, `flows::the_rule_editor_shows_the_cores_error`, `forms::tests::the_rule_form_edits_every_part_of_a_rule`; `std__dialog__{rule,rule_error}`, `std__app__detail_{template,upcoming}`.
- [x] **Projects and folders: create, rename, icon, colour, nest, reorder, delete** — `flows::projects_and_folders` (with the confirmation), `forms::tests::the_project_form_edits_title_icon_colour_and_the_default_assignee`, `live` (a default assignee from the member list); `std__dialog__{project_form,confirm_delete,tree_parent,actions_project}`, `std__app__editing_new_project`.
- [x] **Search `/`** — `flows::search_from_the_keys`; `std__overlay__search*`.
- [x] **Yours/All, assignee chips, member colours** — `live` (a shared space: Yours hides the partner's task, the filter on screen), `ui::tests::styles_follow_the_view_model_and_the_theme` (chip colours from the presets); `std__app__{shared,shared_yours,detail_shared}`.
- [x] **Trash: list, restore, purge** — `flows::trash_list_restore_and_purge`; `std__overlay__trash*`.
- [x] **Settings: account, server URL, members and invites, agent tokens, spaces** — `live` (sign-in from the welcome screen with the debug server, profile, a token shown once, copied and revoked, invites, rename, the partner joining and being removed, a second space, switching, sign-out), `flows::settings_signed_out_offers_sign_in`, `flows::{settings_arrange_every_layout,settings_pick_a_theme,settings_work_with_the_mouse}` and `ui::tests::settings_mark_the_cell_and_keep_the_swatches` (Layout and Appearance), `cli` (`login`, `logout`); `std__overlay__{settings,settings_layout}`, `std__dialog__confirm_sign_out`, `std__app__welcome`.
- [x] **Sync status, offline queue, live updates** — `cli::login_add_status_sync_and_logout_against_the_server` (status and the count waiting, offline then synced), `live` (the partner's capture arrives over the event stream with no key pressed); the status line in every `std__` snapshot.
- [x] **Quick capture: `iwilldo add`, and quick add by name and place** — `shared_replica` (`iwilldo add` reaches a running TUI in a pty within a second, concurrent writers lose nothing), `cli` (`add` offline), `flows::quick_capture_with_its_live_preview` (`Ctrl-a`), `flows::the_quick_add_popup_is_one_line` and `shared_replica::the_quick_add_line_needs_a_space` (`iwilldo add` without a text), `flows::{a_named_task_is_placed_with_the_arrows,a_task_is_placed_on_today,a_task_is_placed_with_the_mouse}`, `ui::tests::{the_place_of_a_new_task_stands_out,placing_names_the_keymaps_keys}`; `std__app__placing_*`, `std__dialog__capture`, `std__capture__{empty,preview,another_day,where}`.
- [x] **Today widget** — not in the TUI column (—).
- [x] **Configurable keymap, layout and theme (TOML)** — `app::tests::every_default_binding_dispatches_its_command`, `app::tests::remaps_and_sequences_from_the_config`, `keys::tests`, `iwilldo-config`'s tests, `flows::the_config_sets_the_start_layout`, `ui::tests::{key_hints_follow_a_remapped_keymap,styles_follow_the_view_model_and_the_theme,the_help_overlay_shows_this_keymaps_keys}`, `ui::tests::{a_truecolor_terminal_shows_each_theme,the_terminals_colours_stay_when_asked_or_without_truecolor,the_configs_roles_win_over_the_theme,preset_colours_read_on_every_theme}`, `checks.tui-hm-module`.

The split: `flows::the_split_turns_and_resizes_by_keys`, `flows::{the_divider,every_pane_divider}_is_dragged_with_the_mouse`, `ui::tests::the_mouse_grabs_only_the_divider`. Zen and help: `flows::panes_zen_and_help`, `ui::tests::help_shows_every_description_whole`. The status line's keys: `ui::tests::the_status_line_says_what_comes_next`, `flows::the_first_project_comes_from_the_status_lines_keys`. The narrow fallback: `ui::tests::narrow_terminals_show_one_pane` (`narrow__*` snapshots).

## Tests and tiers

- **T0**: `cargo nextest run -p iwilldo-tui -p iwilldo-config` (unit, snapshot, `flows`, `live`, `cli`, `shared_replica`); clippy and fmt on the workspace.
- **Snapshots**: `ui::tests::every_fixture_at_the_standard_size` draws every `fixtures/viewmodels/*.json` at 160×45 (`std__*`), and `narrow_terminals_show_one_pane` ten of them at 80×30 plus one at 60×30 (`narrow*__*`), and `the_layout_at_three_sizes` a hand-made project in every plan mode and split direction at 80×24, 120×40 and 200×50 (`layout__*`), into `crates/tui/src/ui/snapshots/`. A new or changed fixture fails T1 until its snapshot is reviewed: `INSTA_UPDATE=always cargo nextest run -p iwilldo-tui --lib`, view the diff, commit. Snapshots hold characters, not styles: a palette change leaves them alone. Colours and attributes are asserted by the theme tests in `ui::tests` and shown by T5.
- **T1** (`nix flake check`): all of the above (the CLI tests set `IWILLDO_DEBUG=1`, as T1 builds release), plus `checks.tui-hm-module`: `hm-module.nix` evaluated under a stub home-manager twice (TUI-only under sway's options, with the GUI and a profile under niri-flake's), checking the generated `config.toml` loads with no issues (`iwilldo keys`), the helper's command, the bindings and window rules, and the snippets.
- **T5** (`nix run .#ux-shots`, or `nix run .#tui-shots` alone): every fixture drawn by the real `ui::draw` (`iwilldo dev render --format svg`) on a dark and a light terminal at 160×45, with the fixture's theme (Claude's when it follows the system), plus five at 80×30, rasterised by resvg with pinned fonts (DejaVu Sans Mono, Noto Color Emoji; box lines as strokes) into `$UX_SHOTS_DIR/tui` (default `target/ux-shots/tui`): 163 PNGs.

## Gaps and gotchas

- **The mouse doesn't select or drag tasks.** That is the GUI's; the matrix asks keys of the TUI.
- **`status` reads the member count from the Settings overlay** (opening it also loads the tokens and invites); the account and the server come from `ViewModel.account`.
- **The external editor hand-off** (pausing the input thread, leaving and re-entering the alternate screen) is exercised by hand; the tests cover the editor call and the App's side.
- **Settings and the help overlay keep a cursor and a scroll offset in the shell**: the core's `SettingsVm` has no focus.
- **The terminal's background is read once, at start**: when it changes from light to dark under a running TUI with the System theme, the TUI follows on its next start.
- T5 draws in 24-bit colour. `iwilldo dev render` with a config that sets `terminal_colors = true` draws the 16-colour look, on a fixed VS Code-like dark or light set; a real terminal shows its own colours.
- crossterm: the input thread polls (never blocks in `read`), so it can be paused while `$EDITOR` owns the terminal; `supports_keyboard_enhancement` reads the terminal and must run before the thread starts.
- insta inside a loop panics at the first mismatch; `snapshot_all` catches each so one run lists every changed snapshot.
