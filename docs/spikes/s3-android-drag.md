# Spike S3: Android drag

Status: **done**. Compose does it well, with no library. In one `LazyColumn` with sticky list headers:
- a long press lifts a task and it follows the finger;
- the other rows slide out of the way;
- crossing the `Today` header moves the target into Today;
- the list auto-scrolls near its edges;
- the drop is **one** `Event.Drag` to the real Rust core.

The gesture suite passes on the emulator **20 runs in a row (180/180)**, and five deliberate breakages of the implementation are each caught. T2 and T3 are green (evidence in the track report).

The PWA's failure (dragging doesn't work on phones) was the reason for the rewrite. This spike shows the Android side of the fix, against the M0 spike core (`Inbox` and `Today` stand in for the plan's day lists).

## What was built

All of it is in `shells/android/app/src/main/kotlin/com/idanreed/iwilldo/plan/`, hand-rolled on Compose Foundation 1.13 (BOM 2026.11.01) and Material 3:

| File | What it does |
|---|---|
| `PlanRows.kt` | Flattens the core's `ViewModel` into rows: a header per list, then its tasks, or a `No tasks` row so an empty list can take a drop. Optionally applies the drag **preview** (one task shown at its target). Keys are stable (`header:INBOX`, `task:<id>`, `empty:TODAY`). |
| `DragMath.kt` | Pure Kotlin (JVM-tested): the row under a long press, the target for a finger position (`retarget`), the drop event in the core's index terms (`dropEvent`), the sheet's move to a list's end, and the auto-scroll velocity. |
| `LongPressDrag.kt` | The gesture detector, on the `LazyColumn` itself (see "Approach" below). |
| `PlanDragController.kt` | One drag session: start, move, retarget on every layout, drop or cancel, the overlay settling into its slot, the auto-scroll loop, and the end of the preview when the core answers. |
| `PlanScreen.kt` | The screen: sticky headers, rows with `Modifier.animateItem()` (placement only), the lifted overlay (shadow, 3 % scale), a grip glyph, and haptics on lift. |
| `ScheduleSheet.kt` | The stub sheet. A tap on a row opens a `ModalBottomSheet` with Today, Tomorrow, Stash, Inbox, Pick date… and Move to project…. Today and Inbox each send one `Event.Drag` to the end of that list; the rest are disabled placeholders. |
| `PlanActivity.kt` | The screen as its own activity and second launcher entry, "IWillDo Plan", so S2's spike screen is untouched. It opens its own `Core` on the same replica file. |

The only edit to an S2-owned file is the `<activity>` entry for `PlanActivity` in `app/src/main/AndroidManifest.xml`, in its own commit. The version catalog didn't change: everything used was already a dependency.

### Approach

1. **Hand-rolled, no library.** Reorderable libraries (Calvin-LL's `reorderable` and the like) reorder one list's items. We need one flat list that spans several model lists, with headers, where a cross-list move is just a reorder. The core then decides what that means. The Compose sample's `dragContainer` idea covers about 80 % of it; the rest is below. The package is about 870 lines with comments, and the tests about 820.
2. **The detector sits on the `LazyColumn`, not on its rows.** A row's `pointerInput` is cancelled when that row leaves composition, which happens when it scrolls out or when auto-scroll outruns it. The list's own gesture survives all of that. The long-press position is mapped to a row through `layoutInfo`; a sticky header is drawn over the rows and wins.
3. **Consume in the Initial pass after the long press.** Foundation's `detectDragGesturesAfterLongPress` consumes in the Main pass. In that pass the list's own scrollable, which is a *descendant* of the modifier, sees each event first. If the first event after the long press is already past touch slop (a quick finger), the list starts scrolling and the drag is cancelled. Our detector waits for the long press without consuming anything, so a quick swipe still scrolls and a tap still opens the sheet. After the long press it consumes every event of that pointer in `PointerEventPass.Initial`. `aFastFirstMoveStillDrags` covers this; it fails with Main-pass consumption.
4. **The dragged row is an overlay; the list shows a slot.** The lifted row is drawn above the list at the finger, clamped to the viewport. In the list, the dragged task's own row is an empty tinted slot of the same height, placed at the preview position, and `animateItem()` slides the others. If the slot scrolls away, the overlay stays put.
5. **The drop rule (`retarget`): the slot goes where its centre would be nearest the dragged row's centre.** This is computed against the layout *without* the dragged row: rows below the slot are shifted up by its height.
   - It is a pure function of the finger. There is no history, so rows of different heights can't oscillate.
   - A row brought back to where it started is home, with half a row of slack either way.
   - Headers count like rows, so crossing the `Today` header moves the target into Today.
   - A sticky header pinned at the top, rather than in its place above its next row, is not counted. `visibleItemsInfo` reports a pinned header at offset 0, not at its natural position.
   - Nothing goes above the first header.
   - A first attempt stepped the slot past a neighbour when the centre crossed that neighbour's centre. That rule has hysteresis, so a row dragged away and brought back exactly to its origin stayed displaced: a coin flip for a "cancel by returning". It was replaced.
6. **Retarget on layout, too.** A `snapshotFlow { layoutInfo }` retargets on every layout, so a scroll or rows making room under a still finger keep the target right. A layout that doesn't match the rows yet (keys at the wrong indices) is skipped until the next one.
7. **Index anchoring while dragging.** LazyList keeps its scroll position anchored on the first visible item's *key*. When that item is the slot and the slot moves, the whole list moves with it, and the next retarget moves it again (a runaway at the top edge). On each target change the controller calls `listState.requestScrollToItem(firstVisibleItemIndex, firstVisibleItemScrollOffset)`, so the next layout is anchored by index.
8. **Auto-scroll** runs when the finger is within 72 dp of the list's top or bottom edge. Speed rises linearly from 15 % to 100 % of 1,400 dp/s at the edge, scrolled each frame by velocity × frame time. The loop runs only while the finger is in a zone *and* the list can still move, so Compose goes idle otherwise (and tests can wait for idle).
9. **One event, and the core decides.**
   - On release the target becomes one `Event.Drag(from, fromIndex, to, toIndex)`, in the core's terms: indices into the lists as displayed before the drag, so in its own list a row dropped below itself counts one more.
   - `fromIndex` is taken from the current view model at the drop.
   - A drop where it started sends nothing, and so does a gesture the system cancels (`ACTION_CANCEL`).
   - The preview holds until the core's next view model differs from the one at the drop, or for at most 1 s. Then the list shows whatever the core decided. There is no other local reordering.
   - `everyDropDoesWhatThePreviewShowed` (JVM) checks, over 300+ cases, that the core's `drag` rule applied to the event yields exactly the order the preview showed. The rule is modelled in Kotlin from `crates/core`'s `drag` and `move_task`.

## Tests

### JVM (`app/src/test/.../plan/`, T2): 23 tests

- `PlanRowsTest` (4): flattening, counts, previews within and across lists, clamping.
- `DragMathTest` (19):
  - the nearest-centre rule, with hand-computed thresholds;
  - `theTargetDependsOnlyOnTheFinger`: every centre from −100 to 520 px, under every possible preview, gives the same target;
  - home with ±27 px of slack;
  - crossing the header both ways;
  - an empty list;
  - the first header;
  - a stale layout;
  - mixed heights;
  - an off-screen slot;
  - a pinned header (not counted) versus a header in its place (counted);
  - the long-press hit test;
  - the core's index convention, against `crates/core`'s own tests' cases;
  - preview versus core over all small cases;
  - the sheet's moves;
  - the auto-scroll curve.

### Instrumented (`app/src/androidTest/.../plan/`, T3): 9 tests, real core on the emulator

`PlanHarness` launches `PlanActivity` on a fresh database (S2's `deleteDatabase()`). It seeds tasks through the core (`Event.Add`), performs gestures, and reads results from the core's `ViewModel`, the source of truth. `assertScreenMatchesCore()` also checks that the rows on screen are a run of the core's order.

| Test | Gesture | Asserts (core order unless noted) |
|---|---|---|
| `longPressReordersWithinAList` | I1 down two rows; then I5 up to the top | mid-drag: the overlay is under the finger and over its slot, and I2/I3 have slid up; the core is unchanged until the drop; then `[I2 I3 I1 I4 I5]`, then `[I5 I2 I3 I1 I4]` |
| `crossingTheTodayHeaderMovesATaskIntoToday` | I2 down past the Today header; T3 up past it | Today `[T1 I2 T2 T3]`; Inbox `[I1 T3 I3]` |
| `anEmptyListTakesADrop` | I1 onto Today's "No tasks" | Today `[I1]` |
| `autoScrollCarriesADragDownToAnOffScreenList` | 40 Inbox tasks, Today off screen (asserted); hold at the bottom edge until the list ends; take T2's place | Today `[T1 I1 T2 T3]` |
| `autoScrollCarriesADragUpToTheTopOfTheInbox` | scrolled to the end, Inbox top off screen; T3 held at the top edge until the list is at 0 | Inbox `[T3 I1 … I40]` |
| `aFastFirstMoveStillDrags` | 20 tasks; the first event after the long press is a two-row jump | still dragging, list not scrolled, then the drop lands |
| `theScheduleSheetMovesToTheEndOfTodayOrTheInbox` | tap I2 → Today; tap T1 → Inbox | the four stubs are disabled; Today `[T1 I2]`, then Inbox `[I1 I3 T1]`; the sheet closes |
| `aDragReleasedAtItsOriginSendsNothing` | I2 dragged 1.2 rows away (preview checked) and back; then a long press with no move | order unchanged **and focus unchanged**: a no-op `Event.Drag` would have focused the dragged task; no sheet opened |
| `aCancelledGestureSendsNothing` | I1 dragged into Today, then `ACTION_CANCEL` | nothing moved, focus unchanged |

**Gesture technique.** The tests use Compose touch injection (`performTouchInput`: `down`, then `advanceEventTime(longPressTimeout + 100)`, `move`/`moveTo` one 16 ms frame apart in 12 px steps, then `up` or `cancel`). These are real `MotionEvent`s dispatched into the activity's root view, through Compose's real pointer-input and hit-testing path.
- **The clock.** `AndroidInputDispatcher` advances the `MainTestClock` between batched events (`advanceClockTime`). The long-press timeout, the frame-driven auto-scroll loop and the item animations therefore run on virtual time, deterministically, whatever the host load.
- **Multi-call gestures.** A gesture may span several `performTouchInput` calls, because the dispatcher keeps the pointer state per root. So a test can hold the finger, poll the screen (`holdUntil` the scroll range hits its end), and then aim and release.
- **Aiming.** The finger holds a row at its centre, so the dragged row's centre *is* the finger. To take row R's place, drop on R's centre as laid out before the drag: going down that puts it after R, going up before R. That leaves half a row of margin either way.

**Mutation checks** (each deliberately broken in the code, never committed, then restored):

| Breakage | Caught by |
|---|---|
| the drop never sends its event | the 5 drop tests (reorder, cross-list, empty list, both auto-scrolls) |
| auto-scroll disabled | both auto-scroll tests ("timed out waiting until the list reached its end/top") |
| a drop at the origin sends a no-op `Event.Drag` | `aDragReleasedAtItsOriginSendsNothing` (focus moved to I2) |
| a system cancel drops instead | `aCancelledGestureSendsNothing` |
| drag events consumed in the Main pass (Foundation's way) | `aFastFirstMoveStillDrags` ("still dragging") |

## Repeated runs, timings, flakiness

- **20 consecutive runs of `PlanDragTest`** on `emulator-5584` (`am instrument`, one install): **180/180 passed**, 12.5–13.1 s per run, including the instrumentation process start. Gradle's `connectedDebugAndroidTest` on the class takes about 32 s including the install.
- Per test (JUnit XML): 0.7 s (empty list) to 3.0 s (auto-scroll up, which seeds 40 tasks and scrolls first).
- Emulator (`google_apis` 37.0 x86_64, swiftshader, KVM): cold boot 21 s; 1080×2400 at 420 dpi; long-press timeout 400 ms.
- UI constants: lift 120 ms; settle 150 ms; the preview is held for at most 1 s; auto-scroll zone 72 dp, at most 1,400 dp/s.
- **Flakiness found and fixed** (all deterministic, none timing-related):
  - "Today starts off screen" first failed because LazyColumn **composes the next sticky header** although it is off screen, so the tests check `onScreen()` (placed and overlapping the list), not existence.
  - Under the first, hysteresis drop rule, "released at the origin" was ambiguous (see Approach 5).
  - The fast-finger test first passed even with the Main-pass mutation. The helper's still-finger `move()` after the long press is consumed by the drag, and the scrollable then abandons the gesture for good. So the race needs *no* event between the long press and the jump: `press(still = false)`.

## Gotchas (for M3 C3 and anyone dragging in Compose)

1. `detectDragGesturesAfterLongPress` consumes in the Main pass. On a `LazyColumn` the scrollable sees events first and can steal a fast drag. Consume in `Initial` after the long press (`LongPressDrag.kt`).
2. Put the detector on the lazy list, not on its items: an item's pointer input dies with its composition.
3. `ACTION_CANCEL` reaches a detector as an *up that is already consumed*. Treat that as a cancel, not a drop.
4. Sticky headers:
   - `visibleItemsInfo` includes a pinned header at its pinned offset (0, or negative while it is being pushed), not its natural one, so drop math must ignore it;
   - it is drawn over the rows, so hit tests must prefer it;
   - the list composes the *next* sticky header before it is on screen.
5. Key-based scroll anchoring plus moving the first visible item makes the list chase the drag. Call `requestScrollToItem(firstVisibleItemIndex, firstVisibleItemScrollOffset)` whenever the target changes.
6. Any frame loop (`withFrameNanos`) must stop when it has nothing to do (finger out of the zone, list at its end). Otherwise Compose never idles: tests hang, and battery is wasted.
7. Compose UI tests: touch injection advances `MainTestClock` between events; gestures can span `performTouchInput` calls; `VerticalScrollAxisRange` semantics give the scroll position and its maximum; and a lazy list's composed-but-unplaced rows exist in the semantics tree.
8. Instrumented tests that use the real core and `createEmptyComposeRule()` (the v2 rule) get the `Core` through `ViewModelProvider(activity)[Core::class.java]` (the same instance as `by viewModels()`), and `Event`s can be sent from the test thread (`Core.update` posts to the main thread).

## What M3 C3 should reuse

- **Copy as is, generalising `ListId` to the plan's day and source keys:**
  - `DragMath.kt`: `retarget`, `posAfterMove`, `slotAt`, `autoScrollVelocity`; `dropEvent` once the M2 drag event is fixed;
  - `PlanRows.kt` (flatten plus preview);
  - `LongPressDrag.kt`;
  - `PlanDragController.kt` (the session lifecycle, overlay, index anchoring, auto-scroll loop, preview until the core answers);
  - their JVM tests, including the preview-versus-core property.
- **Copy the test approach:**
  - `PlanHarness` (seed through the core, multi-call gestures, `holdUntil`, `onScreen`, screen-matches-core);
  - the aiming rule;
  - asserting focus to prove "nothing was sent";
  - the mutation list (re-run it when the drag code changes).
- **Still to build:**
  - accessibility (TalkBack custom actions such as "Move up", "Move to Today"; drag alone is not accessible);
  - select-mode multi-drag;
  - drag between the two panes on tablets;
  - the sheet's real actions;
  - an undo snackbar after a move (PLAN §5);
  - day headers for two weeks;
  - one real-time smoke test (see "Not done").

## Observations for the contract (M2 B1)

- `Event.Drag` addresses the task by `(list, index as displayed)`. The shell recomputes `from_index` from its latest view model at the drop, but a sync landing between that view model and the core's model could make the index point at another task. **The M2 drag event should name the task** (id), plus the target list and a position the core can check: an index, or the neighbour ids it lands between.
- A no-op `Event.Drag` still moves focus to the dragged task (`move_task` sets focus). The shell doesn't send no-ops, so it doesn't matter here. The M2 core may want "drop where it was" to change nothing at all.
- The plan needs stable list keys in the view model (days by date). Rows need stable ids, as now, for animations and for the drag to survive a re-render.

## Not done / later

- **No real-time, system-pipeline injection.** Compose touch injection dispatches real `MotionEvent`s into the root view on virtual time. It doesn't go through the system `InputDispatcher` on real time. A UiAutomation-injected (`injectInputEvent`) real-time smoke test, with no compose rule and positions from the accessibility tree (`testTagsAsResourceId`), would close that gap; it fits M3 C3.
- No manual pass on a physical phone yet (PLAN §6 T5 is per milestone).
- The sheet opens on tap; swipe-to-open isn't built (the brief allowed either).
- Two launcher icons (`IWillDo` and `IWillDo Plan`) until M3's navigation.
