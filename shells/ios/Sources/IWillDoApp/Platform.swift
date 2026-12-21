// iOS implementations of IWillDoKit's handler protocols (Idid's, adapted).
// Each is a thin adapter: the decisions are made in the core or in
// Linux-tested IWillDoKit code.
#if os(iOS)
import AuthenticationServices
import BackgroundTasks
import Foundation
import IWillDoCore
import Security
import UIKit
import WidgetKit

// MARK: Keychain

/// The session in the Keychain, readable after the first unlock so a
/// background refresh can sync.
final class KeychainStore: SecureStore {
    private let service = "com.idanreed.iwilldo.auth"
    private let account = "session"

    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: account]
    }

    func read() throws -> Data? {
        var q = query
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: AnyObject?
        let status = SecItemCopyMatching(q as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess else { throw KeychainError(status: status) }
        return result as? Data
    }

    func write(_ data: Data) throws {
        let update: [String: Any] = [kSecValueData as String: data]
        let status = SecItemUpdate(query as CFDictionary, update as CFDictionary)
        if status == errSecItemNotFound {
            var add = query
            add[kSecValueData as String] = data
            add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            let added = SecItemAdd(add as CFDictionary, nil)
            guard added == errSecSuccess else { throw KeychainError(status: added) }
        } else if status != errSecSuccess {
            throw KeychainError(status: status)
        }
    }

    func delete() throws {
        let status = SecItemDelete(query as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else { throw KeychainError(status: status) }
    }
}

struct KeychainError: Error, CustomStringConvertible {
    let status: OSStatus
    var description: String { "Keychain error \(status)" }
}

// MARK: Browser sign-in

/// `ASWebAuthenticationSession`: the browser leg of Authorization Code + PKCE.
final class WebAuthenticationSessionAuthenticator: NSObject, WebAuthenticator,
    ASWebAuthenticationPresentationContextProviding
{
    private var session: ASWebAuthenticationSession?

    func authenticate(
        url: URL, callbackScheme: String, ephemeral: Bool,
        completion: @escaping (Result<URL, WebAuthenticationError>) -> Void
    ) {
        DispatchQueue.main.async {
            let session = ASWebAuthenticationSession(url: url, callbackURLScheme: callbackScheme) {
                [weak self] callback, error in
                self?.session = nil
                if let callback {
                    completion(.success(callback))
                } else if let error = error as? ASWebAuthenticationSessionError, error.code == .canceledLogin {
                    completion(.failure(.cancelled))
                } else {
                    completion(.failure(.failed(error?.localizedDescription ?? "Sign-in failed")))
                }
            }
            session.presentationContextProvider = self
            session.prefersEphemeralWebBrowserSession = ephemeral
            self.session = session
            if !session.start() {
                self.session = nil
                completion(.failure(.failed("Couldn't open the sign-in page")))
            }
        }
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.flatMap(\.windows).first { $0.isKeyWindow } ?? ASPresentationAnchor()
    }
}

// MARK: Platform

/// `Platform` on UIKit: links, the pasteboard, a haptic tap.
final class UIKitPlatform: PlatformUI {
    func openURL(_ url: URL) {
        DispatchQueue.main.async { UIApplication.shared.open(url) }
    }

    func copyText(_ text: String) {
        DispatchQueue.main.async { UIPasteboard.general.string = text }
    }

    func haptic() {
        DispatchQueue.main.async { UIImpactFeedbackGenerator(style: .light).impactOccurred() }
    }

    /// The app has no capture-only window: the share extension queues
    /// captures instead (docs/ios.md).
    func closeWindow() {}
}

// MARK: Widgets

struct WidgetCenterReloader: WidgetReloader {
    func reloadAll() {
        WidgetCenter.shared.reloadAllTimelines()
    }
}

// MARK: Background refresh

/// `BGAppRefreshTask` sync: the system wakes the app now and then; shared
/// captures are sent and the core syncs (if signed in); the task ends when
/// the round does.
enum BackgroundRefresh {
    static let identifier = "com.idanreed.iwilldo.sync"

    /// From `application(_:didFinishLaunchingWithOptions:)`.
    static func register(_ model: AppModel) {
        BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: .main) { task in
            guard let task = task as? BGAppRefreshTask else { return task.setTaskCompleted(success: false) }
            run(task, model)
        }
    }

    /// When the app goes to the background, and after each refresh.
    static func schedule() {
        let request = BGAppRefreshTaskRequest(identifier: identifier)
        request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(request)
    }

    private static func run(_ task: BGAppRefreshTask, _ model: AppModel) {
        schedule()
        let sync = BackgroundSync(core: model.core, captures: model.captures)
        task.expirationHandler = { sync.cancel() }
        sync.run { success in task.setTaskCompleted(success: success) }
    }
}

final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        BackgroundRefresh.register(AppModel.shared)
        return true
    }
}

// MARK: Shake to undo

extension Notification.Name {
    static let deviceDidShake = Notification.Name("IWillDoDeviceDidShake")
}

extension UIWindow {
    /// iOS's undo gesture. The app's undo history is the core's, so the
    /// shake shows the app's own Undo/Redo alert (`ShakeUndo`).
    open override func motionEnded(_ motion: UIEvent.EventSubtype, with event: UIEvent?) {
        if motion == .motionShake {
            NotificationCenter.default.post(name: .deviceDidShake, object: nil)
        }
        super.motionEnded(motion, with: event)
    }
}
#endif
