# The iOS shell (`shells/ios`)

> **Status (M3 C4, 2026-12-21):** iOS's whole column of PLAN §5's matrix is built. Everything that isn't a SwiftUI view lives in `IWillDoKit` and is tested on Linux, against every fixture in `fixtures/viewmodels/` and against the real core over FFI. The SwiftUI app, the widget and the share extension are thin views over `IWillDoKit`'s screen models and are **syntax-checked only** until the Xcode 27.1 SDK is installed (`nix run .#ios-sdk-setup`): then `nix run .#ios-build` type-checks, links and packs them. Nothing here has run on a phone yet.

The SwiftUI app for the partner's iPhone (PLAN §0). Like every shell it renders the core's `ViewModel`, performs the core's shell-bound effects and reports gestures; it holds no behaviour (PLAN §2, `docs/core.md`). It is built on Linux with xtool and installed with SideStore (PLAN §7, Idid's ADR 0003).

## Commands

```sh
nix run .#ios-codegen        # Generated/: Swift types, BoltFFI bindings, type schema, Info.plists
nix run .#swift-linux-test   # codegen, iwilldo-ffi staticlib, swift build + swift test (Linux)
nix run .#ios-build          # needs the SDK: out/IWillDo.ipa (app + widget + share) + out/IWillDoFFI.xcframework
nix run .#ios-sdk-status     # is the SDK there? how to install it
nix run .#ios-sdk-setup -- ~/Downloads/Xcode_27.1.xip   # one-time, the user's step (PLAN §11.2)
UPDATE_IOS_SCREENS=1 nix run .#swift-linux-test         # rewrite the screen digests after a reviewed change
```

`nix run .#verify` (T2) runs `swift-linux-test`, then `ios-build` when the SDK is installed, and prints `SKIP ios-build: SDK missing …` otherwise. `IWILLDO_IOS_CONFIGURATION=debug nix run .#ios-build` builds the debug configuration: the only one that talks plain HTTP to local addresses and lets Settings change the server and the OIDC issuer. Build outputs (cargo target, SwiftPM scratch) live in `~/.cache/iwilldo/ios/<checkout>/`, keyed by the checkout's path, so worktrees never share them. **T5:** no iOS screenshots until the SDK exists; the screen digests below are the evidence.

## Layout

```
shells/ios/
  Package.swift          one SwiftPM package: xtool, swift test on Linux, Xcode later
  xtool.yml              app com.idanreed.iwilldo + extensions .widget and .share (3 App IDs)
  boltffi.apple.toml     overlay enabling [targets.apple] for `boltffi generate swift`
  Generated/             (git-ignored) SharedTypes + Serde, IWillDoFFI bindings, schema.json, Info/
  Sources/
    CIWillDoFFI/         module map over the generated boltffi.h (git-ignored), links libiwilldo_ffi.a
    IWillDoKit/          Foundation only, Linux-tested (below)
    IWillDoCore/         FfiBridge: IWillDoKit's Core over BoltFFI's CoreFfi (links Rust)
    IWillDoUI/           SwiftUI shared by the app and the extensions: colours, rows, chips, the widget's view
    IWillDoApp/          the app: RootView, Panes, Month, Detail (+ editor, dialogs), Overlays, Platform adapters
    IWillDoWidget/       the WidgetKit extension (read-only; never links Rust)
    IWillDoShare/        the share extension (queues text in the App Group; never links Rust)
  Support/               Info.plists (app, debug ATS keys, widget, share) and App Group entitlements
  Resources/AppIcon.png  xtool iconPath (no asset catalogs)
  Tests/
    IWillDoTestSupport/  a test executor, fake transports and bridge, the fixture reader, ScreenDigest
    IWillDoKitTests/     fixtures, screens, reorder, dialogs, auth, widgets, lifecycle, packaging, wire, handlers
    IWillDoCoreTests/    the real core over FFI: the matrix rows through the screens, sign-in, sync
    Screens/             one screen digest per fixture (reviewed goldens)
```

