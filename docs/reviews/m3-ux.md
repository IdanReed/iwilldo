# M3 T5 review: the shells' screenshot sets

- **Scope:**
  - The GUI (`iwilldo-desktop`) and Android (Roborazzi + emulator) screenshot sets on `main` at `0d56539`.
  - The TUI set on `main` at `8008996`, after C1 merged. The TUI section was written in a second round.
- **How the sets were made:**
  - GUI and Android: `nix run .#ux-shots` in a scratch worktree of `main` (`0d56539`). Exit 0, `ux-shots: 2 steps passed`:
    - `android-ux-shots`: Roborazzi verified, then 127 Roborazzi + 25 emulator images (`target/ux-shots/android/{roborazzi,emulator}/`).
    - `desktop-verify-t5`: 112 GUI images (`target/ux-shots/gui/`).
    - The 112 GUI images and the 127 Roborazzi images are byte-identical to the goldens (`crates/desktop/goldens/`, `shells/android/app/src/test/screenshots/`).
  - TUI: `nix run .#tui-shots` alone, in the same scratch worktree updated to `main` (`8008996`). Exit 0, "117 images" (`target/ux-shots/tui/`). I didn't rerun the full `ux-shots`: the machine was loaded, and P2/P3 were using the emulator.
    - Between the two rounds, F2 regenerated the fixtures. Where the TUI shows the same thing as the other shells, I compared against the current fixture JSON.
- **Method:** every image was looked at. GUI and Android: light themes one by one, and dark themes in 2×2 or 4-across montages (each still readable). TUI: every fixture, full size or in 2×2 montages at 73 %, which is still readable. I looked at the dark (default) palette of every fixture and spot-checked the light one. I checked the images against PLAN §5 (the matrix, layout, keyboard, mobile, quick capture and look), `docs/core.md`, `docs/desktop.md`, `docs/android.md` and `docs/tui.md`. Where an image left a doubt, I checked the fixture JSON or the shell's code; the defect says so when that happened.
- **Image names:**
  - GUI: `gui/<fixture>.<light|dark>.png`.
  - TUI: `tui/<fixture>-<dark|light>.png` at 160×45 cells, and `tui/narrow__<fixture>-dark.png` at 80×30.
  - Roborazzi: `roborazzi/<fixture>[_dark|_phone].png`. A plain `app__*` name is the 1024×640 dp landscape tablet; `mobile__*`, `dialog__*`, `overlay__*` and `capture__*` are the 360×780 dp phone.
  - Emulator: `emulator/<scene>[-dark].png`. These are the real app on a seeded week, with today being Mon 21 Dec.
- **Severity:**
  - **blocker:** a §5 feature is unusable or missing in the shell.
  - **major:** a §5 feature is hard to reach or read in daily use, or a visible rendering bug.
  - **minor:** a wrong or confusing detail with a workaround.
  - **polish:** cosmetic.

## Counts

| Shell | blocker | major | minor | polish |
|---|---|---|---|---|
| GUI | 0 | 3 | 10 | 10 |
| Android | 0 | 1 | 10 | 9 |
| TUI | 0 | 1 | 4 | 9 |
| Cross-shell (core text, consistency) | 0 | 0 | 5 | 8 |

The cross-shell row grew in the TUI round: X12 is new (minor), and so are X11 and X13 (polish). X12 and X13 are the core side of GUI D8 and GUI D22.

---

## GUI (`iwilldo-desktop`, 1280×800)

### What's good

- The layout is §5's:
  - sources | plan | detail;
  - two rows of seven columns, Monday first;
  - today's column is tinted, and past days' headers are muted;
  - Today in the sources is the overdue group plus today's list.
- Nature is a small dot, member chips show initials on the member's colour, and home chips carry the project's colour and icon.
- The two themes match. Dark mode is clean, with no contrast loss on chips, markers or the focus edge (`*.dark.png`).
- The date dialog has a Monday-first grid with quick chips and typed entry (`dialog__date`).
- Help lists this keymap's keys (`overlay__help`).
- The toast's Undo sits next to the sync status (`app__toast`).
- Settings covers the whole §5 row: account, server, profile, members and invites, spaces, tokens, theme and sync now (`overlay__settings`).
- The `--quick-add` popup is clear (`capture__*`).

### Defects

**D1 (major): plan titles are cut to a few characters.** Images: `app__loaded`, `app__detail_task`, `app__shared`, `app__detail_shared` (both themes).
- **What's wrong:**
  - At 1280 px with the sources pane, a day column is about 137 px wide, and titles show about 9 characters ("Fix the si…", "Call the plu…", "Review PR…").
  - With the detail pane open (`app__detail_task`), the columns are about 80 px and titles keep 3–4 characters ("Fix…", "Pr…", "Vacu…"). Even "Nothing planned" becomes "Nothing…".
  - In a shared space the assignee chip comes before the title. `app__detail_shared` shows "C…", "V…" and, for Prepare slides, just ".". `app__shared` shows "Va…" next to "1/3 🏠 N".
  - Meanwhile each week row leaves more than half its height empty.
