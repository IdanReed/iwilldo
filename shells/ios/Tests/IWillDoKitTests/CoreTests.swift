import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// The shell's `Core` against a fake bridge: every effect reaches its
/// handler, requests are resolved on the executor, notifications never are,
/// and a closed core does nothing.
final class CoreTests: XCTestCase {
    private func shell(session: AuthSession? = nil) -> (FakeBridge, TestShell) {
        let bridge = FakeBridge()
        return (bridge, TestShell(session: session, makeBridge: bridge.make))
    }

    private func output<T: WireType>(_ bridge: FakeBridge, _ id: UInt32, as: T.Type) throws -> T {
        let resolved = try XCTUnwrap(bridge.resolved.first { $0.0 == id }, "request \(id) was resolved")
        return try T.fromBincode(resolved.1)
    }

    private let session = AuthSession(
        issuer: "https://auth.example/application/o/iwilldo/", clientId: "iwilldo",
        tokenEndpoint: "https://auth.example/application/o/token/", accessToken: "access",
        refreshToken: "refresh", expiresAt: 1_800_000_000_000, subject: "sub", username: "idan",
        email: "idan@example.com")

    func testEventsReachTheBridgeAsBincode() {
        let (bridge, shell) = shell()
        shell.send(.app(.foreground))
        shell.send(.capture(text: "Buy milk @today"))
        XCTAssertEqual(bridge.events, [.app(.foreground), .capture(text: "Buy milk @today")])
    }

    func testRenderRereadsTheView() {
        let (bridge, shell) = shell()
        XCTAssertEqual(shell.view.phase, .loading)
        var ready = ViewModel.placeholder
        ready.phase = .ready
        bridge.setView(ready)
        XCTAssertEqual(shell.view.phase, .loading, "nothing changes before a Render")
        bridge.emit([Request(id: 0, effect: .render(RenderOperation()))])
        XCTAssertTrue(shell.wait { $0.phase == .ready })
    }

