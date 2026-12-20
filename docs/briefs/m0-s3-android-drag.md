# M0 · S3: Android drag

Read `docs/briefs/README.md` first. Then PLAN.md §5 ("Mobile"), §6 (T3), §9 M0 (S3), §10 ("Android drag regressions").

## Goal

The PWA's failure is the reason for the rewrite: dragging tasks doesn't work on phones. Prove on the emulator that Compose can do it well: **long-press reorder**, and a **cross-day move through sticky day headers in one `LazyColumn`, with auto-scroll**, each reported to the core as one gesture. Plus a schedule sheet stub.

You start from `main` after S2-mobile's Android skeleton merged (commit 2c2c639): `shells/android` (Gradle, `:shared`, `:app`, `core/Core.kt`, `ui/TaskScreen.kt`) and `nix/android.nix` exist. S2-mobile is still running in parallel (it owns `crates/ffi`, `nix/android.nix` and the rest of `shells/android`, and is adding its instrumented round-trip test), so `nix run .#android-test-e2e` may still be maturing on main; if something in its files blocks you, report it rather than fixing it there.

## You own

- `shells/android/app/src/main/kotlin/com/idanreed/iwilldo/plan/` (new package: the plan list, drag state, schedule sheet stub)
- `shells/android/app/src/androidTest/kotlin/com/idanreed/iwilldo/plan/` (instrumented gesture tests)
- `shells/android/app/src/test/kotlin/com/idanreed/iwilldo/plan/` (JVM tests of drag math)
- `docs/spikes/s3-android-drag.md`
- Minimal, clearly separated edits to S2-mobile's files only where unavoidable (navigation entry to your screen, a dependency in the version catalog). List each one in your report.

## Build

1. **A plan screen** rendering the spike core's `ViewModel` as **one `LazyColumn`**: a sticky header per list (`Inbox`, `Today`, standing in for day headers) and the tasks under each.
2. **Long-press drag** (no handle needed; a handle is optional): the dragged row follows the finger and lifts; other rows animate out of the way; dropping sends **one** `Event.Drag(from, fromIndex, to, toIndex)` to the core; the core's next view model decides the result (no optimistic local reordering that could disagree with the core, beyond the in-flight drag preview).
3. **Crossing a header** moves the drop target into the next list: dragging a task past the `Today` header and releasing drops it into Today at that position. A cross-list move is just a reorder in one list.
4. **Auto-scroll** when the finger nears the top or bottom edge, with enough tasks (e.g. 40) that the target list starts off screen.
5. **Schedule sheet stub**: swipe or tap on a row opens a bottom sheet with Today / Tomorrow / Stash / Inbox / Pick date / Move to project; in the spike, Today and Inbox send `Event.Drag` to the end of that list, the rest are disabled placeholders.
6. **Instrumented tests with real gestures** (`androidx.compose.ui.test` touch injection with `down`/`moveTo`/`up` and long-press timing, or UiAutomator `drag`): reorder within a list; cross-list through the header; a drag that needs auto-scroll; the sheet's Today action; and a cancelled drag (released at the origin) sending nothing or a no-op. Each asserts the core's resulting order (via the view model / UI), not just the UI. Run each test several times in a row to show they're not flaky.

## Verify

- T2 `nix run .#verify` and T3 `nix run .#verify-e2e`, green on your branch rebased on `main`. Use emulator port **5584** while you iterate (`IWILLDO_EMULATOR_PORT=5584`) so you don't collide with another track's emulator.

## Done when

- The gesture tests pass on the emulator repeatedly (report runs × passes).
- `docs/spikes/s3-android-drag.md` records the approach (libraries or hand-rolled), the gesture-test technique, timings, flakiness findings, and what M3 C3 should reuse.
