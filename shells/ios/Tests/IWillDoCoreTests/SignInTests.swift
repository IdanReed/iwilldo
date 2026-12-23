import Foundation
import IWillDoCore
import IWillDoTestSupport
import XCTest

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// `ASWebAuthenticationSession`'s part, played by the test: it answers the
/// authorize URL with the issuer's redirect (the code and the state).
private final class RedirectingBrowser: WebAuthenticator {
    private let lock = NSLock()
    private var _urls: [URL] = []

    var urls: [URL] {
        lock.lock()
        defer { lock.unlock() }
        return _urls
    }

    func authenticate(
        url: URL, callbackScheme: String, ephemeral: Bool,
        completion: @escaping (Result<URL, WebAuthenticationError>) -> Void
    ) {
        lock.lock()
        _urls.append(url)
        lock.unlock()
        let state = FormEncoding.query(of: url)["state"] ?? ""
        completion(.success(URL(string: "\(callbackScheme):/oauth2redirect?code=the-code&state=\(state)")!))
    }
}

/// Signing in from the welcome screen, with the real core: the core asks
/// `Auth::SignIn`, the handler runs discovery, the browser leg and the code
/// exchange (answered by the test), stores the session, and the core syncs
/// with it.
final class SignInTests: XCTestCase {
    private var dir: TempDir!

    override func setUp() { dir = TempDir() }
    override func tearDown() { dir.remove() }

    private let space = "01900000-0000-7000-8000-0000000d0001"
    private let me = "01900000-0000-7000-8000-0000000d0002"
    private let issuer = "https://auth.idanreed.com/application/o/iwilldo/"

