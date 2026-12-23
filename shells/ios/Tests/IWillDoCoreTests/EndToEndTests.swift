import Foundation
import IWillDoCore
import IWillDoTestSupport
import XCTest

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The real core (iwilldo-ffi over `DeviceStore`) through BoltFFI's Swift
/// bindings, driven the way the app drives it, with the effect handlers over
/// test fakes: a fixed clock (noon UTC, Sunday 2026-12-20), Http and the
/// live-update stream answered by the test, in-memory secure storage.
final class EndToEndTests: XCTestCase {
    private var dir: TempDir!
    private var databasePath: String { dir.path + "/data/iwilldo.db" }
    private var filesDir: String { dir.path + "/files" }

    private let today = "2026-12-20"
    private let tomorrow = "2026-12-21"

    override func setUp() {
        dir = TempDir()
    }

    override func tearDown() {
        dir.remove()
    }

    /// A new Rust core on the test's replica, started and past loading.
    private func launch(session: AuthSession? = nil) -> TestShell {
        let path = databasePath
        let files = filesDir
        let shell = TestShell(session: session) { processEffects in
            FfiBridge(databasePath: path, filesDir: files, processEffects: processEffects)
        }
        XCTAssertEqual(shell.view.phase, .loading)
        shell.executor.sync { shell.core.start(filesDir: files, debug: true) }
        XCTAssertTrue(shell.wait { $0.phase != .loading }, "the replica loads")
        return shell
    }

    /// One local space, as the on-device tests make.
    private func seed() {
        XCTAssertFalse(DevTools.seedLocalSpace(databasePath: databasePath, name: "Personal").isEmpty)
    }

    private func capture(_ shell: TestShell, _ text: String) {
        let title = text.components(separatedBy: " @")[0]
        shell.send(.capture(text: text))
        XCTAssertTrue(
            shell.wait { $0.toast?.message.contains("“\(title)”") == true }, "\(title) is created")
    }

    func testAFreshDeviceWelcomes() {
        let shell = launch()
        defer { shell.close() }
        XCTAssertEqual(shell.view.phase, .welcome)
        XCTAssertEqual(shell.view.sync.state, .signedOut)
    }

