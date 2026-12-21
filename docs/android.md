# The Android shell (`shells/android`)

> **Status (M2 B5, 2026-12-21):** the Android shell now runs on `iwilldo-core` through the bridge (`CoreFfi(shell, dbPath, filesDir)`, the six shell effects Render/Http/Time/Auth/Platform/Widgets, `seedLocalSpace` for on-device tests, a minimal `HomeScreen` and the plan drag screen). Sections below that describe the M0 spike screen are out of date until M3 rewrites this guide; `docs/core.md` is the authoritative shell guide.


A Compose app that renders the core's `ViewModel` and performs its shell-bound effects; it holds no behaviour (PLAN §2). M0 state: the spike screen from S2-mobile (`docs/spikes/s2-mobile.md`). Pins: ADR 0001 (Idid's ADR 0002 table: AGP 9.5.3, Gradle 9.9.2 from nixpkgs, JDK 21, Kotlin 2.4.21, Compose BOM 2026.11.01, compileSdk 37.2, minSdk 28, NDK 28.2.13676358).

## Layout

```
shells/android/
  settings.gradle.kts, build.gradle.kts, gradle.properties, gradle/libs.versions.toml
  shared/          generated code only: BoltFFI bindings (CoreFfi, CruxShell), facet types, libiwilldo_ffi.so
  generated/       written by every nix script (git-ignored)
  app/src/
    main/kotlin/com/idanreed/iwilldo/
      MainActivity.kt      the only activity: renders, reports gestures
      core/Core.kt         the bridge: update(event), view (Compose state); Render re-reads view()
      effects/HttpEffects  crux_http requests over OkHttp (Idid's handler)
      ui/TaskScreen.kt     the spike screen (both lists, add, toggle, server check)
    debug/res/xml/         network security config: cleartext to 127.0.0.1, localhost, 10.0.2.2
    test/                  JVM: WireFormatTest (fixtures shared with crates/ffi/tests/bridge.rs and Swift), HttpEffectsTest
    androidTest/           on the emulator against the real Rust core: PersistenceTest, HttpRoundTripTest
```

There is no gradlew: Gradle comes from the devshell, wrapped with the NixOS aapt2 override.

## The bridge

`Core` is an `AndroidViewModel` that owns one `CoreFfi` over `<databases>/iwilldo.db` and sends `Event.Start` with a random node. It survives configuration changes; finishing the activity clears it, and `close()` drops the Rust core, which flushes queued writes first. Effects arrive on Rust worker threads, and inside `update` itself, so `process_effects` is always posted to the main looper; `Http` is performed on OkHttp's threads and resolved back on the main thread. `Store` never reaches Kotlin: Rust handles it.

Release builds send HTTPS only (the handler refuses `http://`, and the release network security config forbids cleartext); debug builds may talk plain HTTP to the device itself and the emulator's host alias.

## Running things

```sh
nix run .#android-build        # .so + bindings + types + assembleDebug
nix run .#android-emulator     # boot AVD iwilldo-api37_0 on 5582 (-- stop); IWILLDO_EMULATOR_PORT=… for another
nix run .#android-test-e2e     # T3: connectedDebugAndroidTest on the emulator; extra args go to Gradle
nix develop .#android          # gradle, adb, emulator, cargo, boltffi
```

A filtered run: `nix run .#android-test-e2e -- -Pandroid.testInstrumentationRunnerArguments.class=com.idanreed.iwilldo.PersistenceTest`.

State is under `~/.cache/iwilldo/` (Gradle home, `ANDROID_USER_HOME`, the AVD, the emulator log). Emulator instances run `-read-only`, so several tracks can share the AVD on different ports; `android-test-e2e` takes `~/.cache/iwilldo/e2e-<port>.lock` for the whole run, reuses a running emulator on its port and stops only one it started.
