import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// Every fixture through every screen's mapping (PLAN §7: each iOS screen
/// renders `fixtures/viewmodels/` in a Linux test). Three layers:
///
/// 1. The digest: a text picture of what the SwiftUI views draw, kept per
///    fixture in `Tests/Screens/<fixture>.txt`. A changed fixture or mapping
///    fails here until the new digest is reviewed and written
///    (`UPDATE_IOS_SCREENS=1 nix run .#swift-linux-test`).
/// 2. Invariants every mapped screen keeps (ids, gestures, layers).
/// 3. Key facts per fixture (`ScreenFactsTests`).
final class ScreenTests: XCTestCase {
    static let screens = Repo.shell.appendingPathComponent("Tests/Screens")

    func testEveryFixtureMatchesItsScreenDigest() throws {
        let update = ProcessInfo.processInfo.environment["UPDATE_IOS_SCREENS"] == "1"
        let names = try Repo.fixtureNames()
        var written: [String] = []
        for name in names {
            let digest = ScreenDigest.render(AppScreen(try Repo.view(name)))
            let file = Self.screens.appendingPathComponent("\(name).txt")
            let old = try? String(contentsOf: file, encoding: .utf8)
            if old == digest { continue }
            if update {
                try FileManager.default.createDirectory(at: Self.screens, withIntermediateDirectories: true)
                try digest.write(to: file, atomically: true, encoding: .utf8)
                written.append(name)
            } else {
                XCTFail("\(name): the screen digest changed (review, then UPDATE_IOS_SCREENS=1):\n\(digest)")
            }
        }
        // Digests of fixtures that no longer exist.
        let kept = Set(names.map { "\($0).txt" })
        for stale in (try? FileManager.default.contentsOfDirectory(atPath: Self.screens.path)) ?? []
        where stale.hasSuffix(".txt") && !kept.contains(stale) {
            if update {
                try FileManager.default.removeItem(at: Self.screens.appendingPathComponent(stale))
            } else {
                XCTFail("\(stale): a digest without a fixture")
            }
        }
        if !written.isEmpty { print("wrote \(written.count) screen digests: \(written)") }
    }

    func testEveryFixtureMapsConsistently() throws {
        for name in try Repo.fixtureNames() {
            let view = try Repo.view(name)
            let screen = AppScreen(view)
            checkLayers(name, view, screen)
            checkList(name, screen.plan.list, selectMode: screen.selectMode)
            for column in screen.plan.columns { checkList(name, column, selectMode: screen.selectMode) }
            checkList(name, screen.sources.lists, selectMode: screen.selectMode)
            if let stash = screen.sources.stash { checkList(name, stash, selectMode: screen.selectMode) }
            if let detail = screen.detail { checkList(name, detail.checklist, selectMode: false) }
            checkPlan(name, view, screen.plan)
            checkSources(name, view, screen.sources)
            checkActions(name, screen)
            checkDialog(name, screen)
        }
    }

    // MARK: invariants

    private func checkLayers(_ name: String, _ view: ViewModel, _ screen: AppScreen) {
        switch view.phase {
        case .loading: XCTAssertEqual(screen.root, .loading, name)
        case .welcome: XCTAssertEqual(screen.root, .welcome(WelcomeModel(view)), name)
        case .ready: XCTAssertEqual(screen.root, .ready, name)
        }
        XCTAssertEqual(screen.tab, view.layout.mobileTab, name)
        XCTAssertEqual(screen.detailPushed, view.detail != nil, name)
        XCTAssertEqual(screen.overlay == nil, view.overlay == nil, name)
        XCTAssertEqual(screen.modalHost, view.overlay != nil ? .overlay : .root, name)
        XCTAssertEqual(screen.editor == nil, view.editing == nil, name)
        // The capture preview belongs to the editor, every other dialog is its own.
        if case .capture? = view.dialog {
            XCTAssertNil(screen.dialog, name)
            XCTAssertNotNil(screen.editor?.preview, name)
        } else {
            XCTAssertEqual(screen.dialog == nil, view.dialog == nil, name)
        }
        XCTAssertEqual(screen.selectBar != nil, view.layout.selectMode, name)
        XCTAssertEqual(screen.toast?.message, view.toast?.message, name)
        XCTAssertEqual(screen.toast?.undo != nil, view.toast?.undo ?? false, name)
        XCTAssertEqual(screen.chrome.yours != nil, view.space?.shared ?? false, name)
    }

