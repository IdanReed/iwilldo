# The desktop GUI (`iwilldo-desktop`)

The gpui shell (PLAN §1 "Desktop GUI", §5): gpui `=0.3.0`, gpui_platform `=0.3.0`, gpui-component `=1.0.0`, in process on `iwilldo-runtime` (docs/runtime.md). It renders the core's `ViewModel` and reports what the user did; what any of it means is the core's (docs/core.md). Code: `crates/desktop`; nix: `nix/desktop.nix`.

```sh
nix run .#iwilldo-desktop -- [--profile NAME | --replica PATH] [--config PATH]
nix run .#iwilldo-desktop -- --quick-add            # the quick-add window
nix run .#iwilldo-desktop -- --fixture fixtures/viewmodels/app__loaded.json [--theme dark]
nix run .#desktop-shots -- [--out DIR] [--only REGEX] [--size WxH] [--config FILE]   # every fixture, light and dark
nix run .#desktop-goldens [-- --only REGEX]             # the shots against the goldens (T2)
nix run .#desktop-wayland-e2e                            # real Wayland input (T2)
cargo nextest run -p iwilldo-desktop                     # the test-support suites (T1)
```

## Layout

docs/layout.md is the contract; this is what the GUI makes of it.

```
┌ space · Yours/All ─ [+ Add a task  Ctrl-a] ──────── panes · split · zen · search · undo · redo · trash · settings · keys ┐
│ Inbox     3 │ Week 2 left │ Month 1 left│ Ideas  │ Stash  2 ×║ [ Today │ Week │ 2 weeks │ Month ] │ ☐ Vacuum             │
│ Stash     2 │▐☐ Fix sink ▌│▐☐ Paint …  ▌│No tasks│▐☐ Read … ▌║ 14 – 20 Dec 2026 [1 overdue] ‹ ›  │ ⌂ Home › Week        │
│ ▾ Areas     │▐☐ Vacuum   ▌│             │        │           ║ Monday, 14 December       1 left  │ description          │
│   🏠 Home   │ Done · 1    │             │        │           ║▐☐ Fix the sink                   ▌│ Checklist        1/3 │
│   💼 Work   │             │             │        │           ║ Tuesday, 15 December              │▐☐ Bedroom …         ▌│
│ + New proj. │             │             │        │           ║ …                                 │ [actions]            │
├ the placing bar while quick add places a task · bulk actions of a selection ────────────────────────────────────────────┤
└ sync status · clipboard · config notices ·                                              toast [Undo] · ? keys ─────────┘
```

