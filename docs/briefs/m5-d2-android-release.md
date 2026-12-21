# M5 prep · D2: Android release build (local only)

Read `docs/briefs/README.md` first. Then `docs/android.md`, `docs/deploy.md` (D1's runbook, the release section), `.github/workflows/release.yml`, and Idid's `nix/android.nix` (`android-release`), `shells/android/app/build.gradle.kts` (`checkReleaseSigning`) and its docs on the keystore at `~/local/projects/uhabits-clone` (read-only; copy and adapt).

## Goal

`nix run .#android-release` builds a signed, minified-or-not (match Idid) release APK `shells/android/out/iwilldo-<version>.apk` plus its `.sha256`, with signing read from a properties file given by `IWILLDO_RELEASE_PROPERTIES` (keystore path, alias, passwords), refusing to build unsigned or with a certificate whose fingerprint differs from the pinned one when one is pinned. Release ABIs as Idid ships. The `.so` built with `--release`.

## Hard limits

Never publish, upload or push anything; never create or touch a real release keystore. Tests use a throwaway keystore generated under your scratch dir (keytool from the flake). Document in `docs/android.md` how the user creates the real keystore (outside the repo, backed up) and where the fingerprint gets pinned; leave the pin as a `[CONFIRM]` until the user does that.

## You own

`nix/android.nix`, `shells/android/app/build.gradle.kts` (release signing only), `docs/android.md` (release section), `.github/workflows/release.yml` (only to align with the app's interface).

## Verify

T1, T2; `nix run .#android-release` with the throwaway keystore produces an APK that `apksigner verify --print-certs` accepts with the throwaway certificate; the refusal paths (no properties, wrong fingerprint) fail clearly.
