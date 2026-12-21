# M3 · C4: iOS

Read `docs/briefs/m3-common.md` first (and everything it lists), then PLAN §7, `docs/ios.md`, `docs/spikes/s2-mobile.md` (iOS part), and `shells/ios` as B5 left it; Idid's iOS shell (`~/local/projects/uhabits-clone/shells/ios`, its `docs/ios.md`, ADR 0003) is the plumbing reference.

## Goal

iOS's full column of PLAN §5's matrix in SwiftUI (iOS 17+, `ObservableObject`, SwiftPM layout built with xtool): Plan and Sources, drag and the schedule sheet, select mode, the undo snackbar (and shake), `ASWebAuthenticationSession` sign-in, BG refresh, a read-only WidgetKit Today widget, a share extension if xtool can build one. Without the Xcode SDK, iOS is verified by Swift-on-Linux tests: **every screen's view-model mapping renders every fixture in `fixtures/viewmodels/` in a Linux test** (PLAN §7), and the SwiftUI code stays thin.

## You own

`shells/ios/`, `nix/ios.nix`, `docs/ios.md` (rewrite it for the real shell). `crates/ffi` is C3's: request iOS-facing changes through the orchestrator.

## Requirements

- Every row of the matrix (as C3's, adapted to iOS idioms: drag + sheet, select mode, undo snackbar + shake/menu, share extension*, WidgetKit read-only*).
- `IWillDoKit` (Linux-tested) holds everything that isn't a SwiftUI view: effect handlers, the store bridge, view-model → presentation mappings (row models, section models, colours, labels), and a test per fixture that maps it without crashing and asserts key presentation facts.
- The xtool build (`nix run .#ios-build`) SKIPs cleanly while the SDK is absent and builds the app, widget and (if possible) share extension once it's installed; `docs/ios.md` documents what's unverified until then and the SideStore install.
- **T5**: none until the SDK exists (say so); the Linux mapping tests are the evidence.

## Verify

T1, T2 (`swift-linux-test` and the SKIPping xtool build) on your branch rebased on `main`.

## Done when

Your column's checklist in `docs/ios.md` is complete, each row with its Linux test or marked "needs the SDK"; T1/T2 green; core requests listed.