- **What §5 asks:** a dense, calm plan you can read. The plan is the GUI's main view, and `v` (the detail) is a daily key.
- **Fix:**
  - Let titles wrap to two or three lines in day columns; the vertical room is there.
  - Move the home, checklist and assignee chips to a second line under the title, as Android does, or drop them before the title goes below about 12 characters. The detail pane already has everything.
  - Narrow the default sources width while the detail is visible, or let the detail overlay the plan.

**D2 (major): the in-window quick-add preview is painted under the sources pane.** Images: `dialog__capture.light`, `dialog__capture.dark`.
- **What's wrong:**
  - With Ctrl-a, the core's live preview has six lines (title, In, On, Must do, Stashed, and the warning).
  - Only a box from x≈320 to 495 is visible, and inside it only the tail "…goes to the Inbox" can be read. The rest of the box lies under the sources pane.
  - The box is also see-through: the plan's "Fix the si…" row shows inside it.
  - The `--quick-add` popup (`capture__preview`) renders the same preview correctly.
- **What §5 asks:** quick capture whose preview shows where the task goes before Enter. That preview is the core's feature in every shell.
- **Fix:** draw the preview as a top-level overlay above every pane (a deferred or anchored layer), with an opaque surface background.

**D3 (major): there is no mouse path to manage projects, folders and sections, or to open the action menu.** Images: `app__empty_space`, `app__loaded`, `dialog__actions_project`.
- **What's wrong:**
  - The tree has no "+" and no header actions, and nothing in the GUI opens a context menu on right-click (I checked `crates/desktop/src`: no right-button handler).
  - Creating, renaming and editing a project, new folders and sections, Move to… and Delete are reachable only through keys: `o`/`i` on a tree row, or `a` for the action menu.
  - Help doesn't say that `o` on a tree row makes a project.
  - On a first run (`app__empty_space`), the sources pane shows Today, Inbox and Stash with nothing that hints at making a project.
- **What §5 asks:** the matrix row "Projects and folders: create, rename, icon, colour, nest, reorder, delete" ✓ in the GUI column, visibly reachable.
- **Fix:**
  - Right-click on a row opens the core's action menu (`Click` + `ActionMenu`, as Android's ⋮ does).
  - Add a "+" (New project / folder) on hover of the tree area, or below the tree.
  - Give the empty state a "New project" button.

**D4 (minor): editors live in the top line, far from the row, and nothing marks where a new row goes.** Images: `app__editing_new_task`, `app__editing_checklist`, `app__editing_title`, `app__editing_new_project`.
- **What's wrong:**
  - `o` puts "New task" in the toolbar. The plan shows only the focused row's tint, so whether the task lands above or below it, and in which list, isn't visible.
  - A new checklist item is typed at the top centre while the checklist is in the right pane.
- **What §5 asks:** `o`/`O` new below/above and `c` checklist item, with the fork's in-place feel.
- **Fix:** this is known (`docs/desktop.md` contract request 3, F2). Until then, draw a ghost row (an insertion line labelled "New task") at the target, and echo the target in the label ("New task in Wed 16, after Call the plumber").

**D5 (minor): the detail pane can't set nature.** Images: `app__detail_task`, `app__detail_shared`.
- **What's wrong:** the detail shows nature only as the title's dot when it is set. Neither the facts line nor the action buttons offer Must do / Nice to do. For one task by mouse, nature needs the keyboard (the bulk bar has it, but only for a selection).
- **What §5 asks:** a detail pane that holds the nature, among other things. Android's detail has nature chips (`roborazzi/mobile__detail`).
- **Fix:** add a three-way nature control (Must / Nice / none) to the facts line, as on Android.

**D6 (minor): no button rolls overdue tasks to today.** Images: `app__loaded`, `app__plan_today`.
- **What's wrong:** the sources' Overdue header shows "1 task" only, so the roll is `R` alone. Android shows "Roll to today" in the same header (`roborazzi/mobile__sources`).
- **What §5 asks:** "roll overdue to today" as one action.
- **Fix:** add a "Roll to today" header button.

**D7 (minor): destructive buttons are pale pink with pink text and read as disabled.** Images: `dialog__confirm_delete.light`, `dialog__confirm_sign_out.light`, `overlay__settings.light` ("Sign out", "Remove", "Delete this space…").
- **What's wrong:** low contrast on the one button that matters in each dialog.
- **What §5 asks:** good contrast in both themes.
- **Fix:** a solid danger fill with white text, or a red outline with dark-red text.

**D8 (minor): the list-dialog highlight can start on a disabled entry.** Image: `dialog__schedule_sheet`.
- **What's wrong:** "Today" is disabled (the task is already on today) but highlighted, so Enter does nothing.
- **What §5 asks:** a one-tap schedule sheet.
- **Fix:** start `highlighted` at the first enabled choice. That belongs in the core, so it fixes every shell.

