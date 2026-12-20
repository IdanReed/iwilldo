import IWillDoKit
import IWillDoTestSupport
import XCTest

/// The shell's `Core` against a fake bridge: effect dispatch, Render, Http
/// resolution, closing.
final class CoreTests: XCTestCase {
    private func task(_ title: String, done: Bool = false) -> TaskVm {
        TaskVm(id: title, title: title, done: done, focused: false)
    }

    func testEventsReachTheBridgeAsBincode() {
        let bridge = FakeBridge()
        let shell = TestShell(makeBridge: bridge.make)
        shell.send(.start(node: 7))
        shell.send(.add(list: .inbox, title: "Buy milk"))
        XCTAssertEqual(bridge.events, [.start(node: 7), .add(list: .inbox, title: "Buy milk")])
    }

    func testRenderRereadsTheView() {
        let bridge = FakeBridge()
        let shell = TestShell(makeBridge: bridge.make)
        XCTAssertFalse(shell.view.loaded)
        let inbox = ListVm(id: .inbox, title: "Inbox", tasks: [task("a", done: true)])
        bridge.setView(ViewModel(loaded: true, lists: [inbox], server: "", error: nil))
        XCTAssertFalse(shell.view.loaded, "nothing changes before a Render")
        bridge.emit([Request(id: 0, effect: .render(RenderOperation()))])
        XCTAssertTrue(shell.wait { $0.loaded })
        XCTAssertEqual(shell.view.tasks(.inbox).map(\.0), ["a"])
    }

    func testHttpIsPerformedAndResolvedOnTheExecutor() throws {
        let bridge = FakeBridge()
        let shell = TestShell(makeBridge: bridge.make)
        let request = HttpRequest(method: "GET", url: "http://127.0.0.1:9/api/health", headers: [], body: [])
        bridge.emit([Request(id: 5, effect: .http(request))])
        XCTAssertTrue(shell.executor.wait { shell.transport.requests.count == 1 })
        XCTAssertTrue(bridge.resolved.isEmpty)
        shell.transport.respond(status: 200, body: "ok\n")
        XCTAssertTrue(shell.executor.wait { bridge.resolved.count == 1 })
        let (id, output) = bridge.resolved[0]
        XCTAssertEqual(id, 5)
        guard case .ok(let response) = try HttpResult.fromBincode(output) else { return XCTFail("Ok") }
        XCTAssertEqual(response.status, 200)
        XCTAssertEqual(response.body, Array("ok\n".utf8))
    }

    func testAClosedCoreSendsAndResolvesNothing() {
        let bridge = FakeBridge()
        let shell = TestShell(makeBridge: bridge.make)
        let request = HttpRequest(method: "GET", url: "http://127.0.0.1:9/api/health", headers: [], body: [])
        bridge.emit([Request(id: 1, effect: .http(request))])
        XCTAssertTrue(shell.executor.wait { shell.transport.requests.count == 1 })
        shell.close()
        XCTAssertTrue(bridge.closed)
        shell.transport.respond(status: 200, body: "late")
        shell.send(.start(node: 1))
        // Let the executor drain whatever the response queued.
        _ = shell.executor.sync { true }
        XCTAssertTrue(bridge.resolved.isEmpty)
        XCTAssertTrue(bridge.events.isEmpty)
    }
}