    private func checkList(_ name: String, _ list: FlatList, selectMode: Bool) {
        let ids = list.items.map(\.id)
        XCTAssertEqual(Set(ids).count, ids.count, "\(name): ids are unique within a list")
        for (i, item) in list.items.enumerated() {
            // Nothing moves onto itself or above the first header.
            XCTAssertNil(list.drop(from: i, to: i), "\(name) #\(i)")
            XCTAssertNil(list.drop(from: i, to: i + 1), "\(name) #\(i)")
            XCTAssertNil(list.drop(from: i, to: 0), "\(name) #\(i)")
            guard case .row(let row, _, _) = item else {
                XCTAssertNil(list.drop(from: i, to: list.items.count), "\(name): only rows move")
                continue
            }
            XCTAssertEqual(row.id, row.row.key, name)
            XCTAssertEqual(list.row(key: row.id), row, name)
            switch row.tap(selectMode: selectMode) {
            case .pointer(.activate(let ref)):
                XCTAssertEqual(ref, row.row, name)
                XCTAssertFalse(selectMode && (row.kind == .task || row.kind == .template), "\(name): select mode taps toggle")
            case .pointer(.click(let ref, let modifiers)):
                XCTAssertEqual(ref, row.row, name)
                XCTAssertTrue(selectMode, name)
                XCTAssertEqual(modifiers, Modifiers(range: false, toggle: false), name)
            default:
                XCTFail("\(name): a tap is Activate or Click")
            }
            XCTAssertEqual(row.toggleDone != nil, row.kind == .task || row.kind == .checklistItem, name)
            XCTAssertEqual(row.swipe != nil, row.kind == .task, name)
            XCTAssertEqual(row.dragKey != nil, row.vm.draggable, name)
            if row.dragKey == nil {
                XCTAssertNil(list.drop(from: i, to: list.items.count), "\(name): \(row.title) can't be dragged")
            } else if let event = list.drop(from: i, to: list.items.count) {
                // Dragged to the very end: after the last list's last todo
                // row, or into it when it has none.
                guard case .pointer(.drop(let rows, let at)) = event else { return XCTFail(name) }
                XCTAssertTrue(rows.contains(row.row), name)
                switch at {
                case .row(_, let edge): XCTAssertEqual(edge, .bottom, name)
                case .list(_, let edge): XCTAssertEqual(edge, .top, name)
                case .project: XCTFail(name)
                }
            }
        }
    }

    private func checkPlan(_ name: String, _ view: ViewModel, _ plan: PlanScreen) {
        let headers = plan.list.items.filter { if case .header = $0 { return true } else { return false } }
        XCTAssertEqual(headers.count, view.plan.days.count + (view.plan.overdue == nil ? 0 : 1), name)
        let rows = view.plan.days.reduce(view.plan.overdue?.rows.count ?? 0) { $0 + $1.list.rows.count + $1.upcoming.count + $1.list.done.count }
        XCTAssertEqual(plan.list.rows.count, rows, "\(name): days don't fold")
        XCTAssertEqual(plan.days.map(\.longLabel), view.plan.days.map(\.longLabel), name)
        XCTAssertNil(plan.pinnedHeader(visible: []), name)
        if let first = plan.list.items.first {
            XCTAssertNil(plan.pinnedHeader(visible: [first.id]), "\(name): its own header is showing")
        }
        if plan.list.items.count > 1 {
            XCTAssertEqual(
                plan.pinnedHeader(visible: [plan.list.items[1].id])?.list,
                view.plan.overdue?.list ?? view.plan.days.first?.list.list, name)
        }
        for choice in PlanScreen.modes {
            XCTAssertEqual(plan.setMode(choice.mode), .nav(.setPlanMode(mode: choice.mode)), name)
        }
        XCTAssertEqual(plan.steps, view.plan.mode != .today, name)
        // The overdue tasks roll from every mode: from their group, or from
        // the bar in the modes that don't list them.
        XCTAssertEqual(plan.rollOverdue != nil, !view.plan.overdueLabel.isEmpty, name)
        XCTAssertEqual(plan.overdueBar, plan.rollOverdue != nil && view.plan.overdue == nil, name)
        // The columns and the month's weeks hold every day once, in order.
        XCTAssertEqual(plan.columns.flatMap(\.items), plan.list.items, name)
        XCTAssertEqual(plan.columns.count, view.plan.mode == .twoWeeks ? 2 : 1, name)
        XCTAssertEqual(plan.month.flatMap { $0 }.map(\.date), view.plan.mode == .month ? view.plan.days.map(\.date) : [], name)
        XCTAssertTrue(plan.month.allSatisfy { $0.count == 7 }, name)
        for day in plan.days {
            XCTAssertTrue(plan.list.items.contains { $0.id == plan.headerId(day.date) }, "\(name): \(day.date) can be scrolled to")
        }
    }

