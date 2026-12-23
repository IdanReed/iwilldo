import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// The forms that hold typed values between keystrokes, and the colours.
final class DialogTests: XCTestCase {
    private func form(_ spec: RuleSpec) -> RuleForm {
        RuleForm(title: "Repeat", spec: spec, text: "", error: nil)
    }

    func testTheRuleFormRoundTripsEverySpec() {
        let specs = [
            RuleSpec(freq: .daily, interval: 1, weekdays: [], monthDay: nil, month: nil, end: .never),
            RuleSpec(freq: .weekly, interval: 2, weekdays: [0, 3], monthDay: nil, month: nil, end: .count(count: 5)),
            RuleSpec(freq: .monthly, interval: 1, weekdays: [], monthDay: 15, month: nil, end: .until(date: "2027-06-30")),
            RuleSpec(freq: .yearly, interval: 1, weekdays: [], monthDay: 24, month: 12, end: .never),
        ]
        for spec in specs {
            XCTAssertEqual(form(spec).spec, spec)
            XCTAssertEqual(form(spec).submit, .dialog(.rule(rule: spec)))
        }
    }

    func testEditingTheRuleForm() {
        var f = form(RuleSpec(freq: .daily, interval: 1, weekdays: [], monthDay: nil, month: nil, end: .never))
        XCTAssertEqual(f.unit, "day")
        XCTAssertFalse(f.showsWeekdays)
        f.freq = .weekly
        f.interval = 3
        XCTAssertEqual(f.unit, "weeks")
        XCTAssertTrue(f.showsWeekdays)
        f.toggle(weekday: 4)
        f.toggle(weekday: 0)
        f.toggle(weekday: 4)
        f.toggle(weekday: 6)
        f.end = .count
        f.count = 8
        XCTAssertEqual(f.spec, RuleSpec(freq: .weekly, interval: 3, weekdays: [0, 6], monthDay: nil, month: nil, end: .count(count: 8)))
        // Switching to monthly drops the weekdays and asks for a day of the month.
        f.freq = .monthly
        f.monthDay = 31
        f.end = .until
        f.until = "2027-01-31"
        XCTAssertTrue(f.showsMonthDay)
        XCTAssertFalse(f.showsMonth)
        XCTAssertEqual(f.spec, RuleSpec(freq: .monthly, interval: 3, weekdays: [], monthDay: 31, month: nil, end: .until(date: "2027-01-31")))
        f.freq = .yearly
        f.month = 2
        XCTAssertEqual(f.spec.month, 2)
        XCTAssertEqual(RuleForm.weekdayLabels.count, 7)
        XCTAssertEqual(RuleForm.monthLabels.count, 12)
        // Validation is the core's: out-of-range values go through as typed.
        f.monthDay = 40
        XCTAssertEqual(f.spec.monthDay, 40)
    }

    func testDatesForTheCalendar() {
        XCTAssertEqual(DateDialog.date(year: 2026, month: 1, day: 5), "2026-01-05")
        XCTAssertEqual(DateDialog.components("2026-12-24")?.day, 24)
        XCTAssertNil(DateDialog.components("soon"))
        let dialog = DateDialog(title: "Schedule", selected: nil, today: "2026-12-16", quick: [])
        XCTAssertEqual(dialog.pick("2026-12-20"), .dialog(.date(date: "2026-12-20")))
        let capture = DateDialog(title: "When", selected: nil, today: "2026-12-16", quick: [], capture: true)
        XCTAssertEqual(capture.pick("2026-12-20"), .dialog(.captureWhen(when: .day(date: "2026-12-20"))))
        XCTAssertEqual(dialog.initial, "2026-12-16", "no date yet: the calendar opens on today")
    }

