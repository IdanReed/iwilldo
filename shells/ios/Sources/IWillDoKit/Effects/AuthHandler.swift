import Foundation

/// Secret storage for one blob: the Keychain in the app
/// (`IWillDoApp/Platform.swift`), memory in tests (Idid's).
public protocol SecureStore: AnyObject {
    func read() throws -> Data?
    func write(_ data: Data) throws
    func delete() throws
}

public final class InMemorySecureStore: SecureStore {
    private let lock = NSLock()
    private var data: Data?

    public init(_ data: Data? = nil) {
        self.data = data
    }

    public func read() throws -> Data? {
        lock.lock()
        defer { lock.unlock() }
        return data
    }

    public func write(_ data: Data) throws {
        lock.lock()
        defer { lock.unlock() }
        self.data = data
    }

    public func delete() throws {
        lock.lock()
        defer { lock.unlock() }
        data = nil
    }
}

/// `Auth` (docs/core.md, Auth): the session, as bincode, in secure storage.
/// Token refresh is the core's (it POSTs to the token endpoint itself and
/// sends `Store`). The browser sign-in (`ASWebAuthenticationSession`,
/// Authorization Code + PKCE with the `com.idanreed.iwilldo:/oauth2redirect`
/// redirect) arrives with the full iOS shell (M3 C4); until then `SignIn`
/// answers an error the core shows.
public struct AuthHandler {
    public static let signInNotYet = "this build can't sign in yet (the browser sign-in comes with M3)"

    public let store: SecureStore

    public init(store: SecureStore) {
        self.store = store
    }

    /// The stored session; an unreadable one counts as none (signed out).
    public func load() -> AuthSession? {
        guard let data = try? store.read() else { return nil }
        return try? AuthSession.fromBincode([UInt8](data))
    }

    public func handle(_ operation: AuthOperation, completion: @escaping (AuthResult) -> Void) {
        switch operation {
        case .load:
            completion(load().map { .session(session: $0) } ?? AuthResult.none)
        case .store(let session):
            do {
                try store.write(Data(session.bincode()))
                completion(.done)
            } catch {
                completion(.error(message: "couldn't keep the session: \(error)"))
            }
        case .signOut:
            try? store.delete()
            completion(.done)
        case .signIn:
            completion(.error(message: Self.signInNotYet))
        }
    }
}