    func testCaptureToggleAndReloadThroughANewCore() throws {
        seed()
        let shell = launch()
        XCTAssertEqual(shell.view.phase, .ready)
        XCTAssertEqual(shell.view.space?.name, "Personal")
        XCTAssertEqual(shell.view.plan.days.count, 14)
        capture(shell, "Buy milk")
        capture(shell, "Call mum @today")
        let call = try XCTUnwrap(shell.view.row(on: today, titled: "Call mum")).row
        shell.send(.pointer(.toggleDone(row: call)))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).map(\.1) == [true] })
        // Closing flushes the queued writes before it returns.
        shell.close()

        // A new core: the tasks can only come from the SQLite file.
        let again = launch()
        defer { again.close() }
        XCTAssertEqual(again.view.tasks(on: today).map(\.0), ["Call mum"])
        again.send(.nav(.selectSource(source: .inbox)))
        XCTAssertTrue(again.wait { $0.sources.selected == .inbox })
        XCTAssertEqual(again.view.listed.map(\.0), ["Buy milk", "Call mum"])
        XCTAssertEqual(again.view.listed.map(\.1), [false, true])

        // And it keeps working: toggle back.
        let row = try XCTUnwrap(again.view.row(on: today, titled: "Call mum")).row
        again.send(.pointer(.toggleDone(row: row)))
        XCTAssertTrue(again.wait { $0.tasks(on: self.today).map(\.1) == [false] })
    }

    func testADropNamesRowsByIdAndPersists() throws {
        seed()
        let shell = launch()
        for text in ["a @today", "b @today", "x @tomorrow", "y @tomorrow"] {
            capture(shell, text)
        }
        let b = try XCTUnwrap(shell.view.row(on: today, titled: "b")).row
        let x = try XCTUnwrap(shell.view.row(on: tomorrow, titled: "x")).row
        XCTAssertEqual(b.list, .day(date: today))
        // b dragged across tomorrow's header, below x: one gesture, one event.
        shell.send(.pointer(.drop(rows: [b], at: .row(row: x, edge: .bottom))))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.tomorrow).map(\.0) == ["x", "b", "y"] })
        XCTAssertEqual(shell.view.tasks(on: today).map(\.0), ["a"])
        XCTAssertEqual(shell.view.toast?.undo, true, "a move offers Undo")
        shell.close()

        let again = launch()
        defer { again.close() }
        XCTAssertEqual(again.view.tasks(on: today).map(\.0), ["a"])
        XCTAssertEqual(again.view.tasks(on: tomorrow).map(\.0), ["x", "b", "y"])
    }

    private let space = "01900000-0000-7000-8000-0000000d0001"
    private let me = "01900000-0000-7000-8000-0000000d0002"

    private var session: AuthSession {
        AuthSession(
            issuer: "https://auth.example/application/o/iwilldo/", clientId: "iwilldo",
            tokenEndpoint: "https://auth.example/application/o/token/", accessToken: "device-token",
            refreshToken: "refresh", expiresAt: 1_797_768_000_000 + 3_600_000, subject: "sub-device",
            username: "idan", email: "idan@example.com")
    }

    private var meJSON: String {
        #"{"profile":{"user":"\#(me)","name":"Idan","email":"idan@example.com","color":null},"username":"idan"}"#
    }

    private var syncJSON: String {
        #"{"server_id":"server-d","dataset_id":"dataset-d","spaces":[{"space":"\#(space)","cursor":1,"changes":[]}],"#
            + #""memberships":[{"id":"\#(space)","name":"Device test","members":[{"user":"\#(me)","role":"owner"}]}],"#
            + #""profiles":[{"user":"\#(me)","name":"Idan","email":"idan@example.com","color":null}],"agents":[]}"#
    }

    private func waiting(_ shell: TestShell, _ path: String) -> Bool {
        shell.executor.wait { shell.transport.waiting.contains { $0.url?.path == path } }
    }

    func testASessionSyncsThroughTheHttpHandlerAndListensForHints() throws {
        let shell = launch(session: session)
        defer { shell.close() }
        XCTAssertTrue(waiting(shell, "/api/v1/me"))
        XCTAssertTrue(waiting(shell, "/api/v1/sync"))
        let sync = try XCTUnwrap(shell.transport.waiting.first { $0.url?.path == "/api/v1/sync" })
        XCTAssertEqual(sync.httpMethod, "POST")
        XCTAssertEqual(sync.url?.absoluteString, "https://iwilldo.svc.idanreed.com/api/v1/sync")
        XCTAssertEqual(sync.value(forHTTPHeaderField: "Authorization"), "Bearer device-token")
        XCTAssertTrue(String(decoding: try XCTUnwrap(sync.httpBody), as: UTF8.self).contains(#""api_version":1"#))

        XCTAssertTrue(shell.transport.respond(path: "/api/v1/me", status: 200, body: meJSON))
        XCTAssertTrue(shell.transport.respond(path: "/api/v1/sync", status: 200, body: syncJSON))
        XCTAssertTrue(shell.wait { $0.space?.name == "Device test" && $0.sync.label.hasSuffix("last synced just now") })
        // The Inbox the device made; this server never takes it.
        XCTAssertEqual(shell.view.sync.label, "2 changes waiting · last synced just now")

        // The live-update stream, with the session's bearer.
        XCTAssertTrue(shell.executor.wait { !shell.streams.opened.isEmpty })
        let stream = shell.streams.opened[shell.streams.opened.count - 1]
        XCTAssertEqual(stream.request.url?.absoluteString, "https://iwilldo.svc.idanreed.com/api/v1/events")
        XCTAssertEqual(stream.request.value(forHTTPHeaderField: "Authorization"), "Bearer device-token")
        // A hint past the cursor: the core syncs again.
        let before = shell.transport.requests.filter { $0.url?.path == "/api/v1/sync" }.count
        stream.send(#"data: {"space":"\#(space)","seq":5}"#)
        XCTAssertTrue(
            shell.executor.wait {
                shell.transport.requests.filter { $0.url?.path == "/api/v1/sync" }.count > before
            }, "the hint made the core sync")
    }

    func testAnUnreachableServerIsOffline() {
        let shell = launch(session: session)
        defer { shell.close() }
        XCTAssertTrue(waiting(shell, "/api/v1/sync"))
        while shell.transport.fail(URLError(.cannotConnectToHost)) {}
        XCTAssertTrue(shell.wait { $0.sync.state == .offline }, shell.view.sync.label)
        XCTAssertTrue(shell.view.sync.label.hasPrefix("Offline"), shell.view.sync.label)
    }

    func testManyCoresCanComeAndGo() {
        seed()
        for n in 0..<5 {
            let shell = launch()
            shell.send(.nav(.selectSource(source: .inbox)))
            XCTAssertTrue(shell.wait { $0.sources.selected == .inbox })
            XCTAssertEqual(shell.view.listed.count, n)
            capture(shell, "Task \(n)")
            shell.close()
        }
    }
}
