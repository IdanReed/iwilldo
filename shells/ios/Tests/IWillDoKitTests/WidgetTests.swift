import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

private final class CountingReloader: WidgetReloader {
    var count = 0
    func reloadAll() { count += 1 }
}

/// The Today widget's App Group payload, the widget's model, deep links, the
/// share extension's queue, and the App Group lookup.
final class WidgetTests: XCTestCase {
    private var dir: TempDir!

    override func setUp() { dir = TempDir() }
    override func tearDown() { dir.remove() }

    private let today = TodayWidgetVm(
        title: "Today · Wed 16 Dec",
        rows: [
            WidgetRowVm(task: "t1", title: "Call the plumber", done: false, nature: .unknown),
            WidgetRowVm(task: "t2", title: "Prepare slides", done: false, nature: .green),
            WidgetRowVm(task: "t3", title: "Expense report", done: true, nature: .red),
        ],
        overdue: "1 overdue", empty: "Nothing planned today")

    func testThePayloadIsWrittenForTheExtensionAndReloadedOnlyWhenItChanges() throws {
        let store = WidgetStore(container: dir.url)
        let reloader = CountingReloader()
        let handler = WidgetsHandler(store: store, reloader: reloader)
        XCTAssertNil(store.read(), "nothing before the app has run")
        handler.handle(.update(today: today))
        XCTAssertEqual(store.read(), today)
        XCTAssertEqual(handler.latest, today)
        XCTAssertEqual(reloader.count, 1)
        handler.handle(.update(today: today))
        XCTAssertEqual(reloader.count, 1, "unchanged: no reload")
        var later = today
        later.rows[0].done = true
        handler.handle(.update(today: later))
        XCTAssertEqual(store.read(), later)
        XCTAssertEqual(reloader.count, 2)
        XCTAssertTrue(FileManager.default.fileExists(atPath: dir.url.appendingPathComponent("Widgets/today.bin").path))
    }

    func testWithoutAnAppGroupTheLatestIsStillKept() {
        let handler = WidgetsHandler()
        handler.handle(.update(today: today))
        XCTAssertEqual(handler.latest, today)
    }

    func testAnUnreadablePayloadIsNone() throws {
        let store = WidgetStore(container: dir.url)
        try FileManager.default.createDirectory(at: store.directory, withIntermediateDirectories: true)
        try Data([1, 2, 3]).write(to: store.directory.appendingPathComponent("today.bin"))
        XCTAssertNil(store.read())
    }

    func testTheWidgetsModel() {
        let model = TodayWidgetModel(today, dark: true)
        XCTAssertEqual(model.title, "Today · Wed 16 Dec")
        XCTAssertEqual(model.rows.map(\.title), ["Call the plumber", "Prepare slides", "Expense report"])
        XCTAssertEqual(model.rows.map(\.nature), [nil, Palette.color("green", dark: true), Palette.color("red", dark: true)])
        XCTAssertEqual(model.overdue, "1 overdue")
        let small = model.shown(capacity: 2)
        XCTAssertEqual(small.rows.map(\.id), ["t1", "t2"])
        XCTAssertEqual(small.more, 1)
        XCTAssertEqual(model.shown(capacity: 10).more, 0)
        let empty = TodayWidgetModel(TodayWidgetVm(title: "Today", rows: [], overdue: "", empty: "Nothing planned today"), dark: false)
        XCTAssertTrue(empty.rows.isEmpty)
        XCTAssertEqual(empty.empty, "Nothing planned today")
        XCTAssertEqual(TodayWidgetModel.tap.absoluteString, "com.idanreed.iwilldo://plan")
        XCTAssertEqual(TodayWidgetModel.add.absoluteString, "com.idanreed.iwilldo://capture")
    }

    func testDeepLinks() {
        XCTAssertEqual(DeepLink(url: DeepLink.plan.url), .plan)
        XCTAssertEqual(DeepLink(url: DeepLink.capture.url), .capture)
        XCTAssertEqual(DeepLink.capture.events, [.command(command: .quickAdd)])
        XCTAssertEqual(DeepLink.plan.events, [.nav(.setMobileTab(tab: .plan))])
        XCTAssertNil(DeepLink(url: URL(string: "com.idanreed.iwilldo:/oauth2redirect?code=x")!), "the OIDC redirect isn't a link")
        XCTAssertNil(DeepLink(url: URL(string: "https://example.com/capture")!))
        XCTAssertNil(DeepLink(url: URL(string: "com.idanreed.iwilldo://elsewhere")!))
    }

    func testSharedTextQueuesForTheApp() throws {
        let queue = CaptureQueue(container: dir.url)
        XCTAssertEqual(queue.drain(), [], "an empty queue")
        try queue.enqueue("Buy milk @today", now: Date(timeIntervalSince1970: 2))
        try queue.enqueue("Read https://example.com/article", now: Date(timeIntervalSince1970: 1))
        XCTAssertEqual(
            queue.drainEvents(),
            [.capture(text: "Read https://example.com/article"), .capture(text: "Buy milk @today")], "oldest first")
        XCTAssertEqual(queue.drain(), [], "drained once")
    }

    func testAShareBecomesOneCaptureLine() {
        XCTAssertEqual(CaptureQueue.line(text: "  Buy milk \n", url: nil), "Buy milk")
        XCTAssertEqual(
            CaptureQueue.line(text: "An article", url: "https://example.com/a"), "An article https://example.com/a")
        XCTAssertEqual(CaptureQueue.line(text: "https://example.com/a", url: "https://example.com/a"), "https://example.com/a")
        XCTAssertEqual(CaptureQueue.line(text: "Line one\n\nline two", url: nil), "Line one line two")
        XCTAssertNil(CaptureQueue.line(text: "  ", url: nil))
        XCTAssertNil(CaptureQueue.line(text: nil, url: nil))
    }

    func testTheAppGroupIsFoundWhereverTheSignerPutIt() {
        XCTAssertEqual(AppGroup.resolve(infoDictionary: nil, provisioningProfile: nil), "group.com.idanreed.iwilldo")
        XCTAssertEqual(
            AppGroup.resolve(infoDictionary: ["ALTAppGroups": ["group.com.idanreed.iwilldo.TEAM123"]], provisioningProfile: nil),
            "group.com.idanreed.iwilldo.TEAM123")
        let plist = """
            <?xml version="1.0" encoding="UTF-8"?>
            <plist version="1.0"><dict><key>Entitlements</key><dict>
            <key>com.apple.security.application-groups</key>
            <array><string>group.other</string><string>group.XTL-1.com.idanreed.iwilldo</string></array>
            </dict></dict></plist>
            """
        let profile = Data([0x30, 0x80]) + Data(plist.utf8) + Data([0, 0])
        XCTAssertEqual(AppGroup.resolve(infoDictionary: [:], provisioningProfile: profile), "group.XTL-1.com.idanreed.iwilldo")
    }
}
