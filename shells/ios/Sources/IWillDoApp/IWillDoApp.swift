// The SwiftUI app. Parsed on Linux (no SwiftUI there); built by
// `nix run .#ios-build` once the Darwin SDK is installed (docs/ios.md).
#if os(iOS)
import Foundation
import IWillDoCore
import IWillDoUI
import SwiftUI
import UIKit

@main
struct IWillDoApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @Environment(\.scenePhase) private var phase
    @ObservedObject private var model = AppModel.shared

    var body: some Scene {
        WindowGroup {
            RootView(model: model, core: model.core)
                .onOpenURL { model.open($0) }
                .onReceive(NotificationCenter.default.publisher(for: UIApplication.significantTimeChangeNotification)) { _ in
                    // A new day, a time zone or clock change: the core re-reads the clock.
                    model.foreground()
                }
        }
        // `initial`: a launch straight into the active phase is a foreground too.
        .onChange(of: phase, initial: true) { _, phase in
            switch phase {
            case .active: model.foreground()
            case .background:
                model.background()
                BackgroundRefresh.schedule()
            default: break
            }
        }
    }
}

/// The process's one core: the replica in Application Support, the session
/// in the Keychain, the widget payload and shared captures in the App Group,
/// UIKit for the platform requests.
final class AppModel: ObservableObject {
    static let shared = AppModel()

    let environment: AppEnvironment
    let core: Core
    let captures: CaptureQueue?
    private let lifecycle: Lifecycle
    /// Stores the app's theme for the widget, from every new view.
    private let widgetTheme: ObserverToken

    private init() {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
        environment = AppEnvironment.standard(appVersion: version, debugBuild: AppModel.debugBuild)
        let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: AppGroup.current)
        captures = container.map(CaptureQueue.init(container:))
        let transport = URLSessionTransport()
        let widgets = WidgetsHandler(store: container.map(WidgetStore.init(container:)), reloader: WidgetCenterReloader())
        let handlers = EffectHandlers(
            time: TimeHandler(),
            http: HttpHandler(transport: transport, allowInsecure: AppModel.debugBuild),
            auth: AuthHandler(
                store: KeychainStore(), browser: WebAuthenticationSessionAuthenticator(), transport: transport,
                config: AuthConfig(allowInsecureIssuer: AppModel.debugBuild)),
            platform: PlatformHandler(
                ui: UIKitPlatform(),
                events: ServerEvents(transport: URLSessionEventStreams(), allowInsecure: AppModel.debugBuild)),
            widgets: widgets)
        let core = Core.open(
            databasePath: environment.databasePath, filesDir: environment.filesDir, executor: QueueExecutor.main,
            handlers: handlers)
        self.core = core
        widgetTheme = core.observe { widgets.theme($0) }
        let dark = UITraitCollection.current.userInterfaceStyle == .dark
        lifecycle = Lifecycle(systemDark: dark, captures: captures) { core.update($0) }
        lifecycle.start(environment.platformInfo(systemDark: dark))
    }

    /// A debug build (`IWILLDO_IOS_CONFIGURATION=debug`): plain HTTP to local
    /// servers and the server/issuer settings. Release builds are https only.
    static var debugBuild: Bool {
        #if DEBUG
        return true
        #else
        return false
        #endif
    }

    static func systemIsDark() -> Bool {
        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        return (scene?.traitCollection.userInterfaceStyle ?? UITraitCollection.current.userInterfaceStyle) == .dark
    }

    func foreground() { lifecycle.foreground(systemDark: AppModel.systemIsDark()) }
    func background() { lifecycle.background() }
    func systemTheme(dark: Bool) { lifecycle.systemThemeChanged(dark: dark) }

    func open(_ url: URL) {
        DeepLink(url: url)?.events.forEach(core.update)
    }

    func send(_ event: Event) { core.update(event) }
    func send(_ gesture: Gesture) { gesture.forEach(core.update) }
}
#endif