- **The tree** (left): Inbox, Stash, then folders and projects with chevrons, icons, colours, counts and overdue counts, and "+ New project" under it ("No projects yet" on a first run). Without a size of its own it takes `[layout] sources_width` of the window, between 180 and 300 px; dragged, it goes down to 140 px.
- **The selected source's lists**: a project has one list per section, and done rows fold under "Done · n". `Across` (the default) gives each a column of its own with its own scroll, and the row of columns scrolls sideways when they would be under 200 px; `Down` stacks them in one scrolling column.
- **The stash column** (`\`, the toolbar's stash button, its ×) sits between the lists and the plan.
- **Plan**: a Today / Week / 2 weeks / Month switch, the title, ‹ / This week / › (This month in Month; none in Today). On one line when the plan is wide enough, else on two.
  - Today: the overdue group with "Roll to today", then today. `Across` puts the overdue group in a column left of today.
  - Week, 2 weeks, `Down`: a column per week, Monday at the top. The days share the height (`geometry::share_heights`): a full day takes room from the others, and every day keeps its header and a row. `Across`: a row per week with a column per day, at least 140 px each, scrolling sideways under that.
  - Month: a row per week; a cell shows what fits and "+N more", and scrolls while it has the focus. A cell is one line per task, without chips.
  - Outside Today the header has "n overdue" and "Roll to today"; on a narrow plan they are one button labelled "n overdue".
- **The dividers**: a line with a grip, and an 11 px strip that grabs it, with a hover colour and a resize cursor. The panes follow the drag; the release sends one event.
  - Between the left side and the plan: `SetPlanShare`, and a double click runs `ResetSplit`. The core keeps a share per mode and direction. The toolbar's split button and `|` switch the direction. `[layout] plan` and `split` in `config.toml` set both at start.
  - Between tree and lists, between section columns, between lists and stash, and at the detail's edge: `SetPaneSize`, and a double click forgets the size. The section columns share one width.
  - `geometry.rs` applies the sizes and stops each divider where a pane would be too small (the plan 200×170 px, the lists 200, the stash 160, the detail 240, the stacked left side 120 px high).
- **Row density** follows the width of the row's column (`Density::for_width`). From 380 px (`Wide`) the title wraps beside its chips; under it (`Compact`) the title has the width and short chips go on a line under it; under 130 px (`Tight`) the checkbox, markers and chips have a line of their own above the title. Titles wrap to three lines. Search and the detail's checklist keep one line per row (`Full`), a month's cells one small line (`Cell`).
- **Detail** (right, `v`; `[layout] detail_width`% until its edge is dragged): title with its checkbox and nature, home/day/stash/recurrence/assignee facts, the description through gpui-component's Markdown view (click to edit in a modal text area; Ctrl-Enter saves), the checklist (a list like any other: click, drag, `c`), the core's `actions` as buttons (without the nature's: it has its dots), and "Created by …".
- **Overlays** replace the panes: search results (the text line is the search box), the trash (a block per task with the place it came from, Restore and Delete forever), help (the core's groups with *this* keymap's keys, `Keymap::keys_for`), and Settings.
- **Settings** is a layer of its own: account and sign-in, debug server/issuer, profile name and colour, the space with members, invites and removal, spaces, agent tokens shown once with Copy, appearance, layout, sync now.
  - Appearance: follow the system, light or dark, and a swatch for each of the eight colour themes (`SetPalette`).
  - Layout: a row for each of the eight arrangements (both splits with every plan mode), grouped by split and with the one on screen marked: how the lists and the plan's days run (`Down` / `Across`), and the plan's share, typed or stepped (`SetArrangement`). "Reset all layouts" is `ResetArrangements` (the dragged widths too).
- **Dialogs** are a modal over the window, drawn from `ViewModel.dialog` every frame (see Decisions).
- **Rows**: a checkbox (tasks and checklist items), a template's ↻, the nature dot, the title with inline Markdown (`**bold**`, `*italic*`, `` `code` ``, `~~strike~~`), then description/stash/checklist/day markers, the home chip with the project's colour, and the assignee chip (initials on the member's colour). Each is a block of its own (the palette's `card`), with a gap to the next. The focused one has an accent ring, a selected one the selected shade, and a pending cut is faded.
- **Look**: the core's palette (`ThemeVm.palette`, eight themes: docs/layout.md §Themes), flat (no shadows except dialogs), radius 4/6, no animation; the caret doesn't blink in screenshot runs. The tree, the lists, the plan and the detail each have a shade of their own. The window's appearance is sent as `AppEvent::SystemTheme` (at start and when it changes). `[theme]` in `config.toml` sets the accent, muted text, danger and the two nature colours over the palette (`#rrggbb` or a terminal colour name). Colour presets (`red orange yellow green teal blue purple pink`) have a light and a dark shade.
- **Text**: Consolas where the system has it, else the bundled Inconsolata, at 14 px. `[theme] font` and `font_size` change it. Rows, headers, icons, small text, dialogs and the quick-add window grow with the size: lengths that hold text go through `MainView::em` (`theme::em` outside it), never a bare `px`.

## Input

- **Keys**: `iwilldo-config`'s keymap, every binding (sequences included) a gpui `KeyBinding` to `RunCommand { command }` in the panes' key context (`IWillDoPanes`), forwarded as `Event::Command`. Text fields are never inside that context (the line, dialogs and Settings are siblings of the panes), so typing never fires a command. The defaults include Ctrl-Z / Ctrl-Shift-Z next to `u` / Ctrl-r.
- **Quick add in the window** (Ctrl-a, or "Add a task" in the top bar once there is a space; docs/layout.md §Quick add): a popup asks for the name (each keystroke is `DialogEvent::Filter`, its preview shows what the capture syntax says), and Enter closes it and starts placing.
- **Placing** (`ViewModel.placing`): the target list or tree entry has an accent outline and a ghost of the task at its end, everything else recedes, and the placing bar at the bottom says what goes where with "Add here", "Add to today" and "Change the name". Arrows move the target, Enter, `t` and Escape are the buttons. A click on a list, a day or a tree entry places it there (`NavEvent::PlaceIn`). On a wide window the bar's parts stay together in the middle.
- **The text line** in the top bar is the open one-line editor (`EditEvent::Submit`, Escape cancels; Enter in a checklist item is `SubmitAndNext`, which chains) or the search box (`NavEvent::SearchQuery` per keystroke; Up/Down move through the hits, Enter goes to the focused one, Tab leaves the box for the results). "Add a task" is there otherwise.
- **Dialogs**: a list dialog's filter sends `DialogEvent::Filter` per keystroke, Up/Down move the highlight, Enter picks; without a focused field (confirmations, the rule editor) Enter answers and Escape cancels; command keys still reach the core (the action menu forwards them).
- **Mouse**: click = `Pointer::Click` (Shift: range, Ctrl/Super: toggle), double click = `Activate`, a checkbox = `ToggleDone`, a chevron = `ToggleExpanded`, "Done · n" = `ToggleExpanded` with the section's id. Buttons that run commands (toolbar, detail actions, bulk actions, Undo) send the same `Event::Command` a key would; per-row buttons (trash) click the row first, as the keyboard would focus it. A **right-click** on a row, a tree entry or a trash row opens the core's action menu, as a desktop's context menu does: on a row of the selection it is the selection's menu (`ActionMenu`); any other row is clicked first (`Click` + `ActionMenu`). "+ New project" is the core's `NewBelow` on the Inbox entry (`Pointer::Run`: a top-level project, as `o` there); folders, sub-projects and sections are in each tree entry's menu.
- **Drag and drop**: every draggable row (tasks, templates, checklist items, tree projects and folders) drags itself, or the whole selection when it is part of it. Each list body has one drop handler; at the release, the target comes from the rows as painted: on a row, `Top`/`Bottom` of its middle; on a header or above the rows `DropAt::List { Top }`; below them `DropAt::List { Bottom }`. A list's body is all of its area, so the empty part of a day is `DropAt::List { Bottom }` of that day; rows scrolled out of sight take no drops. Exactly one `Pointer::Drop { rows, at }` per gesture, and none for a release outside the lists or a press under gpui's threshold. While a task is dragged every plan day that accepts it has a dashed outline, and the one under the pointer a solid outline and a fill. An insertion line shows where it would land; on a tree entry a task drag highlights the whole entry (it moves the task to that source) and a tree-node drag shows the line. List-level indicators only show where `ListVm.accepts_drops`; the drop is still sent and the core decides.
- **Window**: activation sends `Foreground`/`Background`; `Platform::CopyText` goes to gpui's clipboard; the runtime does the rest (sign-in on a loopback redirect, SSE, `xdg-open`).

## Quick add (`--quick-add`)

A capture-only process on the profile's replica (`Options.capture_only`) that shows the capture sheet (docs/layout.md §The capture sheet), drawn from `DialogVm::Capture.sheet`: the name, when, where, what else the name says, and Add. The core holds every choice.

| Part | Keys | Events |
|---|---|---|
| Name (focused first) | typing | `DialogEvent::Filter` |
| When | Left/Up, Right/Down; a click | `CaptureStep { When }`; `CaptureWhen` |
| The date picker, while it is open: the calendar | the arrows mark a day, which shows in the date field; a click takes one | `CaptureWhen::Day` |
| The picker's date field | `YYYY-MM-DD` | `CaptureWhen::Day` when the field is left or the task is added |
| Where | typing filters, Up/Down choose; a click | `CaptureFilter`, `CaptureStep { Place }`; `CaptureWhere` |

- Tab and Shift-Tab go through the parts, in a circle; arrowing onto "Another day…" opens the picker.
- Enter in any part, and Add, send `EditEvent::Submit` with the name, after the picker's day if one is marked. A date that can't be read adds nothing and says so.
- Once the task is saved the core's `Platform::CloseWindow` closes the window, and the running main window shows it through the shared replica. Until then the Add button reads "Saving…"; a failed save leaves the window as it was, with the error, and Enter tries again.
- Escape closes the date picker, then the window. After an Enter the window asks the core instead (`EditEvent::Cancel`), also for its own close button, so a task that is still being saved isn't lost.
- On Wayland it's a **wlr-layer-shell overlay** (namespace `com.idanreed.iwilldo.quickadd`, top of the output, exclusive keyboard: always on top, no window rule needed); elsewhere a `PopUp` window with app id `com.idanreed.iwilldo.quickadd`. 560×580 px at the default text size.
- It stays on its screen (`quick_add_size`, leaving room for a bar): the places give up their height first, then they scroll together with the calendar. The name, "when" and Add always show, and Tab brings the part it goes to into view. Wayland says which output a layer is on only once it is there, so the window opens at the size for the smallest output and then takes its own output's (`QuickAddView::fit`).
- A profile with no space has nothing to add to: the window shows the core's welcome text (or that the first sync is still to come) with no field, "Open IWillDo" (Enter: the main window on the same profile, a process of its own) and "Close" (Escape). With data it adds as always, signed out or offline.

Bind it in the compositor:

```kdl
// niri: ~/.config/niri/config.kdl
binds {
    Mod+Shift+A { spawn "iwilldo-desktop" "--quick-add"; }
}
```

```
# sway
bindsym $mod+Shift+a exec iwilldo-desktop --quick-add
```

Without layer shell (X11 sessions), float the pop-up: sway `for_window [app_id="com.idanreed.iwilldo.quickadd"] floating enable`; niri `window-rule { match app-id="com.idanreed.iwilldo.quickadd"; open-floating true; }`. Add `--profile NAME` for another profile. (`hm-module.nix`'s quick-add helper is C1's; the snippet above went to the orchestrator for it.)

## Screenshots and goldens

- `--fixture FILE.json` (repeatable, `--theme light|dark`) renders fixed view models with no core; gestures go nowhere (`IWILLDO_FIXTURE_EVENTS=1` prints them). A hidden `--shots LIST` takes `<name> <theme> <file>` lines, each optionally followed by `text <typed>` (what the user had typed in the field: a view model holds only the editor's starting text, so `app__editing_error` shows its emptied field and `capture__preview` its capture) or `drag <pane>/<title> -> <pane>/<title>/<top|bottom|middle|header|end>` (a drag held in flight: pressed on one painted row and moved onto another, dispatched as the platform would, released after the capture); with `--ready-file`, the app writes `<index> <name>` once each fixture is presented (two frames after it was drawn) and waits for the file's removal before showing the next, then quits. `--drag-scenes` prints the set's drags (`DRAG_SCENES`: a task from a project between a day's rows, on the empty part of a day in 2 weeks and in Month, over a tree entry; a tree node between entries; a section header that takes drops; the Overdue header, which doesn't).
- `desktop-shots` runs the packaged app (or `$IWILLDO_DESKTOP_BIN`, e.g. a cargo build, in `nix develop .#desktop`) under a private headless sway (1280×800 unless `--size` says otherwise, pixman) on lavapipe with pinned fonts (the bundled Inconsolata, DejaVu, Noto Color Emoji) and `--config`'s file, else no config, one process for the main window's fixtures and one for the `capture__` ones in the popup, and captures each with `grim`: `<fixture>.<light|dark>.png` and `<fixture>.<drag scene>.<light|dark>.png`, 178 shots, with one full screen for each theme that isn't Claude's. The sway seat hides its pointer.
- `desktop-goldens` (the T2 step) compares them with `crates/desktop/goldens/`. **Tolerance**: a shot matches when at most 0.1% of its pixels differ from the golden by more than 2% of the colour range (`magick compare -metric AE -fuzz 2%`); lavapipe and the font rasteriser are deterministic on one machine (two runs: identical), and the fuzz absorbs CPU-dependent antialiasing. Failures leave the shot and a diff image in `target/desktop-shots/failed/`.
- **Updating**: `UPDATE_GOLDENS=1 nix run .#desktop-goldens` rewrites the goldens that differ (and writes missing ones). Only together with a viewed diff: look at the shot and its `.diff.png` in `target/desktop-shots/failed/` first (run once without `UPDATE_GOLDENS`), then update, and say which and why in the commit.
- T5 (`nix run .#ux-shots`, step `desktop-verify-t5`) writes the same set to `target/ux-shots/gui/`.

## The matrix (PLAN §5, the GUI column)

Each row with the tests that prove it (`crates/desktop/tests/`; T1 runs them all, headless on gpui's test platform against the real core on a real replica holding the core's standard week; `gpui_interaction.rs` is the M2 suite, kept).

- [x] **Sources: Inbox, Stash, Projects tree (folders → projects → sections)** — `screens::the_panes_are_sources_plan_detail_left_to_right`, `screens::source_entries_select_their_source`, `screens::chevrons_and_double_clicks_fold_the_tree`, `screens::done_tasks_fold_under_their_section`, `screens::a_key_folds_the_focused_section_s_done_tasks` (`D`).
- [x] **Plan: Today, Week, 2 weeks, Month (Monday start); previous/next** — `screens::the_plan_moves_by_week_and_switches_to_today`, `screens::the_plan_mode_is_a_switch_and_today_has_no_weeks`, `screens::the_panes_are_sources_plan_detail_left_to_right`, `screens::plan_titles_wrap_and_their_chips_go_under_them`; roll overdue to today: `screens::the_overdue_header_rolls_overdue_to_today`; how the days share the height: `split::a_full_day_takes_room_from_the_others`, `split::the_focus_scrolls_a_day_and_a_short_week_into_view`, `split::a_month_s_cell_counts_what_it_has_no_room_for`.
- [x] **The split: the divider, side by side or stacked, the stash column (docs/layout.md)** — `split::the_divider_moves_live_and_reports_its_share_once`, `split::the_divider_stops_where_a_pane_gets_too_small`, `split::stacked_the_divider_moves_up_and_down`, `split::without_the_left_side_there_is_no_divider`, `split::the_config_sets_the_layout_at_start`, `overlays::settings_edits_every_arrangement`, `split::the_stash_beside_a_project_plans_and_takes_tasks`, and `geometry.rs`'s unit tests.
- [x] **Create, edit, complete, nature, assignee, checklists** — `screens::the_line_edits_titles_and_creates_tasks`, `screens::keys_move_focus_and_the_task` (nature, done), `gpui_interaction::clicks_focus_rows_and_checkboxes_toggle`, `dialogs::assigning_in_a_shared_space`, `screens::the_detail_edits_its_task` (checklist toggle, add with chaining, description, actions), `screens::the_detail_sets_the_nature`, `screens::the_detail_shows_the_nature_once`, `screens::a_new_row_s_place_is_marked_where_it_goes`; the action menu by mouse: `dialogs::a_right_click_opens_the_action_menu`, real Wayland right-click: `desktop-wayland-e2e` step 6.
- [x] **Move: reorder, schedule to a day, stash, move to a section, unschedule — drag + keys** — drags: `split::a_task_from_the_left_lands_on_a_day_in_every_mode`, `split::the_empty_part_of_a_day_takes_a_drop_stacked_too`, `split::rows_scrolled_out_of_sight_take_no_drops`, `drags::a_task_onto_an_empty_day_schedules_it_there`, `drags::a_drop_on_a_day_header_puts_it_first`, `drags::a_drag_across_days_and_within_a_day`, `drags::onto_the_stash_and_a_project_in_the_sidebar`, `drags::onto_a_section_header_in_a_project`, `drags::checklist_items_reorder_in_the_detail`, `drags::lists_without_drops_show_no_indicator_but_the_core_still_decides`, `drags::a_press_without_a_move_is_a_click_not_a_drag`; keys: `screens::keys_move_focus_and_the_task` (Ctrl-k, Ctrl-l), `screens::the_toast_offers_undo` (`r` unschedules), `dialogs::the_date_picker_schedules_by_click_grid_and_typing`, `dialogs::the_project_picker_filters_and_picks_by_keys`; real Wayland pointer: `desktop-wayland-e2e` step 2.
- [x] **Multi-select with bulk actions; copy, cut and paste** — `screens::clicks_select_ranges_and_toggles_and_bulk_actions_apply` (Shift/Ctrl-click, `J`/`K`, the bulk bar), `drags::a_dragged_selection_moves_as_one_drop`, `screens::copy_puts_titles_on_the_clipboard`.
- [x] **Undo/redo: Ctrl-Z / Ctrl-Shift-Z** — `screens::keys_move_focus_and_the_task` (Ctrl-Z, Ctrl-Shift-Z, `u`, Ctrl-r), `screens::the_toast_offers_undo` (the toast's Undo), `drags::a_dragged_selection_moves_as_one_drop` (one step per drop).
- [x] **Recurring templates: create, edit the RRULE, convert task ⇄ template** — `dialogs::the_rule_editor_converts_a_task_to_a_template`, `dialogs::a_refused_rule_keeps_the_editor_open_with_the_error`, `matrix::a_template_edits_its_rule_and_converts_back`, `screens::an_upcoming_occurrence_leads_to_its_template`.
- [x] **Projects and folders: create, rename, icon, colour, nest, reorder, delete** — `matrix::projects_folders_and_sections_are_created_from_the_tree`, `dialogs::the_project_form_edits_a_project`, `drags::tree_nodes_reorder_and_nest`, `dialogs::tree_nodes_move_through_move_to`, `dialogs::confirmations_answer_by_enter_click_and_escape` (delete), `dialogs::the_project_form_picks_any_member`; by mouse ("+ New project", a tree entry's menu): `matrix::the_tree_is_managed_by_mouse`.
- [x] **Search: `/` + box** — `overlays::search_types_in_the_box_and_goes_to_a_hit`, `screens::keys_still_reach_the_panes_after_a_toolbar_click`.
- [x] **Yours/All, assignee chips, member colours** — `screens::yours_and_all_and_member_chips_in_a_shared_space`; chips and colours in every shared fixture (`fixtures::every_fixture_renders_in_both_themes`, goldens `app__shared*`).
- [x] **Trash: list, restore, purge** — `overlays::the_trash_restores_and_purges`, `gpui_interaction::key_sequences_open_overlays`.
- [x] **Settings: account, server URL, members and invites, agent tokens, spaces** — `overlays::settings_signs_in_through_the_loopback_flow`, `overlays::settings_fields_send_their_events`, `overlays::debug_builds_set_the_server_and_issuer`, `overlays::a_new_token_is_shown_once_with_copy`, `overlays::revoking_a_token_asks_first`, `overlays::the_profile_colour_is_a_swatch_or_a_hex`.
- [x] **Sync status, offline queue, live updates** — `overlays::the_status_bar_shows_sync_and_the_offline_queue`, `matrix::another_process_s_write_shows_up` (the shared replica, as the runtime's watcher reports it); SSE hints are the runtime's (`crates/runtime` tests, testkit scenarios); real processes: `desktop-wayland-e2e` step 5.
- [x] **Quick add** — the window (`--quick-add`): `quick_add::a_name_and_enter_is_enough`, `quick_add::the_arrows_choose_when`, `quick_add::the_calendar_is_reached_and_used_by_keyboard`, `quick_add::a_typed_date_is_taken_or_refused`, `quick_add::typing_in_where_filters_and_the_arrows_choose`, `quick_add::shift_tab_goes_back`, `quick_add::clicks_choose_and_add`, `quick_add::escape_closes_the_picker_first`, `quick_add::adding_without_a_name_says_so_until_one_is_typed`, `quick_add::typing_previews_and_enter_captures_and_closes` (the syntax), `quick_add::on_a_small_screen_the_places_give_way`, `quick_add::without_a_space_it_offers_the_main_window`, `quick_add::with_data_it_adds_signed_out_and_offline`, `quick_add::every_when_fits_at_a_large_text_size`, `quick_add::a_date_out_of_range_adds_nothing`, `quick_add::closing_after_enter_waits_for_the_core`, `quick_add::the_capture_fixtures_render_in_the_popup`; real Wayland layer shell and keyboard: `desktop-wayland-e2e` step 5. In the main window: `screens::quick_add_in_the_window_previews_the_capture` and the `placing::` suite; real Wayland: `desktop-wayland-e2e` step 3 (the button, the name, the highlighted list; nothing is added before the second Enter).
- [x] **Today widget** — not in the GUI column (—).
- [x] **Configurable keymap, layout and theme: TOML** — `gpui_interaction::the_config_keymap_is_what_gets_bound`, `overlays::help_lists_the_keymap`, `matrix::the_config_sets_pane_widths_and_colours`, `matrix::the_config_sets_the_font_and_its_size`; dark/light: `screens::the_system_theme_and_settings_switch_dark_and_light`, `overlays::settings_picks_a_theme_by_its_swatch`, `fixtures::every_fixture_renders_in_both_themes`.

Every screen: `fixtures::every_fixture_renders_in_both_themes` draws every view-model fixture of the window, light and dark, and checks every row is painted, rows don't overlap, the panes run left side | plan | detail (the plan under the left side when stacked), and each dialog and overlay has its controls; the goldens compare their pixels. The drags held in the screenshot set: `fixtures::the_drag_scenes_hover_what_they_show`.

## Decisions

- **Dialogs are drawn by this view**, as a modal over the window, from `ViewModel.dialog` each frame, using gpui-component's controls (`Input`, `Textarea`, `Button`, `Kbd`, `Icon`) and its dialog surface's tokens. gpui-component's own dialog host keeps its own open/closed state, takes the focus and animates the entrance; the core owns whether a dialog is open and what it offers, command keys must still reach the core while one is open (the action menu forwards them), and screenshots must not catch an animation.
- **Lists and the tree are drawn by this view**, not gpui-component's `List`/`Tree`: those own their selection and focus (the core's here), and every row must be a drag source and a drop target with recorded bounds.
- **The month grid of the date dialog and the quick-add window is drawn here** (`calendar.rs` and `dates.rs`, Monday first): gpui-component's calendar marks the system clock's today, which would tie the goldens to the day they run; this one marks the core's `today`.
- **One-line editors live in the text line**, labelled with what is edited ("Rename", "New task", …) and, for a new row, where it goes ("after “Call the plumber”", "in Tue 15"). Their place is marked at the row too (review D4): a new row's ghost (what is typed, else "New task") right below its anchor, or above it when `EditingVm.above` (`O`); a renamed row shows the typed title in place, tinted. One copy of a row shown twice carries the mark: the focused one, else the first painted. The field itself stays in the line: a text field inside the panes would be under their key context, where every letter is a command. The description editor is a modal text area.
- **Icons** are gpui-component's Lucide names, served from inline SVGs (`icons.rs`, ISC licence): its asset crate's `bundled` feature pulls wasm-only TLS crates into the lockfile.
- **The colour theme has no config key**: it is the core's in-app preference (Settings → Appearance; `iwilldo-config` says so too); the system's appearance is followed by default.

- **A tree nobody sized stays between 180 and 300 px.** Under that the default share cuts project names short, above it only takes room from task titles.
- **A placeholder without text takes no line** (a day whose rows are all done or upcoming) unless it has the focus; the day's whole area takes drops.
- **Month cells are blank when empty**, without "Nothing planned"; a focused empty cell says it.

## Contract requests (crates/core)

M2's four are in (F2): `ChoiceVm.command` and `hint` (the action menu shows this keymap's keys), the project form's members with their ids (`ChoiceVm.id`), `EditingVm.above` (the ghost row's side) and `CommandId::ToggleDoneFold`. Open, from the M3 review (P2):

1. **A menu opened by `PointerEvent::Run { row, ActionMenu }` runs its command entries on that row.** Today `Action::Command` runs on the focus and selection at pick time, so a right-click menu has to click the row first (moving the focus). With the fix the GUI would send `Run` and keep the focus.
2. **`ActionMenu` in the trash overlay.** `dialogs::trash_menu` exists, but the overlay's command filter drops `ActionMenu`, so a right-click on a trash row opens nothing (the rows' Restore and Delete forever buttons are the mouse path).
3. **A top-level "New folder" (and "New project" appended at the end)** that needs no anchor row: "+ New project" under the tree runs `NewBelow` on the Inbox entry (first at the top level); a folder needs an entry's menu.
4. **Labels the GUI still writes**: the nature switch's tooltips ("Must do", "Nice to do", "Clear nature"), "Roll to today", "No projects yet", the plan switch's "Today" / "Week" / "2 weeks" / "Month", "This week" / "This month", "+N more", the quick-add notice before the first sync and its buttons (X3, X5).

## Gotchas

1. gpui-component's single-line `Input` emits `PressEnter` **and propagates** Enter: an ancestor `enter` binding fires too. Bind a dialog's Enter on a focusable leaf (`IWillDoModalKeys`), not around its fields.
2. `App::open_window` returns a `Task` in gpui 0.3: whatever needs the window (fixture driving, the ready file) must await it.
3. The test platform's window is 1536×1095 (`DEFAULT_WINDOW_SIZE`); layout assertions use shares of the viewport.
4. `Event` isn't `Clone`; the test recorder round-trips it through serde.
5. After a schedule or move takes the focused row out of its list, the core focuses the next row of that list: tests click the row again before the next command.
6. Screenshots: no caret blink (`Theme.cursor_blink = CursorBlink::steady()`), `LC_ALL=C` for the fixture order, Noto Color Emoji for project icons, and the fixture text is the view model's starting text (what the user typed isn't in a view model: `--shots` lines carry it, and every shot starts from an empty field).
7. A headless sway supports wlr-layer-shell, and wayvnc's virtual keyboard reaches an exclusive layer surface, so the popup is tested with real input.
8. A popup or preview hung under an element painted before the panes is covered by them: `deferred(..)` paints it last (and `occlude()` keeps the pointer off what is under it).
9. Synthetic input for a held drag: `Window::dispatch_event(PlatformInput::MouseDown/MouseMove { pressed_button: Some(Left) })` goes through gpui's own dispatch, so `on_drag`, `on_drag_move` and the drag preview behave as for the platform's events.
10. gpui-component 1.0's danger button is a pale tint by default (`button_danger` at 10–20%): set `button_danger*` in `Theme::update` for a solid fill.
11. gpui-component's text fields bind Tab (`IndentInline`) and Up/Down (`MoveUp`, `MoveDown`) themselves, deeper than any ancestor's binding: take those actions with `capture_action` around the field and stop them there.
