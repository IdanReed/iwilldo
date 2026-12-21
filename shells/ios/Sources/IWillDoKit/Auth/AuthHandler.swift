import Foundation

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Secret storage for one blob: the Keychain in the app
/// (`IWillDoApp/Platform.swift`), memory in tests.
public protocol SecureStore: AnyObject {
    func read() throws -> Data?
    func write(_ data: Data) throws
    func delete() throws
}

public final class InMemorySecureStore: SecureStore {
    private let lock = NSLock()
    private var data: Data?
    /// Every write, in order (tests check what was persisted when).
    public private(set) var writes: [Data] = []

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
        writes.append(data)
    }

    public func delete() throws {
        lock.lock()
        defer { lock.unlock() }
        data = nil
    }
}

public enum WebAuthenticationError: Error, Equatable {
    case cancelled
    case failed(String)
}

/// The browser leg of the sign-in: open `url`, return the redirect to
/// `callbackScheme`. `ASWebAuthenticationSession` in the app; tests answer it
/// themselves (or run the authorize request against dev-oidc).
public protocol WebAuthenticator {
    func authenticate(
        url: URL, callbackScheme: String, ephemeral: Bool,
        completion: @escaping (Result<URL, WebAuthenticationError>) -> Void)
}

/// A browser that can't sign in (tests that never reach it, and previews).
public struct NoBrowser: WebAuthenticator {
    public init() {}

    public func authenticate(
        url: URL, callbackScheme: String, ephemeral: Bool,
        completion: @escaping (Result<URL, WebAuthenticationError>) -> Void
    ) {
        completion(.failure(.failed("No browser")))
    }
}

/// How the handler signs in. The issuer and client id are the core's (a
/// debug build's Settings can point them at dev-oidc).
public struct AuthConfig {
    /// Accept an `http://` issuer (dev-oidc). Debug builds only.
    public var allowInsecureIssuer: Bool
    /// Sent as `login_hint` (dev-oidc picks that user without a page).
    public var loginHint: String?
    /// `prefersEphemeralWebBrowserSession`.
    public var ephemeralBrowserSession: Bool

    public init(allowInsecureIssuer: Bool = false, loginHint: String? = nil, ephemeralBrowserSession: Bool = false) {
        self.allowInsecureIssuer = allowInsecureIssuer
        self.loginHint = loginHint
        self.ephemeralBrowserSession = ephemeralBrowserSession
    }
}

/// `Auth` (docs/core.md, Auth; Idid's handler): the browser sign-in with
/// Authorization Code + PKCE, and the session in secure storage.
///
/// - `Load` reads the stored session (bincode of `AuthSession`; an
///   unreadable one counts as none).
/// - `SignIn` discovers the issuer, runs the browser leg
///   (`ASWebAuthenticationSession`, redirect
///   `com.idanreed.iwilldo:/oauth2redirect`), exchanges the code, checks
///   the state and the ID token's nonce, **stores the session, then**
///   answers. One sign-in runs at a time: a second `SignIn` while one is in
///   flight gets the same answer instead of a second browser session.
/// - `Store` is the core's token refresh, written synchronously before the
///   answer, so a crash after a rotation can't lose the new refresh token.
/// - `SignOut` forgets the session, then revokes its refresh token at the
///   issuer, best effort.
public final class AuthHandler {
    public let store: SecureStore
    private let browser: WebAuthenticator
    private let transport: HttpTransport?
    private let clock: Clock
    private let config: AuthConfig
    private let random: (Int) -> [UInt8]

    private let lock = NSLock()
    private var signInWaiters: [(AuthResult) -> Void]?

