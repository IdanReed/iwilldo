import Foundation
import IWillDoCore
import IWillDoTestSupport
import XCTest

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The matrix rows driven through the screens' own mappings against the
/// real core (iwilldo-ffi over `DeviceStore`): every gesture below is what a
/// SwiftUI view sends from `AppScreen`, and every check reads `AppScreen`.
/// Noon UTC, Sunday 2026-12-20; the plan shows 14 – 27 December.
final class ScreensEndToEndTests: XCTestCase {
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

    private func launch(seed: Bool = true, widgets: WidgetsHandler = WidgetsHandler()) -> TestShell {
        if seed { XCTAssertFalse(DevTools.seedLocalSpace(databasePath: databasePath, name: "Personal").isEmpty) }
        let path = databasePath
        let files = filesDir
        let shell = TestShell(widgets: widgets) { processEffects in
            FfiBridge(databasePath: path, filesDir: files, processEffects: processEffects)
        }
        shell.executor.sync { shell.core.start(filesDir: files, debug: true) }
        XCTAssertTrue(shell.wait { $0.phase != .loading })
        return shell
    }

    private func capture(_ shell: TestShell, _ texts: String...) {
        for text in texts {
            let title = text.components(separatedBy: " @")[0].components(separatedBy: " +")[0]
            shell.send(.capture(text: text))
            XCTAssertTrue(shell.wait { $0.toast?.message.contains("“\(title)”") == true }, title)
        }
    }

    private func titles(_ shell: TestShell, on date: String) -> [String] {
        shell.view.tasks(on: date).map(\.0)
    }

    private func planIndex(_ shell: TestShell, _ title: String, on date: String) -> Int? {
        shell.screen.plan.list.items.firstIndex { $0.row?.title == title && $0.row?.row.list == .day(date: date) }
    }

    private func headerIndex(_ shell: TestShell, _ date: String) -> Int {
        shell.screen.plan.list.items.firstIndex { $0.id == "header/day:\(date)" }!
    }

    private func choose(_ shell: TestShell, _ label: String) throws {
        guard case .choose(let dialog)? = shell.screen.dialog else { return XCTFail("a list dialog") }
        let choice = try XCTUnwrap(dialog.choices.first { $0.label == label }, label)
        shell.send(try XCTUnwrap(choice.event, "\(label) is enabled"))
    }

    // MARK: Plan: drag across a day header

