import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// A browser that records the authorize URL and answers with a scripted
/// redirect (what `ASWebAuthenticationSession` returns).
private final class ScriptedBrowser: WebAuthenticator {
    var urls: [URL] = []
    var schemes: [String] = []
    var answer: (URL) -> Result<URL, WebAuthenticationError>
    /// Holds completions until `release()` (to overlap two sign-ins).
    var hold = false
    private var held: [() -> Void] = []

    init(answer: @escaping (URL) -> Result<URL, WebAuthenticationError>) {
        self.answer = answer
    }

    func authenticate(
        url: URL, callbackScheme: String, ephemeral: Bool,
        completion: @escaping (Result<URL, WebAuthenticationError>) -> Void
    ) {
        urls.append(url)
        schemes.append(callbackScheme)
        let result = answer(url)
        if hold { held.append { completion(result) } } else { completion(result) }
    }

    func release() {
        held.forEach { $0() }
        held = []
    }

    /// The issuer's redirect for a signed-in user: the code and the request's state.
    static func redirect(code: String = "the-code", state: @escaping (String?) -> String? = { $0 })
        -> (URL) -> Result<URL, WebAuthenticationError>
    {
        { url in
            let query = FormEncoding.query(of: url)
            var pairs = [("code", code)]
            if let s = state(query["state"]) { pairs.append(("state", s)) }
            return .success(FormEncoding.url("com.idanreed.iwilldo:/oauth2redirect", adding: pairs)!)
        }
    }
}

/// `Auth` (docs/core.md): Authorization Code + PKCE through the browser, the
/// session in secure storage, refreshes stored synchronously, sign-out
/// revoking the refresh token.
final class AuthHandlerTests: XCTestCase {
    private let issuer = "https://auth.example/application/o/iwilldo/"
    private let redirect = "com.idanreed.iwilldo:/oauth2redirect"
    private var signIn: AuthOperation {
        .signIn(issuer: issuer, clientId: "iwilldo", redirectUri: redirect, scopes: ["openid", "profile", "email", "offline_access"])
    }
    private let clock = FixedClock(date: Date(timeIntervalSince1970: 1_700_000_000))