    func testTheProjectFormEditsLocally() throws {
        let light = try Repo.light()
        let noa = ChoiceVm(
            label: "Noa", detail: "noa@example.com", icon: "", color: "pink", enabled: true, checked: false, id: "u-2",
            command: nil, hint: "")
        var model = ProjectFormModel(
            form: ProjectForm(title: "Home", icon: "🏠", color: "green", defaultAssignee: "u-1"),
            colors: Palette.presets, members: [noa], title: "Edit “Home”", unassigned: "Anyone", theme: light)
        XCTAssertEqual(model.assignees.map(\.label), ["Anyone", "Noa"])
        model.form.defaultAssignee = model.assignees[1].id
        XCTAssertEqual(model.submit, .dialog(.project(form: ProjectForm(title: "Home", icon: "🏠", color: "green", defaultAssignee: "u-2"))))
        model.form.title = "House"
        model.form.color = "#123abc"
        model.form.defaultAssignee = model.assignees[0].id
        XCTAssertEqual(model.color(theme: light), RGB(0x12, 0x3a, 0xbc))
        XCTAssertEqual(
            model.submit, .dialog(.project(form: ProjectForm(title: "House", icon: "🏠", color: "#123abc", defaultAssignee: ""))))
        XCTAssertEqual(model.swatches.last?.key, "", "and no colour")
    }

    func testPresetsAndHexColours() {
        XCTAssertEqual(Palette.presets.count, 8)
        for key in Palette.presets {
            XCTAssertNotNil(Palette.color(key, dark: false), key)
            XCTAssertNotEqual(Palette.color(key, dark: false), Palette.color(key, dark: true), "\(key) has a dark variant")
        }
        XCTAssertEqual(Palette.color("blue", dark: false), RGB(0, 122, 255))
        XCTAssertEqual(Palette.color("#A1b2C3", dark: true), RGB(0xa1, 0xb2, 0xc3))
        XCTAssertEqual(RGB(0xa1, 0xb2, 0xc3).hex, "#a1b2c3")
        for invalid in [nil, "", "#12345", "#1234567", "1234567", "#gg0000", "mauve"] as [String?] {
            XCTAssertNil(Palette.color(invalid, dark: false), invalid ?? "nil")
        }
        XCTAssertEqual(Palette.text(on: RGB(255, 204, 0)), .black, "dark text on yellow")
        XCTAssertEqual(Palette.text(on: RGB(0, 122, 255)), .white, "white text on blue")
    }

    func testChipsAndBadges() throws {
        let vm = RowVm(
            row: RowRef(list: .section(id: "s"), item: .task(id: "t")), title: "Pay *rent*", kind: .task, done: false,
            nature: .red, assignee: ChipVm(label: "Noa", short: "N", color: "pink"),
            home: ChipVm(label: "Home › Week", short: "🏠", color: nil), day: "overdue 3d", stashed: true, recurring: true,
            hasDescription: true, checklist: "1/3", focused: false, selected: false, cut: false, draggable: true)
        let row = RowModel(vm, theme: try Repo.light())
        XCTAssertEqual(row.assignee?.color, Palette.color("pink", dark: false))
        XCTAssertEqual(row.assignee?.textColor, Palette.text(on: Palette.color("pink", dark: false)!))
        XCTAssertNil(row.home?.color)
        XCTAssertEqual(row.home?.icon, "🏠")
        XCTAssertNil(row.assignee?.icon, "initials are no icon")
        XCTAssertEqual(row.badges, [.day("overdue 3d", overdue: true), .stashed, .recurring, .description, .checklist("1/3")])
        XCTAssertEqual(row.dragKey, "section:s/task:t")
        XCTAssertFalse(row.muted)
    }

    func testCommandsFromAContextMenuFocusTheRowFirst() {
        let ref = RowRef(list: .stash, item: .task(id: "t"))
        XCTAssertEqual(
            ref.run(.actionMenu),
            [.pointer(.click(row: ref, modifiers: Modifiers(range: false, toggle: false))), .command(command: .actionMenu)])
    }
}
