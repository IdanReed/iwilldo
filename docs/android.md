# The Android shell (`shells/android`)

A Compose + Material 3 app (minSdk 28) that renders the core's `ViewModel` and performs its shell-bound effects; it holds no behaviour (PLAN §2, `docs/core.md`). Every gesture is one `Event` to the core, which decides what it means. Pins: ADR 0001 (Idid's: AGP 9.5.3, Gradle 9.9.2 from nixpkgs, JDK 21, Kotlin 2.4.21, Compose BOM 2026.11.01, compileSdk 37.2, NDK 28.2.13676358; Glance 1.2.0, AppAuth 0.11.1, WorkManager 2.12.0, Robolectric 4.18.1, Roborazzi 1.80.0).

Status: M3 C3 — the whole Android column of PLAN §5's matrix (checklist below), T2 and T3 green. M3 P3 — the T5 review's Android defects D1–D20 fixed (`docs/reviews/m3-ux.md`; what's left needs the core: "Open questions" below).

## Layout

```
shells/android/
  settings.gradle.kts, build.gradle.kts, gradle.properties, gradle/libs.versions.toml
  shared/          generated code only: BoltFFI bindings (CoreFfi, CruxShell), facet types, libiwilldo_ffi.so
  generated/       written by every nix script (git-ignored)
  out/             android-release's signed APKs and their .sha256 (git-ignored)
  app/src/
    main/kotlin/com/idanreed/iwilldo/
      IWillDoApp.kt        the process: one Core, its effect handlers, lifecycle, WorkManager
      MainActivity.kt      renders AppContent; performs the activity-bound effects (sign-in, links, haptics)
      core/Core.kt         the bridge: update(event), view (StateFlow + Compose state); Render re-reads view()
      core/Effects.kt      the handlers, and UiRequests (effects that need the foreground activity)
      effects/             Http (OkHttp), Time, Auth (Keystore session + AppAuthSignIn), Platform, ServerEvents (SSE)
      ui/                  AppContent (phases, phone tabs, wide panes), Panes (plan, sources), Rows, Detail,
                           Editor, CaptureSheet, Dialogs, Overlays (search, trash, help), Settings, Chrome, Theme, Markdown, Icons
      plan/                the drag list (S3's, generalised): PlanRows, DragMath, LongPressDrag,
                           PlanDragController, DragList, PaneDrag (between panes)
      capture/             CaptureActivity (+ CaptureContent), CaptureTileService, ShareActivity
      widget/              TodayWidget (Glance), WidgetStore (the last TodayWidgetVm, on disk)
      sync/SyncWorker.kt   WorkManager: AppEvent.BackgroundSync
    debug/  release/       AuthConnections: debug builds allow dev-oidc over http
    test/                  JVM: Robolectric + Roborazzi, shell event tests, drag maths, wire format, effects
    test/screenshots/      the Roborazzi goldens
    androidTest/           on the emulator against the real Rust core (T3)
```

There is no gradlew: Gradle comes from the devshell, wrapped with the NixOS aapt2 override.

## The bridge and the process

`IWillDoApp` owns **one `Core` per process** (one Rust core over `<databases>/iwilldo.db`): the activity, the share target, the capture dialog, the widget's actions and the background worker all send to it. `ProcessLifecycleOwner` reports `AppEvent.Foreground` / `Background` (the core syncs and opens the live-update stream on foreground and stops it on background: SSE only in the foreground), configuration changes report `AppEvent.SystemTheme`. Effects arrive on Rust worker threads and inside `update`, so they are always posted to the main looper (S2 gotcha 5). Effects that need an activity (AppAuth's intent, starting an activity, haptics) go through `UiRequests`, a queue the activity collects while started. Debug builds log every event (`iwilldo-event`) and have `IWillDoApp.restartCore`, which tests use as a process relaunch (closing flushes the writes; the new core reads only the file).

Release builds send HTTPS only; debug builds may talk plain HTTP to the device, the emulator's host alias and loopback (`adb reverse`).

## Screens