    private func checkSources(_ name: String, _ view: ViewModel, _ sources: SourcesScreen) {
        XCTAssertEqual(sources.entries.count, view.sources.entries.count, name)
        for (i, entry) in sources.entries.enumerated() {
            if entry.vm.source != nil {
                XCTAssertEqual(entry.tap, .pointer(.click(row: entry.vm.row, modifiers: Modifiers(range: false, toggle: false))), name)
            } else {
                XCTAssertEqual(entry.tap, .pointer(.activate(row: entry.vm.row)), name)
            }
            XCTAssertNil(sources.moveEntry(from: i, to: i), name)
            XCTAssertNil(sources.moveEntry(from: i, to: i + 1), name)
            if !entry.movable {
                XCTAssertNil(sources.moveEntry(from: i, to: sources.entries.count), name)
            }
        }
        let total = view.sources.lists.reduce(0) {
            $0 + $1.rows.count + (($1.list.sectionId != nil && $1.doneFolded) ? 0 : $1.done.count)
        }
        XCTAssertEqual(sources.lists.rows.count, total, "\(name): folded sections hide their done rows")
        XCTAssertEqual(sources.stash == nil, view.sources.stash == nil, name)
        XCTAssertEqual(sources.toggleStash == nil, view.sources.selected == .stash, name)
    }

    private func checkActions(_ name: String, _ screen: AppScreen) {
        for action in screen.selectBar?.actions ?? [] {
            XCTAssertEqual(action.event, .command(command: action.vm.command), name)
        }
        if let detail = screen.detail {
            // Every action of the core shows, and none twice.
            let shown = detail.actions.map(\.vm.command) + detail.natureChoices.map(\.action.vm.command)
            XCTAssertEqual(Set(shown).count, shown.count, name)
            let own: Set<CommandId> = detail.kind == .upcoming ? [] : [.editTitle, .editDescription, .addChecklistItem]
            XCTAssertEqual(Set(shown), Set(detail.vm.actions.map(\.command)).subtracting(own), name)
            XCTAssertTrue(detail.natureChoices.allSatisfy { $0.enabled || $0.current || detail.vm.nature == .unknown }, name)
            // The detail's buttons act on its own row, whatever has the focus.
            for action in detail.actions {
                XCTAssertEqual(detail.run(action), [detail.vm.row.focusEvent, .command(command: action.vm.command)], name)
            }
        }
    }

    private func checkDialog(_ name: String, _ screen: AppScreen) {
        guard case .choose(let choose)? = screen.dialog else { return }
        for choice in choose.choices {
            XCTAssertEqual(choice.event, choice.enabled ? .dialog(.choose(index: UInt32(choice.index))) : nil, name)
        }
        XCTAssertEqual(choose.choices.filter(\.highlighted).count, choose.choices.isEmpty ? 0 : 1, name)
    }
}
