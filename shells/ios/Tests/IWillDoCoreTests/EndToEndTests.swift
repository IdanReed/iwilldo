import Foundation
import IWillDoCore
import IWillDoTestSupport
import XCTest

/// The real core (iwilldo-ffi, rusqlite) over BoltFFI's Swift bindings,
/// driven the way the app drives it, with Http answered by the test.
final class EndToEndTests: XCTestCase {
    private var dir: TempDir!
    private var databasePath: String { dir.path + "/data/iwilldo.db" }

    override func setUp() {
        dir = TempDir()
    }

    override func tearDown() {
        dir.remove()
    }

    /// A new Rust core on the test's database, started and loaded.
    private func launch(node: UInt64) -> TestShell {
        let path = databasePath
        let shell = TestShell { processEffects in
            FfiBridge(databasePath: path, processEffects: processEffects)
        }
        XCTAssertFalse(shell.view.loaded)
        shell.executor.sync { shell.core.start(node: node) }
        XCTAssertTrue(shell.wait { $0.loaded }, "the replica loads")
        return shell
    }

    private func add(_ shell: TestShell, _ title: String, to list: ListId = .inbox) {
        shell.send(.add(list: list, title: title))
        XCTAssertTrue(shell.wait { $0.task(titled: title) != nil }, "\(title) is listed")
    }

    func testAddToggleAndReloadThroughANewCore() throws {
        let shell = launch(node: 1)
        XCTAssertEqual(shell.view.lists.map(\.title), ["Inbox", "Today"])
        XCTAssertTrue(shell.view.tasks(.inbox).isEmpty)
        add(shell, "Buy milk")
        add(shell, "Call mum")
        let id = try XCTUnwrap(shell.view.task(titled: "Call mum")?.id)
        shell.send(.toggle(id: id))
        XCTAssertTrue(shell.wait { $0.task(titled: "Call mum")?.done == true })
        // Closing flushes the queued writes before it returns.
        shell.close()

        // A new core: the rows can only come from the SQLite file.
        let again = launch(node: 2)
        defer { again.close() }
        XCTAssertEqual(again.view.tasks(.inbox).map(\.0), ["Buy milk", "Call mum"])
        XCTAssertEqual(again.view.tasks(.inbox).map(\.1), [false, true])
        XCTAssertNil(again.view.error)

        // And it keeps working: toggle back.
        again.send(.toggle(id: id))
        XCTAssertTrue(again.wait { $0.task(titled: "Call mum")?.done == false })
    }

    func testADragIsOneGestureAndPersists() {
        let shell = launch(node: 1)
        add(shell, "a")
        add(shell, "b")
        add(shell, "x", to: .today)
        add(shell, "y", to: .today)
        shell.send(.drag(from: .inbox, fromIndex: 1, to: .today, toIndex: 1))
        XCTAssertTrue(shell.wait { $0.tasks(.today).map(\.0) == ["x", "b", "y"] })
        XCTAssertEqual(shell.view.task(titled: "b")?.focused, true, "the core focuses the dropped task")
        shell.close()

        let again = launch(node: 2)
        defer { again.close() }
        XCTAssertEqual(again.view.tasks(.inbox).map(\.0), ["a"])
        XCTAssertEqual(again.view.tasks(.today).map(\.0), ["x", "b", "y"])
    }

    func testCheckServerIsAnHttpRequestTheShellResolves() throws {
        let shell = launch(node: 1)
        defer { shell.close() }
        shell.send(.checkServer(baseUrl: "http://127.0.0.1:10312/"))
        XCTAssertTrue(shell.executor.wait { shell.transport.requests.count == 1 })
        let sent = try XCTUnwrap(shell.transport.requests.first)
        XCTAssertEqual(sent.httpMethod, "GET")
        XCTAssertEqual(sent.url?.absoluteString, "http://127.0.0.1:10312/api/health")
        XCTAssertEqual(shell.view.server, "", "nothing until the shell answers")

        XCTAssertTrue(shell.transport.respond(status: 200, body: "ok\n"))
        XCTAssertTrue(shell.wait { $0.server == "ok: ok" }, shell.view.server)

        // A transport failure is shown too.
        shell.send(.checkServer(baseUrl: "http://127.0.0.1:9"))
        XCTAssertTrue(shell.executor.wait { shell.transport.requests.count == 2 })
        XCTAssertTrue(shell.transport.fail(URLError(.cannotConnectToHost)))
        XCTAssertTrue(shell.wait { $0.server.hasPrefix("error:") }, shell.view.server)
    }

    func testManyCoresCanComeAndGo() {
        for n in 0..<5 {
            let shell = launch(node: UInt64(n + 1))
            XCTAssertEqual(shell.view.tasks(.inbox).count, n)
            add(shell, "Task \(n)")
            shell.close()
        }
    }
}
