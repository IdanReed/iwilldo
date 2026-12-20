// swift-tools-version: 6.0
// iOS shell (Idid's HabitsKit layout). One SwiftPM package serves three builds
// over the same sources:
//   - xtool on Linux (this file + xtool.yml) -> IWillDo.app / IWillDo.ipa
//   - `swift build` / `swift test` on Linux for everything that isn't SwiftUI
//   - later, Xcode on a Mac (`xtool dev generate-xcode-project`)
// Architecture and what each target may contain: docs/ios.md.
//
// Generated/ and Sources/CIWillDoFFI/boltffi.h come from `nix run .#ios-codegen`
// (git-ignored, like shells/android/generated/): run it before building.
import PackageDescription

// Rust staticlibs are staged here (git-ignored), one directory per Rust target
// triple, by `nix run .#ios-build` and `nix run .#swift-linux-test`.
let rustLibs = Context.packageDirectory + "/.rust"

// Swift 5 language mode everywhere: the generated code isn't Swift 6 clean
// (PLAN §10, Crux #670) and the UI target hasn't met the Darwin SDK yet.
let swift5: [SwiftSetting] = [.swiftLanguageMode(.v5)]

let package = Package(
    name: "IWillDo",
    platforms: [.iOS(.v17)],
    products: [
        // The app. xtool.yml selects it with `product: IWillDo`; the name
        // becomes the executable and bundle name (IWillDo.app).
        .library(name: "IWillDo", targets: ["IWillDoApp"]),
        // Non-UI glue: what an Xcode project links as a local package.
        .library(name: "IWillDoCore", targets: ["IWillDoCore"]),
    ],
    targets: [
        // ── generated (nix run .#ios-codegen) ──
        // Facet typegen (crates/ffi codegen binary): Event, ViewModel, Effect,
        // Requests and every payload, with bincode serialization.
        .target(name: "Serde", path: "Generated/SharedTypes/Sources/Serde", swiftSettings: swift5),
        .target(
            name: "SharedTypes",
            dependencies: ["Serde"],
            path: "Generated/SharedTypes/Sources/SharedTypes",
            swiftSettings: swift5
        ),
        // C declarations of iwilldo-ffi (boltffi.h); the module map links it.
        .systemLibrary(name: "CIWillDoFFI", path: "Sources/CIWillDoFFI"),
        // BoltFFI's Swift bindings: CoreFfi and the CruxShell callback.
        .target(
            name: "IWillDoFFI",
            dependencies: ["CIWillDoFFI"],
            path: "Generated/IWillDoFFI",
            swiftSettings: swift5,
            linkerSettings: [
                .unsafeFlags(["-L\(rustLibs)/aarch64-apple-ios"], .when(platforms: [.iOS])),
                .unsafeFlags(["-L\(rustLibs)/x86_64-unknown-linux-gnu"], .when(platforms: [.linux])),
            ]
        ),

        // ── hand-written ──
        // Foundation only, no Rust: the shell's Core (bridge, effect
        // dispatch) and the Http handler. Built and tested on Linux.
        .target(name: "IWillDoKit", dependencies: ["SharedTypes"], swiftSettings: swift5),
        // IWillDoKit's Core over the real FFI (links libiwilldo_ffi.a).
        .target(name: "IWillDoCore", dependencies: ["IWillDoKit", "IWillDoFFI"], swiftSettings: swift5),
        // The SwiftUI app. Empty on Linux (no SwiftUI there).
        .target(name: "IWillDoApp", dependencies: ["IWillDoCore"], swiftSettings: swift5),

        // A test executor, a fake Http transport, a fake bridge.
        .target(
            name: "IWillDoTestSupport",
            dependencies: ["IWillDoKit"],
            path: "Tests/IWillDoTestSupport",
            swiftSettings: swift5
        ),
        .testTarget(
            name: "IWillDoKitTests",
            dependencies: ["IWillDoKit", "IWillDoTestSupport"],
            swiftSettings: swift5
        ),
        .testTarget(
            name: "IWillDoCoreTests",
            dependencies: ["IWillDoCore", "IWillDoTestSupport"],
            swiftSettings: swift5
        ),
    ]
)
