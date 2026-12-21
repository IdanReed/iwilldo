# M3 · C3: Android

Read `docs/briefs/m3-common.md` first (and everything it lists), then `docs/android.md`, `docs/spikes/s2-mobile.md`, `docs/spikes/s3-android-drag.md`, and `shells/android`, `crates/ffi` as B5 left them; Idid's Android shell (`~/local/projects/uhabits-clone/shells/android`: AppAuth, Keystore, WorkManager, Glance, Roborazzi) is the plumbing reference.

## Goal

Android's full column of PLAN §5's matrix in Compose + Material 3 (minSdk 28): the Plan and Sources destinations, drag and the schedule sheet, select mode, the undo snackbar, AppAuth sign-in, WorkManager sync, SSE in the foreground, the interactive Glance Today widget, the share target and the Quick Settings tile, Roborazzi rendering of every fixture, and real-gesture instrumented tests.

## You own

`shells/android/`, `nix/android.nix`, `crates/ffi/` (Android-facing additions; tell C4 about anything shared), `docs/android.md` (rewrite it for the real shell).

## Requirements

- **Destinations** (PLAN §5 Mobile): Plan (the two weeks as one continuous list with sticky day headers, or Today alone; prev/next week) and Sources (Today, Inbox, Stash, the project tree; a source's list with section headers); tablets and landscape get the desktop's two panes with drag between them.
- **Every row of the matrix**: create/edit/complete/nature/assignee/checklists (the detail screen); moves by **drag + sheet** (long-press drag inside a list and across day headers with auto-scroll — keep S3/B5's gesture tests passing; the schedule sheet on swipe and on tap); select mode with bulk actions; undo snackbar + menu; templates (rule editor); projects and folders; search; Yours/All, chips, colours; trash; settings (AppAuth sign-in with the custom-scheme redirect `com.idanreed.iwilldo:/oauth2redirect`, debug server/issuer override, members, invites, tokens, spaces); sync status, offline queue, live updates.
- **Quick capture**: share target (text → `Event::Capture`), Quick Settings tile (opens a capture dialog), the Glance widget's add button.
- **Glance Today widget**: renders `TodayWidgetVm` (persist the last one), toggling done from the widget works without opening the app (`WidgetEvent::ToggleDone`).
- **Background**: WorkManager periodic sync (`AppEvent::BackgroundSync`); SSE only in the foreground.
- **Tests**: JVM unit tests; **Robolectric + Roborazzi** screenshots rendering every `fixtures/viewmodels/*.json` (light and dark) compared with goldens (T2); instrumented tests on the emulator (T3) with real gestures: reorder, cross-day through a header, the schedule sheet, select mode, the Glance widget toggle, the share target, and the sign-in flow against dev-oidc.
- **T5**: Roborazzi images plus a few emulator captures under `target/ux-shots/android/`.

## Verify

T1, T2 (`nix run .#verify`: JVM + Roborazzi + assembleDebug), T3 (`nix run .#verify-e2e`), your T5 step, on your branch rebased on `main`. Use emulator port 5584 while iterating.

## Done when

Your column's checklist in `docs/android.md` is complete with a test per row; T1–T3 green; T5 shots produced; core and ffi requests listed.
