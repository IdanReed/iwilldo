# M2 · B5: the mobile bridge on the new core (starts after B1a/B1b merge)

Read `docs/briefs/README.md` first. Then ADR 0003 (§Effects); `docs/spikes/s2-mobile.md`, `docs/spikes/s3-android-drag.md`, `docs/android.md`, `docs/ios.md`; `crates/ffi` as S2 left it (on the spike core); Idid's `crates/ffi` (the full `EffectRouter` with Store and Io workers on `DeviceStore`).

## Goal

Move `crates/ffi` and the mobile shells from the spike core to `iwilldo-core`: the FFI effect becomes Render, Http, Time, Auth, Platform and Widgets; `Store` runs on a worker over `DeviceStore`; codegen emits the new Kotlin and Swift types; the Android and iOS spike screens render a minimal view of the new `ViewModel`, and S3's drag screen renders the plan days and sends `Pointer::Drop`, so its real-gesture tests keep proving the drag on the emulator. M3 C3/C4 build the full shells on this.

## You own

- `crates/ffi/`, `nix/android.nix`, `nix/ios.nix`, `shells/android/`, `shells/ios/`; deleting `crates/spike` once nothing uses it.

## Verify

T1, T2 (`nix run .#verify`: Android JVM tests, `assembleDebug`, Swift on Linux), T3 (`nix run .#verify-e2e`: the persistence test through a relaunch, and the drag tests) on your branch rebased on `main`.

## Done when

T1–T3 green with pass counts; no crate depends on `iwilldo-spike-core`.