- **Phone (< 600 dp): two destinations**, Plan and Sources (`NavEvent.SetMobileTab`), in a bottom bar that also holds the + button (`CommandId.QuickAdd`: quick add). The + sits in the bar, not over the list, so it covers no row.
  - **Plan** (`ui/PlanPane.kt`): a switch with the core's four modes (`NavEvent.SetPlanMode`), on its own line below 640 dp. Today, Week and 2 weeks are one `LazyColumn` in date order with sticky day headers; Month is a compact grid (`ui/Month.kt`: each date with its count of tasks left) over the same list, and a tap on a date scrolls the list to it. ‹ › and this week or month (`PrevWeek`/`NextWeek`/`ThisWeek`) in every mode but Today. Each day: its todo rows, the core's upcoming occurrences (greyed), then "Done · n" and its done rows. A placeholder ("Nothing planned") adds a task there on tap. Today mode lists the overdue group above the day, with "Roll to today"; without overdue tasks the day has no header of its own, since the pane's header says "Today, Wed 16 Dec" and the day's count. The other modes show the overdue count in a bar with "Roll to today". Every day, in the lists and in the month, takes a dragged task.
  - **Sources** opens on the sources: Inbox, Stash and the project tree with counts, then "New project". A tap selects (`Click`) and shows that source's lists (a project: its sections, each with "▾ Done · n", which folds; the Inbox and the Stash: their one list, under the pane's header); the back arrow, system back (when the core has nothing to unwind) and the Sources tab go back to the sources. A folder or the chevron folds (`Activate` / `ToggleExpanded`); ⋮ opens the core's action menu for the node (`Click` + `ActionMenu`: rename, edit project…, new project/sub-project/folder/section, move to…, move up/down, delete); "New project" is `PointerEvent.Run(the Inbox's entry, NewBelow)`, the core's new top-level project. Which of the two screens shows is the shell's navigation (`SourcesNav`, kept in `AppContent` so it outlives overlays and rotation); a source the core selects (a new project, search's go-to) shows its lists.
  - **The detail** (`PointerEvent.Activate` on a row) replaces the destination: title (tap → `EditTitle`), home (tap → `MoveToProject`), nature chips, day, assignee (shared spaces), recurrence (→ the rule editor), the Markdown description (tap → `EditDescription`), the checklist (toggle, tap to edit, add), and as buttons the core's other `actions` with their enabled flags (`detailButtons`: none that a control above already runs). An upcoming occurrence's detail is read-only (its controls disabled) and says it previews its template.
- **Tablets and landscape (≥ 600 dp)**: the desktop's split: the sources' lists on the left, the plan on the right with the core's share of the width (`LayoutVm.plan_share`; the plan keeps at least 300 dp, the lists 240 dp). Dragging the divider sends `SetPlanShare` on release, a double tap `ResetSplit`. 2 weeks are two columns when the plan has 480 dp; Month is a calendar with titles when it has 520 × 340 dp (a tap on a title opens it, a tap beside the titles shows that day's week, a long press drags a title). The menu's "Open/Close the stash" (`ToggleStash`) shows the Stash beside the lists from 460 dp, else under them. The entries are a column from 900 dp (1200 dp while the detail is open; else behind the menu button, in a drawer), the detail as a side panel, the + in the top bar. The core's `LayoutVm.sources_visible` (off in zen) hides the sources; the menu's "Hide/Show the sources" is `ToggleSources`. A drag may leave its pane: the row follows the finger over the panes with a line where it would land, and the release is one `Drop` there (a day schedules, a section moves, an entry moves the task to that source).
- **Rows** (`ui/Rows.kt`): a task is a rounded block on the palette's `card` shade (`card_selected` when selected), with an accent ring when it is dragged, or focused where the focus means something (`focusShown`: a wide layout with the detail open, or tasks on the clipboard). In it: the nature marker, the done checkbox, the title (light Markdown), a meta line (home chip with the project's icon or colour, day — "overdue 2d" in red —, stashed, checklist count, recurring, description, the assignee's initials on the member's colour), a calendar button and a grip. Tap: detail (select mode: `Click`, the core toggles); long press anywhere: drag; swipe either way or the calendar button: the core's schedule sheet (`PointerEvent.Swipe`).
- **Select mode** (menu → Select tasks, `NavEvent.SelectMode`): the top bar shows the core's count; rows show a selection circle instead of the done box, and selected rows an accent tint. The bottom bar has Schedule, Stash, Move and Trash, and More for the rest of `SelectionVm.actions` (done, today, reset, assign, nature, copy, cut, delete, paste). Dragging a selected row drags the selection. A cut or copy shows a banner with Paste and Cancel.
- **Themes** (`ui/Theme.kt`): every colour is the core's `ThemeVm.palette` (docs/layout.md §Themes). `shadesOf` reads it, `colorScheme` maps every Material role onto it, and `Pane` puts a pane on its own shade; no composable has a text colour of its own. Phones keep the system font. Settings lists the core's palettes, dark and light, each tile drawn in its own colours (`SettingsEvent.SetPalette`).
- **The capture sheet** (`ui/CaptureSheet.kt`, docs/layout.md §Quick add): quick add over the app and in `CaptureActivity`, from `DialogVm.Capture.sheet`. Its top is fixed (Cancel, Add, the name) and the choices scroll under it, above the keyboard: nothing in it moves when the keyboard opens, or a tap aimed at "Tomorrow" would land on a place. Every keystroke of the name is `DialogEvent.Filter`, a tap `CaptureWhen` or `CaptureWhere`, the "where" field `CaptureFilter`; Add, or the keyboard's Done in either field, submits the name. Add without a name is only dimmed: the tap goes to the core, whose error shows at the name. Back closes the open date picker first, then the sheet. Until the replica is loaded there is no sheet, and the plain editor takes the name.
- **Chrome**: the space name and sync label (tap: sync now), Yours/All in shared spaces, search, the menu (undo, redo, select, sync now, trash, settings, help). The core's toast is the undo snackbar, just above the bottom bar. The system bars' icons follow the core's theme (`applySystemBars`), not the system's.
- **Editor, dialogs, overlays**: the open editor (`ViewModel.editing`) is a field above the keyboard (Save, Save + next for chains, Cancel; the core's errors under it). Lists (schedule sheet, project picker with filter, action menus, assignees) and the date picker are bottom sheets, one line per entry with the entry's detail muted at its end (never a desktop key hint: `ChoiceVm.hint`); the date sheet shows "Fri 18 Dec" beside each name, and "Pick a date…" opens Material's date picker. The rule editor (its error under the field it names), the project form and confirmations are dialogs. Search, trash (an empty one says so at the top), settings (signed out: no member list or invites) and help (the gestures; Android has no keymap) are full screens. System back is `NavEvent.Back` while the core has something to unwind (`canGoBack`), else it leaves the app.
- **Welcome**: sign in, and a way to Settings (debug builds: server and issuer).

## Effects

| Effect | Android |
|---|---|
| `Http` | OkHttp (15 s connect, 30 s read/write); every response is `Ok`, transport failures `Err`; `http://` refused in release builds |
| `Time` | wall clock + the zone's offset; `After` on the main looper (the core re-arms on foreground) |
| `Auth` | `Load`/`Store`/`SignOut`: the session AES-GCM-encrypted with a Keystore key (`SessionStore`). `SignIn`: AppAuth (discovery from the core's issuer, Auth Code + PKCE in Custom Tabs, redirect `com.idanreed.iwilldo:/oauth2redirect`, token exchange; the session from the token response and the ID token's `sub`, `preferred_username`, `email`). No refresh token is an error. Debug builds accept http issuers (dev-oidc) |
| `Platform` | `ListenEvents`/`StopEvents`: `ServerEvents` (one SSE stream, hints → `AppEvent.ServerHint`); `CopyText`: the clipboard; `OpenUrl`: an `ACTION_VIEW`; `Haptic`: the activity; `CloseWindow`: nothing (no capture-only process) |
| `Widgets` | `Update { today }`: `WidgetStore` keeps it in memory and in `files/widget/today.bin` and redraws the widget |

