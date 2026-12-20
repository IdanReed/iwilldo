# Spike S2-mobile: one core over the FFI on Android and iOS

Status: **done**. T1, T2 and T3 are green on x86_64 NixOS (16 cores, KVM). Crux 0.20.0 + BoltFFI 0.29.3 work here exactly as in Idid; nothing differs from ADR 0001's pins.

This spike is mostly Idid's proven plumbing, copied and renamed (Idid `docs/spikes/s2-android.md` and `s3-ios.md` were the map). What is new is the spike core (`crates/core`, the M0 contract) behind it: two task lists, the `Store` effect handled in Rust, one `Http` call, and a drag gesture.

## What was built

```
Compose / SwiftUI ──Event (bincode)──▶ CoreFfi.update ─┐   (BoltFFI: JNI on Android, C ABI on iOS)
      ▲                                                ▼
      │                          EffectRouter<IWillDo> (crux_core 0.20)
      │                            ├─ Store(Load/Put) ─▶ Worker thread ─▶ rusqlite (bundled, WAL)
      │                            │                        └─ resolve via ResolveSink ─┐
      │                            └─ Render, Http ─▶ Serialized lane ─▶ CruxShell.process_effects(bytes)
      └── Core.kt / Core.swift: hop to the UI thread; Render re-reads view(); Http performed and resolved ◀┘
```

- **`crates/ffi` (`iwilldo-ffi`)**:
  - `CoreFfi` (BoltFFI-exported) wraps `iwilldo_core::IWillDo` in an `EffectRouter`. `Store` goes to `worker::Worker`, a single thread that owns a `store::Store` (a `rusqlite::Connection`, WAL, `tasks(id TEXT PRIMARY KEY, title, done, list, ord)`): `Load` returns every row, `Put` upserts its rows in one transaction. `Render` and `Http` go through the `Serialized` lane to the shell.
  - Dropping `CoreFfi` (Kotlin `close()`, Swift releasing it) closes the queue, **flushes queued writes and joins the worker**, so a new core on the same file can't race an old write.
  - The worker is Idid's generalised one: a panic in the handler answers that request with `StoreResult::Error` and, for the store (`AfterPanic::Fail`), every later one too; it never leaves a request unresolved.
  - The shell-visible `Effect` has `Render` and `Http` only (Idid S2 gotcha 4), so `Store` gets no foreign type.
  - The `codegen` bin writes Kotlin and Swift types for `Event`, `ViewModel` and that `Effect`, plus the facet registry as JSON (`schema`), and refuses Swift-keyword names.
  - Tests (14 in T1): store unit tests (upsert, reopen, WAL, one transaction, unopenable file), worker tests (panics, shutdown flush), and host tests in `tests/bridge.rs` that drive the real FFI surface (bincode in, `process_effects` out, `resolve`) against temp SQLite files: persistence across cores, a drag as one gesture that persists, ten cores in a row, the Http round trip (success and transport failure), an unusable database, and the **wire-format fixtures** shared with Kotlin and Swift.
- **`shells/android`**: Idid's skeleton (AGP 9.5.3, Kotlin 2.4.21, Compose BOM 2026.11.01, version catalog, no gradlew). `:shared` holds generated code only; `:app` has one Compose screen (`ui/TaskScreen.kt`): both lists, a field + Add (to Inbox), tap to toggle, a server URL + "Check server", the `server` text. `core/Core.kt` is an `AndroidViewModel` over `CoreFfi`; `effects/HttpEffects.kt` is Idid's OkHttp handler. App id `com.idanreed.iwilldo`, minSdk 28.
  - JVM tests (7): `WireFormatTest` (shared fixtures), `HttpEffectsTest` (request mapping, the cleartext rule).
  - Instrumented tests (3): `PersistenceTest` adds two tasks, toggles one, `recreate()`s (same core), then closes and relaunches the activity (a **new Rust core**, counted by `Core.opened`, so the rows can only come from SQLite) and sees both with the right done state, toggles back and relaunches again. `HttpRoundTripTest` answers `GET /api/health` from a raw `ServerSocket` on the device's loopback and waits for the view model's `server` text to read `ok: ok`; a second test checks a refused connection shows `error: …`.
  - I confirmed `PersistenceTest` fails when persistence is broken (a per-core database name): it times out waiting for the relaunched rows.
- **`shells/ios`**: Idid's HabitsKit layout, renamed. `IWillDoKit` (Foundation only: `Core`, `HttpHandler`, wire helpers), `IWillDoCore` (`FfiBridge` over BoltFFI's `CoreFfi`), `IWillDoApp` (the SwiftUI spike screen, compiled out on Linux), `xtool.yml`, Info.plists (release https only, debug `NSAllowsLocalNetworking`), a generated placeholder icon.
  - Swift-on-Linux tests (17): wire fixtures (shared), Http mapping and plain-HTTP refusal, `Core` dispatch against a fake bridge (Render re-reads, Http performed and resolved on the executor, a closed core does nothing), and **end to end over the real FFI**: add, toggle, close, reload through a new core (persisted), a drag that persists, five cores in a row, and a `CheckServer` request that the test resolves through a fake transport (success, then a transport failure).