Every target uses Swift 5 language mode (the generated code isn't Swift 6 clean). On Linux the SwiftUI targets compile to empty modules, but their source is **parsed** (inactive `#if os(iOS)` code must be valid syntax), so a syntax error fails `swift-linux-test`.

### IWillDoKit

- `Core` (bridge, effect dispatch on an executor), `Wire` (bincode helpers), the effect handlers: `HttpHandler` (`URLSession`, 30 s timeout, https only outside debug), `TimeHandler`, `AuthHandler` (below), `PlatformHandler` with `ServerEvents` (SSE live updates), `WidgetsHandler` (App Group payload).
- `Present/`: **every screen's view-model mapping.** `AppScreen(view)` is the whole screen: the root (loading, welcome, ready), the tab, the plan (`PlanScreen`, with `MonthDay` for the month), the sources (`SourcesScreen`), the split of a wide window (`Split`), the pushed detail (`DetailScreen`), the overlay (`OverlayModel`: search, trash, settings, help), the editor (`EditorModel`, with the capture sheet, `CaptureSheetModel`, and its preview), the dialog (`DialogModel`: date, choose, rule form, project form, confirm), the snackbar (`ToastModel`), select mode's bar (`SelectBar`) and the chrome (title, sync status, Yours/All, the menu). Rows (`RowModel`) carry their chips (member and project colours), badges and the events their gestures send; `FlatList` flattens lists with their headers and turns a reorder into a drop. `Theme` is the core's palette (`ThemeVm`) as colours: the panes, a task's block, the text; `Palette` maps the project and member presets and `#rrggbb` to sRGB (Apple's system colours, light and dark).
- `Auth/`: Authorization Code + PKCE (`AuthHandler`, `OIDC`, `SHA256`; Idid's).
- `Widgets/`: `WidgetStore`, `TodayWidgetModel`, `DeepLink`, `CaptureQueue`. `AppGroup` finds the signed group ID. `Environment`: `AppEnvironment`, `Lifecycle`, `BackgroundSync`.
- `Fixtures/`: `JSON`, `TypeSchema`, `Transcoder` (Idid's): the core's serde-JSON fixtures → bincode → the generated Swift types. The schema names variants as Rust does (`ChecklistItem`), the fixtures as serde does (`checklist_item`); the transcoder accepts both and writes snake_case.

### Themes

- **Colours.** The eight themes of `docs/layout.md` §Themes, all from `ThemeVm.palette`. A view names a role of the theme (`.foregroundStyle(.muted)`, `.background(.plan)`; `ThemeStyle` in `IWillDoUI`) and never a colour of its own or the system's. `ThemeTests` holds every pair of text and ground the views draw to 4.5:1 in all eight. Accent words are never written on a selected block: two themes have less than 4.5:1 there.
- **Panes.** The tree, the lists, the plan and the detail in their shades, the bars in `window`, sheets and the toast in `popup`. A phone's Sources list draws its entries on the tree's shade and the lists on theirs.
- **Tasks are blocks** (`Theme.block`): `card`, `card_selected` when selected, 8 pt corners, a 4 pt gap, at least 44 pt tall. An empty list's row has no block. The accent ring marks the focused row only while the clipboard holds rows, for where Paste goes; a finger has no focus otherwise.
- **Projects and members.** Their colour is a dot or a fill, never text: a home is its icon or a dot with a muted name.
- **System-drawn parts** keep iOS's colours for the theme's light or dark side: alerts, menus, the segmented switch, the calendar, search fields. iOS writes on swipe buttons in white, so their tints are the same in every theme (`Palette.swipe…`).
- **Choice.** Settings has System / Light / Dark (`SetTheme`) and a tile per theme in its own colours (`SetPalette`).
- **The widget** wears the app's theme. The app stores the last light and the last dark one it showed (`WidgetsHandler.theme`, `WidgetTheme`), and with System the extension picks by the phone's side.

### The capture sheet

Quick add is `docs/layout.md`'s capture sheet, drawn from `DialogVm::Capture.sheet` (`CaptureForm` over `CaptureSheetModel`): Cancel, the title and Add in the bar, the name under it, and the choices scrolling below. It is full height from the start, so the keyboard moves nothing under a finger. Every tap is one `DialogEvent`; Add and the keyboard's Done send the name. Add is dimmed without a name but still goes to the core, which says what is missing at the name. Until the replica is loaded the core sends no sheet, and the name is typed over its preview.

## The matrix (PLAN §5, iOS column)

Each row: how iOS does it, and the Linux tests that prove it. "Fixture" tests run every listed fixture through the mapping (`ScreenFactsTests`, `ScreenTests`); "core" tests drive the real core over FFI through the same mappings the views use (`IWillDoCoreTests`). Everything marked **SDK** is the SwiftUI drawing and the system API, unverified until the SDK is in.

- [x] **Sources: Inbox, Stash, Projects tree.** The Sources tab: entries (indent, disclosure, icon, colour, counts, overdue), then the selected source's lists with headers. On an iPad the menu opens the Stash under them (`SourcesScreen.toggleStash`). Fixtures: `mobile__sources`, `app__inbox`, `app__stash`, `app__stash_column`, `app__project*`, `app__tree_collapsed`, `app__empty_space`. Core: `testSourcesSelectAndProjectsComeFromTheActionMenu`. SDK: drawing.
- [x] **Plan: Today, Week, 2 weeks, Month; previous/next week or month.** A segmented switch with the core's four modes (`PlanScreen.modes`), and arrows in every mode but Today. Today, Week and 2 weeks are one `List` with a header per day and a pinned header for the day at the top (`PlanScreen.pinnedHeader`); 2 weeks are two lists from 480 pt. Today lists the overdue group above the day; the other modes show the count in a bar; both have "Roll to today". Month is a compact grid with counts over the days' list (a tap on a date scrolls to it), and from 520 × 340 pt a calendar with titles (`MonthDay`; a tap on a title opens it, a tap beside the titles shows that day's week). Fixtures: `mobile__plan`, `app__plan_*`; `ReorderTests.testThePinnedHeaderFollowsTheTopRow`, `LayoutTests`. Core: `testThePlansModeAndWeeks`. SDK: the grid, the calendar, the pinned header while scrolling, the scroll to a day.
- [x] **Create, edit, complete, nature, assignee, checklists.** "+" opens the capture sheet; a row's action menu offers "Add task after/before"; a placeholder tap adds into that list. The detail (pushed on tap) edits the title and notes, sets the nature (the core's nature actions, left out of the buttons below), shows the assignee and runs the core's other actions (Assign opens the core's member list); its checklist adds, ticks and reorders items. The done box and a leading swipe toggle done. Fixtures: `mobile__detail`, `app__detail_*`, `app__editing_*`, `dialog__assignee`, `capture__*`, `dialog__capture`. Core: `testQuickAddPreviewsAndCreates`, `testTheCaptureSheetTakesADayAndAPlaceByTaps`, `testTheDetailEditsTitleNatureAndChecklist`. Assigning to another member needs a shared space (a server); the mapping is fixture-tested.
- [x] **Move: reorder, schedule to a day, stash, move to a section, unschedule (drag + sheet).** Long-press drag in the plan's single list: dropping past a day's header moves the task to that day (`FlatList.drop`: before the next todo row, after the previous one, or into an empty day; the dragged row or the whole selection). The same in a project's sections, the checklist, and the tree. A trailing swipe opens the core's schedule sheet (Today, Tomorrow, the week, Next Monday, Stash, Inbox, Pick date…, Move to project…). A day of the month takes a dragged task at its end (`DropTarget.day`). A regular width shows both sides, split by the core's share of the width (`Split`: the divider drags, a double tap resets it); a row dragged onto a source entry or a day header is a drop there (`RowIndex.drop`). `ReorderTests` (14), `LayoutTests`; core: `testDraggingPastADayHeaderMovesTheTaskToThatDay`, `testADropOnADayOfTheMonthPlansTheTask`, `testTheDividerKeepsAShareForEachMode`, `testASwipeOpensTheScheduleSheetAndAChoiceMovesTheTask`, `testUnscheduleFromTheDetailAndMoveToAProjectFromTheSheet`. SDK: `List.onMove` reordering across header rows, auto-scroll, the iPad cross-pane drag.
- [x] **Multi-select with bulk actions; copy, cut and paste (select mode).** "Select" in the toolbar (or a row's context menu) enters select mode; taps toggle; the bottom bar shows the count and the core's bulk commands; cut/copy from the bar or a context menu, "Paste here" on a row. Fixtures: `mobile__select_mode`, `app__selection`, `app__clipboard_cut`, `dialog__actions_bulk`. Core: `testSelectModeTapsToggleAndTheBarRunsOnTheSelection`, `testCopyAndPasteFromAContextMenu`.
- [x] **Undo/redo (snackbar + shake/menu).** The core's toast is the snackbar with Undo; shaking the phone shows an Undo/Redo alert (`ShakeUndo`); the menu has Undo and Redo. Fixtures: `app__toast`, `overlay__trash_empty`. Core: `testUndoThenRedoFromTheMenu`, the drag and select-mode tests. SDK: the shake (`UIWindow.motionEnded`).
- [x] **Recurring templates: create, edit the RRULE, convert task ⇄ template.** The core's rule dialog as a form (`RuleForm`: frequency, interval, weekdays, day of month, month, end), the core's words and errors under it. Fixtures: `dialog__rule`, `dialog__rule_error`, `app__detail_template`, `app__detail_upcoming` (its "Go to template" opens the template); `DialogTests`. Core: `testConvertingATaskToATemplateThroughTheRuleForm`, `testATemplatesRuleIsEditedAndItTurnsBackIntoATask`.
- [x] **Projects and folders: create, rename, icon, colour, nest, reorder, delete.** An entry's context menu opens the core's action menu (New project / sub-project / folder, Edit project…, Rename, Move to…, Delete); the project form edits title, icon, colour (presets or `#rrggbb`) and the default assignee; dragging entries reorders the tree; deleting asks first. Fixtures: `dialog__actions_project`, `dialog__project_form`, `dialog__tree_parent`, `dialog__confirm_delete`, `app__editing_new_project`. Core: `testProjectsAreEditedReorderedAndDeleted`.
- [x] **Search.** The menu's Search: a search field sends every keystroke; tapping a hit goes to the task. Fixtures: `overlay__search*`. Core: `testSearchGoesToTheTaskAndTheTrashRestores`.
- [x] **Yours/All, assignee chips, member colours.** In shared spaces the toolbar's Yours/All toggles the filter; rows show the assignee's initials on the member colour; homes show the project's icon or colour. Fixtures: `app__shared`, `app__shared_yours`, `app__detail_shared`; `DialogTests.testChipsAndBadges`. A shared space needs a server, so there is no core test.
- [x] **Trash: list, restore, purge.** The menu's Trash: swipe to restore or delete forever (the core asks), or select and use the bottom bar. Fixtures: `overlay__trash*`. Core: `testSearchGoesToTheTaskAndTheTrashRestores`, `testPurgingFromTheTrashAsksFirst`.
- [x] **Settings: account, server URL, members and invites, agent tokens, spaces.** Sign in and out, profile name and colour, the server (editable in debug builds), the space's members (remove), invites (by Authentik username, cancel), rename/delete/create/switch spaces, agent tokens (create, shown once with Copy, revoke after a confirmation), the theme. Fixtures: `overlay__settings`, `dialog__confirm_sign_out`. Core: `testSettingsAndTheme`, `testRevokingATokenAsksFirst`, `SignInTests`. Members, invites and tokens need a server; their mapping is fixture-tested.
- [x] **Sync status, offline queue, live updates.** The toolbar shows `SyncVm.label` ("Offline · 3 changes waiting"); pull to refresh syncs; the SSE stream is open while the app is in front (`ServerEvents`); `BGAppRefreshTask` syncs in the background (`BackgroundSync`). Core: `EndToEndTests.testASessionSyncsThroughTheHttpHandlerAndListensForHints`, `testAnUnreachableServerIsOffline`, `testABackgroundRefreshWhileSignedOutHasNothingToDo`; `LifecycleTests`. SDK: `BGTaskScheduler` under free signing.
- [x] **Quick capture: share extension\*, widget.** Share → IWillDo queues the text in the App Group; the app captures it on its next foreground or background refresh (the core parses the syntax). The widget's + opens quick capture. `WidgetTests.testSharedTextQueuesForTheApp`, `testAShareBecomesOneCaptureLine`, `testDeepLinks`; core: `testSharedTextIsCapturedOnForeground`, `testAShareLeavesAnOpenCaptureSheetAlone`, `testTheWidgetPayloadFollowsTodaysList`. SDK: whether xtool packs a share extension at all (\*).
- [x] **Today widget: WidgetKit, read-only\*.** The app writes the core's `TodayWidgetVm` to the App Group on every `Widgets::Update` and reloads the timeline; the extension draws title, overdue count and rows (nature markers, done) and opens the app on tap. `WidgetTests`; core: `testTheWidgetPayloadFollowsTodaysList`. SDK: the extension rendering (xtool #313), the App Group under SideStore.
- [x] **Theme.** Above; Settings' System / Light / Dark and the eight themes; the system's own switch is sent as `AppEvent::SystemTheme`. `ThemeTests`, `WidgetTests.testTheWidgetKeepsTheAppsThemeForBothSides`; core: `testSettingsAndTheme`, `testChoosingAThemeChangesTheColoursAndTheWidgets`; `LifecycleTests.testStartForegroundBackgroundAndTheme`.
- [x] **Sign-in (`ASWebAuthenticationSession`).** `AuthHandler` discovers the issuer, opens the authorize URL (PKCE S256, state, nonce) in `ASWebAuthenticationSession` with the `com.idanreed.iwilldo` callback scheme, exchanges the code, checks state and nonce, stores the session in the Keychain, then answers; refreshes are the core's and stored synchronously; sign-out revokes. `AuthHandlerTests` (8: RFC 7636 and NIST vectors, single flight, forged state, replayed nonce, cancel, http refusal, revocation); core: `SignInTests` (welcome → sign in → first sync). SDK: the browser sheet, the Keychain.

## Screens and fixtures

Three layers of Linux tests read `fixtures/viewmodels/` (PLAN §7):

1. **Screen digests** (`ScreenTests.testEveryFixtureMatchesItsScreenDigest`): `ScreenDigest` writes, per fixture, a text picture of what the views draw from `AppScreen` (layers, every list, row, chip colour, badge, dialog and button) to `Tests/Screens/<fixture>.txt`. A changed fixture or mapping fails until the digest is reviewed and rewritten with `UPDATE_IOS_SCREENS=1`. These are this shell's goldens: they change only with a viewed diff, like the other shells' screenshots.
2. **Invariants** (`ScreenTests.testEveryFixtureMapsConsistently`): ids unique, every row's tap/toggle/swipe/drag event, nothing moves onto itself or above the first header, every choice's event, the layer and modal host rules, folded sections, the detail's buttons.
3. **Key facts** (`ScreenFactsTests`): one entry per fixture (a new fixture fails until it has one).

Plus `FixtureTests`: every fixture decodes into the generated `ViewModel`, re-encodes to the same bincode and reads back as the same JSON.

## Gestures

- **Tap** a row: `Activate` (open the detail; on a placeholder, add there). In select mode: `Click`, which the core toggles. **Done box**, leading swipe: `ToggleDone`. **Trailing swipe**: `Swipe` (the schedule sheet). **Context menu**: Actions… (the row is focused, then `ActionMenu`: the core's menu), Select, Paste here.
- **Drag**: a `List` with one `ForEach` per pane over `FlatList.items` and `onMove`. Headers are rows that can't move, so a drag past a header is a reorder in one list; `FlatList.drop(from:to:)` reads SwiftUI's gap and sends one `PointerEvent.Drop` naming the rows by id (Android's insertion rule, `DragMath.kt`). Rows the core doesn't mark `draggable` (placeholders, occurrences) can't be picked up.
- **The detail's buttons** run commands, which act on the focused row; a tap in the checklist moves the focus to an item, so each button first focuses the detail's own row again (`DetailScreen.run`).

## Platform

- **Auth:** above. The Keychain item is readable after first unlock, so a background refresh can sync.
- **Lifecycle** (`Lifecycle`): `Start` once (random `process_node`, `files_dir` in Application Support), `Foreground` on every activation (and on a significant time change: a new day), `Background` when leaving (the core stops the event stream), `SystemTheme` when the system flips. Shared captures are sent on foreground.
- **Background refresh:** `BGAppRefreshTask` `com.idanreed.iwilldo.sync`, scheduled on entering the background (15 min earliest) and after each run: captures, then `AppEvent::BackgroundSync`, finishing when the round ends (or at once when signed out).
- **Widget and share extension** read and write the App Group (`group.com.idanreed.iwilldo`, rewritten by SideStore; `AppGroup.current` finds the signed ID). Neither links the core: the widget reads `Widgets/today.bin`; the share extension writes `Capture/<time>-<uuid>.txt`. Without App Intents a WidgetKit widget can't toggle a task (PLAN §5 \*).
- **Share extension:** SwiftPM builds it as an executable, so its `main` calls `NSExtensionMain`, which creates `IWillDoShareViewController` (the Info.plist's principal class, pinned by `PackagingTests`). If the first SDK build shows xtool can't pack it, drop its entry from `xtool.yml`: the app and the widget don't depend on it, and the share extension waits for the Mac (PLAN §5 \*).

## What is verified where

| | Linux, now (`swift-linux-test`) | Needs the SDK (`ios-build`) | Needs a device |
|---|---|---|---|
| Generated types | every fixture decodes, re-encodes to the same bytes, reads back as the same JSON; wire bytes shared with Rust and Kotlin | | |
| Screen mappings | every fixture through every screen: digests, invariants, key facts | | |
| Gestures → events | reorders and cross-pane drops, swipes, taps, menus, the detail's buttons, against the fixtures and the real core | | `List.onMove` and drag behaviour, swipes, context menus |
| Handlers | Http, Time, Auth (PKCE, single flight, state/nonce, http refusal, revocation), SSE hints, widgets, deep links, share queue, App Group lookup, lifecycle, background sync | | |
| Real core over FFI | the matrix rows above, sign-in to first sync, sync and live updates through the Http handler, relaunch on the same SQLite file | aarch64 staticlib, the hand-built xcframework | |
| Packaging | Info.plists (URL scheme, BG task, no ATS in release, debug `NSAllowsLocalNetworking` only), extension plists, App Group entitlements, xtool.yml ↔ Package.swift, extensions not linking the core | the `.ipa`: app, widget and share appex, their plists, no `boltffi_` symbols in the extensions | |
| SwiftUI app, widget, share extension | **syntax only** | type-checking, linking | rendering, gestures, Keychain, `ASWebAuthenticationSession`, BG refresh, App Group under SideStore |

## Installing (SideStore, free Apple ID)

Idid's `docs/install-ios.md` is the tested-by-docs walkthrough (it is a draft there too); the IWillDo differences are the names and the App ID count. In short:

1. **Once, on Linux:** `services.usbmuxd.enable = true;` in NixOS; the SDK (`nix run .#ios-sdk-status` prints the steps; one SDK serves Idid and IWillDo); then `nix run .#ios-build` → `shells/ios/out/IWillDo.ipa` (unsigned).
2. **Once, on the iPhone:** LocalDevVPN from the App Store; plug in, Trust; `nix develop .#ios -c iloader` → sign in with the Apple ID → Install SideStore; trust the developer profile (Settings → General → VPN & Device Management); Developer Mode on; in SideStore sign in with the same Apple ID. (Already done if Idid is installed.)
3. **Install:** put `IWillDo.ipa` in Files (e.g. `nix shell nixpkgs#python3 -c python3 -m http.server 8000 --directory shells/ios/out`, then Safari); Tailscale off, LocalDevVPN on; SideStore → My Apps → + → `IWillDo.ipa` → **Keep app extensions**. IWillDo takes **3 App IDs** (app, widget, share extension) of the free account's 10 per week, and 1 of the 3 active app slots. LocalDevVPN off, Tailscale on.
4. **Check:** sign in (Authentik; sync needs Tailscale on Headscale); add a task with + and drag it across a day; add the IWillDo Today widget; share a link from Safari to IWillDo and open the app: it appears in the Inbox.
5. **Every 7 days:** LocalDevVPN on, SideStore → Refresh All, Tailscale back on.

## Core gaps

Found while building the shell; each is worked around here or noted.

1. **Commands act on the focus, not on a given row.** Mobile shells that run a command for a row (a context menu, the detail's buttons) send `Click` first. It works, but it clears the selection and moves the focus as a side effect. Proposal: `Event::Command { command, row: Option<RowRef> }` or a `PointerEvent::Run { row, command }`.
2. **Command labels live only in the help overlay.** The shell's chrome (Undo, Redo, Search, Trash, Settings, Sync now, Roll to today, Open/Close the stash, the plan's mode names) repeats the core's help labels. Proposal: `ViewModel.commands: Vec<ActionVm>` (labels and enabled flags) always present.
3. **No `draggable` on tree entries.** `SourceEntryVm` has no flag; the shell keeps Inbox/Stash fixed by their `source`. Proposal: `SourceEntryVm.draggable`.
4. **The widget's theme.** The view model has only the theme on screen, so the widget knows a side once the app has shown it. Proposal: both sides' palettes with `Widgets::Update`.

## Risks for the first SDK build

- The SwiftUI, WidgetKit and share code has never been type-checked: expect a round of compile fixes (API availability, `ThemeStyle` as a `ShapeStyle`, builder type inference, `ToolbarContentBuilder` branches).
- `List.onMove` reordering across non-movable header rows, with `contextMenu`, swipe actions and `itemProvider` on the same rows; the pinned header from `onAppear`/`onDisappear`.
- The themed bars, sheets and list backgrounds (`toolbarBackground`, `presentationBackground`, `scrollContentBackground`), blocks as `listRowBackground` while a row is swiped or dragged, and the capture sheet staying still under the keyboard.
- The split's divider (a drag and a double tap on one 16 pt handle), and drops on the month's days next to the list's own `onMove`.
- xtool packing two extensions (xtool #313 for widgets; a share extension's `NSExtensionMain` entry), App Groups under SideStore (SideStore #1437), the Keychain and `BGTaskScheduler` under free signing.
- `.systemLibrary` + `-L` linking under Swift Build for iOS (Idid ADR 0003); fallback: the xcframework as a `.binaryTarget`. Bundled SQLite against `iPhoneOS27.1.sdk` with nixpkgs clang.