    private func idToken(_ claims: [String: String]) -> String {
        let header = Base64URL.encode(Array(#"{"alg":"RS256","typ":"JWT"}"#.utf8))
        let payload = Base64URL.encode(Array(try! JSONSerialization.data(withJSONObject: claims)))
        return "\(header).\(payload).c2ln"
    }

    /// An issuer answering discovery and the code exchange. The ID token
    /// echoes the nonce of the last authorize URL unless `nonce` says otherwise.
    private func issuerTransport(browser: ScriptedBrowser, nonce: String? = nil, tokenStatus: Int = 200) -> FakeTransport {
        FakeTransport { [issuer] request in
            let url = request.url!
            if url.absoluteString == issuer + ".well-known/openid-configuration" {
                return FakeTransport.response(url, status: 200, json: """
                    {"issuer": "\(issuer)",
                     "authorization_endpoint": "https://auth.example/application/o/authorize/",
                     "token_endpoint": "https://auth.example/application/o/token/",
                     "revocation_endpoint": "https://auth.example/application/o/revoke/"}
                    """)
            }
            if url.absoluteString == "https://auth.example/application/o/token/" {
                if tokenStatus != 200 {
                    return FakeTransport.response(
                        url, status: tokenStatus, json: #"{"error":"invalid_grant","error_description":"Code expired"}"#)
                }
                let sent = browser.urls.last.map { FormEncoding.query(of: $0)["nonce"] ?? "" } ?? ""
                let token = self.idToken([
                    "sub": "u-1", "preferred_username": "noa", "email": "noa@example.com", "nonce": nonce ?? sent,
                ])
                return FakeTransport.response(url, status: 200, json: """
                    {"access_token": "access-1", "token_type": "Bearer", "expires_in": 300,
                     "refresh_token": "refresh-1", "id_token": "\(token)", "scope": "openid email profile offline_access"}
                    """)
            }
            return FakeTransport.response(url, status: 200, json: "{}")
        }
    }

    private func run(_ handler: AuthHandler, _ operation: AuthOperation) -> AuthResult {
        var result: AuthResult?
        handler.handle(operation) { result = $0 }
        return result!
    }

    private var expected: AuthSession {
        AuthSession(
            issuer: issuer, clientId: "iwilldo", tokenEndpoint: "https://auth.example/application/o/token/",
            accessToken: "access-1", refreshToken: "refresh-1", expiresAt: 1_700_000_300_000, subject: "u-1",
            username: "noa", email: "noa@example.com")
    }

    func testSignInRunsAuthorizationCodeWithPKCEAndStoresTheSession() throws {
        let browser = ScriptedBrowser(answer: ScriptedBrowser.redirect())
        let transport = issuerTransport(browser: browser)
        let handler = AuthHandler(store: InMemorySecureStore(), browser: browser, transport: transport, clock: clock)

        XCTAssertEqual(run(handler, signIn), .session(session: expected))
        XCTAssertEqual(handler.load(), expected, "stored before answering")
        XCTAssertEqual(run(handler, .load), .session(session: expected))

        XCTAssertEqual(browser.schemes, ["com.idanreed.iwilldo"], "ASWebAuthenticationSession's callback scheme")
        let authorize = FormEncoding.query(of: browser.urls[0])
        XCTAssertTrue(browser.urls[0].absoluteString.hasPrefix("https://auth.example/application/o/authorize/?"))
        XCTAssertEqual(authorize["response_type"], "code")
        XCTAssertEqual(authorize["client_id"], "iwilldo")
        XCTAssertEqual(authorize["redirect_uri"], redirect)
        XCTAssertEqual(authorize["scope"], "openid profile email offline_access")
        XCTAssertEqual(authorize["code_challenge_method"], "S256")
        XCTAssertNotNil(authorize["state"])
        XCTAssertNotNil(authorize["nonce"])

        let exchange = transport.requests[1]
        XCTAssertEqual(exchange.httpMethod, "POST")
        XCTAssertEqual(exchange.value(forHTTPHeaderField: "Content-Type"), "application/x-www-form-urlencoded")
        let form = FormEncoding.query(of: URL(string: "x:?" + String(decoding: exchange.httpBody!, as: UTF8.self))!)
        XCTAssertEqual(form["grant_type"], "authorization_code")
        XCTAssertEqual(form["code"], "the-code")
        XCTAssertEqual(form["redirect_uri"], redirect)
        XCTAssertEqual(form["client_id"], "iwilldo")
        // The verifier sent at the exchange hashes to the challenge sent at authorize.
        XCTAssertEqual(PKCE.challenge(for: form["code_verifier"]!), authorize["code_challenge"])
        XCTAssertEqual(form["code_verifier"]?.count, 43)
    }

    func testOneBrowserSessionAtATime() {
        let browser = ScriptedBrowser(answer: ScriptedBrowser.redirect())
        browser.hold = true
        let handler = AuthHandler(
            store: InMemorySecureStore(), browser: browser, transport: issuerTransport(browser: browser), clock: clock)
        var results: [AuthResult] = []
        handler.handle(signIn) { results.append($0) }
        handler.handle(signIn) { results.append($0) }
        XCTAssertEqual(browser.urls.count, 1, "the second sign-in joins the first")
        browser.release()
        XCTAssertEqual(results, [.session(session: expected), .session(session: expected)])
        // Once finished, a new sign-in starts a new browser session.
        browser.hold = false
        _ = run(handler, signIn)
        XCTAssertEqual(browser.urls.count, 2)
    }

    func testRejectedResponses() {
        func outcome(_ browser: ScriptedBrowser, nonce: String? = nil, tokenStatus: Int = 200) -> AuthResult {
            let handler = AuthHandler(
                store: InMemorySecureStore(), browser: browser,
                transport: issuerTransport(browser: browser, nonce: nonce, tokenStatus: tokenStatus), clock: clock)
            let result = run(handler, signIn)
            XCTAssertNil(handler.load(), "nothing stored for \(result)")
            return result
        }
        guard case .error = outcome(ScriptedBrowser(answer: ScriptedBrowser.redirect(state: { _ in "forged" }))) else {
            return XCTFail("a state mismatch fails")
        }
        guard case .error = outcome(ScriptedBrowser(answer: ScriptedBrowser.redirect()), nonce: "other") else {
            return XCTFail("a nonce mismatch fails")
        }
        XCTAssertEqual(
            outcome(ScriptedBrowser(answer: ScriptedBrowser.redirect()), tokenStatus: 400), .error(message: "Code expired"))
        // The user closing the browser, or denying on the issuer's page.
        XCTAssertEqual(outcome(ScriptedBrowser { _ in .failure(.cancelled) }), .cancelled)
        XCTAssertEqual(
            outcome(ScriptedBrowser { _ in .success(URL(string: "com.idanreed.iwilldo:/oauth2redirect?error=access_denied")!) }),
            .cancelled)
        XCTAssertEqual(
            outcome(ScriptedBrowser { _ in .failure(.failed("Couldn't open the sign-in page")) }),
            .error(message: "Couldn't open the sign-in page"))
    }

    func testPlainHTTPIssuerOnlyInDebugBuilds() {
        let browser = ScriptedBrowser(answer: ScriptedBrowser.redirect())
        let devIssuer = "http://127.0.0.1:18612/application/o/iwilldo/"
        let devSignIn = AuthOperation.signIn(
            issuer: devIssuer, clientId: "iwilldo", redirectUri: redirect, scopes: ["openid"])
        let transport = FakeTransport { _ in .failure(URLError(.cannotConnectToHost)) }
        let strict = AuthHandler(store: InMemorySecureStore(), browser: browser, transport: transport, clock: clock)
        guard case .error(let message) = run(strict, devSignIn) else { return XCTFail("http refused") }
        XCTAssertTrue(message.contains("https"), message)
        XCTAssertTrue(transport.requests.isEmpty, "nothing sent to an http issuer")

        let debug = AuthHandler(
            store: InMemorySecureStore(), browser: browser, transport: transport, clock: clock,
            config: AuthConfig(allowInsecureIssuer: true, loginHint: "noa"))
        guard case .error(let unreachable) = run(debug, devSignIn) else { return XCTFail("unreachable") }
        XCTAssertTrue(unreachable.hasPrefix("Sign-in server unreachable"), unreachable)
        XCTAssertEqual(transport.requests.first?.url?.absoluteString, devIssuer + ".well-known/openid-configuration")
    }

    func testStoreIsSynchronousAndSignOutRevokes() throws {
        let browser = ScriptedBrowser(answer: ScriptedBrowser.redirect())
        let transport = issuerTransport(browser: browser)
        let store = InMemorySecureStore()
        let handler = AuthHandler(store: store, browser: browser, transport: transport, clock: clock)
        _ = run(handler, signIn)

        // The core's refresh: rotated tokens.
        var rotated = try XCTUnwrap(handler.load())
        rotated.accessToken = "access-2"
        rotated.refreshToken = "refresh-2"
        var answered: AuthResult?
        handler.handle(.store(session: rotated)) { answered = $0 }
        XCTAssertEqual(answered, .done, "answered synchronously")
        XCTAssertEqual(handler.load(), rotated)
        XCTAssertEqual(store.writes.count, 2)

        XCTAssertEqual(run(handler, .signOut), .done)
        XCTAssertNil(handler.load())
        let revoke = transport.requests.last!
        XCTAssertEqual(revoke.url?.absoluteString, "https://auth.example/application/o/revoke/")
        let form = FormEncoding.query(of: URL(string: "x:?" + String(decoding: revoke.httpBody!, as: UTF8.self))!)
        XCTAssertEqual(form["token"], "refresh-2", "the rotated token is the one revoked")
        XCTAssertEqual(form["client_id"], "iwilldo")
    }

    func testSHA256Vectors() {
        func hex(_ s: String) -> String { SHA256.hash(Array(s.utf8)).map { String(format: "%02x", $0) }.joined() }
        XCTAssertEqual(hex(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        XCTAssertEqual(hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        XCTAssertEqual(
            hex("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
        XCTAssertEqual(
            hex(String(repeating: "a", count: 1000)),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3")
    }

    func testPKCEMatchesRFC7636AppendixB() {
        XCTAssertEqual(
            PKCE.challenge(for: "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM")
        let pkce = PKCE.generate { Array(repeating: 7, count: $0) }
        XCTAssertEqual(pkce.verifier.count, 43)
        XCTAssertEqual(pkce.challenge, PKCE.challenge(for: pkce.verifier))
        XCTAssertNotEqual(PKCE.generate(random: PKCE.systemRandom), PKCE.generate(random: PKCE.systemRandom))
    }

    func testFormEncodingEscapesEverythingButUnreserved() {
        XCTAssertEqual(FormEncoding.escape("a b+c/d=e&f~g.h-i_j"), "a%20b%2Bc%2Fd%3De%26f~g.h-i_j")
        XCTAssertEqual(IDTokenClaims.decode(jwt: idToken(["sub": "s", "nonce": "n"]))?.nonce, "n")
        XCTAssertNil(IDTokenClaims.decode(jwt: "not-a-jwt"))
    }
}