    private func idToken(nonce: String) -> String {
        let claims = #"{"sub":"sub-noa","preferred_username":"noa","email":"noa@example.com","nonce":"\#(nonce)"}"#
        return Base64URL.encode(Array(#"{"alg":"RS256"}"#.utf8)) + "." + Base64URL.encode(Array(claims.utf8)) + ".c2ln"
    }

    private func waiting(_ shell: TestShell, _ path: String) -> Bool {
        shell.executor.wait { shell.transport.waiting.contains { $0.url?.path == path } }
    }

    func testSigningInFromTheWelcomeScreenStoresTheSessionAndSyncs() throws {
        let browser = RedirectingBrowser()
        let path = dir.path + "/iwilldo.db"
        let files = dir.path + "/files"
        let shell = TestShell(browser: browser) { processEffects in
            FfiBridge(databasePath: path, filesDir: files, processEffects: processEffects)
        }
        defer { shell.close() }
        shell.executor.sync { shell.core.start(filesDir: files, debug: true) }
        XCTAssertTrue(shell.wait { $0.phase == .welcome })
        guard case .welcome(let welcome) = shell.screen.root else { return XCTFail("welcome") }

        shell.send(welcome.signIn)
        XCTAssertTrue(waiting(shell, "/application/o/iwilldo/.well-known/openid-configuration"))
        XCTAssertTrue(
            shell.transport.respond(
                path: "/application/o/iwilldo/.well-known/openid-configuration", status: 200,
                body: """
                    {"issuer": "\(issuer)",
                     "authorization_endpoint": "https://auth.idanreed.com/application/o/authorize/",
                     "token_endpoint": "https://auth.idanreed.com/application/o/token/"}
                    """))

        // The browser leg ran with PKCE; the code goes to the token endpoint.
        // (`URL.path` drops the trailing slash.)
        XCTAssertTrue(waiting(shell, "/application/o/token"))
        let authorize = FormEncoding.query(of: try XCTUnwrap(browser.urls.first))
        XCTAssertEqual(authorize["client_id"], "iwilldo")
        XCTAssertEqual(authorize["redirect_uri"], "com.idanreed.iwilldo:/oauth2redirect")
        XCTAssertEqual(authorize["scope"], "openid profile email offline_access")
        let token = """
            {"access_token": "device-token", "refresh_token": "refresh", "expires_in": 300,
             "id_token": "\(idToken(nonce: authorize["nonce"] ?? ""))"}
            """
        XCTAssertTrue(shell.transport.respond(path: "/application/o/token", status: 200, body: token))

        // Signed in: the session is in secure storage, and the core syncs with it.
        XCTAssertTrue(shell.executor.wait { (try? shell.secure.read()) != nil })
        let stored = try AuthSession.fromBincode([UInt8](XCTUnwrap(shell.secure.read())))
        XCTAssertEqual(stored.username, "noa")
        XCTAssertEqual(stored.subject, "sub-noa")
        XCTAssertEqual(stored.issuer, issuer)
        XCTAssertEqual(stored.tokenEndpoint, "https://auth.idanreed.com/application/o/token/")

        XCTAssertTrue(waiting(shell, "/api/v1/me"))
        let meBody = #"{"profile":{"user":"\#(me)","name":"Noa","email":"noa@example.com","color":"pink"},"username":"noa"}"#
        XCTAssertTrue(shell.transport.respond(path: "/api/v1/me", status: 200, body: meBody))
        XCTAssertTrue(waiting(shell, "/api/v1/sync"))
        let sync = try XCTUnwrap(shell.transport.waiting.first { $0.url?.path == "/api/v1/sync" })
        XCTAssertEqual(sync.value(forHTTPHeaderField: "Authorization"), "Bearer device-token")
        let body = #"{"server_id":"server-d","dataset_id":"dataset-d","spaces":[{"space":"\#(space)","cursor":1,"changes":[]}],"#
            + #""memberships":[{"id":"\#(space)","name":"Shared","members":[{"user":"\#(me)","role":"owner"}]}],"#
            + #""profiles":[{"user":"\#(me)","name":"Noa","email":"noa@example.com","color":"pink"}],"agents":[]}"#
        XCTAssertTrue(shell.transport.respond(path: "/api/v1/sync", status: 200, body: body))
        XCTAssertTrue(shell.wait { $0.phase == .ready && $0.space?.name == "Shared" })
        // The Inbox the device made; this server never takes it.
        XCTAssertTrue(shell.wait { $0.sync.label == "2 changes waiting · last synced just now" }, shell.screen.chrome.syncLabel)

        shell.send(Chrome.settings)
        XCTAssertTrue(shell.wait { if case .settings? = $0.overlay { return true } else { return false } })
        guard case .settings(let settings)? = shell.screen.overlay else { return XCTFail("settings") }
        XCTAssertEqual(settings.account, .signedIn(name: "Noa", email: "noa@example.com"))
        XCTAssertEqual(settings.accountColor, Palette.color("pink", dark: false))
    }

    func testCancellingTheBrowserLeavesTheWelcomeScreen() throws {
        final class Cancelling: WebAuthenticator {
            func authenticate(
                url: URL, callbackScheme: String, ephemeral: Bool,
                completion: @escaping (Result<URL, WebAuthenticationError>) -> Void
            ) { completion(.failure(.cancelled)) }
        }
        let path = dir.path + "/iwilldo.db"
        let files = dir.path + "/files"
        let shell = TestShell(browser: Cancelling()) { processEffects in
            FfiBridge(databasePath: path, filesDir: files, processEffects: processEffects)
        }
        defer { shell.close() }
        shell.executor.sync { shell.core.start(filesDir: files, debug: true) }
        XCTAssertTrue(shell.wait { $0.phase == .welcome })
        shell.send(Chrome.settings)
        shell.send(.settings(.signIn))
        XCTAssertTrue(waiting(shell, "/application/o/iwilldo/.well-known/openid-configuration"))
        shell.transport.respond(
            status: 200,
            body: #"{"issuer":"x","authorization_endpoint":"https://auth.idanreed.com/a/","token_endpoint":"https://auth.idanreed.com/t/"}"#)
        XCTAssertTrue(shell.wait { view in
            if case .settings(let s)? = view.overlay { return s.account == .signedOut }
            return false
        })
        XCTAssertNil(try shell.secure.read())
        XCTAssertEqual(shell.view.phase, .welcome)
    }
}
