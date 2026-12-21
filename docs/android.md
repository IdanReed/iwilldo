# The Android shell (`shells/android`)

A Compose + Material 3 app (minSdk 28) that renders the core's `ViewModel` and performs its shell-bound effects; it holds no behaviour (PLAN §2, `docs/core.md`). Every gesture is one `Event` to the core, which decides what it means. Pins: ADR 0001 (Idid's: AGP 9.5.3, Gradle 9.9.2 from nixpkgs, JDK 21, Kotlin 2.4.21, Compose BOM 2026.11.01, compileSdk 37.2, NDK 28.2.13676358; Glance 1.2.0, AppAuth 0.11.1, WorkManager 2.12.0, Robolectric 4.18.1, Roborazzi 1.80.0).

Status: M3 C3 — the whole Android column of PLAN §5's matrix (checklist below), T2 and T3 green.

## Layout

```
shells/android/
  settings.gradle.kts, build.gradle.kts, gradle.properties, gradle/libs.versions.toml
  shared/          generated code only: BoltFFI bindings (CoreFfi, CruxShell), facet types, libiwilldo_ffi.so
  generated/       written by every nix script (git-ignored)
  app/src/
    main/kotlin/com/idanreed/iwilldo/
      IWillDoApp.kt        the process: one Core, its effect handlers, lifecycle, WorkManager
      MainActivity.kt      renders AppContent; performs the activity-bound effects (sign-in, links, haptics)
      core/Core.kt         the bridge: update(event), view (StateFlow + Compose state); Render re-reads view()
      core/Effects.kt      the handlers, and UiRequests (effects that need the foreground activity)
      effects/             Http (OkHttp), Time, Auth (Keystore session + AppAuthSignIn), Platform, ServerEvents (SSE)
      ui/                  AppContent (phases, phone tabs, wide panes), Panes (plan, sources), Rows, Detail,
                           Editor, Dialogs, Overlays (search, trash, help), Settings, Chrome, Theme, Markdown, Icons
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

- **Phone (< 600 dp): two destinations**, Plan and Sources (`NavEvent.SetMobileTab`), with a + button (`CommandId.QuickAdd`: the core's capture editor with its live preview).
  - **Plan**: the two weeks as one `LazyColumn` with sticky day headers, or Today alone (the 2w / 1d toggle, `NavEvent.SetPlanMode`); ‹ › and this week (`PrevWeek`/`NextWeek`/`ThisWeek`). Each day: its todo rows, the core's upcoming occurrences (greyed), its done rows. A placeholder ("Nothing planned") adds a task there on tap.
  - **Sources**: the selected source's lists with section headers (Today: the overdue group, with "Roll to today", and today's list; a project: its sections, done tasks under the core's fold). The menu icon opens a drawer with the entries (Today, Inbox, Stash, the project tree with counts): a tap selects (`Click`), a folder or the chevron folds (`Activate` / `ToggleExpanded`), ⋮ opens the core's action menu for the node (`Click` + `ActionMenu`: rename, edit project…, new project/sub-project/folder/section, move to…, move up/down, delete).
  - **The detail** (`PointerEvent.Activate` on a row) replaces the destination: title (tap → `EditTitle`), home (tap → `MoveToProject`), nature chips, day, assignee (shared spaces), recurrence (→ the rule editor), the Markdown description (tap → `EditDescription`), the checklist (toggle, tap to edit, add), and the core's `actions` with their enabled flags.
- **Tablets and landscape (≥ 600 dp)**: the desktop's panes — the sources' lists beside the plan, the entries as a column from 900 dp (else the drawer), the detail as a side panel. A drag may leave its pane: the row follows the finger over the panes with a line where it would land, and the release is one `Drop` there (a day schedules, a section moves, an entry moves the task to that source).
- **Rows** (`ui/Rows.kt`): the nature marker, the done checkbox, the title (light Markdown), a meta line (home chip with the project's icon or colour, day — "overdue 2d" in red —, stashed, checklist count, recurring, description, the assignee's initials on the member's colour), a calendar button and a grip. Tap: detail (select mode: `Click`, the core toggles); long press anywhere: drag; swipe either way or the calendar button: the core's schedule sheet (`PointerEvent.Swipe`).
- **Select mode** (menu → Select tasks, `NavEvent.SelectMode`): the bar shows the core's count and its bulk actions (`SelectionVm.actions`); dragging a selected row drags the selection. A cut or copy shows a banner with Paste (on the focused row) and Cancel.
- **Chrome**: the space name and sync label (tap: sync now), Yours/All in shared spaces, search, the menu (undo, redo, select, sync now, trash, settings, help). The core's toast is the undo snackbar, above the + button.
- **Editor, dialogs, overlays**: the open editor (`ViewModel.editing`) is a field above the keyboard (Save, Save + next for chains, Cancel; the core's errors under it). Lists (schedule sheet, project picker with filter, action menus, assignees) and the date picker are bottom sheets ("Pick a date…" opens Material's date picker); the rule editor, the project form and confirmations are dialogs. Search, trash, settings and help are full screens. System back is `NavEvent.Back` while the core has something to unwind (`canGoBack`), else it leaves the app.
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
- **Quick Settings tile** "Add task" (`CaptureTileService`) and the **widget's +** open `CaptureActivity`: a translucent dialog with the core's capture editor (`QuickAdd`) and its preview; it closes when the editor does.
- **The Today widget** (`TodayWidget`, Glance, 3×2 resizable): the stored `TodayWidgetVm` (title, "N overdue", today's rows, the empty text), as many rows as fit plus "+N more". A checkbox sends `WidgetEvent.ToggleDone` to the process's core (a cold start queues it until the replica is loaded); the action waits for the core's new widget state, then queues a sync. The title opens the app; the launcher's periodic redraw sends `WidgetEvent.Refresh`.
- **WorkManager**: a periodic `SyncWorker` (15 min, online) sends `AppEvent.BackgroundSync` and keeps the process alive until the round ends; a widget toggle queues a one-off run.

## The matrix (PLAN §5, Android column) — done, with the test per row

JVM = `ShellEventsTest` (each gesture sends the core's event) unless noted; device = the instrumented suite against the real core; shots = Roborazzi goldens of the fixtures.

| Row | Android | Tests |
|---|---|---|
| Sources: Today, Inbox, Stash, project tree | drawer / column of entries; a source's lists | JVM `sourcesPickASourceFoldAFolderAndOpenTheNodesMenu`, `theOverdueGroupRollsToToday`; device `PersistenceTest`, `MobileFlowsTest.aTaskBecomesARecurringTemplate` (Inbox); shots `mobile__sources`, `app__inbox/stash/project/tree_collapsed` |
| Plan: 2 weeks ⇄ Today; prev/next week | Plan destination, sticky day headers | device `MobileFlowsTest.thePlanTogglesTodayAndMovesByWeeks`; JVM `theWeekTheModeTheTabsAndQuickAdd`; shots `mobile__plan`, `app__plan_today`, `app__plan_next_week` |
| Create, edit, complete, nature, assignee, checklists | + / placeholders / editor; detail | device `MobileFlowsTest.theDetailEditsTitleNatureAndChecklist`, `PersistenceTest`; JVM `theDetailEditsThroughTheCoresCommands`, `aSharedDetailAssigns`, `theEditorSubmitsChainsAndCancels`, `anEmptyDayAddsATaskThere` |
| Move: drag + sheet | long-press drag in a list and across day headers with auto-scroll; between panes on wide screens; the schedule sheet on swipe or the calendar button | device `plan/PlanDragTest` (9, S3's gestures on the real Plan), `plan/PaneDragTest` (2, landscape), `MobileFlowsTest.aSwipeOpensTheScheduleSheetAndTheSnackbarUndoesTheMove`; JVM `DragMathTest`, `PlanRowsTest`, `planRowsReportTapsChecksSchedulesAndSwipes`, `theScheduleSheetChoosesByIndexAndSkipsDisabledChoices` |
| Multi-select, bulk actions; copy, cut, paste | select mode + the core's actions; clipboard banner | device `MobileFlowsTest.selectModeRunsBulkActionsOnTheSelection`; JVM `selectModeTapsToggleAndTheBarRunsTheCoresActions`, `theClipboardPastesOnTheFocusedRow`; shots `mobile__select_mode`, `app__clipboard_cut` |
| Undo/redo: snackbar + menu | the toast's Undo; menu Undo/Redo | device `aSwipeOpensTheScheduleSheetAndTheSnackbarUndoesTheMove`; JVM `theUndoSnackbarUndoes`, `theToastNeverCoversTheAddButton`, `theMenuUndoesRedoesSelectsAndOpensTrashSettingsAndHelp` |
| Recurring templates: create, edit the rule, task ⇄ template | detail → Convert to template / the recurrence chip → rule editor; template menu → Convert to task | device `MobileFlowsTest.aTaskBecomesARecurringTemplate`; JVM `theRuleEditorSendsTheSpec`, `aTemplatesRuleIsEditable`; shots `dialog__rule`, `dialog__rule_error`, `app__detail_template` |
| Projects and folders: create, rename, icon, colour, nest, reorder, delete | the entries' ⋮ (the core's tree menu), the project form, Move to…, Move up/down | device `MobileFlowsTest.projectsAndFoldersAreManagedFromTheTree`; JVM `theProjectFormSendsTheForm`, `theProjectPickerFilters`, `confirmationsConfirmOrCancel`; shots `dialog__project_form`, `dialog__tree_parent`, `dialog__actions_project` |
| Search | search screen, every keystroke | device `MobileFlowsTest.searchFindsAndGoesToATask`; JVM `searchSendsEveryKeystrokeAndGoesToAHit`; shots `overlay__search*` |
| Yours/All, assignee chips, member colours | chip in the bar; initials on member colours | JVM `yoursAndAllInASharedSpace`; shots `app__shared`, `app__shared_yours`, `app__detail_shared`, `dialog__assignee` |
| Trash: list, restore, purge | trash screen (purge after the core's confirmation) | device `MobileFlowsTest.theTrashRestores`; JVM `theTrashRestoresAndPurges`; shots `overlay__trash*` |
| Settings: account, server, members and invites, tokens, spaces | settings screen | device `SignInSyncTest` (debug server/issuer, sign-in), `HttpRoundTripTest`; JVM `settingsAreSettingsEvents`, `theWelcomeScreenSignsIn`; shots `overlay__settings`, `dialog__confirm_sign_out`, `app__welcome` |
| Sync status, offline queue, live updates | the bar's label; WorkManager; SSE in the foreground | device `HttpRoundTripTest.aStoredSessionSyncsWithTheServerAndListensForHints`, `.anUnreachableServerIsShownAsOffline`, `.theBackgroundWorkerSyncs`, `SignInSyncTest` (+ the script's server check); JVM `EffectsTest.liveUpdateLinesBecomeHints` |
| Quick capture: share target, QS tile, widget | `ShareActivity`, `CaptureTileService` → `CaptureActivity`, the widget's + | device `QuickCaptureTest` (5: the share sheet offers it, shared text, a shared link, the capture dialog, the tile clicked through `cmd statusbar`); JVM `quickAddPreviewsEveryKeystroke`, `ShellPiecesTest.sharedTextBecomesOneCaptureLine`; shots `capture__*` |
| Today widget: Glance, interactive | `TodayWidget` | device `WidgetToggleTest` (the test is the widget host: a tap on the drawn checkbox toggles the task in the real core and the widget redraws it ticked); shots `widget__*` (9, through `GlanceRemoteViews` + `RemoteViews.apply`) |
| Theme only | System/Light/Dark from the core's `ThemeVm` | every fixture light and dark; JVM `settingsAreSettingsEvents` (`SetTheme`) |

Not built (not in the matrix): TalkBack custom actions for moves (drag alone isn't accessible; the sheet and the menus are); long-press drag of tree nodes (the tree reorders and nests through the core's menu).

## Tests

- **JVM (T2, `testDebugUnitTest`)**: `ShellEventsTest` (each gesture on a rendered fixture sends the core's event), `FixtureDecodeTest` (every fixture decodes into the generated types and round-trips through bincode), `ShellPiecesTest`, `SignInSessionTest`, `EffectsTest`, `HttpEffectsTest`, `WireFormatTest`, `DragMathTest`, `PlanRowsTest`.
- **Screenshots (T2)**: `PhoneScreenshotTest` renders every non-`app__` fixture on a phone (360 × 780 dp) and a few `app__` ones as a phone shows them; `TabletScreenshotTest` renders the `app__` fixtures (the desktop panes) on a landscape tablet (1024 × 640 dp); both light and dark. `WidgetScreenshotTest` renders the widget through Glance. Fixtures are decoded from `fixtures/viewmodels/*.json` by reflection (`FixtureJson`, Idid's). A plain `testDebugUnitTest` **verifies** the goldens (`src/test/screenshots/`, 127 images); `nix run .#android-screenshots -- compare` writes diffs to `app/build/outputs/roborazzi/`, `-- record` rewrites them. Update goldens only with a viewed diff.
- **Instrumented (T3)**: real gestures (Compose touch injection on virtual time, `cmd statusbar` for the tile, a widget host for the widget) against the real Rust core: `PlanDragTest`, `PaneDragTest`, `MobileFlowsTest`, `QuickCaptureTest`, `WidgetToggleTest`, `PersistenceTest`, `HttpRoundTripTest` (a fake server on the device's loopback), `SignInSyncTest` (dev-oidc + iwilldo-server). A wait that times out captures the screen (`FailureShots`, pulled into `~/.cache/iwilldo/e2e/<checkout>/failures/`).
- **T5** (`nix run .#android-ux-shots`, verify.t5): the Roborazzi set (verified first) and `UxShotsTest`'s emulator captures of the real app on a seeded week (plan, a drag in flight, the sheet, Today, detail, sources, the drawer, select mode, quick add, search, settings, the capture dialog; light and dark) under `target/ux-shots/android/{roborazzi,emulator}/`.

### The sign-in e2e

`android-test-e2e` starts dev-oidc and iwilldo-server on loopback (ports: the emulator's + 10000 and + 10001, so 15582/15583 for the default emulator), forwards them with `adb reverse`, and passes `devOidcIssuer` and `syncServer`. `SignInSyncTest` sets them in the debug build's Settings, signs in (the test APK's `TestBrowserActivity` is the browser: it fetches dev-oidc's authorize URL for `login_hint=alice`, which redirects at once, and hands the redirect to AppAuth), gets "Personal" from the first sync, adds a task and waits until it synced; the script then checks the server holds it.

## Running things

```sh
nix run .#android-build                  # .so + bindings + types + assembleDebug
nix run .#android-emulator               # boot AVD iwilldo-api37_0 on 5582 (-- stop); IWILLDO_EMULATOR_PORT=… for another
nix run .#android-test-e2e               # T3 (+ dev-oidc, the server, the server check); extra args go to Gradle
nix run .#android-screenshots [-- verify|record|compare]
nix run .#android-ux-shots               # T5
nix develop .#android                    # gradle, adb, emulator, cargo, boltffi
```

A filtered run: `nix run .#android-test-e2e -- -Pandroid.testInstrumentationRunnerArguments.class=com.idanreed.iwilldo.MobileFlowsTest` (it skips the server check).

State is under `~/.cache/iwilldo/` (Gradle home, `ANDROID_USER_HOME`, the AVD, emulator logs, `e2e/<checkout>/` backend logs and failure screens). Emulator instances run `-read-only`, so several tracks can share the AVD on different ports; the e2e and ux-shots scripts take `~/.cache/iwilldo/e2e-<port>.lock` for the whole run, reuse a running emulator on their port and stop only one they started.

## Gotchas

1. **One core per process.** Activities, receivers, the tile, the widget's callbacks and workers can each start the process; an activity-scoped core (M2) would mean two Rust cores on one replica. Tests relaunch with `IWillDoApp.restartCore`.
2. **A toast over the + button** turned taps meant for "add" into Undo; the emulator caught it (the toast now sits above the button, and `theToastNeverCoversTheAddButton` guards it).
3. **A tap during the drawer's close animation** lands on the scrim; tests wait for the drawer to close (`awaitDrawerClosed`).
4. **A permanent column and a drawer** both composing the entries give duplicate nodes; the wide layout composes the drawer content only when the column isn't shown.
5. **Glance in a test host** draws at the widget's options size; set `OPTION_APPWIDGET_*` (and `OPTION_APPWIDGET_SIZES`) for a realistic placement. Glance puts a checkbox's content description on its wrapper, not on the `CompoundButton`.
6. **`TestListenableWorkerBuilder(context)`** hands the worker an instrumentation `ContextImpl`; build it with the app (`IWillDoApp`) so `applicationContext` is the app.
7. **The QS tile** binds only once it is in the panel: `cmd statusbar add-tile`, `expand-settings`, then `click-tile`.
8. **Robolectric dialogs and sheets** are separate windows a root capture misses; screenshot tests render them inline (`LocalInlineDialogs`).
9. The S2/S3 gotchas still apply (posting effects to the main looper, the Initial-pass long press, sticky headers in `visibleItemsInfo`, index anchoring while dragging, frame loops that stop).
