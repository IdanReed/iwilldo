import Foundation
import IWillDoCore
import IWillDoTestSupport
import XCTest

/// More matrix rows through the screens' mappings, against the real core:
/// the plan's mode and weeks, redo, unscheduling and moving from the detail
/// and the schedule sheet, templates both ways, project editing, tree
/// order and deletion, purging from the trash.
final class MatrixEndToEndTests: XCTestCase {
    private var dir: TempDir!
    private var databasePath: String { dir.path + "/data/iwilldo.db" }
    private var filesDir: String { dir.path + "/files" }
    private let today = "2026-12-20"

    override func setUp() { dir = TempDir() }
    override func tearDown() { dir.remove() }

    private func launch() -> TestShell {
        XCTAssertFalse(DevTools.seedLocalSpace(databasePath: databasePath, name: "Personal").isEmpty)
        let path = databasePath
        let files = filesDir
        let shell = TestShell { processEffects in
            FfiBridge(databasePath: path, filesDir: files, processEffects: processEffects)
        }
        shell.executor.sync { shell.core.start(filesDir: files, debug: true) }
        XCTAssertTrue(shell.wait { $0.phase == .ready })
        return shell
    }

    private func capture(_ shell: TestShell, _ texts: String...) {
        for text in texts {
            let title = text.components(separatedBy: " @")[0]
            shell.send(.capture(text: text))
            XCTAssertTrue(shell.wait { $0.toast?.message.contains("“\(title)”") == true }, title)
        }
    }

    private func dialogShown(_ shell: TestShell) -> Bool {
        shell.wait { $0.dialog != nil }
    }

    private func choose(_ shell: TestShell, _ prefix: String) throws {
        guard case .choose(let dialog)? = shell.screen.dialog else { return XCTFail("a list dialog, not \(String(describing: shell.view.dialog))") }
        let choice = try XCTUnwrap(dialog.choices.first { $0.label.hasPrefix(prefix) }, "\(prefix) in \(dialog.choices.map(\.label))")
        shell.send(try XCTUnwrap(choice.event, "\(prefix) is enabled"))
    }

    private func newProject(_ shell: TestShell, _ name: String) throws {
        let inbox = try XCTUnwrap(shell.screen.sources.entries.first { $0.title == "Inbox" })
        shell.send(inbox.vm.row.run(.actionMenu))
        XCTAssertTrue(dialogShown(shell))
        try choose(shell, "New project")
        XCTAssertTrue(shell.wait { $0.editing?.kind == .newProject })
        shell.send(try XCTUnwrap(shell.screen.editor).submit(name))
        XCTAssertTrue(shell.wait { $0.sources.entries.contains { $0.title == name } })
    }

    func testThePlansModeAndWeeks() throws {
        let shell = launch()
        defer { shell.close() }
        XCTAssertEqual(shell.screen.plan.title, "14 – 27 Dec 2026")
        shell.send(shell.screen.plan.nextWeek)
        XCTAssertTrue(shell.wait { $0.plan.title == "21 Dec 2026 – 3 Jan 2027" })
        shell.send(shell.screen.plan.thisWeek)
        XCTAssertTrue(shell.wait { $0.plan.title == "14 – 27 Dec 2026" })
        shell.send(shell.screen.plan.setMode(.today))
        XCTAssertTrue(shell.wait { $0.plan.mode == .today && $0.plan.days.count == 1 })
        XCTAssertEqual(shell.screen.plan.days.first?.date, today)
        shell.send(shell.screen.plan.setMode(.week))
        XCTAssertTrue(shell.wait { $0.plan.mode == .week && $0.plan.days.count == 7 })
        XCTAssertEqual(shell.screen.plan.title, "14 – 20 Dec 2026")
        shell.send(shell.screen.plan.setMode(.month))
        XCTAssertTrue(shell.wait { $0.plan.mode == .month && $0.plan.title == "December 2026" })
        XCTAssertEqual(shell.screen.plan.month.count, 5)
        shell.send(shell.screen.plan.nextWeek)
        XCTAssertTrue(shell.wait { $0.plan.title == "January 2027" }, "the arrows move by the mode's period")
        // A tap on a day of the month shows its week.
        let day = try XCTUnwrap(shell.screen.plan.month.flatMap { $0 }.first { $0.date == "2027-01-13" })
        shell.send(day.openWeek)
        XCTAssertTrue(shell.wait { $0.plan.mode == .week && $0.plan.title == "11 – 17 Jan 2027" })
        shell.send(shell.screen.plan.thisWeek)
        shell.send(shell.screen.plan.setMode(.twoWeeks))
        XCTAssertTrue(shell.wait { $0.plan.mode == .twoWeeks && $0.plan.days.count == 14 })
    }

