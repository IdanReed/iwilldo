# The iOS shell (`shells/ios`)

> **Status (M2 B5, 2026-12-21):** the iOS shell now runs on `iwilldo-core` through the bridge (`CoreFfi(shell, dbPath, filesDir)`, the six shell effects Render/Http/Time/Auth/Platform/Widgets, `seedLocalSpace` for on-device tests, a minimal `HomeScreen` and the plan drag screen). Sections below that describe the M0 spike screen are out of date until M3 rewrites this guide; `docs/core.md` is the authoritative shell guide.


The SwiftUI app for the partner's iPhone. Like the Android shell it renders the core's `ViewModel` and performs the core's shell-bound effects; it holds no behaviour (PLAN §2). It is built on Linux with xtool and installed with SideStore (PLAN §7, Idid's ADR 0003 and `docs/install-ios.md`). M0 state: the spike screen from S2-mobile (`docs/spikes/s2-mobile.md`); everything but SwiftUI is built and tested on Linux against the real core, and the SwiftUI code is only syntax-checked until the Darwin SDK is installed.

## Commands

```sh
nix run .#ios-codegen        # Generated/: Swift types, BoltFFI bindings, type schema, Info.plists
nix run .#swift-linux-test   # codegen, iwilldo-ffi staticlib, swift build + swift test
nix run .#ios-build          # needs the SDK: out/IWillDo.ipa + out/IWillDoFFI.xcframework
nix run .#ios-sdk-status     # is the SDK there? how to install it
nix run .#ios-sdk-setup -- ~/Downloads/Xcode_27.1.xip   # one-time, the user's step (PLAN §11.2)
```

`nix run .#verify` (T2) runs `swift-linux-test`, then `ios-build` when the SDK is installed and prints `SKIP ios-build: SDK missing …` otherwise. `IWILLDO_IOS_CONFIGURATION=debug nix run .#ios-build` builds the debug configuration, the only one that may talk plain HTTP to local addresses. The SDK lives in SwiftPM's directory and is shared with Idid. Build outputs (cargo target, SwiftPM scratch) live in `~/.cache/iwilldo/ios/<checkout>/`, keyed by the checkout's path, so worktrees never share them.

## Layout

```
shells/ios/
  Package.swift          one SwiftPM package: xtool, swift test on Linux, Xcode later
  xtool.yml              app com.idanreed.iwilldo (no extensions yet)
  boltffi.apple.toml     overlay enabling [targets.apple] for `boltffi generate swift`
  Generated/             (git-ignored) SharedTypes + Serde, IWillDoFFI bindings, schema.json, Info/
  Sources/
    CIWillDoFFI/         module map over the generated boltffi.h (git-ignored), links libiwilldo_ffi.a
    IWillDoKit/          Foundation only, Linux-tested: Core (bridge, effect dispatch), HttpHandler, wire helpers
    IWillDoCore/         FfiBridge: IWillDoKit's Core over BoltFFI's CoreFfi (links Rust)
    IWillDoApp/          the SwiftUI app (compiled out where SwiftUI doesn't exist)
  Tests/
    IWillDoTestSupport/  a test executor, a fake Http transport, a fake bridge
    IWillDoKitTests/     wire format (fixtures shared with Rust and Kotlin), Http mapping, Core dispatch
    IWillDoCoreTests/    the real core over FFI: add, toggle, reload through a new core, drag, Http
  Support/               IWillDo-Info.plist (every configuration), IWillDo-Info.debug.plist (the ATS exception)
  Resources/AppIcon.png  xtool iconPath (no asset catalogs)
```

Every target uses Swift 5 language mode (the generated code isn't Swift 6 clean).

## Codegen and linking

As in Idid: the facet types come from `cargo run -p iwilldo-ffi --features codegen --bin codegen -- swift Generated`; the bindings from `boltffi generate swift --overlay shells/ios/boltffi.apple.toml` run in `crates/ffi` (`boltffi pack apple` needs macOS). The Swift bindings call BoltFFI's binding-expansion export names (`boltffi_init_class_iwilldo_ffi_core_ffi_new`), so the scripts build the staticlib as `boltffi build` does: `cargo rustc -p iwilldo-ffi --lib --crate-type staticlib … -- --cfg boltffi_binding_expansion` with the `BOLTFFI_BINDING_EXPANSION*` environment (`ffiStaticlib` in `nix/ios.nix`). A plain `cargo build` of the crate links no Swift shell.

## The bridge

`Core` (IWillDoKit) owns a `CoreBridge` and an `Executor` (the main queue in the app, a serial queue in tests). Effects arrive on Rust threads and hop to the executor; `Render` re-reads `view()`; `Http` is performed by `HttpHandler` (`URLSession`; every completed exchange is `Ok`, only transport failures are errors; `http://` only in debug builds) and resolved on the executor. `Core` is an `ObservableObject` where Combine exists (manual `objectWillChange`, no `@Observable`: xtool #197). `close()` releases `CoreFfi`, which flushes the store worker before returning.