**D9 (minor): an upcoming occurrence's detail is a dead end.** Image: `app__detail_upcoming`.
- **What's wrong:** a "Checklist" heading has nothing under it (no "No items"), and there are no actions. Nothing says this is a preview of a recurring template, or how to edit it.
- **Fix:** a line such as "Upcoming · from the template 'Take out the trash'" with an "Open template" action, and drop the empty checklist heading.

**D10 (minor): dialog titles show raw Markdown.** Image: `mobile__schedule_sheet.light` (the GUI's render): the title is "Read \*Dune\*". Rows render inline Markdown, and so do Android's titles.
- **Fix:** run dialog and detail titles through the same inline-Markdown renderer as rows.

**D11 (minor): the repeat-rule editor's controls are tiny.** Images: `dialog__rule`, `dialog__rule_error`.
- **What's wrong:** Daily/Weekly/Monthly/Yearly, Never/After/Until and the −/+ steppers are about 10 px text in about 16 px boxes, much smaller than the rest of the dialog. They are hard to hit and hard to read.
- **Fix:** use the dialog's normal button size.

**D12 (minor): the profile colour shows no current choice.** Image: `overlay__settings`.
- **What's wrong:** eight swatches with none ringed, and the colour as the word "blue" in a text field. Android ticks the chosen swatch.
- **Fix:** ring or tick the current swatch, and keep the text field for `#rrggbb` only.

**D13 (minor, coverage): the GUI set has no shot of a drag in flight.** No image shows the insertion line, the whole-entry highlight on a tree drop, or a list that refuses drops. T5 asks for drag affordances to be reviewed, and Android's set has `emulator/plan-dragging`.
- **Fix:** add a `desktop-shots` scene that holds a drag (gpui test-support or wayvnc pointer) over a day row, over a tree entry, and over the sources' section header.

**D14 (polish): the mouse pointer is in every shot.** An I-beam cursor sits at about (717, 107), over the focused row of Wed 16 (`app__loaded` and most `app__*`). Hide the pointer in the headless sway (`seat * hide_cursor 1`) or park it off-window.

**D15 (polish): toolbar icons.** Trash is a ⌫ "delete key" icon and keys/help is ⓘ. The two pane toggles have no on/off state. Use a trash can and a keyboard or `?` icon, and tint active toggles.

**D16 (polish): the plan header in Today mode.** Image: `app__plan_today`.
- The mode button names the current mode ("Two weeks" or "Today"), so it reads as a label rather than a switch.
- "‹ This week ›" stays in Today mode; Android hides it there.
- Fix: use a segmented 2 weeks | Today control, and hide the week navigation in Today mode.

**D17 (polish): a template row shows ↻ twice**, at the start and at the end (`app__project`, `app__detail_template`). Keep one.

**D18 (polish, tooling): some shots can't show typed text, so they read oddly.**
- `app__editing_error`: the field holds "Call the plumber" next to "Title can't be empty".
- `capture__preview`: an empty field above a filled preview.
- Fix: let `--shots` take the typed text per fixture.

**D19 (polish): Loading shows the "synced" check-circle icon next to "Starting…"** (`app__loading`). Use a neutral or spinner icon until the first sync status.

**D20 (polish): Welcome says "Sign in to sync" three times** (`app__welcome`): in the subtitle, under the button and in the status bar. Drop the line under the button.

**D21 (polish): search results span the whole 1280 px** (`overlay__search`), with the title far left and the day and home far right. Cap the result list's width, or put the chips right after the title.

**D22 (polish): folders in "Move to…" have no folder icon** (`dialog__tree_parent`: "Areas" looks like a project without an icon). Show the folder icon, as the tree does.

**D23 (polish): the detail's and bulk bar's actions are plain small text** (`app__detail_task`, `app__selection`), with no button affordance until hover. Use the ghost-button style the dialogs use.

---

## Android (Compose)

### What's good

- The phone Plan is §5's list: the two weeks with sticky day headers, today's header in the accent, and past days muted.
- Every movable row has a grip and a calendar button.
- A drag lifts the row and opens a clear gap where it will land, in both themes (`emulator/plan-dragging*`).
- The schedule sheet has §5's entries, and entries the drop rules refuse are disabled (`emulator/schedule-sheet`).
- Nature is a slim coloured edge, chips name the home in the project's colour, and member initials sit on the member's colour (`roborazzi/app__shared_phone`).
- The Today source has a "Roll to today" header action.
- The capture preview renders in full, in the app and in the capture dialog (`emulator/quick-add`, `capture-dialog-dark`).
- Tablets get the panes, with drag between them.
- The widgets read well in both themes and every state: loaded, empty, signed out, no data (`roborazzi/widget__*`).

### Defects

**D1 (major): the select-mode action bar shows 3 of about 13 bulk actions.** Images: `roborazzi/mobile__select_mode`, `mobile__select_mode_dark`, `emulator/select-mode`, `select-mode-dark`.
- **What's wrong:**
  - The bottom bar is a single row of text buttons, "Toggle done · Schedule date · Schedule today · Reset sch…", cut at the screen edge.
  - Stash, Move to project, Assign, nature, Copy, Cut, Delete and Move to trash are off-screen, with no fade, chevron or overflow to say the bar scrolls.
- **What §5 asks:** multi-select with bulk actions (select mode) ✓ in the Android column, visibly reachable.
- **Fix:** show 3–4 icon actions (schedule, stash, move, trash) plus a ⋮ overflow that opens the rest as the core's action sheet. At least, add an end fade and "More".

**D2 (minor): the Sources destination doesn't show the sources.** Images: `emulator/sources-today`, `sources-drawer`, `sources-inbox`, `roborazzi/mobile__sources`.
- **What's wrong:**
  - The Sources tab opens on the selected source's list, which defaults to Today and repeats what Plan shows.
  - Today, Inbox, Stash and the project tree are behind a hamburger drawer inside the tab (two levels of navigation).
- **What §5 asks:** "Sources lists each source".
- **Fix:** open the tab on the entries list, where a tap pushes the source's list with a back arrow. Or make the source title a dropdown and show the tree above the list when nothing is selected.

**D3 (minor): nothing visible creates the first project.** Image: `emulator/sources-drawer` (a fresh device: Today, Inbox and Stash only).
- **What's wrong:** "New project" is in Inbox's ⋮ menu, where nobody looks for it. Folders are the same.
- **What §5 asks:** the projects-and-folders matrix row.
- **Fix:** add a "+ New project" row (or a header button) at the end of the drawer's tree. See also GUI D3.

**D4 (minor): selected rows are hard to tell apart.** Images: `emulator/select-mode`, `roborazzi/mobile__select_mode`.
- **What's wrong:** the selection is a faint grey tint (light theme). The leading box stays the done checkbox, which is exactly where users tap to select.
- **Fix:** in select mode, swap the done box for a selection check (or overlay one), and use the secondary container colour for the tint.

**D5 (minor): touch screens show keyboard hints.** Images: `roborazzi/dialog__actions`, `dialog__actions_bulk`, `dialog__actions_project`, `overlay__help`.
- **What's wrong:**
  - The action sheets print the desktop keys under each entry ("v", "Space", "Ctrl-k", "Ctrl-Backspace").
  - Help is the keyboard map (j/k, Ctrl-h…), and doesn't explain the gestures.
- **Fix:**
  - Hide `ChoiceVm.detail` when it is a key hint on Android; this needs the core to separate hints from paths (`ChoiceVm.command` is already an F2 request).
  - Make Help on phones describe the gestures: long-press drag, swipe or the calendar button for the sheet, select mode, and the snackbar's Undo.

**D6 (minor): a section's done tasks can't be folded again.** Images: `roborazzi/app__project` and `mobile__plan` (done rows follow the todo rows with no "Done · n" header).
- **What's wrong:** Android draws a fold row only while folded (`PlanRows.extrasOf`), so once unfolded there is nothing to tap. The GUI always shows "Done · n".
- **Fix:** always draw the "n done" row, with ▾ when unfolded and ▸ when folded.

**D7 (minor): the + button covers row controls.**
- **Images:** `emulator/plan`, `plan-dragging`, `roborazzi/mobile__plan`, `app__toast_phone`; tablets: `app__detail_shared`, `app__detail_task`.
- **What's wrong:**
  - The FAB sits over the grip and calendar button of whichever row is at the bottom, and over a header's "1 left".
  - On tablets it sits over the detail pane's action buttons ("Assign to…", "Reset schedule").
- **Fix:** give the lists bottom padding of the FAB's height, so the last row can scroll clear. On tablets, anchor the FAB to the plan pane, not the window.

**D8 (minor): a tablet with the detail open shows four cramped panes.** Images: `roborazzi/app__detail_task`, `app__detail_shared`, `app__detail_template`.
- **What's wrong:**
  - At 1024 dp the entries, the source's list, the plan and the detail each get about 150–250 dp.
  - Titles wrap ("Call the / plumber"), and chips and headers ellipsize ("Home › We…", "Wednesday, 16 Decemb…", "… Roll to today").
  - The 2w/1d toggle shrinks to "2 | 1".
- **What §5 asks:** "Tablets and landscape get the desktop's two panes".
- **Fix:** fold the entries column into the drawer while the detail is open, below about 1200 dp.

**D9 (minor): an upcoming occurrence's detail looks editable.** Image: `roborazzi/app__detail_upcoming`.
- **What's wrong:** the nature chips, the day chip and "Add a description" are drawn enabled for a read-only projection.
- **Fix:** draw them disabled with a line "Upcoming · edit the template" and an "Open template" action. See also GUI D9.

**D10 (minor): with the in-app dark theme on a light system, the status bar is unreadable.** Images: `emulator/plan-dark`, `detail-dark`, `sources-*-dark`, `select-mode-dark` and `settings-dark`. The clock and icons are dark grey on black.
- **Fix:** set the system bars' icon appearance from `ThemeVm.dark` (`WindowInsetsControllerCompat.isAppearanceLightStatusBars`), not from the system theme.

**D11 (minor): the empty trash looks blank.** Image: `roborazzi/overlay__trash_empty`.
- **What's wrong:** the core's "The trash is empty." note is drawn at the very bottom, after the list, and the "Restored 1 task" snackbar sits over it. The screen reads as empty and broken.
- **Fix:** when there are no rows, show the note at the top or in the centre, as the GUI does.

**D12 (polish): the date sheet shows ISO dates.** Image: `roborazzi/dialog__date`: "2026-12-16". The schedule sheet and every other surface say "Wed 16 Dec". Use the core's short label.

**D13 (polish): headers are duplicated.**
- `emulator/plan-today`: "Today, Mon 21 Dec" above "Monday, 21 December".
- `emulator/sources-inbox`: "≡ Inbox ⋮" above "Inbox 9 left".
- Drop the inner header when the list is the only one.

**D14 (polish): the detail's buttons repeat its chips.** Images: `emulator/detail` and `roborazzi/mobile__detail`. "Schedule date" repeats the day chip, "Add checklist item" repeats "Add item", and "Edit description" repeats "Add a description". Hide actions that have an inline control.

**D15 (polish): the schedule sheet is tall.** Image: `emulator/schedule-sheet`. The 12 two-line entries with an empty leading column fill the screen. Put the days on one line each ("Wednesday · 23 Dec"), or show the week as a chip row.

**D16 (polish): the 3×2 widget wastes a row.** Image: `roborazzi/widget__loaded__3x2` leaves about a row's height empty under "+2 more". Count the rows from the real height.

**D17 (polish): the clipboard banner uses the error colour.** Image: `roborazzi/app__clipboard_cut`: "2 cut" on pink (maroon in dark). Use the neutral or secondary container.

**D18 (polish): tablets ignore zen.** `roborazzi/app__zen` is identical to `app__loaded`; the core says `sources_visible=false`. Either honour `LayoutVm` on tablets or note it as a deliberate deviation.

**D19 (polish): the rule editor's error sits under the dialog title, away from the field it names.** Image: `roborazzi/dialog__rule_error`. Put it under "Day of month" as a supporting text.

**D20 (polish): a signed-out device's only member is "me · owner".** Image: `emulator/settings`. Say "You (this device)", or hide Members until sign-in.

---

## Cross-shell inconsistencies (same fixture, different shells, or core text)

**X1 (minor, core): "Delete" on a day row means unschedule.**
- **Images:** GUI `dialog__actions`, `app__selection` and `app__clipboard_cut` (bulk bar: "Delete" next to "Move to trash"); Android `dialog__actions_bulk` ("Delete 2 items"); TUI `tui/dialog__actions` ("Delete d / x / Backspace"), `tui/dialog__actions_bulk` and `tui/overlay__help` ("Delete: Remove from this list…").
- **What's wrong:** `RemoveFromList` is labelled "Delete" whatever the list. On a day row it unschedules, which "Reset schedule" also does. The fork's label is "Remove from the day".
- **Fix:** label it by list in the core: "Remove from day", "Unstash", "Delete" (section rows), "Delete forever" (trash).

**X2 (minor, core): the capture preview contradicts itself.** Images: GUI `dialog__capture` (tail visible), Android `roborazzi/dialog__capture` and TUI `tui/dialog__capture`, where all six lines show.
- **What's wrong:** for "Buy paint @fri #home/month !r +stash #nowhere", the preview says "In: Home › Month" and then "No project matches 'nowhere'; the task goes to the Inbox". The title also keeps "#nowhere".
- **Fix:** the warning should say the token was kept as text, for example "'#nowhere' matches no project; kept in the title".

**X3 (minor): the unassigned value has four names.**
- **Images:**
  - The assignee dialog says "Anyone" (`dialog__assignee`, all three shells).
  - The project form's default assignee says "Shared" in the GUI (`dialog__project_form`), "None" on Android (`roborazzi/dialog__project_form`) and "Nobody (shared)" in the TUI (`tui/dialog__project_form`).
- **Fix:** take the label from the core and use "Anyone" everywhere.

**X4 (minor, core): "Nothing planned" comes before the day's planned occurrences.**
- **Images:**
  - GUI `app__plan_next_week` and `app__loaded` (Mon 21: "Nothing planned", then "Take out th…").
  - Android `roborazzi/app__plan_next_week`.
  - TUI `tui/app__loaded` and `tui/app__plan_next_week` (Mon 21: "Nothing planned", then "↻ Take out the…"). In narrow columns the TUI already shortens the placeholder to "·" (`tui/app__detail_task`).
- **What's wrong:** the placeholder says the day is empty right above a recurring occurrence.
- **Fix:** when a day has upcoming occurrences, keep the placeholder as a drop target but give it no text, or the text "+ Add".

**X5 (polish): nature names differ.**
- The GUI says "Must do / Nice to do / Clear nature" (help, bulk bar).
- The TUI says the same in help (`tui/overlay__help`) and "nice to do" in the detail (`tui/app__detail_shared`).
- Android's detail says "Must / Nice / Unsorted".
- Pick one set in the core.

**X6 (polish): the sync label contradicts itself.** "Synced just now · 1 change waiting" (`app__toast`, all three shells). Something like "1 change waiting · last synced just now", or "Syncing…" while the 2 s debounce runs.

**X7 (polish): the Welcome screens differ, three ways now.**
- GUI: "Welcome to IWillDo / Sign in to sync your spaces with the server."
- Android: "IWillDo / Plan your week, together. Sign in to sync your spaces."
- TUI: "Welcome to IWillDo / Sign in with your IWillDo account to sync your tasks." (`tui/app__welcome`). The account is an Authentik one, not an IWillDo one.
- All three repeat "Sign in to sync" under the button or in the status line.
- Fix: the same text everywhere, from the core.

**X8 (polish): the purge button differs.** The GUI says "Delete forever" (`overlay__trash`), and so does the TUI's key line (`tui/overlay__trash`: "d / x / Backspace delete forever"). Android says "Delete" (`roborazzi/overlay__trash`). All three confirm, but Android's row button should say "Delete forever" too.

**X9 (polish): the project form's title differs, three ways.** GUI "Edit “Home”", Android "Project", TUI "Edit project" (`dialog__project_form`).

**X10 (polish): trash rows don't say where the task lived.** Images: `overlay__trash`, all three shells ("Old idea · Deleted yesterday · 29 days left"). Add the home chip, so restoring isn't a guess.

**X11 (polish, core): the date picker's shortcuts carry ISO dates only.**
- **Images:** `tui/dialog__date` ("Now on 2026-12-16", "1 Today 2026-12-16 … 6 Next Monday 2026-12-21") and Android `roborazzi/dialog__date` (Android D12).
- **What's wrong:** `DialogVm::Date.quick[]` and `selected` are bare dates. The schedule sheet's `ChoiceVm.detail` carries "Wed 16 Dec" for the same days.
- **Fix:** give the date dialog the sheet's short labels, so no shell formats dates itself.

**X12 (minor, core): a list dialog's highlight starts on a disabled entry.**
- **Images:** GUI `dialog__schedule_sheet` (GUI D8) and TUI `tui/dialog__schedule_sheet`: "Today" is struck through and highlighted, so Enter does nothing.
- **Fix:** the core starts `highlighted` at the first enabled choice. One fix covers GUI D8 too.

**X13 (polish, core): folders in "Move to…" have no icon.** Images: GUI `dialog__tree_parent` (GUI D22) and `tui/dialog__tree_parent`, where "Areas" looks like a project with no icon. The folder's `ChoiceVm.icon` is empty. Give it a folder marker in the core, or a kind the shells can draw.

Behaviour that differs between shells and is listed in the shell sections:
- **Roll to today:** Android has the button. The GUI and the TUI have keys only (GUI D6; the TUI is keyboard-first, so it's fine there).
- **Done fold:** the GUI always shows the "Done · n" row. Android shows it only while folded (Android D6), and the TUI's unfolded lists have no marker either (TUI D11).
- **Making a project:** no shell has a visible entry point (GUI D3, Android D3, TUI D4).
- **Nature in the detail:** Android has chips. The GUI has none (GUI D5). The TUI shows it only once set, and has no key hint for it (TUI D14).
- **Profile colour:** Android ticks the current swatch; the GUI doesn't (GUI D12). The TUI names it ("Profile: Idan · blue").

---

## TUI (`iwilldo`, 160×45 and 80×30)

Reviewed on `main` at `8008996`, 117 images from `nix run .#tui-shots`: 56 fixtures × dark and light at 160×45, plus 5 narrow at 80×30. The `mobile__*` fixtures draw as the desktop panes, which is expected.

### The matrix (`docs/tui.md`) against the shots

Every row of the TUI column is visible in the set and reachable by keys:
- **Sources and plan:** `app__inbox`, `stash`, `project` and `tree_collapsed`; `app__plan_today` and `plan_next_week`.
- **Create, edit, complete, nature, assignee, checklists:** `app__editing_*`, `dialog__assignee`, `app__detail_*`.
- **Moves by keys:** `dialog__date`, `projects`, `projects_filtered` and `schedule_sheet`.
- **Selection and clipboard:** `app__selection`, `app__clipboard_cut`, `dialog__actions_bulk`.
- **Undo:** the toast's "u / Ctrl-z: undo" (`app__toast`).
- **Templates:** `dialog__rule`, `rule_error`, `app__detail_template`.
- **Projects and folders:** `dialog__project_form`, `actions_project`, `tree_parent`, `confirm_delete`; `app__editing_new_project`.
- **Search, trash, settings:** `overlay__search*`, `overlay__trash*`, `overlay__settings`.
- **Sync status:** the status line in every shot.
- **Quick capture:** `capture__*`, `dialog__capture`.
- **Keymap:** `overlay__help`, "keys from your config.toml".

So nothing is missing. The defects below are about reading and finding things.

### What's good

- The layout is §5's: sources | plan | detail.
  - Monday-first rows of seven, with today bold and marked "•", and past days muted.
  - No backgrounds, and only the terminal's palette.
  - The focused pane's title is bright and the others are muted.
- Rows are dense and calm:
  - a `▍` nature marker;
  - `○`/`✓`/`↻` for todo, done and template or upcoming;
  - chips give way (the least important first) before the title does, so the plan never shows an assignee chip in place of a title (unlike GUI D1).
- Shared spaces:
  - the assignee is an initial in the member's colour (`app__shared`, `detail_shared`);
  - "All"/"Yours" shows in the pane title and in the status line.
- In-window quick add shows the core's full preview (`dialog__capture`), unlike GUI D2.
- Dialogs show their keys at the bottom ("j/k · Enter pick · Esc close"), and action menus show this keymap's keys (F2's `ChoiceVm.command`). Destructive confirmations are red with "Enter/y" and "Esc/n" (`dialog__confirm_delete`, `overlay__trash_confirm_purge`).
- The trash's empty note sits at the top (`overlay__trash_empty`), unlike Android D11.
- The trash's key line says "delete forever".
- Narrow terminals show one pane at a time and name it in the status line ("Plan pane", "Sources pane"). When there is room, the detail stacks under the plan (`narrow__app__detail_task`).
- Both palettes are legible (light spot-checked on `app__loaded`, `app__detail_shared`, `app__shared`, `dialog__actions`, `dialog__project_form`, `overlay__settings` and `app__welcome`).

### Defects

**D1 (major): plan titles are cut to 6–9 characters whenever the plan has less than the whole width.**
- **Images:**
  - `tui/app__detail_task`, `app__detail_shared`, `app__detail_template` (detail open at 160 columns): "Fix the …", "Call the…", "Prepare …", "Review P…", "Expense …".
  - `tui/narrow__app__loaded`, `narrow__app__detail_task` (80 columns): "Fix the…", "Call t…", "Prepar…", "Review…", "Water …".
  - Even `tui/app__loaded`, with the sources pane only, cuts at about 13 characters: "Call the plu…", "Prepare slid…", "Expense repo…".
- **What's wrong:**
  - The two-weeks grid stays at seven columns down to `MIN_DAY_WIDTH = 9` cells (`crates/tui/src/ui/panes.rs`), and the side panes shrink only until the plan gets `7 × 12` cells.
  - A 12-cell column leaves the title about 8 cells after the marker, the box and the ellipsis.
  - The `v` detail (a daily key) and a half-screen terminal both land there, while each week row is more than half empty.
  - The days-list fallback exists, but only takes over below 9-cell columns.
  - This is the same symptom as GUI D1, though milder, because chips go first.
- **What §5 asks:** a dense plan you can read, and `v` for the detail.
- **Fix:**
  - Switch to the days list (or one week of seven) when a day column would be under about 18 cells.
  - Or wrap titles onto a second line in day columns; the rows are there.
  - Narrowing the sources pane while the detail is open would also help.

**D2 (minor): a new row's editor marks its anchor with ✎ and doesn't say where the new row goes.**
- **Images:** `tui/app__editing_new_task` ("○ ✎ Call the p…" in both copies, and "New task:" on the bottom line) and `tui/app__editing_checklist` ("✓ ✎ Living room", and "Checklist item:").
- **What's wrong:** ✎ on an existing row reads as "renaming this row", but the text goes into a new row below (or above) it.
- **What §5 asks:** `o`/`O` new below/above and `c` checklist item.
- **Fix:**
  - F2's `EditingVm.above` now says which side. Draw a ghost row with ✎ on that side, and keep ✎ on the row itself only for `Title` and `ChecklistItem` edits.
  - Name the target in the prompt: "New task (after Call the plumber, Wed 16):".
  - Repeats GUI D4.

**D3 (minor): an upcoming occurrence's detail invites an edit it can't take.**
- **Image:** `tui/app__detail_upcoming`: "No description · e to write one" under a read-only projection, and no action keys.
- **What's wrong:** the hint is drawn for any empty description (`panes.rs`), and nothing says the row is a preview of the template.
- **Fix:**
  - Skip the hint for `Upcoming` rows.
  - Add "Upcoming · edit the template", with the key that opens it.
  - Repeats GUI D9 and Android D9.

**D4 (minor): nothing on screen says how to make a project, or what to do with a selection.**
- **Images:** `tui/app__empty_space` (Today, Inbox and Stash, and nothing else), `tui/app__selection` and `app__clipboard_cut` (the status line says "2 selected", "2 cut" with no next key).
- **What's wrong:**
  - Projects come from `o` on a tree row (or `a`), but help describes `o` as "Add task after: Add a task after the focused one…" (`overlay__help`).
  - In the empty space, nobody would guess that `o` on the Inbox entry makes a project.
  - A selection doesn't hint at `a` for its actions.
- **Fix:**
  - Status-line hints in context: tree focused → "o new project · a actions"; a selection → "a actions · Esc clear".
  - Give help's `o` entry the tree case.
  - The same gap as GUI D3 and Android D3, in the TUI's form.

**D5 (minor): dialog titles show raw Markdown.** Image: `tui/mobile__schedule_sheet`, titled "Read \*Dune\*". Rows render inline Markdown. Render dialog titles the same way. Repeats GUI D10.

**D6 (polish, tooling): emoji are squeezed to one cell in the T5 images.**
- **Images:**
  - `tui/app__loaded` (the 🏠/💼 home chips in the sources' Today list);
  - `tui/app__detail_template` (the bold "Home" tree row);
  - `tui/dialog__project_form` (the icon field);
  - `tui/dialog__projects`, `dialog__projects_filtered`, `dialog__actions_project` (highlighted rows, where the reverse-video bar also starts with a stray block).
- **Cause:** `iwilldo dev render --format svg` gives a lone emoji span `textLength` of one cell (8.43), so resvg squeezes the glyph into it.
- **This is the exporter, not the TUI:** the cell layout is right (two cells follow the glyph), and the text snapshots count emoji as two cells.
- **Fix:** size spans by display width (`unicode-width`) in the SVG writer.

**D7 (polish): help cuts every description at the column edge** (`tui/overlay__help`: "Focus the next row; past a list's end, the …", "Remove from this list: trash from a section, un…"). `?` is the TUI's main reference.
- **Fix:** wrap descriptions onto a second indented line, or show the full text of the focused command at the bottom.

**D8 (polish): the search box shows the query twice.**
- **Images:** `tui/overlay__search` ("/ p" in the overlay and "/ p" on the bottom line), `overlay__search_empty`, `overlay__search_no_matches`.
- The results also span the full width, with the title at the left and the chips at the right edge, as in GUI D21.
- **Fix:** keep one input, and put the chips next to the title, or cap the width.

**D9 (polish): signed-out is drawn as an error.** Image: `tui/app__welcome`: the status line's "Sign in to sync" is red under a welcome box that already says to sign in. Use the muted colour for the signed-out state, and keep red for failures. See also X7.

**D10 (polish): member lines in Settings don't look actionable** (`tui/overlay__settings`).
- Owner actions are bold ("Rename…", "Invite by username…"), but "N Noa noa@example.com" is plain, and Enter on it removes Noa (after a confirmation).
- **Fix:** add "remove…" to the line, or make it bold like the other actions.

**D11 (polish): unfolded done tasks have no marker.**
- **Images:** `tui/app__project` (Week: "✓ Water the plants" follows the template with no "Done · 1"), and the Wed 16 column of `tui/app__loaded`.
- The fold row is drawn only while folded (`rows.rs`, `if list.done_folded`), so nothing shows that `D` folds them.
- **Fix:** draw a muted "▾ n done" line before unfolded done rows, like the GUI's "Done · n". Same as Android D6.

**D12 (polish, tooling): some shots can't show typed text.**
- `tui/app__editing_error`: "Title: Call the plumber" next to "Title can't be empty".
- `tui/dialog__capture` and `capture__preview`: a placeholder field above a filled preview.
- Same as GUI D18; `dev render` could take the typed text.

**D13 (polish): green on the light palette is faint.** Images: `tui/app__loaded-light` ("Home › Week"), `tui/app__detail_shared-light` ("nice to do"). The T5 light palette is a stand-in, but many light terminal themes have a bright green. Consider a darker default for `nice` and green chips when the terminal background is light (OSC 11 query), or say so in `docs/tui.md`.

**D14 (polish): the detail doesn't show nature until it's set, and its key list leaves out 1/2/3.** Image: `tui/app__detail_task` (Vacuum: no nature line, and the action keys stop at "Ctrl-Backspace Move to trash"). The keys work and help lists them. Add "1/2/3 nature" to the detail's key list (it comes from `DetailVm.actions`, which has no nature entries; compare GUI D5).

### GUI and Android findings that the TUI repeats or avoids

- **Repeats:**
  - GUI D1, milder (TUI D1);
  - GUI D3 and Android D3 (TUI D4);
  - GUI D4 (TUI D2);
  - GUI D8 (X12);
  - GUI D9 and Android D9 (TUI D3);
  - GUI D10 (TUI D5);
  - GUI D18 (TUI D12);
  - GUI D21 (TUI D8);
  - GUI D22 (X13);
  - Android D6 (TUI D11);
  - Android D12 (X11).
- **Avoids:**
  - GUI D2: the preview is complete.
  - GUI D17: one ↻ per template.
  - GUI D19: "Starting…" with no icon.
  - Android D11: the empty-trash note is at the top.
  - Android D5: the keys shown are the keymap's own.
- **Not applicable** (no mouse or touch, by design, `docs/tui.md`): GUI D3's mouse half, D7, D11–D16, D23, and Android D1, D2, D4, D7, D8 and D10.
