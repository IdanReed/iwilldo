// The SwiftUI app. Only syntax-checked on Linux (no SwiftUI there); built by
// `nix run .#ios-build` once the Darwin SDK is installed (docs/ios.md).
#if canImport(SwiftUI)
import Foundation
import IWillDoCore
import SwiftUI

@main
struct IWillDoApp: App {
    @StateObject private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            TaskScreen(core: model.core)
        }
    }
}

/// Owns the process's one core (persisting to Application Support).
final class AppModel: ObservableObject {
    let core: Core

    init() {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let path = support.appendingPathComponent("iwilldo.db").path
        #if DEBUG
        let debugBuild = true
        #else
        let debugBuild = false
        #endif
        core = Core.open(
            databasePath: path,
            http: HttpHandler(transport: URLSessionTransport(), allowInsecure: debugBuild))
        core.start()
    }
}
#endif
