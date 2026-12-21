// iOS implementations of IWillDoKit's handler protocols (Idid's, trimmed).
// Each is a thin adapter: the decisions are made in the core or in
// Linux-tested IWillDoKit code.
#if os(iOS)
import Foundation
import IWillDoCore
import Security
import UIKit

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

    /// The app has no capture-only window yet (the share extension is M3's).
    func closeWindow() {}
}
#endif