    public init(
        store: SecureStore, browser: WebAuthenticator = NoBrowser(), transport: HttpTransport? = nil,
        clock: Clock = SystemClock(), config: AuthConfig = AuthConfig(),
        random: @escaping (Int) -> [UInt8] = PKCE.systemRandom
    ) {
        self.store = store
        self.browser = browser
        self.transport = transport
        self.clock = clock
        self.config = config
        self.random = random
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
            completion(persist(session))
        case .signOut:
            completion(signOut())
        case .signIn(let issuer, let clientId, let redirectUri, let scopes):
            signIn(issuer: issuer, clientId: clientId, redirectUri: redirectUri, scopes: scopes, completion: completion)
        }
    }

    // MARK: storage

    private func persist(_ session: AuthSession) -> AuthResult {
        do {
            try store.write(Data(session.bincode()))
            return .done
        } catch {
            return .error(message: "Couldn't keep the session: \(error)")
        }
    }

    private func signOut() -> AuthResult {
        let previous = load()
        try? store.delete()
        if let previous, !previous.refreshToken.isEmpty, let transport,
            let discoveryURL = OIDCDiscovery.url(issuer: previous.issuer), allowed(discoveryURL)
        {
            getJSON(OIDCDiscovery.self, URLRequest(url: discoveryURL), transport: transport) { [self] result in
                guard case .success(let discovery) = result, let endpoint = discovery.revocationEndpoint,
                    let url = URL(string: endpoint), allowed(url)
                else { return }
                let pairs = [
                    ("token", previous.refreshToken), ("token_type_hint", "refresh_token"),
                    ("client_id", previous.clientId),
                ]
                transport.send(formRequest(url, pairs)) { _ in }
            }
        }
        return .done
    }

    // MARK: sign-in

    private func signIn(
        issuer: String, clientId: String, redirectUri: String, scopes: [String],
        completion: @escaping (AuthResult) -> Void
    ) {
        lock.lock()
        if signInWaiters != nil {
            signInWaiters!.append(completion)
            lock.unlock()
            return
        }
        signInWaiters = [completion]
        lock.unlock()

        let finish: (AuthResult) -> Void = { [weak self] result in
            guard let self else { return }
            self.lock.lock()
            let waiters = self.signInWaiters ?? []
            self.signInWaiters = nil
            self.lock.unlock()
            waiters.forEach { $0(result) }
        }

        guard let transport else { return finish(.error(message: "This build can't sign in")) }
        guard let discoveryURL = OIDCDiscovery.url(issuer: issuer), allowed(discoveryURL) else {
            return finish(.error(message: "The sign-in server must use https: \(issuer)"))
        }
        getJSON(OIDCDiscovery.self, URLRequest(url: discoveryURL), transport: transport) { [self] discovery in
            switch discovery {
            case .failure(let error):
                finish(.error(message: "Sign-in server unreachable: \(error)"))
            case .success(let discovery):
                authorize(
                    discovery, issuer: issuer, clientId: clientId, redirectUri: redirectUri, scopes: scopes,
                    transport: transport, finish: finish)
            }
        }
    }

    private func authorize(
        _ discovery: OIDCDiscovery, issuer: String, clientId: String, redirectUri: String, scopes: [String],
        transport: HttpTransport, finish: @escaping (AuthResult) -> Void
    ) {
        let pkce = PKCE.generate(random: random)
        var pairs = [
            ("response_type", "code"),
            ("client_id", clientId),
            ("redirect_uri", redirectUri),
            ("scope", scopes.joined(separator: " ")),
            ("state", pkce.state),
            ("nonce", pkce.nonce),
            ("code_challenge", pkce.challenge),
            ("code_challenge_method", "S256"),
        ]
        if let hint = config.loginHint { pairs.append(("login_hint", hint)) }
        guard let url = FormEncoding.url(discovery.authorizationEndpoint, adding: pairs), allowed(url),
            let tokenURL = URL(string: discovery.tokenEndpoint), allowed(tokenURL),
            let scheme = URL(string: redirectUri)?.scheme
        else {
            return finish(.error(message: "The sign-in server's endpoints are invalid or not https"))
        }
        browser.authenticate(url: url, callbackScheme: scheme, ephemeral: config.ephemeralBrowserSession) {
            [self] outcome in
            switch outcome {
            case .failure(.cancelled):
                finish(.cancelled)
            case .failure(.failed(let message)):
                finish(.error(message: message))
            case .success(let callback):
                let query = FormEncoding.query(of: callback)
                if let error = query["error"] {
                    // The user backed out on the issuer's page.
                    if error == "access_denied" { return finish(.cancelled) }
                    return finish(.error(message: query["error_description"] ?? error))
                }
                guard query["state"] == pkce.state, let code = query["code"] else {
                    return finish(.error(message: "The sign-in response didn't match the request"))
                }
                exchange(
                    code: code, pkce: pkce, tokenURL: tokenURL, discovery: discovery, issuer: issuer,
                    clientId: clientId, redirectUri: redirectUri, transport: transport, finish: finish)
            }
        }
    }

    private func exchange(
        code: String, pkce: PKCE, tokenURL: URL, discovery: OIDCDiscovery, issuer: String, clientId: String,
        redirectUri: String, transport: HttpTransport, finish: @escaping (AuthResult) -> Void
    ) {
        let request = formRequest(
            tokenURL,
            [
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", redirectUri),
                ("code_verifier", pkce.verifier),
                ("client_id", clientId),
            ])
        getJSON(OIDCTokenResponse.self, request, transport: transport, acceptErrors: true) { [self] response in
            switch response {
            case .failure(let error):
                return finish(.error(message: "Token request failed: \(error)"))
            case .success(let token):
                guard let accessToken = token.accessToken else {
                    return finish(.error(message: token.errorDescription ?? token.error ?? "No access token"))
                }
                var claims = IDTokenClaims()
                if let idToken = token.idToken {
                    guard let decoded = IDTokenClaims.decode(jwt: idToken) else {
                        return finish(.error(message: "Unreadable ID token"))
                    }
                    guard decoded.nonce == pkce.nonce else {
                        return finish(.error(message: "The ID token's nonce doesn't match"))
                    }
                    claims = decoded
                }
                let nowMs = Int64((clock.now().timeIntervalSince1970 * 1000).rounded(.down))
                let session = AuthSession(
                    issuer: issuer,
                    clientId: clientId,
                    tokenEndpoint: discovery.tokenEndpoint,
                    accessToken: accessToken,
                    refreshToken: token.refreshToken ?? "",
                    expiresAt: nowMs + (token.expiresIn ?? 300) * 1000,
                    subject: claims.sub ?? "",
                    username: claims.preferredUsername ?? claims.sub ?? "",
                    email: claims.email ?? "")
                if case .error(let message) = persist(session) {
                    return finish(.error(message: message))
                }
                finish(.session(session: session))
            }
        }
    }

    // MARK: HTTP

    private func allowed(_ url: URL) -> Bool {
        PlainHTTP.allows(url, debugBuild: config.allowInsecureIssuer)
    }

    private func formRequest(_ url: URL, _ pairs: [(String, String)]) -> URLRequest {
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 30)
        request.httpMethod = "POST"
        request.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.httpBody = Data(FormEncoding.encode(pairs).utf8)
        return request
    }

    /// Decodes a JSON body. Non-2xx statuses fail, unless `acceptErrors`
    /// (token errors are JSON bodies with 400).
    private func getJSON<T: Decodable>(
        _ type: T.Type, _ request: URLRequest, transport: HttpTransport, acceptErrors: Bool = false,
        completion: @escaping (Result<T, AuthFlowError>) -> Void
    ) {
        transport.send(request) { outcome in
            switch outcome {
            case .failure(let error):
                completion(.failure(AuthFlowError(String(describing: error))))
            case .success(let (response, body)):
                guard (200..<300).contains(response.statusCode) || acceptErrors else {
                    return completion(.failure(AuthFlowError("HTTP \(response.statusCode)")))
                }
                do {
                    completion(.success(try JSONDecoder().decode(T.self, from: body)))
                } catch {
                    completion(.failure(AuthFlowError("HTTP \(response.statusCode), unreadable body")))
                }
            }
        }
    }
}

struct AuthFlowError: Error, CustomStringConvertible {
    let description: String

    init(_ description: String) {
        self.description = description
    }
}