    func testUndoThenRedoFromTheMenu() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "a @today")
        let a = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "a" })
        shell.send(a.row.run(.unschedule))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).isEmpty })
        let undo = try XCTUnwrap(shell.screen.chrome.menu.first { $0.label == "Undo" })
        shell.send(undo.event)
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).map(\.0) == ["a"] })
        let redo = try XCTUnwrap(shell.screen.chrome.menu.first { $0.label == "Redo" })
        shell.send(redo.event)
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).isEmpty })
    }

    func testUnscheduleFromTheDetailAndMoveToAProjectFromTheSheet() throws {
        let shell = launch()
        defer { shell.close() }
        try newProject(shell, "Garden")
        capture(shell, "Plant bulbs @today")
        let row = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "Plant bulbs" })
        // The schedule sheet's "Move to project…" opens the project picker.
        shell.send(try XCTUnwrap(row.swipe))
        XCTAssertTrue(dialogShown(shell))
        try choose(shell, "Move to project")
        XCTAssertTrue(shell.wait { view in
            if case .choose(let title, _, _, _)? = view.dialog { return title.contains("project") || title.contains("Move") }
            return false
        })
        try choose(shell, "Garden")
        let garden = try XCTUnwrap(shell.screen.sources.entries.first { $0.title == "Garden" })
        shell.send(garden.tap)
        XCTAssertTrue(shell.wait { AppScreen($0).sources.lists.rows.contains { $0.title == "Plant bulbs" } })

        // Unschedule from the detail's action.
        let planned = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "Plant bulbs" })
        shell.send(planned.tap(selectMode: false))
        XCTAssertTrue(shell.wait { $0.detail?.title == "Plant bulbs" })
        let detail = try XCTUnwrap(shell.screen.detail)
        let unschedule = try XCTUnwrap(detail.actions.first { $0.vm.command == .unschedule })
        shell.send(detail.run(unschedule))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).isEmpty })
    }

    func testATemplatesRuleIsEditedAndItTurnsBackIntoATask() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "Water the plants @today")
        let row = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "Water the plants" })
        shell.send(row.row.run(.convertToTemplate))
        XCTAssertTrue(dialogShown(shell))
        guard case .rule(let form)? = shell.screen.dialog else { return XCTFail("rule") }
        shell.send(form.submit)
        XCTAssertTrue(shell.wait { $0.dialog == nil })
        shell.send(.nav(.selectSource(source: .inbox)))
        XCTAssertTrue(shell.wait { AppScreen($0).sources.lists.rows.contains { $0.kind == .template } })
        let template = try XCTUnwrap(shell.screen.sources.lists.rows.first { $0.kind == .template })

        // Edit its rule: weekly on Monday and Thursday; the core words it.
        shell.send(template.tap(selectMode: false))
        XCTAssertTrue(shell.wait { $0.detail?.kind == .template })
        let detail = try XCTUnwrap(shell.screen.detail)
        let edit = try XCTUnwrap(detail.actions.first { $0.label.hasPrefix("Edit repeat") })
        shell.send(detail.run(edit))
        XCTAssertTrue(dialogShown(shell))
        guard case .rule(var weekly)? = shell.screen.dialog else { return XCTFail("rule") }
        weekly.freq = .weekly
        weekly.weekdays = [0, 3]
        shell.send(weekly.submit)
        XCTAssertTrue(shell.wait { $0.detail?.recurrence == "every week on Monday, Thursday" }, shell.view.detail?.recurrence ?? "")

        // And back: the action menu's "Convert to task".
        shell.send(AppScreen.back)
        XCTAssertTrue(shell.wait { $0.detail == nil })
        let again = try XCTUnwrap(shell.screen.sources.lists.rows.first { $0.kind == .template })
        shell.send(again.row.run(.actionMenu))
        XCTAssertTrue(dialogShown(shell))
        try choose(shell, "Convert to task")
        XCTAssertTrue(shell.wait { view in
            let rows = AppScreen(view).sources.lists.rows
            return !rows.contains { $0.kind == .template } && rows.contains { $0.title == "Water the plants" }
        })
    }

    func testProjectsAreEditedReorderedAndDeleted() throws {
        let shell = launch()
        defer { shell.close() }
        try newProject(shell, "Garden")
        try newProject(shell, "Attic")

        // Icon and colour through the project form.
        let garden = try XCTUnwrap(shell.screen.sources.entries.first { $0.title == "Garden" })
        shell.send(garden.vm.row.run(.actionMenu))
        XCTAssertTrue(dialogShown(shell))
        try choose(shell, "Edit project")
        XCTAssertTrue(shell.wait { if case .project? = $0.dialog { return true } else { return false } })
        guard case .project(var form)? = shell.screen.dialog else { return XCTFail("project form") }
        form.form.icon = "🌱"
        form.form.color = "green"
        shell.send(form.submit)
        XCTAssertTrue(shell.wait { view in
            AppScreen(view).sources.entries.contains { $0.title == "Garden" && $0.icon == "🌱" && $0.color == Palette.color("green", dark: false) }
        })

        // Reorder: whichever comes second goes first.
        let entries = shell.screen.sources.entries
        let projects = entries.enumerated().filter { $0.element.title == "Garden" || $0.element.title == "Attic" }
        XCTAssertEqual(projects.count, 2)
        let (first, second) = (projects[0], projects[1])
        shell.send(try XCTUnwrap(shell.screen.sources.moveEntry(from: second.offset, to: first.offset)))
        XCTAssertTrue(shell.wait { view in
            let titles = view.sources.entries.map(\.title).filter { $0 == "Garden" || $0 == "Attic" }
            return titles == [second.element.title, first.element.title]
        })

        // Delete Attic: the core asks first.
        let attic = try XCTUnwrap(shell.screen.sources.entries.first { $0.title == "Attic" })
        shell.send(attic.vm.row.run(.removeFromList))
        XCTAssertTrue(shell.wait { if case .confirm? = $0.dialog { return true } else { return false } })
        guard case .confirm(let confirm)? = shell.screen.dialog else { return XCTFail("confirm") }
        XCTAssertTrue(confirm.destructive)
        shell.send(confirm.confirm)
        XCTAssertTrue(shell.wait { !$0.sources.entries.contains { $0.title == "Attic" } })
    }

    func testPurgingFromTheTrashAsksFirst() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "Old idea @today")
        let row = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "Old idea" })
        shell.send(row.row.run(.trash))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).isEmpty })
        shell.send(Chrome.trash)
        XCTAssertTrue(shell.wait { if case .trash? = $0.overlay { return true } else { return false } })
        guard case .trash(let trash)? = shell.screen.overlay else { return XCTFail("trash") }
        shell.send(trash.rows[0].purge)
        XCTAssertTrue(shell.wait { if case .confirm? = $0.dialog { return true } else { return false } })
        XCTAssertEqual(shell.screen.modalHost, .overlay, "the alert comes from the trash's sheet")
        guard case .confirm(let confirm)? = shell.screen.dialog else { return XCTFail("confirm") }
        shell.send(confirm.confirm)
        XCTAssertTrue(shell.wait { view in
            if case .trash(let t)? = AppScreen(view).overlay { return t.isEmpty }
            return false
        })
    }
}