    func testDraggingPastADayHeaderMovesTheTaskToThatDay() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "a @today", "b @today", "x @tomorrow", "y @tomorrow")
        let b = try XCTUnwrap(planIndex(shell, "b", on: today))
        let x = try XCTUnwrap(planIndex(shell, "x", on: tomorrow))
        // b dropped in the gap below x: one gesture, one event.
        let drop = try XCTUnwrap(shell.screen.plan.list.drop(from: b, to: x + 1))
        shell.send(drop)
        XCTAssertTrue(shell.wait { $0.tasks(on: self.tomorrow).map(\.0) == ["x", "b", "y"] })
        XCTAssertEqual(titles(shell, on: today), ["a"])
        XCTAssertNotNil(shell.screen.toast?.undo, "a move offers Undo")

        // Into an empty day, through its header.
        let a = try XCTUnwrap(planIndex(shell, "a", on: today))
        let empty = headerIndex(shell, "2026-12-23")
        shell.send(try XCTUnwrap(shell.screen.plan.list.drop(from: a, to: empty + 1)))
        XCTAssertTrue(shell.wait { $0.tasks(on: "2026-12-23").map(\.0) == ["a"] })

        // The snackbar's Undo puts it back.
        shell.send(try XCTUnwrap(shell.screen.toast?.undo))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).map(\.0) == ["a"] })
    }

    // MARK: Plan: a drop on a day of the month, and the divider

    func testADropOnADayOfTheMonthPlansTheTask() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "Read Dune +stash", "x @2026-12-24")
        shell.send(shell.screen.plan.setMode(.month))
        XCTAssertTrue(shell.wait { $0.plan.mode == .month })
        shell.send(try XCTUnwrap(shell.screen.sources.toggleStash).event)
        XCTAssertTrue(shell.wait { $0.sources.stash?.rows.map(\.title) == ["Read Dune"] })

        // From the stash beside the source onto the 24th: after x.
        let row = try XCTUnwrap(shell.screen.sources.stash?.rows.first)
        let payload = DragPayload.encode(try XCTUnwrap(row.dragKey))
        shell.send(try XCTUnwrap(shell.screen.rowIndex.drop(payload: payload, on: .day(.day(date: "2026-12-24")))))
        XCTAssertTrue(shell.wait { $0.tasks(on: "2026-12-24").map(\.0) == ["x", "Read Dune"] })
        XCTAssertNotNil(shell.screen.toast?.undo)

        // From day to day.
        let x = try XCTUnwrap(shell.screen.plan.month.flatMap { $0 }.flatMap(\.rows).first { $0.title == "x" })
        let again = DragPayload.encode(try XCTUnwrap(x.dragKey))
        shell.send(try XCTUnwrap(shell.screen.rowIndex.drop(payload: again, on: .day(.day(date: "2026-12-02")))))
        XCTAssertTrue(shell.wait { $0.tasks(on: "2026-12-02").map(\.0) == ["x"] })
        XCTAssertEqual(titles(shell, on: "2026-12-24"), ["Read Dune"])
    }

    func testTheDividerKeepsAShareForEachMode() throws {
        let shell = launch()
        defer { shell.close() }
        let own = shell.screen.split.share
        shell.send(try XCTUnwrap(shell.screen.split.release(width: 700, total: 1000)))
        XCTAssertTrue(shell.wait { $0.layout.planShare == 70 })
        shell.send(shell.screen.plan.setMode(.week))
        XCTAssertTrue(shell.wait { $0.plan.mode == .week && $0.layout.planShare == 40 })
        shell.send(shell.screen.plan.setMode(.twoWeeks))
        XCTAssertTrue(shell.wait { $0.layout.planShare == 70 })
        shell.send(Split.reset)
        XCTAssertTrue(shell.wait { Int($0.layout.planShare) == own })
    }

    // MARK: the schedule sheet

    func testASwipeOpensTheScheduleSheetAndAChoiceMovesTheTask() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "Read Dune +stash")
        shell.send(.nav(.selectSource(source: .stash)))
        XCTAssertTrue(shell.wait { $0.sources.selected == .stash })
        let row = try XCTUnwrap(shell.screen.sources.lists.rows.first { $0.title == "Read Dune" })
        shell.send(try XCTUnwrap(row.swipe))
        XCTAssertTrue(shell.wait { if case .choose? = $0.dialog { return true } else { return false } })
        guard case .choose(let sheet)? = shell.screen.dialog else { return XCTFail("the schedule sheet") }
        XCTAssertEqual(sheet.title, "Read Dune")
        XCTAssertTrue(sheet.choices.contains { $0.label == "Pick date…" })
        try choose(shell, "Tomorrow")
        XCTAssertTrue(shell.wait { $0.tasks(on: self.tomorrow).map(\.0) == ["Read Dune"] })
        XCTAssertNil(shell.screen.dialog)
    }

    // MARK: select mode and bulk actions

    func testSelectModeTapsToggleAndTheBarRunsOnTheSelection() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "a @today", "b @today", "c @today")
        shell.send(Chrome.select)
        XCTAssertTrue(shell.wait { $0.layout.selectMode })
        for title in ["a", "c"] {
            let row = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == title })
            shell.send(row.tap(selectMode: true))
        }
        XCTAssertTrue(shell.wait { $0.selection.count == 2 })
        let bar = try XCTUnwrap(shell.screen.selectBar)
        XCTAssertEqual(bar.label, "2 selected")
        let stash = try XCTUnwrap(bar.actions.first { $0.vm.command == .stash && $0.enabled })
        shell.send(stash.event)
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).map(\.0) == ["b"] }, "stashing a day row unschedules it")
        shell.send(.nav(.selectSource(source: .stash)))
        XCTAssertTrue(shell.wait { Set($0.listed.map(\.0)) == ["a", "c"] })
        // Shake (or the menu): undo.
        shell.send(ShakeUndo.undo)
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).map(\.0) == ["a", "b", "c"] })
        shell.send(SelectBar.done)
        XCTAssertTrue(shell.wait { !$0.layout.selectMode })
    }

    func testCopyAndPasteFromAContextMenu() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "a @today", "b @tomorrow")
        let a = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "a" })
        shell.send(a.row.run(.cut))
        XCTAssertTrue(shell.wait { $0.selection.clipboard != nil })
        XCTAssertEqual(shell.screen.chrome.clipboard, "1 cut")
        let b = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "b" })
        shell.send(b.row.run(.paste))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.tomorrow).map(\.0) == ["b", "a"] })
    }

    // MARK: create, edit, complete, nature, checklists

    func testQuickAddPreviewsAndCreates() throws {
        let shell = launch()
        defer { shell.close() }
        shell.send(Chrome.quickAdd)
        XCTAssertTrue(shell.wait { $0.editing?.kind == .capture })
        let editor = try XCTUnwrap(shell.screen.editor)
        shell.send(try XCTUnwrap(editor.typed("Call mum @tomorrow !r")))
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.preview?.contains("On: Tomorrow") == true })
        shell.send(editor.submit("Call mum @tomorrow !r"))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.tomorrow).map(\.0) == ["Call mum"] })
        XCTAssertNil(shell.screen.editor)
        XCTAssertEqual(shell.screen.plan.list.rows.first { $0.title == "Call mum" }?.nature, shell.screen.theme.must)
    }

    func testTheCaptureSheetTakesADayAndAPlaceByTaps() throws {
        let shell = launch()
        defer { shell.close() }
        // A project to choose.
        shell.send(shell.screen.sources.entries[0].vm.row.run(.actionMenu))
        XCTAssertTrue(shell.wait { $0.dialog != nil })
        try choose(shell, "New project")
        XCTAssertTrue(shell.wait { $0.editing?.kind == .newProject })
        shell.send(try XCTUnwrap(shell.screen.editor).submit("House"))
        XCTAssertTrue(shell.wait { $0.sources.entries.contains { $0.title == "House" } })

        shell.send(Chrome.quickAdd)
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.sheet != nil })
        func sheet() throws -> CaptureSheetModel { try XCTUnwrap(shell.screen.editor?.sheet) }
        // Without a name the core says so, at the name's field; typing clears it.
        XCTAssertEqual(shell.screen.editor?.submitDimmed, true)
        shell.send(try XCTUnwrap(shell.screen.editor).submit(""))
        XCTAssertTrue(shell.wait { $0.editing?.error != nil })
        shell.send(try XCTUnwrap(shell.screen.editor?.typed("Paint the door")))
        XCTAssertTrue(shell.wait { $0.editing?.error == nil && AppScreen($0).editor?.submitDimmed == false })

        // Another day… opens the calendar, and back closes only that.
        let another = try XCTUnwrap(try sheet().when.first { $0.label == "Another day…" })
        shell.send(another.event)
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.sheet?.picker != nil })
        shell.send(AppScreen.back)
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.sheet.map { $0.picker == nil } == true })
        shell.send(another.event)
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.sheet?.picker != nil })
        shell.send(try XCTUnwrap(try sheet().picker).pick("2026-12-24"))
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.sheet?.when.first(where: \.checked)?.label == "Thu 24 Dec" })

        // Where: narrowed by typing, chosen by a tap.
        shell.send(try sheet().typed(filter: "hou"))
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.sheet?.filter == "hou" })
        let place = try XCTUnwrap(try sheet().groups.flatMap(\.places).first)
        XCTAssertTrue(place.label.hasPrefix("House"), place.label)
        shell.send(place.event)
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.sheet?.place == place.label })

        shell.send(try XCTUnwrap(shell.screen.editor).submit("Paint the door"))
        XCTAssertTrue(shell.wait { $0.editing == nil && $0.tasks(on: "2026-12-24").map(\.0) == ["Paint the door"] })
        let row = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "Paint the door" })
        XCTAssertEqual(row.home?.label, place.label)
    }

    func testAShareLeavesAnOpenCaptureSheetAlone() throws {
        let shell = launch()
        defer { shell.close() }
        shell.send(Chrome.quickAdd)
        XCTAssertTrue(shell.wait { AppScreen($0).editor?.sheet != nil })
        let tomorrow = try XCTUnwrap(shell.screen.editor?.sheet?.when.first { $0.label == "Tomorrow" })
        shell.send(tomorrow.event)
        shell.send(.capture(text: "Shared @today"))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).map(\.0) == ["Shared"] })
        XCTAssertEqual(shell.screen.editor?.sheet?.when.first(where: \.checked)?.label, "Tomorrow")
        shell.send(try XCTUnwrap(shell.screen.editor).submit("Mine"))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.tomorrow).map(\.0) == ["Mine"] })
    }

    func testRevokingATokenAsksFirst() throws {
        let shell = launch()
        defer { shell.close() }
        shell.send(Chrome.settings)
        XCTAssertTrue(shell.wait { $0.overlay != nil })
        guard case .settings(let settings)? = shell.screen.overlay else { return XCTFail("settings") }
        let token = TokenVm(agent: "01900000-0000-7000-8000-0000000000c1", name: "Claude", created: "")
        shell.send(settings.revoke(token))
        XCTAssertTrue(shell.wait { $0.dialog != nil })
        guard case .confirm(let confirm)? = shell.screen.dialog else { return XCTFail("a confirmation") }
        XCTAssertEqual(confirm.confirmLabel, "Revoke")
        XCTAssertTrue(confirm.destructive)
        XCTAssertEqual(shell.screen.modalHost, .overlay, "over Settings")
        shell.send(confirm.cancel)
        XCTAssertTrue(shell.wait { $0.dialog == nil })
        XCTAssertNotNil(shell.view.overlay)
    }

    func testChoosingAThemeChangesTheColoursAndTheWidgets() throws {
        let store = WidgetStore(container: dir.url)
        let widgets = WidgetsHandler(store: store)
        let shell = launch(widgets: widgets)
        defer { shell.close() }
        shell.send(Chrome.settings)
        XCTAssertTrue(shell.wait { $0.overlay != nil })
        guard case .settings(let settings)? = shell.screen.overlay else { return XCTFail("settings") }
        for option in settings.palettes.flatMap(\.choices) {
            shell.send(option.event)
            XCTAssertTrue(shell.wait { $0.theme.name == option.id }, option.label)
            // The tile showed the very colours the app now wears.
            XCTAssertEqual(shell.screen.theme.plan, option.theme.plan, option.label)
            XCTAssertEqual(shell.screen.theme.text, option.theme.text, option.label)
            widgets.theme(shell.view)
            XCTAssertEqual(store.readTheme()?.current.name, option.id)
        }
    }

    func testTheDetailEditsTitleNatureAndChecklist() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "Vacuum @today")
        let row = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "Vacuum" })
        shell.send(row.tap(selectMode: false))
        XCTAssertTrue(shell.wait { $0.detail?.title == "Vacuum" })
        var detail = try XCTUnwrap(shell.screen.detail)

        shell.send(detail.editTitle)
        XCTAssertTrue(shell.wait { $0.editing?.kind == .title })
        shell.send(try XCTUnwrap(shell.screen.editor).submit("Vacuum upstairs"))
        XCTAssertTrue(shell.wait { $0.detail?.title == "Vacuum upstairs" })

        detail = try XCTUnwrap(shell.screen.detail)
        shell.send(try XCTUnwrap(detail.set(detail.natureChoices[0])))
        XCTAssertTrue(shell.wait { $0.detail?.nature == .red })

        shell.send(detail.addChecklistItem)
        XCTAssertTrue(shell.wait { $0.editing?.kind == .newChecklistItem })
        let item = try XCTUnwrap(shell.screen.editor)
        shell.send(try XCTUnwrap(item.submitAndNext("Bedroom")))
        XCTAssertTrue(shell.wait { $0.editing?.kind == .newChecklistItem && $0.detail?.checklist.rows.count == 1 })
        shell.send(try XCTUnwrap(shell.screen.editor).submit("Hallway"))
        XCTAssertTrue(shell.wait { $0.detail?.checklist.rows.map(\.title) == ["Bedroom", "Hallway"] })

        // Reorder: Hallway above Bedroom.
        detail = try XCTUnwrap(shell.screen.detail)
        let hallway = try XCTUnwrap(detail.checklist.items.firstIndex { $0.row?.title == "Hallway" })
        shell.send(try XCTUnwrap(detail.checklist.drop(from: hallway, to: 1)))
        XCTAssertTrue(shell.wait { $0.detail?.checklist.rows.map(\.title) == ["Hallway", "Bedroom"] })
        // Tick Hallway: done items go last ("1/2").
        detail = try XCTUnwrap(shell.screen.detail)
        shell.send(try XCTUnwrap(detail.checklist.rows[0].toggleDone))
        XCTAssertTrue(shell.wait { view in
            view.detail?.checklist.rows.map { "\($0.title) \($0.done)" } == ["Bedroom false", "Hallway true"]
                && view.detail?.checklist.subtitle == "1/2"
        })

        // Done from the detail's action, then back.
        detail = try XCTUnwrap(shell.screen.detail)
        let done = try XCTUnwrap(detail.actions.first { $0.vm.command == .toggleDone })
        shell.send(detail.run(done))
        XCTAssertTrue(shell.wait { $0.detail?.done == true })
        shell.send(AppScreen.back)
        XCTAssertTrue(shell.wait { $0.detail == nil })
    }

    // MARK: recurring templates

    func testConvertingATaskToATemplateThroughTheRuleForm() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "Take out the trash @today")
        let row = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "Take out the trash" })
        shell.send(row.row.run(.convertToTemplate))
        XCTAssertTrue(shell.wait { if case .rule? = $0.dialog { return true } else { return false } })
        guard case .rule(var form)? = shell.screen.dialog else { return XCTFail("the rule form") }
        form.freq = .weekly
        form.weekdays = [0, 3]
        shell.send(form.submit)
        XCTAssertTrue(shell.wait { $0.dialog == nil })
        shell.send(.nav(.selectSource(source: .inbox)))
        XCTAssertTrue(shell.wait { view in
            AppScreen(view).sources.lists.rows.contains { $0.kind == .template && $0.title == "Take out the trash" }
        })
        // Upcoming occurrences show in the plan, read-only.
        let upcoming = try XCTUnwrap(shell.screen.plan.list.rows.first(where: \.isUpcoming))
        XCTAssertNil(upcoming.dragKey)
        // One's detail leads to the template.
        shell.send(upcoming.tap(selectMode: false))
        XCTAssertTrue(shell.wait { $0.detail?.kind == .upcoming })
        let detail = try XCTUnwrap(shell.screen.detail)
        shell.send(detail.run(try XCTUnwrap(detail.actions.first { $0.label == "Go to template" })))
        XCTAssertTrue(shell.wait { $0.detail?.kind == .template && $0.detail?.title == "Take out the trash" })
    }

    // MARK: search and trash

    func testSearchGoesToTheTaskAndTheTrashRestores() throws {
        let shell = launch()
        defer { shell.close() }
        capture(shell, "Paint the fence", "Pay rent @today")
        shell.send(Chrome.search)
        XCTAssertTrue(shell.wait { if case .search? = $0.overlay { return true } else { return false } })
        guard case .search(let search)? = shell.screen.overlay else { return XCTFail("search") }
        shell.send(search.typed("pai"))
        XCTAssertTrue(shell.wait { view in
            if case .search(let s)? = AppScreen(view).overlay { return s.results.map(\.title) == ["Paint the fence"] }
            return false
        })
        XCTAssertEqual(shell.screen.modalHost, .overlay)
        shell.send(OverlayModel.close)
        XCTAssertTrue(shell.wait { $0.overlay == nil })

        let rent = try XCTUnwrap(shell.screen.plan.list.rows.first { $0.title == "Pay rent" })
        shell.send(rent.row.run(.trash))
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).isEmpty })
        shell.send(Chrome.trash)
        XCTAssertTrue(shell.wait { view in
            if case .trash(let t)? = AppScreen(view).overlay { return t.rows.map(\.title) == ["Pay rent"] }
            return false
        })
        guard case .trash(let trash)? = shell.screen.overlay else { return XCTFail("trash") }
        shell.send(trash.rows[0].restore)
        XCTAssertTrue(shell.wait { view in
            if case .trash(let t)? = AppScreen(view).overlay { return t.isEmpty }
            return false
        })
        shell.send(OverlayModel.close)
        XCTAssertTrue(shell.wait { $0.tasks(on: self.today).map(\.0) == ["Pay rent"] })
    }

    // MARK: sources: the tree

    func testSourcesSelectAndProjectsComeFromTheActionMenu() throws {
        let shell = launch()
        defer { shell.close() }
        shell.send(shell.screen.setTab(.sources))
        XCTAssertTrue(shell.wait { $0.layout.mobileTab == .sources })
        let inbox = try XCTUnwrap(shell.screen.sources.entries.first { $0.title == "Inbox" })
        shell.send(inbox.tap)
        XCTAssertTrue(shell.wait { $0.sources.selected == .inbox })
        // The inbox entry's action menu offers a new project.
        shell.send(inbox.vm.row.run(.actionMenu))
        XCTAssertTrue(shell.wait { if case .choose? = $0.dialog { return true } else { return false } })
        guard case .choose(let menu)? = shell.screen.dialog else { return XCTFail("menu") }
        let newProject = try XCTUnwrap(menu.choices.first { $0.label.hasPrefix("New project") && $0.enabled }, "\(menu.choices.map(\.label))")
        shell.send(try XCTUnwrap(newProject.event))
        XCTAssertTrue(shell.wait { $0.editing?.kind == .newProject })
        shell.send(try XCTUnwrap(shell.screen.editor).submit("Garden"))
        XCTAssertTrue(shell.wait { $0.sources.entries.contains { $0.title == "Garden" } })
    }

    // MARK: the Today widget and quick capture from outside

    func testTheWidgetPayloadFollowsTodaysList() throws {
        let store = WidgetStore(container: dir.url.appendingPathComponent("group"))
        let shell = launch(widgets: WidgetsHandler(store: store))
        defer { shell.close() }
        capture(shell, "Buy milk @today", "Later @tomorrow")
        XCTAssertTrue(shell.executor.wait { store.read()?.rows.map(\.title) == ["Buy milk"] })
        let model = TodayWidgetModel(try XCTUnwrap(store.read()), theme: .fallback)
        XCTAssertTrue(model.title.hasPrefix("Today"), model.title)
        // A widget's add button opens quick capture.
        shell.send(DeepLink.capture.events)
        XCTAssertTrue(shell.wait { $0.editing?.kind == .capture })
    }

    func testSharedTextIsCapturedOnForeground() throws {
        let queue = CaptureQueue(container: dir.url.appendingPathComponent("group"))
        try queue.enqueue(try XCTUnwrap(CaptureQueue.line(text: "Read this", url: "https://example.com/a")))
        let shell = launch()
        defer { shell.close() }
        shell.executor.sync {
            Lifecycle(systemDark: false, captures: queue) { shell.core.update($0) }.foreground(systemDark: false)
        }
        shell.send(.nav(.selectSource(source: .inbox)))
        XCTAssertTrue(shell.wait { $0.listed.map(\.0) == ["Read this https://example.com/a"] })
    }

    // MARK: settings, theme, background sync

    func testSettingsAndTheme() throws {
        let shell = launch()
        defer { shell.close() }
        shell.send(Chrome.settings)
        XCTAssertTrue(shell.wait { if case .settings? = $0.overlay { return true } else { return false } })
        guard case .settings(let settings)? = shell.screen.overlay else { return XCTFail("settings") }
        XCTAssertEqual(settings.account, .signedOut)
        XCTAssertTrue(settings.serverEditable, "a debug build")
        shell.send(settings.setTheme(.dark))
        XCTAssertTrue(shell.wait { $0.theme.dark && $0.theme.choice == .dark })
        XCTAssertTrue(shell.screen.dark)
    }

    func testABackgroundRefreshWhileSignedOutHasNothingToDo() {
        let shell = launch()
        defer { shell.close() }
        var result: Bool?
        shell.executor.sync { BackgroundSync(core: shell.core).run { result = $0 } }
        XCTAssertTrue(shell.executor.wait { result == true })
    }
}
