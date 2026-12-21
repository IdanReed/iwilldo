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
    IWillDoApp/          the app: RootView, Panes, Detail (+ editor, dialogs), Overlays, Platform adapters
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
- `Present/`: **every screen's view-model mapping.** `AppScreen(view)` is the whole screen: the root (loading, welcome, ready), the tab, the plan (`PlanScreen`), the sources (`SourcesScreen`), the pushed detail (`DetailScreen`), the overlay (`OverlayModel`: search, trash, settings, help), the editor (`EditorModel`, with the capture preview), the dialog (`DialogModel`: date, choose, rule form, project form, confirm), the snackbar (`ToastModel`), select mode's bar (`SelectBar`) and the chrome (title, sync status, Yours/All, the menu). Rows (`RowModel`) carry their chips (member and project colours), badges and the events their gestures send; `FlatList` flattens lists with their headers and turns a reorder into a drop. `Palette` maps the core's colour presets and `#rrggbb` to sRGB (Apple's system colours, light and dark).
- `Auth/`: Authorization Code + PKCE (`AuthHandler`, `OIDC`, `SHA256`; Idid's).
- `Widgets/`: `WidgetStore`, `TodayWidgetModel`, `DeepLink`, `CaptureQueue`. `AppGroup` finds the signed group ID. `Environment`: `AppEnvironment`, `Lifecycle`, `BackgroundSync`.
- `Fixtures/`: `JSON`, `TypeSchema`, `Transcoder` (Idid's): the core's serde-JSON fixtures → bincode → the generated Swift types. The schema names variants as Rust does (`ChecklistItem`), the fixtures as serde does (`checklist_item`); the transcoder accepts both and writes snake_case.

## The matrix (PLAN §5, iOS column)

Each row: how iOS does it, and the Linux tests that prove it. "Fixture" tests run every listed fixture through the mapping (`ScreenFactsTests`, `ScreenTests`); "core" tests drive the real core over FFI through the same mappings the views use (`IWillDoCoreTests`). Everything marked **SDK** is the SwiftUI drawing and the system API, unverified until the SDK is in.

- [x] **Sources: Today, Inbox, Stash, Projects tree.** The Sources tab: entries (indent, disclosure, icon, colour, counts, overdue), then the selected source's lists with headers; Today has the overdue group and "Roll overdue to today". Fixtures: `mobile__sources`, `app__inbox`, `app__stash`, `app__project`, `app__tree_collapsed`, `app__empty_space`. Core: `testSourcesSelectAndProjectsComeFromTheActionMenu`. SDK: drawing.
- [x] **Plan: 2 weeks ⇄ Today; previous/next week.** One `List` of 14 days with a header per day, a pinned header for the day at the top (`PlanScreen.pinnedHeader`), the segmented mode switch and week arrows. Fixtures: `mobile__plan`, `app__plan_today`, `app__plan_next_week`; `ReorderTests.testThePinnedHeaderFollowsTheTopRow`. Core: `testThePlansModeAndWeeks`. SDK: the pinned header's look while scrolling.
- [x] **Create, edit, complete, nature, assignee, checklists.** "+" opens quick add (the core's capture editor with its live preview); a row's action menu offers "Add task after/before"; a placeholder tap adds into that list. The detail (pushed on tap) edits the title and notes, sets the nature, shows the assignee and runs the core's actions (Assign opens the core's member list); its checklist adds, ticks and reorders items. The done box and a leading swipe toggle done. Fixtures: `mobile__detail`, `app__detail_*`, `app__editing_*`, `dialog__assignee`, `capture__*`, `dialog__capture`. Core: `testQuickAddPreviewsAndCreates`, `testTheDetailEditsTitleNatureAndChecklist`. Assigning to another member needs a shared space (a server); the mapping is fixture-tested.
- [x] **Move: reorder, schedule to a day, stash, move to a section, unschedule (drag + sheet).** Long-press drag in the plan's single list: dropping past a day's header moves the task to that day (`FlatList.drop`: before the next todo row, after the previous one, or into an empty day; the dragged row or the whole selection). The same in a project's sections, the checklist, and the tree. A trailing swipe opens the core's schedule sheet (Today, Tomorrow, the week, Next Monday, Stash, Inbox, Pick date…, Move to project…). Tablets and landscape show both panes; a row dragged onto a source entry or a day header is a drop there (`RowIndex.drop`). `ReorderTests` (11); core: `testDraggingPastADayHeaderMovesTheTaskToThatDay`, `testASwipeOpensTheScheduleSheetAndAChoiceMovesTheTask`, `testUnscheduleFromTheDetailAndMoveToAProjectFromTheSheet`. SDK: `List.onMove` reordering across header rows, auto-scroll, the iPad cross-pane drag.
- [x] **Multi-select with bulk actions; copy, cut and paste (select mode).** "Select" in the toolbar (or a row's context menu) enters select mode; taps toggle; the bottom bar shows the count and the core's bulk commands; cut/copy from the bar or a context menu, "Paste here" on a row. Fixtures: `mobile__select_mode`, `app__selection`, `app__clipboard_cut`, `dialog__actions_bulk`. Core: `testSelectModeTapsToggleAndTheBarRunsOnTheSelection`, `testCopyAndPasteFromAContextMenu`.
- [x] **Undo/redo (snackbar + shake/menu).** The core's toast is the snackbar with Undo; shaking the phone shows an Undo/Redo alert (`ShakeUndo`); the menu has Undo and Redo. Fixtures: `app__toast`, `overlay__trash_empty`. Core: `testUndoThenRedoFromTheMenu`, the drag and select-mode tests. SDK: the shake (`UIWindow.motionEnded`).
- [x] **Recurring templates: create, edit the RRULE, convert task ⇄ template.** The core's rule dialog as a form (`RuleForm`: frequency, interval, weekdays, day of month, month, end), the core's words and errors under it. Fixtures: `dialog__rule`, `dialog__rule_error`, `app__detail_template`, `app__detail_upcoming`; `DialogTests`. Core: `testConvertingATaskToATemplateThroughTheRuleForm`, `testATemplatesRuleIsEditedAndItTurnsBackIntoATask`.
- [x] **Projects and folders: create, rename, icon, colour, nest, reorder, delete.** An entry's context menu opens the core's action menu (New project / sub-project / folder, Edit project…, Rename, Move to…, Delete); the project form edits title, icon, colour (presets or `#rrggbb`); dragging entries reorders the tree; deleting asks first. Fixtures: `dialog__actions_project`, `dialog__project_form`, `dialog__tree_parent`, `dialog__confirm_delete`, `app__editing_new_project`. Core: `testProjectsAreEditedReorderedAndDeleted`. Gap: the form can't pick another member as the default assignee (Core gaps 1).
- [x] **Search.** The menu's Search: a search field sends every keystroke; tapping a hit goes to the task. Fixtures: `overlay__search*`. Core: `testSearchGoesToTheTaskAndTheTrashRestores`.
- [x] **Yours/All, assignee chips, member colours.** In shared spaces the toolbar's Yours/All toggles the filter; rows show the assignee's initials on the member colour; homes are tinted with the project colour. Fixtures: `app__shared`, `app__shared_yours`, `app__detail_shared`; `DialogTests.testChipsAndBadges`. A shared space needs a server, so there is no core test.
- [x] **Trash: list, restore, purge.** The menu's Trash: swipe to restore or delete forever (the core asks), or select and use the bottom bar. Fixtures: `overlay__trash*`. Core: `testSearchGoesToTheTaskAndTheTrashRestores`, `testPurgingFromTheTrashAsksFirst`.
- [x] **Settings: account, server URL, members and invites, agent tokens, spaces.** Sign in and out, profile name and colour, the server (editable in debug builds), the space's members (remove), invites (by Authentik username, cancel), rename/delete/create/switch spaces, agent tokens (create, shown once with Copy, revoke), the theme. Fixtures: `overlay__settings`, `dialog__confirm_sign_out`. Core: `testSettingsAndTheme`, `SignInTests`. Members, invites and tokens need a server; their mapping is fixture-tested.
- [x] **Sync status, offline queue, live updates.** The toolbar shows `SyncVm.label` ("Offline · 3 changes waiting"); pull to refresh syncs; the SSE stream is open while the app is in front (`ServerEvents`); `BGAppRefreshTask` syncs in the background (`BackgroundSync`). Core: `EndToEndTests.testASessionSyncsThroughTheHttpHandlerAndListensForHints`, `testAnUnreachableServerIsOffline`, `testABackgroundRefreshWhileSignedOutHasNothingToDo`; `LifecycleTests`. SDK: `BGTaskScheduler` under free signing.
- [x] **Quick capture: share extension\*, widget.** Share → IWillDo queues the text in the App Group; the app captures it on its next foreground or background refresh (the core parses the syntax). The widget's + opens quick capture. `WidgetTests.testSharedTextQueuesForTheApp`, `testAShareBecomesOneCaptureLine`, `testDeepLinks`; core: `testSharedTextIsCapturedOnForeground`, `testTheWidgetPayloadFollowsTodaysList`. SDK: whether xtool packs a share extension at all (\*).
- [x] **Today widget: WidgetKit, read-only\*.** The app writes the core's `TodayWidgetVm` to the App Group on every `Widgets::Update` and reloads the timeline; the extension draws title, overdue count and rows (nature markers, done) and opens the app on tap. `WidgetTests`; core: `testTheWidgetPayloadFollowsTodaysList`. SDK: the extension rendering (xtool #313), the App Group under SideStore.
- [x] **Theme only.** Settings' System / Light / Dark (`SetTheme`); the system's own switch is sent as `AppEvent::SystemTheme`. Core: `testSettingsAndTheme`; `LifecycleTests.testStartForegroundBackgroundAndTheme`.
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

1. **The project form's members carry no user id.** `DialogVm::Project.members` are `ChoiceVm`s without the member's id, so a shell can keep or clear `ProjectForm.default_assignee` but not set it to another member. Proposal: add the id to each member (`ChoiceVm.id: Option<String>`, or a `member_ids` list beside `members`), or answer the member list with `DialogEvent::Choose { index }`.
2. **Commands act on the focus, not on a given row.** Mobile shells that run a command for a row (a context menu, the detail's buttons) send `Click` first. It works, but it clears the selection and moves the focus as a side effect. Proposal: `Event::Command { command, row: Option<RowRef> }` or a `PointerEvent::Run { row, command }`.
3. **Command labels live only in the help overlay.** The shell's chrome (Undo, Redo, Search, Trash, Settings, Sync now, Must do / Nice to do / Clear nature, Roll overdue to today, the plan's mode names) repeats the core's help labels. Proposal: `ViewModel.commands: Vec<ActionVm>` (labels and enabled flags) always present.
4. **Key hints in `ChoiceVm.detail`.** The action menu's `detail` holds key hints ("Ctrl-k"), which a phone shows as noise; the project picker's holds the path. Proposal: a separate `hint` field.
5. **No `draggable` on tree entries.** `SourceEntryVm` has no flag; the shell keeps Today/Inbox/Stash fixed by their `source`. Proposal: `SourceEntryVm.draggable`.

## Risks for the first SDK build

- The SwiftUI, WidgetKit and share code has never been type-checked: expect a round of compile fixes (API availability, builder type inference, `ToolbarContentBuilder` branches).
- `List.onMove` reordering across non-movable header rows, with `contextMenu`, swipe actions and `itemProvider` on the same rows; the pinned header from `onAppear`/`onDisappear`.
- xtool packing two extensions (xtool #313 for widgets; a share extension's `NSExtensionMain` entry), App Groups under SideStore (SideStore #1437), the Keychain and `BGTaskScheduler` under free signing.
- `.systemLibrary` + `-L` linking under Swift Build for iOS (Idid ADR 0003); fallback: the xcframework as a `.binaryTarget`. Bundled SQLite against `iPhoneOS27.1.sdk` with nixpkgs clang.
