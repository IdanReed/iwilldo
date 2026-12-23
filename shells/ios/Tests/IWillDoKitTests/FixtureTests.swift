import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// Every view model the core exports (`fixtures/viewmodels/`, docs/core.md
/// "View models") decodes into the generated Swift types, re-encodes to the
/// same bincode, and reads back as the same JSON.
final class FixtureTests: XCTestCase {
    func testEveryFixtureDecodesIntoTheGeneratedTypes() throws {
        let transcoder = try Repo.transcoder()
        let names = try Repo.fixtureNames()
        // 56 at the time of writing (M2 B1b); new ones are picked up.
        XCTAssertGreaterThanOrEqual(names.count, 56)
        for name in names {
            let json = try Repo.fixture(name)
            do {
                let bytes = try transcoder.bincode(json, as: .typeName("ViewModel"))
                let view = try ViewModel.fromBincode(bytes)
                XCTAssertEqual(view.bincode(), bytes, "\(name): re-encoding changed the bytes")
                let back = try transcoder.json(view)
                XCTAssertTrue(back.matches(json), "\(name): JSON differs after the round trip:\n\(back.text.prefix(400))")
            } catch {
                XCTFail("\(name): \(error)")
            }
        }
    }

    /// Decoding put values where the shell reads them.
    func testDecodedValuesAreInTheRightFields() throws {
        let plan = try Repo.view("mobile__plan")
        XCTAssertEqual(plan.phase, .ready)
        XCTAssertEqual(plan.plan.mode, .twoWeeks)
        XCTAssertEqual(plan.plan.title, "14 – 27 Dec 2026")
        XCTAssertEqual(plan.plan.days.first?.longLabel, "Monday, 14 December")
        XCTAssertEqual(plan.plan.days[2].isToday, true)
        let sink = plan.plan.days[0].list.rows[0]
        XCTAssertEqual(sink.title, "Fix the sink")
        XCTAssertEqual(sink.nature, .red)
        XCTAssertEqual(sink.home, ChipVm(label: "Home › Week", short: "🏠", color: "green"))
        XCTAssertEqual(sink.row, RowRef(list: .day(date: "2026-12-14"), item: .task(id: "01900000-0000-7000-8000-000000070015")))
        XCTAssertEqual(plan.plan.days[1].list.rows[0].kind, .placeholder)

        let sources = try Repo.view("mobile__sources")
        XCTAssertEqual(sources.layout.mobileTab, .sources)
        XCTAssertEqual(sources.sources.lists.first?.list, .section(id: "398a06ea-6a5e-5b2f-93ed-9bdb82badda4"))
        XCTAssertEqual(sources.sources.entries[2].row.item, .folder(id: "01900000-0000-7000-8000-000000070001"))
        XCTAssertEqual(sources.sources.entries[3].source, .project(id: "01900000-0000-7000-8000-000000070002"))

        let capture = try Repo.view("capture__preview")
        XCTAssertEqual(capture.editing?.row, RowRef(list: .tree, item: .placeholder))
        guard case .capture(let preview, let sheet?)? = capture.dialog else { return XCTFail("a capture sheet") }
        XCTAssertEqual(preview, ["Task: Call mum", "In: Inbox", "On: Tomorrow"])
        XCTAssertEqual(sheet.when.filter(\.checked).map(\.when), [.day(date: "2026-12-17")])

        let rule = try Repo.view("dialog__rule")
        guard case .rule(_, let spec, let text, nil)? = rule.dialog else { return XCTFail("a rule dialog") }
        XCTAssertEqual(spec, RuleSpec(freq: .daily, interval: 1, weekdays: [], monthDay: nil, month: nil, end: .never))
        XCTAssertEqual(text, "every day")

        let settings = try Repo.view("overlay__settings")
        guard case .settings(let vm)? = settings.overlay else { return XCTFail("settings") }
        XCTAssertEqual(vm.account, .signedIn(name: "Idan", email: "idan@example.com", color: "blue"))
        XCTAssertEqual(vm.space?.members.map(\.chip.short), ["I", "N"])
    }

    func testJSONParserKeepsNumbersAndOrder() throws {
        let json = try JSON.parse(#"{"b": 9007199254740993, "a": [0.1, -2e-3, "é😀\n"]}"#)
        guard case .object(let members) = json else { return XCTFail("object") }
        XCTAssertEqual(members.map(\.key), ["b", "a"])
        XCTAssertEqual(json["b"], .number("9007199254740993"))
        XCTAssertEqual(json["a"], .array([.number("0.1"), .number("-2e-3"), .string("é😀\n")]))
        XCTAssertTrue(try JSON.parse(json.text).matches(json))
        XCTAssertThrowsError(try JSON.parse("[1,]"))
        XCTAssertThrowsError(try JSON.parse("{\"a\": 1} x"))
    }

    func testVariantsAreSnakeCaseInJSONAndRustCaseInTheSchema() throws {
        XCTAssertEqual(Transcoder.snakeCase("ChecklistItem"), "checklist_item")
        XCTAssertEqual(Transcoder.snakeCase("TwoWeeks"), "two_weeks")
        XCTAssertEqual(Transcoder.snakeCase("Ready"), "ready")
        let t = try Repo.transcoder()
        // Either spelling decodes; JSON is written snake_case, as serde does.
        XCTAssertEqual(try t.decode(SyncVm.self, from: JSON.parse(#"{"state": "Offline", "label": "", "pending": 3}"#)).state, .offline)
        XCTAssertEqual(try t.decode(SyncVm.self, from: JSON.parse(#"{"state": "signed_out", "label": "", "pending": 0}"#)).state, .signedOut)
        XCTAssertEqual(try t.json(SyncVm(state: .signedOut, label: "x", pending: 1)).text, #"{"state":"signed_out","label":"x","pending":1}"#)
    }

    func testTranscoderRejectsUnknownVariantsAndMissingFields() throws {
        let t = try Repo.transcoder()
        XCTAssertThrowsError(try t.decode(SyncVm.self, from: JSON.parse(#"{"state": "nope", "label": "", "pending": 0}"#)))
        XCTAssertThrowsError(try t.decode(SyncVm.self, from: JSON.parse(#"{"state": "idle", "label": "x"}"#)))
    }
}