- **Nix**: `nix/boltffi.nix` (Idid's, same hashes), `nix/android.nix` and `nix/ios.nix` (Idid's, renamed, without dev-oidc/server). Checks `boltffi-cli` and `boltffi-version-pin`.

## Commands

```sh
nix develop .#android             # cargo, boltffi, cargo-ndk, gradle (+aapt2 fix), JDK 21, SDK/NDK, adb, emulator
nix run .#android-build           # boltffi pack android → codegen kotlin → gradle assembleDebug
nix run .#android-emulator        # headless boot of AVD iwilldo-api37_0 as emulator-5582; `-- stop` to stop it
nix run .#android-test-e2e        # build, boot if not up, connectedDebugAndroidTest, stop only if it booted
nix run .#swift-linux-test        # ios-codegen, iwilldo-ffi staticlib, swift build + swift test
nix run .#ios-sdk-status          # is the Darwin SDK there? (missing here: ios-build SKIPs)
nix flake check -L                # T1 (+ iwilldo-ffi tests, boltffi-cli, boltffi-version-pin)
nix run .#verify                  # T2 = T1 + android-verify-t2 (testDebugUnitTest + assembleDebug) + ios-verify-t2
nix run .#verify-e2e              # T3 = android-test-e2e
```

State lives under `~/.cache/iwilldo/` (never Idid's `~/.cache/habits-clone/`): `gradle/`, `android/`, `avd/`, `emulator-5582.log`, `e2e-5582.lock`, and `ios/<checkout>/` (cargo target and SwiftPM scratch per worktree). `IWILLDO_EMULATOR_PORT` (default 5582), `IWILLDO_EMULATOR_BOOT_TIMEOUT`, `IWILLDO_E2E_LOCK_TIMEOUT` and `IWILLDO_IOS_CONFIGURATION` override the defaults.

## Rough timings (this host, warm network, store paths shared with Idid)

| Step | Time |
|---|---|
| `boltffi_cli`, Android SDK, Swift/xtool | 0 s: the same derivations as Idid's, already in the store |
| First `nix run .#android-build` (Gradle home empty, first `boltffi pack`) | ≈73 s (Gradle 45 s) |
| Emulator cold boot (`google_apis` 37.0, swiftshader, KVM) | ≈24 s |
| `connectedDebugAndroidTest` (tests: 3.0 s + 2.8 s) | ≈18–22 s |
| `nix run .#swift-linux-test`, warm | ≈30 s |
| `nix flake check -L`, warm deps | ≈15 s |

Debug `.so` is ≈34 MB per ABI (unstripped), the debug APK 44 MB.

## Gotchas (new here; Idid's S2/S3 lists still apply)

1. **`compgen` isn't available** in `writeShellApplication` scripts (nixpkgs' non-interactive bash has no programmable-completion builtins). Use a `nullglob` array to test for files.
2. **A connected test run writes every suite into one XML per device** (`app/build/outputs/androidTest-results/connected/debug/TEST-<avd>(AVD) - <api>.xml`). Count `<testsuite>` elements, not files; the scripts' `test_counts` does.
3. **SwiftPM on Linux runs each XCTest bundle separately**, printing one `Test Suite 'All tests'` summary per bundle. `swift-linux-test` sums them.
4. **shellcheck SC2329** (function never invoked) fires on the shared `helpers` in `nix/ios.nix`; it is excluded next to SC2034, for the same reason.
5. **Effects can arrive inside `CoreFfi.update`**, on the calling thread (the Render of an event). The Kotlin `Core` therefore always *posts* `process_effects` to the main looper instead of running it inline, so the shell never re-enters the FFI from inside `update`. (Idid runs it inline when already on the main thread; both work, posting is the simpler invariant.)
6. **Generated naming:** Kotlin flattens enum cases (`CommandId.TOGGLEDONE`, `ListId.INBOX`); Swift camel-cases them (`.toggleDone`, `.inbox`). `Bytes` is a value class without structural `equals`, so Kotlin tests compare `content`.
7. **`crux_http::HttpError` is exported at the crate root**, not from `crux_http::protocol` (which imports it privately).
8. **Compose test semantics:** `SemanticsConfiguration.getOrNull` is an extension (`androidx.compose.ui.semantics.getOrNull`) and needs its own import.
9. **Swift 6.4 in Swift 5 mode warns** when a non-`Sendable` closure is passed to `DispatchQueue.async`; the executors rebind it with `nonisolated(unsafe) let` (they serialise all work on one queue).

## Observations for the contract (M2)

- **An unusable database leaves the spike core unloaded.** On `StoreResult::Error` for the initial `Load`, the core sets `error` but never `loaded`, so every later edit is queued forever and the shell shows only the error. Idid's core runs unpersisted in that case. The tests here assert today's behaviour (`error` shown, `loaded == false`); B1 should decide.
- The spike `Store` writes whole rows; M1's `crates/store` (DeviceStore) replaces `store::Store` behind the same worker, as in Idid.

## Not done / later

- No release signing, R8 or `--release` `.so` (M5; Idid's `android-release` is the template).
- No Glance widget, share target, QS tile, AppAuth or WorkManager (M3, C3).
- iOS: no WidgetKit extension yet, and the SwiftUI screen is only syntax-checked until the Xcode 27.1 SDK is installed (`nix run .#ios-sdk-setup`); `ios-build` then also checks the `.ipa`.