## Quick capture, widget, background

- **Share target** (`ShareActivity`, `ACTION_SEND text/plain`): the subject and text joined into one line → `Event.Capture`; the core's "Added …" as a system toast.
- **Quick Settings tile** "Add task" (`CaptureTileService`) and the **widget's +** open `CaptureActivity`: a translucent window with the capture sheet (`QuickAdd`); it closes when the sheet does.
- **The Today widget** (`TodayWidget`, Glance, 3×2 resizable): the stored `TodayWidgetVm` (title, "N overdue", today's rows, the empty text), as many rows as fit plus "+N more". A checkbox sends `WidgetEvent.ToggleDone` to the process's core (a cold start queues it until the replica is loaded); the action waits for the core's new widget state, then queues a sync. The title opens the app; the launcher's periodic redraw sends `WidgetEvent.Refresh`. Its colours are the app's palettes: `Widgets::Update` carries none, so on every render `WidgetStore` keeps the theme now shown and the last light and last dark one (`files/widget/theme*.bin`), for the launcher's day and night; before the first theme the widget has the device's colours.
- **WorkManager**: a periodic `SyncWorker` (15 min, online) sends `AppEvent.BackgroundSync` and keeps the process alive until the round ends; a widget toggle queues a one-off run.

## Decisions

The layout is `docs/layout.md`'s; these are the choices it leaves to the phone.

- **Month on a phone is a compact grid over the days' list.** The grid shows dates and counts; the list below it holds the whole month, and a tap on a date scrolls to it. A seventh of a phone's width is too narrow for titles, and the list keeps every gesture a row has (checkbox, swipe, drag, menu). Every date in the grid also takes a dragged task. A pane at least 520 dp wide but under 340 dp high (a phone on its side) has the grid beside the list.
- **A drop on a day of the month goes to the end of that day.** A cell is too small to aim between two tasks. Reordering is done in the list.
- **2 weeks are two columns from 480 dp**, one per week, each in date order; below that, one list.
- **Wide screens are always side by side.** The stacked split (`LayoutVm.split`) is the desktop's: a tablet held upright has too little width left for a stacked plan's days. The shell never sends `ToggleSplit`. A project's sections stay one vertical list, which scrolls by touch in one direction only.
- **A phone has no stash column.** The Stash is a source there; only the wide layout shows it beside another source.

## The matrix (PLAN §5, Android column) — done, with the test per row

JVM = `ShellEventsTest` (each gesture sends the core's event) unless noted; device = the instrumented suite against the real core; shots = Roborazzi goldens of the fixtures.

| Row | Android | Tests |
|---|---|---|
| Sources: Inbox, Stash, project tree | the Sources tab's list of sources / the tablet's column; a source's lists | JVM `theSourcesTabOpensOnTheSources`, `sourcesPickASourceFoldAFolderAndOpenTheNodesMenu`, `theStashOpensInTheLeftSide`, `theMenuOpensTheStash`, `aSingleListSourceHasNoRepeatedHeader`; device `MobileFlowsTest.theSourcesTabOpensOnTheSourcesAndBackReturnsThere`, `PersistenceTest`, `MobileFlowsTest.aTaskBecomesARecurringTemplate` (Inbox); shots `mobile__sources`, `mobile__sources_list`, `app__inbox/stash/stash_column/project*/tree_collapsed` |
| Plan: Today, Week, 2 weeks, Month; prev/next week or month | Plan destination: sticky day headers, the month's grid or calendar | device `MobileFlowsTest.thePlanHasFourModesAndMovesByWeeks`; JVM `theWeekTheModesTheTabsAndQuickAdd`, `theOverdueTasksRollToToday`, `todayModePutsTheOverdueGroupAboveToday`, `aPhonesWeeksAreOneListInDateOrder`, `aMonthsDayScrollsTheListToIt`, `aTaskDraggedOntoAMonthsDayGoesThere`, `WideLayoutTest` (`thePlanHasTheCoresShareOnTheRight`, `theDividerSetsTheShareAndADoubleTapResetsIt`, `twoWeeksAreTwoColumns`, `theCalendarOpensTasksAndWeeks`, `aTitleIsDraggedToAnotherDay`); shots `mobile__plan`, `app__plan_*` on the phone and the tablet |
| Create, edit, complete, nature, assignee, checklists | + / placeholders / editor; detail | device `MobileFlowsTest.theDetailEditsTitleNatureAndChecklist`, `PersistenceTest`; JVM `theDetailEditsThroughTheCoresCommands`, `aSharedDetailAssigns`, `theEditorSubmitsChainsAndCancels`, `anEmptyDayAddsATaskThere` |
| Move: drag + sheet | long-press drag in a list and across day headers with auto-scroll; between panes on wide screens; the schedule sheet on swipe or the calendar button | device `plan/PlanDragTest` (9, S3's gestures on the real Plan), `plan/PaneDragTest` (3, landscape; one from the open Stash onto a day of the month), `MobileFlowsTest.aSwipeOpensTheScheduleSheetAndTheSnackbarUndoesTheMove`; JVM `DragMathTest`, `PlanRowsTest`, `planRowsReportTapsChecksSchedulesAndSwipes`, `theScheduleSheetChoosesByIndexAndSkipsDisabledChoices` |
| Multi-select, bulk actions; copy, cut, paste | select mode + the core's actions (four buttons and More); clipboard banner | device `MobileFlowsTest.selectModeRunsBulkActionsOnTheSelection`; JVM `selectModeTapsToggleAndTheBarRunsTheCoresActions`, `theSelectBarFitsAPhone`, `selectModeRowsShowTheirSelection`, `theClipboardPastesOnTheFocusedRow`; shots `mobile__select_mode`, `app__clipboard_cut` |
| Undo/redo: snackbar + menu | the toast's Undo; menu Undo/Redo | device `aSwipeOpensTheScheduleSheetAndTheSnackbarUndoesTheMove`; JVM `theUndoSnackbarUndoes`, `theToastNeverCoversTheAddButton`, `theMenuUndoesRedoesSelectsAndOpensTrashSettingsAndHelp` |
| Recurring templates: create, edit the rule, task ⇄ template | detail → Convert to template / the recurrence chip → rule editor; template menu → Convert to task | device `MobileFlowsTest.aTaskBecomesARecurringTemplate`; JVM `theRuleEditorSendsTheSpec`, `aTemplatesRuleIsEditable`; shots `dialog__rule`, `dialog__rule_error`, `app__detail_template` |
| Projects and folders: create, rename, icon, colour, nest, reorder, delete | "New project" after the tree; the entries' ⋮ (the core's tree menu), the project form (with the default assignee), Move to…, Move up/down | device `MobileFlowsTest.projectsAndFoldersAreManagedFromTheTree`; JVM `theSourcesOfferANewProject`, `theProjectFormSendsTheForm`, `theProjectFormSetsTheDefaultAssignee`, `theProjectPickerFilters`, `confirmationsConfirmOrCancel`; shots `dialog__project_form`, `dialog__tree_parent`, `dialog__actions_project` |
| Search | search screen, every keystroke | device `MobileFlowsTest.searchFindsAndGoesToATask`; JVM `searchSendsEveryKeystrokeAndGoesToAHit`; shots `overlay__search*` |
| Yours/All, assignee chips, member colours | chip in the bar; initials on member colours | JVM `yoursAndAllInASharedSpace`; shots `app__shared`, `app__shared_yours`, `app__detail_shared`, `dialog__assignee` |
| Trash: list, restore, purge | trash screen (purge after the core's confirmation) | device `MobileFlowsTest.theTrashRestores`; JVM `theTrashRestoresAndPurges`; shots `overlay__trash*` |
| Settings: account, server, members and invites, tokens, spaces | settings screen | device `SignInSyncTest` (debug server/issuer, sign-in), `HttpRoundTripTest`; JVM `settingsAreSettingsEvents`, `theWelcomeScreenSignsIn`; shots `overlay__settings`, `dialog__confirm_sign_out`, `app__welcome` |
| Sync status, offline queue, live updates | the bar's label; WorkManager; SSE in the foreground | device `HttpRoundTripTest.aStoredSessionSyncsWithTheServerAndListensForHints`, `.anUnreachableServerIsShownAsOffline`, `.theBackgroundWorkerSyncs`, `SignInSyncTest` (+ the script's server check); JVM `EffectsTest.liveUpdateLinesBecomeHints` |
| Quick capture: share target, QS tile, widget | `ShareActivity`, `CaptureTileService` → `CaptureActivity`, the widget's + | device `QuickCaptureTest` (6: the share sheet offers it, shared text, a shared link, the capture window, a share while the sheet is open, the tile clicked through `cmd statusbar`), `MobileFlowsTest.quickAddTakesADayAndAProjectByTaps`, `theKeyboardMovesNothingInTheCaptureSheet`; JVM `CaptureSheetTest`, `quickAddPreviewsEveryKeystroke`, `ShellPiecesTest.sharedTextBecomesOneCaptureLine`; shots `capture__*`, `mobile__capture` |
| Today widget: Glance, interactive | `TodayWidget` | device `WidgetToggleTest` (the test is the widget host: a tap on the drawn checkbox toggles the task in the real core and the widget redraws it ticked); shots `widget__*` (9, through `GlanceRemoteViews` + `RemoteViews.apply`) |
| Theme only | System/Light/Dark and the eight palettes from the core's `ThemeVm`, the system bars and the widget too | every fixture light and dark, `app__plan_week` in every theme; JVM `ThemeTest`, `settingsAreSettingsEvents` (`SetTheme`), `SystemBarsTest`; device `MobileFlowsTest.theStatusBarFollowsTheAppsTheme` |

Not built (not in the matrix): TalkBack custom actions for moves (drag alone isn't accessible; the sheet and the menus are); long-press drag of tree nodes (the tree reorders and nests through the core's menu).

## Tests

- **JVM (T2, `testDebugUnitTest`)**: `ShellEventsTest` (each gesture on a rendered fixture sends the core's event), `WideLayoutTest` (the tablet's panes for the core's layout and the open detail), `SystemBarsTest`, `FixtureDecodeTest` (every fixture decodes into the generated types and round-trips through bincode), `CaptureSheetTest`, `ThemeTest`, `ShellPiecesTest`, `SignInSessionTest`, `EffectsTest`, `HttpEffectsTest`, `WireFormatTest`, `DragMathTest`, `PlanRowsTest`.
- **Screenshots (T2)**: `PhoneScreenshotTest` renders every non-`app__` fixture on a phone (360 × 780 dp) and a few `app__` ones as a phone shows them; `TabletScreenshotTest` renders the `app__` fixtures (the desktop panes) on a landscape tablet (1024 × 640 dp); both light and dark. `WidgetScreenshotTest` renders the widget through Glance. Fixtures are decoded from `fixtures/viewmodels/*.json` by reflection (`FixtureJson`, Idid's). A plain `testDebugUnitTest` **verifies** the goldens (`src/test/screenshots/`, 180 images: `app__plan_week@theme-<name>` is one screen per theme, and the phone also renders `mobile__sources@list`, the Sources tab's second screen, and the plan's four modes, `app__plan_*@phone`); `nix run .#android-screenshots -- compare` writes diffs to `app/build/outputs/roborazzi/`, `-- record` rewrites them. Update goldens only with a viewed diff.
- **Instrumented (T3)**: real gestures (Compose touch injection on virtual time, `cmd statusbar` for the tile, a widget host for the widget) against the real Rust core: `PlanDragTest`, `PaneDragTest`, `MobileFlowsTest`, `QuickCaptureTest`, `WidgetToggleTest`, `PersistenceTest`, `HttpRoundTripTest` (a fake server on the device's loopback), `SignInSyncTest` (dev-oidc + iwilldo-server). A wait that times out captures the screen (`FailureShots`, pulled into `~/.cache/iwilldo/e2e/<checkout>/failures/`).
- **T5** (`nix run .#android-ux-shots`, verify.t5): the Roborazzi set (verified first) and `UxShotsTest`'s emulator captures of the real app on a seeded week (plan, a drag in flight, the sheet, Today, Week, Month, detail, the sources, the Inbox's list, select mode, quick add, search, settings, the capture dialog; light and dark) under `target/ux-shots/android/{roborazzi,emulator}/`.

### The sign-in e2e

`android-test-e2e` starts dev-oidc and iwilldo-server on loopback (ports: the emulator's + 10000 and + 10001, so 15582/15583 for the default emulator), forwards them with `adb reverse`, and passes `devOidcIssuer` and `syncServer`. `SignInSyncTest` sets them in the debug build's Settings, signs in (the test APK's `TestBrowserActivity` is the browser: it fetches dev-oidc's authorize URL for `login_hint=alice`, which redirects at once, and hands the redirect to AppAuth), gets "Personal" from the first sync, adds a task and waits until it synced; the script then checks the server holds it.

## Running things

```sh
nix run .#android-build                  # .so + bindings + types + assembleDebug
nix run .#android-release                # signed release APK → shells/android/out/ (see "Releases")
nix run .#android-release-selftest       # android-release end to end with throwaway keys (in T2)
nix run .#android-emulator               # boot AVD iwilldo-api37_0 on 5582 (-- stop); IWILLDO_EMULATOR_PORT=… for another
nix run .#android-test-e2e               # T3 (+ dev-oidc, the server, the server check); extra args go to Gradle
nix run .#android-screenshots [-- verify|record|compare]
nix run .#android-ux-shots               # T5
nix develop .#android                    # gradle, adb, emulator, cargo, boltffi
```

A filtered run: `nix run .#android-test-e2e -- -Pandroid.testInstrumentationRunnerArguments.class=com.idanreed.iwilldo.MobileFlowsTest` (it skips the server check).

State is under `~/.cache/iwilldo/` (Gradle home, `ANDROID_USER_HOME`, the AVD, emulator logs, `e2e/<checkout>/` backend logs and failure screens). Emulator instances run `-read-only`, so several tracks can share the AVD on different ports; the e2e and ux-shots scripts take `~/.cache/iwilldo/e2e-<port>.lock` for the whole run, reuse a running emulator on their port and stop only one they started.

## Releases

`nix run .#android-release` (in `nix/android.nix`, Idid's, renamed) builds the signed APK that Obtainium installs (`docs/install.md`). It does the following:

1. It checks the signing properties named by `IWILLDO_RELEASE_PROPERTIES` **before building anything** (`release-signing`, a small Java checker that reads them as Gradle and AGP do): all four keys are set, the keystore opens with `storePassword`, `keyAlias` is a private key that `keyPassword` unlocks, the key isn't the Android debug key, and its certificate's SHA-256 equals the pinned one (see below) and `IWILLDO_RELEASE_CERT_SHA256` when that is set. Otherwise it stops with one line saying what is wrong.
2. It builds the Rust `.so` for arm64-v8a and x86_64 with cargo's release profile (`boltffi pack android --release`), the Kotlin bindings and types, then `gradle assembleRelease`, which `app/build.gradle.kts` signs with the same properties. Extra arguments go to Gradle.
3. It checks the APK: the package is `com.idanreed.iwilldo`, it has a `versionName` and `versionCode`, it isn't debuggable, its native code is exactly arm64-v8a and x86_64 with `libiwilldo_ffi.so` in both, and `apksigner verify --print-certs` passes with that key's certificate as the only signer.
4. It copies the APK to `shells/android/out/iwilldo-<versionName>.apk` (git-ignored), writes `iwilldo-<versionName>.sha256` beside it (`sha256sum` format), and prints the size and the SHA-256.

| Variable | |
|---|---|
| `IWILLDO_RELEASE_PROPERTIES` | Required. The properties file: `storeFile` (relative to the properties file, or absolute), `storePassword`, `keyAlias`, `keyPassword`. There is no default location. |
| `IWILLDO_RELEASE_CERT_SHA256` | Optional. A certificate SHA-256 the key must also have (hex; colons and case don't matter). It adds to the pin and can't replace it. |
| `IWILLDO_RELEASE_REQUIRE_PIN=1` | Refuse unless a certificate is pinned. The release workflow sets it. |

Gradle guards the same thing on its own: packaging a release (`packageRelease`, or a bundle) depends on `checkReleaseSigning`, which fails with `Release signing: …` unless the properties are complete and the keystore exists. It never falls back to the debug key and never writes an unsigned APK. Debug builds, release compiles and the unit tests don't need the file.

`versionName` and `versionCode` live in `app/build.gradle.kts` (currently `0.1.0` and `1`). Bump both for every release, because Android refuses an update with a lower `versionCode`. The release is the tag `android-v<versionName>` (the bare `v<version>` tags are the server image's), and `docs/deploy.md` "Android releases" is the runbook.

The APK carries only arm64-v8a (phones) and x86_64 (the emulator), the ABIs `libiwilldo_ffi.so` is built for (`ndk.abiFilters`, as Idid ships). Without the filter, a dependency's 32-bit `.so` would let a 32-bit device install an app that can't load the core.

R8 is off (`isMinifyEnabled = false`, as in Idid), so the 0.1.0 APK is about 54 MB, mostly unshrunk dex. Turning R8 on needs keep rules first, for the BoltFFI JNI bindings (the native methods, and the classes the Rust side looks up by name) and for the generated types, and then a T3 run against the minified build.

### The keystore [CONFIRM]

The release key doesn't exist yet: creating it is the user's step. Keep it **outside the repo**, and **back it up** somewhere other than this machine. Android installs an update only when it is signed by the same key as the installed app. If the key is lost, every phone must uninstall to update, which loses the device's unsynced changes and its settings (the tasks themselves come back from the server on the next sign-in).

`docs/deploy.md` "Android releases" leaves open whether IWillDo gets its own key or reuses Idid's. One key per app limits the damage of a leak, so the default is a new one, made in `nix develop .#android` (keytool comes with the JDK):

```sh
umask 077
mkdir -p ~/.config/iwilldo-release               # any directory outside the repo
cd ~/.config/iwilldo-release
keytool -genkeypair -keystore iwilldo-release.jks -storetype PKCS12 \
  -keyalg RSA -keysize 4096 -validity 11000 -alias iwilldo \
  -dname "CN=IWillDo, O=idanreed"                  # asks for the password
```

Then write `release.properties` beside it with an editor (mode 600; a backslash in a password is written `\\`):

```properties
storeFile=iwilldo-release.jks
storePassword=<the password>
keyAlias=iwilldo
keyPassword=<the same password: a PKCS12 key has the store's>
```

To reuse Idid's key instead, point `IWILLDO_RELEASE_PROPERTIES` at Idid's properties file (its `docs/android.md` "The keystore") and pin Idid's fingerprint.

**Pin the fingerprint.** `keytool -exportcert -keystore iwilldo-release.jks -alias iwilldo | sha256sum` prints the certificate's SHA-256 in the pin's form (lowercase hex without colons; `keytool -list -v` shows the same value with colons). Put it in `nix/android.nix` as `releaseCertSha256` (it is `null` until then), and its colon form below and in `docs/install.md`, in one commit. From then on `android-release` refuses any other key, before building and again on the APK. Until then it accepts any key but the debug key and warns, and the release workflow refuses to run (`IWILLDO_RELEASE_REQUIRE_PIN=1`).

```
SHA-256: [CONFIRM] once the key exists
```

**Build:**

```sh
IWILLDO_RELEASE_PROPERTIES=~/.config/iwilldo-release/release.properties nix run .#android-release
```

To check an APK by hand: `$ANDROID_HOME/build-tools/37.0.0/apksigner verify --print-certs iwilldo-<version>.apk` in `nix develop .#android`.

**In CI**, the `android-apk` job of `.github/workflows/release.yml` writes the keystore and its passwords from the `android-release` environment's secrets into a 0600 properties file in the runner's temp dir and runs the same app with `IWILLDO_RELEASE_REQUIRE_PIN=1`. Uploading the key to GitHub is the user's choice and an **[APPROVAL]** step (`docs/deploy.md`); Idid's precedent is to sign locally and attach the APK to the release by hand.

**Tests.** Only throwaway keys, never the real one:

- **T1**, the `android-release-signing` check: `release-signing` on keystores generated inside the build sandbox. 6 accepted cases (a relative and an absolute `storeFile`, the pin with and without colons, an equal extra certificate, a JKS store with its own key password) and 12 refusals (no file, missing keys, no keystore, a wrong store or key password, an unknown alias, a certificate entry, the debug key, another certificate than the pin or the extra one, a malformed pin).
- **T2**, `nix run .#android-release-selftest` (the last part of the Android T2 step): the whole script with a key made in a temp dir. It runs an unpinned copy of `android-release` that writes its APK to the temp dir, so `shells/android/out/` never holds a throwaway-signed APK and the real pin doesn't stop the test. Three refusals that must come before anything is built (no properties; another certificate than `IWILLDO_RELEASE_CERT_SHA256`; nothing pinned with `IWILLDO_RELEASE_REQUIRE_PIN=1`), then the release build, its `.sha256`, and `apksigner verify --print-certs` showing the throwaway certificate alone.
- By hand (D2): the throwaway-signed release APK installs on the emulator, starts to the welcome screen and loads `libiwilldo_ffi.so`.

## Open questions for the core (T5 review, M3 P3)

What the Android column still needs from `crates/core` (the shell works around none of it):

1. **A top-level "New folder"** (a command, or a tree-level menu): "New project" after the tree runs `NewBelow` on the Inbox's entry; a folder has no such command, so it is still the Inbox's ⋮ → New folder (D3).
2. **"Open template" on an upcoming occurrence** (`DetailVm.actions`, or a command on the `Upcoming` row): the read-only detail can only say so (D9).
3. **The field a rule error is about** (`DialogVm::Rule.error_field`): the shell places the error by its words (`ruleErrorField`), falling back to the title (D19).
4. **Core text (K1):** `RemoveFromList` labelled by list ("Remove from day", "Unstash", "Delete", "Delete forever", X1); the capture preview's "#nowhere" warning (X2); the unassigned label ("Anyone") for the project form's default assignee, which Android still calls "None" (X3); nature names (X5); the trash rows' home (X10); a short label beside each quick date in `DialogVm::Date` (D12: Android formats the ISO date).
5. `ChoiceVm.detail` still repeats the key hint for one round; Android already hides it when it equals `hint`, so dropping it changes no Android golden.
6. **The widget's palettes with its update**: the light and the dark theme the core would use. The shell only knows a side once the app has shown it.

## Gotchas

1. **One core per process.** Activities, receivers, the tile, the widget's callbacks and workers can each start the process; an activity-scoped core (M2) would mean two Rust cores on one replica. Tests relaunch with `IWillDoApp.restartCore`.
2. **A toast over the + button** turned taps meant for "add" into Undo; the emulator caught it (the + is now in the bottom bar and the toast sits above the bar; `theToastNeverCoversTheAddButton` guards it).
3. **A tap during the drawer's close animation** lands on the scrim; tests wait for the drawer to close (`awaitDrawerClosed`).
4. **A permanent column and a drawer** both composing the entries give duplicate nodes; the wide layout composes the drawer content only when the column isn't shown.
5. **Glance in a test host** draws at the widget's options size; set `OPTION_APPWIDGET_*` (and `OPTION_APPWIDGET_SIZES`) for a realistic placement. Glance puts a checkbox's content description on its wrapper, not on the `CompoundButton`.
6. **`TestListenableWorkerBuilder(context)`** hands the worker an instrumentation `ContextImpl`; build it with the app (`IWillDoApp`) so `applicationContext` is the app.
7. **The QS tile** binds only once it is in the panel: `cmd statusbar add-tile`, `expand-settings`, then `click-tile`.
8. **Robolectric dialogs and sheets** are separate windows a root capture misses; screenshot tests render them inline (`LocalInlineDialogs`).
9. **Robolectric's `onAllNodesWithTag` finds a closed drawer's content** (composed off the left edge): check `boundsInRoot.right > 0` for "on screen" (`WideLayoutTest.exists`).
10. **State a phone screen keeps must live above the phase/overlay switch**: `Ready`/`Phone` leave the composition while an overlay shows, and `rememberSaveable` state goes with them (`SourcesNav` lives in `AppContent`).
11. The S2/S3 gotchas still apply (posting effects to the main looper, the Initial-pass long press, sticky headers in `visibleItemsInfo`, index anchoring while dragging, frame loops that stop).
