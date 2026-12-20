import IWillDoKit
import XCTest

/// The generated Swift types speak the same bincode as the Rust core. The
/// byte fixtures are asserted on the Rust side too
/// (crates/ffi/tests/bridge.rs, `wire_format_fixtures`) and in Kotlin
/// (shells/android/app/src/test/.../WireFormatTest.kt), so a drift on any
/// side fails a test. Change all three together.
final class WireFormatTests: XCTestCase {
    func testEventsEncodeAsVariantIndicesAndFields() {
        // Event::Start = 0, node u64
        XCTAssertEqual(Event.start(node: 1).bincode(), [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0])
        // Event::Add = 1, ListId::Today = 1, title "a" (u64 length + UTF-8)
        XCTAssertEqual(
            Event.add(list: .today, title: "a").bincode(),
            [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 97])
        // Event::Command = 3, CommandId::ToggleDone = 3
        XCTAssertEqual(Event.command(command: .toggleDone).bincode(), [3, 0, 0, 0, 3, 0, 0, 0])
        // Event::Drag = 5, Inbox = 0, from_index u32 1, Today = 1, to_index u32 2
        XCTAssertEqual(
            Event.drag(from: .inbox, fromIndex: 1, to: .today, toIndex: 2).bincode(),
            [5, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0])
    }

    func testHttpResultEncodes() {
        // HttpResult::Ok = 0, status u16 200, no headers (u64 0), body "ok"
        XCTAssertEqual(
            HttpResult.ok(HttpResponse(status: 200, headers: [], body: Array("ok".utf8))).bincode(),
            [0, 0, 0, 0, 200, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 111, 107])
    }

    func testHttpRequestBatchDecodes() throws {
        // Vec len 1 (u64), id 3 (u32), Effect::Http = 1, method "GET", url "u",
        // no headers, empty body.
        let wire: [UInt8] = [
            1, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 71, 69, 84, 1, 0, 0, 0, 0, 0,
            0, 0, 117, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]
        let requests = try Requests.fromBincode(wire).value
        XCTAssertEqual(
            requests,
            [Request(id: 3, effect: .http(HttpRequest(method: "GET", url: "u", headers: [], body: [])))])
    }

    func testTrailingBytesAreAnError() {
        XCTAssertThrowsError(try Event.fromBincode([6, 0, 0, 0, 0])) { error in
            XCTAssertEqual(error as? WireError, .trailingBytes(type: "Event", read: 4, total: 5))
        }
    }
}
