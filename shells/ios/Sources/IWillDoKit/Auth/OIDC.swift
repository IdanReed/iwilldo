import Foundation

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The parts of an OpenID Provider's discovery document the app uses.
public struct OIDCDiscovery: Decodable, Equatable {
    public var issuer: String
    public var authorizationEndpoint: String
    public var tokenEndpoint: String
    public var revocationEndpoint: String?

    enum CodingKeys: String, CodingKey {
        case issuer
        case authorizationEndpoint = "authorization_endpoint"
        case tokenEndpoint = "token_endpoint"
        case revocationEndpoint = "revocation_endpoint"
    }

    /// `<issuer>.well-known/openid-configuration` (Authentik's issuers end
    /// with a slash; one is added if missing).
    public static func url(issuer: String) -> URL? {
        URL(string: (issuer.hasSuffix("/") ? issuer : issuer + "/") + ".well-known/openid-configuration")
    }
}

/// A token endpoint response (RFC 6749 §5.1) or error (§5.2).
public struct OIDCTokenResponse: Decodable, Equatable {
    public var accessToken: String?
    public var refreshToken: String?
    public var expiresIn: Int64?
    public var idToken: String?
    public var error: String?
    public var errorDescription: String?

    enum CodingKeys: String, CodingKey {
        case accessToken = "access_token"
        case refreshToken = "refresh_token"
        case expiresIn = "expires_in"
        case idToken = "id_token"
        case error
        case errorDescription = "error_description"
    }
}

/// The ID token claims the app reads. The token comes straight from the
/// token endpoint over the transport the issuer was discovered with, so its
/// signature isn't checked here (the server validates access tokens against
/// the JWKS); the nonce is.
public struct IDTokenClaims: Decodable, Equatable {
    public var sub: String?
    public var preferredUsername: String?
    public var email: String?
    public var nonce: String?

    enum CodingKeys: String, CodingKey {
        case sub
        case preferredUsername = "preferred_username"
        case email
        case nonce
    }

    public static func decode(jwt: String) -> IDTokenClaims? {
        let parts = jwt.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 3, let payload = Base64URL.decode(String(parts[1])) else { return nil }
        return try? JSONDecoder().decode(IDTokenClaims.self, from: Data(payload))
    }
}

/// One authorization request's secrets (RFC 7636 PKCE, plus state and nonce).
public struct PKCE: Equatable {
    public var verifier: String
    public var challenge: String
    public var state: String
    public var nonce: String

    /// `random(n)` returns n random bytes. The verifier is 32 bytes base64url
    /// encoded: 43 unreserved characters, the RFC's minimum length and entropy.
    public static func generate(random: (Int) -> [UInt8]) -> PKCE {
        let verifier = Base64URL.encode(random(32))
        return PKCE(
            verifier: verifier,
            challenge: challenge(for: verifier),
            state: Base64URL.encode(random(16)),
            nonce: Base64URL.encode(random(16)))
    }

    /// `BASE64URL(SHA256(ASCII(verifier)))` (S256).
    public static func challenge(for verifier: String) -> String {
        Base64URL.encode(SHA256.hash(Array(verifier.utf8)))
    }

    public static func systemRandom(_ count: Int) -> [UInt8] {
        var generator = SystemRandomNumberGenerator()
        return (0..<count).map { _ in UInt8.random(in: .min ... .max, using: &generator) }
    }
}

/// `application/x-www-form-urlencoded` and query strings, encoding all but
/// RFC 3986's unreserved characters (so `+` and `/` never reach a server raw).
public enum FormEncoding {
    private static let unreserved = CharacterSet(
        charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")

    public static func encode(_ pairs: [(String, String)]) -> String {
        pairs.map { "\(escape($0.0))=\(escape($0.1))" }.joined(separator: "&")
    }

    public static func escape(_ text: String) -> String {
        text.addingPercentEncoding(withAllowedCharacters: unreserved) ?? text
    }

    /// `base` with `pairs` appended to its query.
    public static func url(_ base: String, adding pairs: [(String, String)]) -> URL? {
        let separator = base.contains("?") ? "&" : "?"
        return URL(string: base + separator + encode(pairs))
    }

    /// The query parameters of a redirect URL (first value wins).
    public static func query(of url: URL) -> [String: String] {
        guard let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems else { return [:] }
        var result: [String: String] = [:]
        for item in items where result[item.name] == nil {
            result[item.name] = item.value ?? ""
        }
        return result
    }
}
