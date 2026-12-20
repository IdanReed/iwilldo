# M0 · S2-mobile: one core over the FFI on Android and iOS

Read `docs/briefs/README.md` first. Then PLAN.md §1 (Core, Device storage, Android, iOS rows), §2, §7, §9 M0.

## Goal

Prove the spike core (`crates/core`, read-only for you) runs over BoltFFI on Android (emulator, instrumented test) and iOS (Swift on Linux), with the `Store` effect handled in Rust by rusqlite and the `Http` effect performed by the shell. This is mostly **copying Idid's proven plumbing** and renaming it; Idid's `docs/spikes/s2-android.md` and `s3-ios.md` are your map.

## You own

- `crates/ffi/` (crate `iwilldo-ffi`)
- `nix/boltffi.nix`, `nix/android.nix`, `nix/ios.nix`
- `shells/android/`, `shells/ios/`
- `docs/spikes/s2-mobile.md` (your spike report: what was built, commands, timings, gotchas)
- `docs/android.md`, `docs/ios.md` (short developer guides, optional at M0)

Don't touch anything else (see README). In particular `crates/core` is the contract.

## Build

1. **`crates/ffi`** from Idid's `crates/ffi` (worker, `EffectRouter`, codegen bin, `boltffi.toml`):
   - `CoreFfi` wraps `iwilldo_core::IWillDo`. `Store` goes to a Rust worker thread that owns a `rusqlite::Connection` (bundled, WAL) with a `tasks(id TEXT PRIMARY KEY, title, done, list, ord)` table: `Load` returns every row, `Put` upserts in one transaction. Drop flushes and joins (Idid's pattern).
   - The shell-visible FFI `Effect` has `Render` and `Http` only (Idid S2 gotcha 4); `codegen` emits Kotlin and Swift types for `Event`, `ViewModel` and that `Effect`.
   - Rust host tests drive the real FFI surface (bincode in, callbacks out) against temp SQLite files, including wire-format fixtures shared with the Kotlin and Swift tests.
2. **`nix/boltffi.nix`**: copy (BoltFFI CLI 0.29.3, same hashes) plus the `boltffi-cli` and `boltffi-version-pin` checks.
3. **`nix/android.nix`** from Idid's: SDK/NDK/emulator pins unchanged; rename to `iwilldo`: AVD `iwilldo-api37_0`, default emulator port **5582** (`IWILLDO_EMULATOR_PORT`), state under `~/.cache/iwilldo/`. Apps `android-build`, `android-emulator`, `android-test-e2e`; `devShells.android`; `verify.t2` (JVM unit tests + `assembleDebug`) and `verify.t3` (`android-test-e2e`).
4. **`shells/android`** from Idid's skeleton (`:shared` generated code, `:app`), app id `com.idanreed.iwilldo`, minSdk 28. A single Compose screen renders the `ViewModel`'s two lists, with a text field + button to add to Inbox, tap to toggle, and a "check server" button. The Kotlin shell performs `Http` (copy Idid's handler).
   - **Commit the compiling Gradle skeleton early, as its own commit** (`build(android): …`): track S3 (Android drag) starts from it.
   - Instrumented test (`connectedDebugAndroidTest` on the emulator): add two tasks, toggle one, `recreate()`, then close and relaunch (a **new Rust core**, so the rows can only come from SQLite) and see both with the right done state; and the Http round trip against a local HTTP server started by the test (e.g. a raw `ServerSocket` answering `GET /api/health`), asserting the view model's `server` text.
   - A JVM `WireFormatTest` shares fixtures with the Rust test.
5. **`nix/ios.nix` + `shells/ios`** from Idid's (`HabitsKit`-style SwiftPM layout, `ios-codegen`, Swift on Linux): a Swift package whose Linux tests drive the real core over the FFI (staticlib or cdylib, as Idid does): add, reload through a new core (persisted), toggle, and an Http request resolved by the test. The xtool app build SKIPs cleanly while the Xcode 27.1 SDK is absent (`ios-sdk-setup` app copied too). `verify.t2` runs the Swift tests (and the xtool build when the SDK exists).

## Verify (must be green before you report)

- T1: `nix flake check -L` (adds your ffi tests and the boltffi checks)
- T2: `nix run .#verify` (T1 + Android JVM tests + `assembleDebug` + iOS `swift test` on Linux)
- T3: `nix run .#verify-e2e` (the instrumented test on the emulator, port 5582)

## Done when

- All three commands are green on your branch, rebased on `main`, with pass counts in your report.
- `docs/spikes/s2-mobile.md` records what was built, the commands, timings and gotchas, and any pin that differs from ADR 0001 (don't edit the ADR; put the change in your report).
- If Crux 0.20 + BoltFFI 0.29.3 fundamentally fails here (it worked in Idid on this machine, so this is unlikely), **stop and report**: the fallback (Crux 0.18 + UniFFI) needs the user's sign-off.
