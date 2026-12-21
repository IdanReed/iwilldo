import IWillDoKit
import XCTest

/// The generated Swift types speak the same bincode as the Rust core. The
/// byte fixtures are asserted on the Rust side too
/// (crates/ffi/tests/bridge.rs, `wire_format_fixtures`) and in Kotlin
/// (shells/android/app/src/test/.../WireFormatTest.kt), so a drift on any
/// side fails a test. Change all three together.
final class WireFormatTests: XCTestCase {
    func testEventsEncodeAsVariantIndicesAndFields() {
        // Event::App = 0, AppEvent::Foreground = 1
        XCTAssertEqual(Event.app(.foreground).bincode(), [0, 0, 0, 0, 1, 0, 0, 0])
        // Event::Command = 1, CommandId::ToggleDone = 19
        XCTAssertEqual(Event.command(command: .toggleDone).bincode(), [1, 0, 0, 0, 19, 0, 0, 0])
        // Event::Capture = 7, text "a" (u64 length + UTF-8)
        XCTAssertEqual(Event.capture(text: "a").bincode(), [7, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 97])
    }

    func testADropNamesItsRowsAndTarget() {
        // Event::Pointer = 2, PointerEvent::Drop = 3, one row (Day "d", Task
        // "t"), DropAt::Row = 0 (Day "d", Task "u"), Edge::Bottom = 1.
        let drop = Event.pointer(
            .drop(
                rows: [RowRef(list: .day(date: "d"), item: .task(id: "t"))],
                at: .row(row: RowRef(list: .day(date: "d"), item: .task(id: "u")), edge: .bottom)))
        XCTAssertEqual(
            drop.bincode(),
            [
                2, 0, 0, 0, 3, 0, 0, 0,
                1, 0, 0, 0, 0, 0, 0, 0,
                1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 100,
                0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 116,
                0, 0, 0, 0,
                1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 100,
                0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 117,
                1, 0, 0, 0,
            ])
    }

    func testOutputsEncode() {
        // TimeResult::Now = 0, epoch_ms i64 1, utc_offset_ms i64 -1
        XCTAssertEqual(
            TimeResult.now(epochMs: 1, utcOffsetMs: -1).bincode(),
            [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255])
        // AuthResult::None = 1
        XCTAssertEqual(AuthResult.none.bincode(), [1, 0, 0, 0])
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

    func testTimeAndPlatformRequestsDecode() throws {
        // Two requests: Time::After { millis: 2000 } with id 4 (Effect::Time =
        // 2, After = 1, u64 millis), then Platform::Haptic with id 5
        // (Effect::Platform = 4, Haptic = 2).
        let wire: [UInt8] = [
            2, 0, 0, 0, 0, 0, 0, 0,
            4, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 208, 7, 0, 0, 0, 0, 0, 0,
            5, 0, 0, 0, 4, 0, 0, 0, 2, 0, 0, 0,
        ]
        XCTAssertEqual(
            try Requests.fromBincode(wire).value,
            [Request(id: 4, effect: .time(.after(millis: 2000))), Request(id: 5, effect: .platform(.haptic))])
    }

    func testTrailingBytesAreAnError() {
        XCTAssertThrowsError(try Event.fromBincode([0, 0, 0, 0, 1, 0, 0, 0, 9])) { error in
            XCTAssertEqual(error as? WireError, .trailingBytes(type: "Event", read: 8, total: 9))
        }
    }
}
