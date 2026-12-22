# M3 · P3: Android polish from the T5 review

Read `docs/briefs/README.md`, `docs/briefs/m3-common.md`, `docs/android.md`, and `docs/reviews/m3-ux.md` (the Android section and the cross-shell items).

## Goal

Fix every Android defect in `docs/reviews/m3-ux.md` (D1 major first, then minors and polish), each with a test (Robolectric/Roborazzi golden with a viewed diff, or an instrumented test for gestures). Cross-shell items that are core labels/text (X1–X3) are not yours: list what Android needs from the core and leave them.

## You own

`shells/android/`, `nix/android.nix` (only if needed), `docs/android.md`.

## Verify

T2 (Roborazzi goldens, each changed golden with a viewed diff listed in your report) and T3 (emulator port 5584 while iterating) on your branch rebased on `main`; your T5 step.
