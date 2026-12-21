// The SwiftUI app. Only parsed on Linux (no SwiftUI there); built by
// `nix run .#ios-build` once the Darwin SDK is installed (docs/ios.md).
#if canImport(SwiftUI)
import Foundation
import IWillDoCore
import SwiftUI

@main
struct IWillDoApp: App {
    @StateObject private var model = AppModel()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            HomeScreen(core: model.core)
        }
        .onChange(of: scenePhase) { _, phase in
            // docs/core.md, Lifecycle: on screen → Foreground (sync, live
            // updates, clock); off screen → Background (stops listening).
            switch phase {
            case .active: model.core.update(.app(.foreground))
            case .background: model.core.update(.app(.background))
            default: break
            }
        }
    }
}

/// Owns the process's one core: the replica in Application Support, the
/// session in the Keychain, UIKit for the platform requests.
final class AppModel: ObservableObject {
    let core: Core

    init() {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let databasePath = support.appendingPathComponent("iwilldo.db").path
        let filesDir = support.appendingPathComponent("files", isDirectory: true).path
        #if DEBUG
        let debugBuild = true
        #else
        let debugBuild = false
        #endif
        let handlers = EffectHandlers(
            time: TimeHandler(),
            http: HttpHandler(transport: URLSessionTransport(), allowInsecure: debugBuild),
            auth: AuthHandler(store: KeychainStore()),
            platform: PlatformHandler(
                ui: UIKitPlatform(),
                events: ServerEvents(transport: URLSessionEventStreams(), allowInsecure: debugBuild)),
            widgets: WidgetsHandler())
        core = Core.open(databasePath: databasePath, filesDir: filesDir, handlers: handlers)
        core.start(filesDir: filesDir, debug: debugBuild)
    }
}
#endif
