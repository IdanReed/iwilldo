import Foundation

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Sends one request. `URLSessionTransport` in the app; fakes in tests.
public protocol HttpTransport {
    func send(
        _ request: URLRequest, completion: @escaping (Result<(HTTPURLResponse, Data), Error>) -> Void)
}

public final class URLSessionTransport: HttpTransport {
    private let session: URLSession

    public init(session: URLSession? = nil) {
        if let session {
            self.session = session
        } else {
            let configuration = URLSessionConfiguration.ephemeral
            configuration.httpCookieStorage = nil
            configuration.urlCache = nil
            configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
            self.session = URLSession(configuration: configuration)
        }
    }

    public func send(
        _ request: URLRequest, completion: @escaping (Result<(HTTPURLResponse, Data), Error>) -> Void
    ) {
        session.dataTask(with: request) { data, response, error in
            if let error {
                completion(.failure(error))
            } else if let response = response as? HTTPURLResponse {
                completion(.success((response, data ?? Data())))
            } else {
                completion(.failure(URLError(.badServerResponse)))
            }
        }.resume()
    }
}

/// The shell's one rule for plain HTTP (Idid's): https always, http only in a
/// debug build (local test and dev servers). The release app also carries no
/// App Transport Security exception.
public enum PlainHTTP {
    public static func allows(_ url: URL, debugBuild: Bool) -> Bool {
        switch url.scheme?.lowercased() {
        case "https": return true
        case "http": return debugBuild
        default: return false
        }
    }
}

/// `Http`: crux_http's request, performed with the transport (Idid's
/// handler). Every completed exchange is `Ok`, whatever its status (crux_http
/// turns 4xx/5xx into errors itself); only transport failures are `Err`. A
/// plain-HTTP request outside a debug build is a URL error, and never reaches
/// the transport.
public struct HttpHandler {
    public let transport: HttpTransport
    public let timeout: TimeInterval
    /// Send `http://` requests (`PlainHTTP`). Debug builds only.
    public let allowInsecure: Bool

    public init(transport: HttpTransport, timeout: TimeInterval = 30, allowInsecure: Bool = false) {
        self.transport = transport
        self.timeout = timeout
        self.allowInsecure = allowInsecure
    }

    public func perform(_ request: HttpRequest, completion: @escaping (HttpResult) -> Void) {
        guard let urlRequest = Self.urlRequest(request, timeout: timeout), let url = urlRequest.url else {
            return completion(.err(.url("invalid URL: \(request.url)")))
        }
        guard PlainHTTP.allows(url, debugBuild: allowInsecure) else {
            return completion(.err(.url("plain HTTP is allowed in debug builds only: \(request.url)")))
        }
        transport.send(urlRequest) { completion(Self.result($0)) }
    }

    /// nil for anything but an absolute http(s) URL.
    public static func urlRequest(_ request: HttpRequest, timeout: TimeInterval) -> URLRequest? {
        guard let url = URL(string: request.url), let scheme = url.scheme?.lowercased(),
            scheme == "http" || scheme == "https", url.host != nil
        else {
            return nil
        }
        var urlRequest = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: timeout)
        urlRequest.httpMethod = request.method
        // Headers as-is (crux_http doesn't validate them, and neither do we);
        // addValue keeps repeated names.
        for header in request.headers {
            urlRequest.addValue(header.value, forHTTPHeaderField: header.name)
        }
        if !request.body.isEmpty {
            urlRequest.httpBody = Data(request.body)
        }
        return urlRequest
    }

    public static func result(_ outcome: Result<(HTTPURLResponse, Data), Error>) -> HttpResult {
        switch outcome {
        case .success(let (response, body)):
            let headers = response.allHeaderFields
                .compactMap { key, value -> HttpHeader? in
                    guard let name = key as? String else { return nil }
                    return HttpHeader(name: name, value: "\(value)")
                }
                .sorted { $0.name.lowercased() < $1.name.lowercased() }
            return .ok(
                HttpResponse(status: UInt16(clamping: response.statusCode), headers: headers, body: [UInt8](body)))
        case .failure(let error):
            if let urlError = error as? URLError {
                switch urlError.code {
                case .timedOut:
                    return .err(.timeout)
                case .badURL, .unsupportedURL:
                    return .err(.url(urlError.localizedDescription))
                default:
                    return .err(.io(urlError.localizedDescription))
                }
            }
            return .err(.io(String(describing: error)))
        }
    }
}