    func testHttpIsPerformedAndResolvedOnTheExecutor() throws {
        let (bridge, shell) = shell()
        let request = HttpRequest(method: "GET", url: "http://127.0.0.1:9/api/v1/me", headers: [], body: [])
        bridge.emit([Request(id: 5, effect: .http(request))])
        XCTAssertTrue(shell.executor.wait { shell.transport.requests.count == 1 })
        XCTAssertTrue(bridge.resolved.isEmpty)
        shell.transport.respond(status: 200, body: "{}")
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 1 })
        guard case .ok(let response) = try output(bridge, 5, as: HttpResult.self) else { return XCTFail("Ok") }
        XCTAssertEqual(response.status, 200)
        XCTAssertEqual(response.body, Array("{}".utf8))
    }

    func testTimeAnswersTheClockAndFiresTimersWhenTheyElapse() throws {
        let (bridge, shell) = shell()
        bridge.emit([
            Request(id: 1, effect: .time(.now)),
            Request(id: 2, effect: .time(.after(millis: 2000))),
        ])
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 1 })
        // Noon UTC on 2026-12-20, offset 0.
        XCTAssertEqual(
            try output(bridge, 1, as: TimeResult.self), .now(epochMs: 1_797_768_000_000, utcOffsetMs: 0))
        XCTAssertEqual(shell.executor.armed, [2000])
        shell.executor.fireTimers()
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 2 })
        XCTAssertEqual(try output(bridge, 2, as: TimeResult.self), .elapsed)
    }

    func testNowCarriesTheZonesOffset() {
        let berlin = TimeHandler(clock: FixedClock(date: Date(timeIntervalSince1970: 1_782_907_200), offsetSeconds: 7200))
        XCTAssertEqual(berlin.now(), .now(epochMs: 1_782_907_200_000, utcOffsetMs: 7_200_000))
    }

    func testAuthKeepsTheSessionInSecureStorage() throws {
        let (bridge, shell) = shell()
        bridge.emit([Request(id: 1, effect: .auth(.load))])
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 1 })
        XCTAssertEqual(try output(bridge, 1, as: AuthResult.self), AuthResult.none)

        bridge.emit([Request(id: 2, effect: .auth(.store(session: session)))])
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 2 })
        XCTAssertEqual(try output(bridge, 2, as: AuthResult.self), .done)
        XCTAssertEqual(try AuthSession.fromBincode([UInt8](XCTUnwrap(shell.secure.read()))), session)

        bridge.emit([Request(id: 3, effect: .auth(.load))])
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 3 })
        XCTAssertEqual(try output(bridge, 3, as: AuthResult.self), .session(session: session))

        bridge.emit([Request(id: 4, effect: .auth(.signOut))])
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 4 })
        XCTAssertEqual(try output(bridge, 4, as: AuthResult.self), .done)
        XCTAssertNil(try shell.secure.read())

        // A handler built without a transport can't run the browser sign-in
        // (AuthHandlerTests covers the real one): an error the core shows.
        bridge.emit([
            Request(id: 5, effect: .auth(.signIn(issuer: "https://auth.example/", clientId: "iwilldo", redirectUri: "com.idanreed.iwilldo:/oauth2redirect", scopes: ["openid"])))
        ])
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 5 })
        XCTAssertEqual(try output(bridge, 5, as: AuthResult.self), .error(message: "This build can't sign in"))
    }

    func testAnUnreadableSessionIsNone() {
        let handler = AuthHandler(store: InMemorySecureStore(Data([1, 2, 3])))
        XCTAssertNil(handler.load())
    }

    func testPlatformRequestsAreNotificationsThatReachTheUI() {
        let (bridge, shell) = shell()
        bridge.emit([
            Request(id: 1, effect: .platform(.openUrl(url: "https://example.com/x"))),
            Request(id: 2, effect: .platform(.copyText(text: "Buy milk"))),
            Request(id: 3, effect: .platform(.haptic)),
            Request(id: 4, effect: .platform(.closeWindow)),
        ])
        XCTAssertTrue(shell.executor.wait { shell.ui.log.count == 4 })
        XCTAssertEqual(shell.ui.log, ["open https://example.com/x", "copy Buy milk", "haptic", "close"])
        XCTAssertTrue(bridge.resolved.isEmpty, "notifications are never resolved")
    }

    func testLiveUpdatesBecomeServerHints() throws {
        let (bridge, shell) = shell()
        bridge.emit([
            Request(id: 1, effect: .platform(.listenEvents(url: "http://127.0.0.1:9/api/v1/events", bearer: "tok")))
        ])
        XCTAssertTrue(shell.executor.wait { shell.streams.opened.count == 1 })
        let stream = shell.streams.opened[0]
        XCTAssertEqual(stream.request.url?.absoluteString, "http://127.0.0.1:9/api/v1/events")
        XCTAssertEqual(stream.request.value(forHTTPHeaderField: "Authorization"), "Bearer tok")
        XCTAssertEqual(stream.request.value(forHTTPHeaderField: "Accept"), "text/event-stream")

        stream.send(": keep-alive")
        stream.send("data: {\"space\":\"s1\",\"seq\":42}")
        XCTAssertTrue(shell.executor.wait { bridge.events.count == 1 })
        XCTAssertEqual(bridge.events, [.app(.serverHint(space: "s1", seq: 42))])

        // A new stream replaces the old one; StopEvents closes it.
        bridge.emit([Request(id: 2, effect: .platform(.listenEvents(url: "http://127.0.0.1:9/api/v1/events", bearer: "tok2")))])
        XCTAssertTrue(shell.executor.wait { shell.streams.opened.count == 2 })
        XCTAssertTrue(stream.cancelled)
        bridge.emit([Request(id: 3, effect: .platform(.stopEvents))])
        XCTAssertTrue(shell.executor.wait { shell.streams.opened[1].cancelled })
    }

    func testPlainHttpStreamsOnlyWhenAllowed() {
        let streams = FakeEventStreams()
        let events = ServerEvents(transport: streams, allowInsecure: false)
        events.listen(url: "http://127.0.0.1:9/api/v1/events", bearer: "tok")
        XCTAssertTrue(streams.opened.isEmpty)
        events.listen(url: "https://example.com/api/v1/events", bearer: "tok")
        XCTAssertEqual(streams.opened.count, 1)
    }

    func testHintsAreParsedFromDataLines() {
        XCTAssertEqual(
            ServerEvents.parseHint("data: {\"space\":\"s\",\"seq\":7}"), ServerEvents.Hint(space: "s", seq: 7))
        XCTAssertEqual(
            ServerEvents.parseHint("data:{\"seq\": 9, \"space\": \"t\"}"), ServerEvents.Hint(space: "t", seq: 9))
        for other in ["", ": keep-alive", "event: hint", "data: {}", "data: {\"space\":\"x\"}", "data: nope"] {
            XCTAssertNil(ServerEvents.parseHint(other), other)
        }
    }

    func testWidgetsKeepTheLatestToday() {
        let (bridge, shell) = shell()
        let today = TodayWidgetVm(title: "Today · Sun 20 Dec", rows: [], overdue: "", empty: "Nothing today")
        bridge.emit([Request(id: 1, effect: .widgets(.update(today: today)))])
        XCTAssertTrue(shell.executor.wait { shell.widgets.latest == today })
        XCTAssertTrue(bridge.resolved.isEmpty)
    }

    func testAClosedCoreSendsAndResolvesNothing() {
        let (bridge, shell) = shell()
        let request = HttpRequest(method: "GET", url: "http://127.0.0.1:9/api/v1/me", headers: [], body: [])
        bridge.emit([Request(id: 1, effect: .http(request))])
        XCTAssertTrue(shell.executor.wait { shell.transport.requests.count == 1 })
        shell.close()
        XCTAssertTrue(bridge.closed)
        shell.transport.respond(status: 200, body: "late")
        shell.send(.app(.foreground))
        // Let the executor drain whatever the response queued.
        _ = shell.executor.sync { true }
        XCTAssertTrue(bridge.resolved.isEmpty)
        XCTAssertTrue(bridge.events.isEmpty)
    }
}
