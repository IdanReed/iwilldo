import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// How crux_http's request maps onto `URLRequest`, and the result back.
final class HttpHandlerTests: XCTestCase {
    private func perform(_ request: HttpRequest, allowInsecure: Bool, transport: FakeTransport) -> HttpResult? {
        var result: HttpResult?
        HttpHandler(transport: transport, allowInsecure: allowInsecure).perform(request) { result = $0 }
        return result
    }

    func testAGetIsSentWithItsHeadersAndTheResponseMapped() throws {
        let transport = FakeTransport()
        let request = HttpRequest(
            method: "GET", url: "https://example.com/api/health",
            headers: [HttpHeader(name: "Accept", value: "text/plain")], body: [])
        var result: HttpResult?
        HttpHandler(transport: transport).perform(request) { result = $0 }
        XCTAssertNil(result, "pending until the transport answers")
        let sent = try XCTUnwrap(transport.requests.first)
        XCTAssertEqual(sent.httpMethod, "GET")
        XCTAssertEqual(sent.url?.absoluteString, "https://example.com/api/health")
        XCTAssertEqual(sent.value(forHTTPHeaderField: "Accept"), "text/plain")
        XCTAssertNil(sent.httpBody)

        transport.respond(status: 503, body: "down", headers: ["Content-Type": "text/plain"])
        guard case .ok(let response)? = result else { return XCTFail("\(String(describing: result))") }
        XCTAssertEqual(response.status, 503, "any status is Ok; the core reads it")
        XCTAssertEqual(response.body, Array("down".utf8))
        XCTAssertEqual(response.headers, [HttpHeader(name: "Content-Type", value: "text/plain")])
    }

    func testAPostCarriesItsBody() throws {
        let transport = FakeTransport()
        let request = HttpRequest(method: "POST", url: "https://example.com/x", headers: [], body: Array("{}".utf8))
        _ = perform(request, allowInsecure: false, transport: transport)
        XCTAssertEqual(transport.requests.first?.httpBody, Data("{}".utf8))
    }

    func testPlainHttpOnlyWhenAllowed() {
        let request = HttpRequest(method: "GET", url: "http://127.0.0.1:8080/api/health", headers: [], body: [])
        let refusing = FakeTransport()
        guard case .err(.url)? = perform(request, allowInsecure: false, transport: refusing) else {
            return XCTFail("refused before the transport")
        }
        XCTAssertTrue(refusing.requests.isEmpty)

        let allowing = FakeTransport()
        XCTAssertNil(perform(request, allowInsecure: true, transport: allowing))
        XCTAssertEqual(allowing.requests.count, 1)
    }

    func testAMalformedUrlIsAUrlError() {
        let transport = FakeTransport()
        let request = HttpRequest(method: "GET", url: "not a url", headers: [], body: [])
        guard case .err(.url)? = perform(request, allowInsecure: true, transport: transport) else {
            return XCTFail("a URL error")
        }
    }

    func testTransportFailuresMapToHttpErrors() {
        XCTAssertEqual(HttpHandler.result(.failure(URLError(.timedOut))), .err(.timeout))
        guard case .err(.io)? = Optional(HttpHandler.result(.failure(URLError(.cannotConnectToHost)))) else {
            return XCTFail("an io error")
        }
    }
}
