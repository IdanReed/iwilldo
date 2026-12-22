import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// What a drag means, as the shell reports it: a reorder in one flat list
/// (headers included) becomes one `PointerEvent.Drop` naming the rows by
/// id and where they landed (before the next todo row, after the previous
/// one, or into an empty list). The core decides the rest.
final class ReorderTests: XCTestCase {
    private func id(_ n: String) -> String { "01900000-0000-7000-8000-0000000700\(n)" }
    private func day(_ d: Int) -> ListRef { .day(date: "2026-12-\(d)") }
    private func task(_ d: Int, _ n: String) -> RowRef { RowRef(list: day(d), item: .task(id: id(n))) }

    private var plumber: RowRef { task(16, "13") }
    private var slides: RowRef { task(16, "1e") }
    private var vacuum: RowRef { task(17, "17") }
    private var sink: RowRef { task(14, "15") }

    private func plan(_ fixture: String) throws -> FlatList { AppScreen(try Repo.view(fixture)).plan.list }

    private func index(_ list: FlatList, _ id: String) -> Int {
        list.items.firstIndex { $0.id == id }!
    }

    private func drop(_ rows: [RowRef], _ at: DropAt) -> Event { .pointer(.drop(rows: rows, at: at)) }

    func testTheFlatPlanIsHeadersTodoUpcomingThenDone() throws {
        let list = try plan("mobile__plan")
        let kinds = list.items.prefix(14).map { item -> String in
            switch item {
            case .header(let h): return "# \(h.title.split(separator: ",")[0])"
            case .row(let row, _, let part): return row.isPlaceholder ? "_" : "\(part)"
            case .doneFold: return "fold"
            }
        }
        XCTAssertEqual(
            kinds,
            ["# Monday", "todo", "# Tuesday", "_", "# Wednesday", "todo", "todo", "done", "done", "# Thursday", "todo",
             "upcoming", "# Friday", "todo"])
    }

    func testAMoveWithinADayGoesAfterThePreviousRow() throws {
        let list = try plan("mobile__plan")
        let from = index(list, plumber.key)
        // Down past "Prepare slides" (and past the done rows: they don't count).
        XCTAssertEqual(list.drop(from: from, to: from + 2), drop([plumber], .row(row: slides, edge: .bottom)))
        XCTAssertEqual(list.drop(from: from, to: from + 4), drop([plumber], .row(row: slides, edge: .bottom)))
        // Up above it: before it.
        let s = index(list, slides.key)
        XCTAssertEqual(list.drop(from: s, to: s - 1), drop([slides], .row(row: plumber, edge: .top)))
    }

    func testCrossingAHeaderMovesToThatDay() throws {
        let list = try plan("mobile__plan")
        let from = index(list, plumber.key)
        let thursday = index(list, "header/\(day(17).key)")
        // Just below Thursday's header: before Vacuum.
        XCTAssertEqual(list.drop(from: from, to: thursday + 1), drop([plumber], .row(row: vacuum, edge: .top)))
        // Below Vacuum and Thursday's upcoming occurrence: after Vacuum.
        XCTAssertEqual(list.drop(from: from, to: thursday + 3), drop([plumber], .row(row: vacuum, edge: .bottom)))
        // Up into Monday, below "Fix the sink".
        XCTAssertEqual(list.drop(from: from, to: index(list, sink.key) + 1), drop([plumber], .row(row: sink, edge: .bottom)))
        // Into an empty day (above or below its placeholder): the day, at its top.
        let tuesday = index(list, "header/\(day(15).key)")
        XCTAssertEqual(list.drop(from: from, to: tuesday + 1), drop([plumber], .list(list: day(15), edge: .top)))
        XCTAssertEqual(list.drop(from: from, to: tuesday + 2), drop([plumber], .list(list: day(15), edge: .top)))
    }

    func testWhatCantMoveOrGoesNowhereSendsNothing() throws {
        let list = try plan("mobile__plan")
        let from = index(list, plumber.key)
        XCTAssertNil(list.drop(from: from, to: 0), "above the first header")
        XCTAssertNil(list.drop(from: from, to: from), "where it started")
        XCTAssertNil(list.drop(from: from, to: from + 1), "where it started")
        let upcoming = list.items.firstIndex { $0.row?.isUpcoming == true }!
        XCTAssertNil(list.drop(from: upcoming, to: 0 + 1), "occurrences don't move")
        let placeholder = list.items.firstIndex { $0.row?.isPlaceholder == true }!
        XCTAssertNil(list.drop(from: placeholder, to: list.items.count), "placeholders don't move")
        XCTAssertNil(list.drop(from: 0, to: 5), "headers don't move")
        XCTAssertNil(list.drop(from: from, to: list.items.count + 1), "out of range")
    }

    func testDraggingASelectedRowMovesTheSelection() throws {
        let list = try plan("mobile__select_mode")
        XCTAssertEqual(list.selection, [plumber, slides])
        let thursday = index(list, "header/\(day(17).key)")
        XCTAssertEqual(
            list.drop(from: index(list, plumber.key), to: thursday + 1),
            drop([plumber, slides], .row(row: vacuum, edge: .top)))
        // An unselected row moves alone.
        XCTAssertEqual(
            list.drop(from: index(list, vacuum.key), to: index(list, sink.key)),
            drop([vacuum], .row(row: sink, edge: .top)))
        // A whole-view selection (two panes) can be passed in.
        XCTAssertEqual(
            list.drop(from: index(list, plumber.key), to: thursday + 1, selection: [plumber]),
            drop([plumber], .row(row: vacuum, edge: .top)))
    }

    func testSectionsReorderAcrossHeadersToo() throws {
        let screen = AppScreen(try Repo.view("app__project"))
        let list = screen.sources.lists
        let section = { (n: String) in ListRef.section(id: self.id(n)) }
        let paint = list.rows.first { $0.title == "Paint the fence" }!.row
        let vacuumHere = list.rows.first { $0.title == "Vacuum" }!.row
        let from = list.items.firstIndex { $0.id == paint.key }!
        // Into the empty "Ideas" section.
        XCTAssertEqual(list.drop(from: from, to: list.items.count), drop([paint], .list(list: section("05"), edge: .top)))
        // Vacuum (Week) to the top of Month: before Paint.
        let vacuumAt = list.items.firstIndex { $0.id == vacuumHere.key }!
        XCTAssertEqual(
            list.drop(from: vacuumAt, to: index(list, "header/\(section("04").key)") + 1),
            drop([vacuumHere], .row(row: paint, edge: .top)))
    }

    func testChecklistItemsReorder() throws {
        let detail = try XCTUnwrap(AppScreen(try Repo.view("mobile__detail")).detail)
        let items = detail.checklist.rows.map(\.row)
        XCTAssertEqual(detail.checklist.drop(from: 1, to: 4), drop([items[0]], .row(row: items[2], edge: .bottom)))
        XCTAssertEqual(detail.checklist.drop(from: 3, to: 1), drop([items[2]], .row(row: items[0], edge: .top)))
    }

    func testTreeEntriesMoveBeforeTheNextOrAfterTheLast() throws {
        let sources = AppScreen(try Repo.view("mobile__sources")).sources
        let rows = sources.entries.map(\.vm.row)
        // Work above Home.
        XCTAssertEqual(sources.moveEntry(from: 4, to: 3), drop([rows[4]], .row(row: rows[3], edge: .top)))
        // Home to the very end: after Website.
        XCTAssertEqual(sources.moveEntry(from: 3, to: 7), drop([rows[3]], .row(row: rows[6], edge: .bottom)))
        // Inbox and Stash stay put.
        for fixed in 0..<2 {
            XCTAssertFalse(sources.entries[fixed].movable)
            XCTAssertNil(sources.moveEntry(from: fixed, to: 7))
        }
    }

    func testCrossPaneDropsByPayload() throws {
        let view = try Repo.view("mobile__plan")
        let index = RowIndex(view)
        let payload = DragPayload.encode(plumber.key)
        XCTAssertEqual(DragPayload.decode(payload), plumber.key)
        XCTAssertNil(DragPayload.decode("Buy milk"), "text from another app")
        XCTAssertEqual(index.drop(payload: payload, on: .header(day(18))), drop([plumber], .list(list: day(18), edge: .top)))
        XCTAssertEqual(
            index.drop(payload: payload, on: .row(vacuum, edge: .bottom)), drop([plumber], .row(row: vacuum, edge: .bottom)))
        // Onto a source entry (Stash): the core moves it to that source.
        let stash = AppScreen(view).sources.entries[1].vm.row
        XCTAssertEqual(index.drop(payload: payload, on: .row(stash, edge: .top)), drop([plumber], .row(row: stash, edge: .top)))
        XCTAssertNil(index.drop(payload: payload, on: .row(plumber, edge: .top)), "onto itself")
        XCTAssertNil(index.drop(payload: "Buy milk", on: .header(day(18))))
        let upcoming = view.plan.days[3].upcoming[0].row
        XCTAssertNil(index.drop(payload: DragPayload.encode(upcoming.key), on: .header(day(18))), "not draggable")

        XCTAssertEqual(DropTarget.edge(y: 10, height: 44), .top)
        XCTAssertEqual(DropTarget.edge(y: 30, height: 44), .bottom)
    }

    func testADropOnADayOfTheMonthGoesToItsEnd() throws {
        let view = try Repo.view("app__plan_month")
        let index = RowIndex(view)
        let payload = DragPayload.encode(plumber.key)
        XCTAssertEqual(index.drop(payload: payload, on: .day(day(17))), drop([plumber], .list(list: day(17), edge: .bottom)))
        // A day of the month before takes it too.
        let before = ListRef.day(date: "2026-11-30")
        XCTAssertEqual(index.drop(payload: payload, on: .day(before)), drop([plumber], .list(list: before, edge: .bottom)))
        XCTAssertNil(index.drop(payload: payload, on: .day(day(16))), "back on its own day")
        // A project's task from the other pane is planned there.
        let paint = try XCTUnwrap(view.sources.lists.flatMap(\.rows).first { $0.title == "Paint the fence" }).row
        XCTAssertEqual(
            index.drop(payload: DragPayload.encode(paint.key), on: .day(day(17))), drop([paint], .list(list: day(17), edge: .bottom)))
    }

    func testASelectionGoesToADayOfTheMonthTogether() throws {
        let index = RowIndex(try Repo.view("mobile__select_mode"))
        let payload = DragPayload.encode(slides.key)
        XCTAssertEqual(index.drop(payload: payload, on: .day(day(17))), drop([plumber, slides], .list(list: day(17), edge: .bottom)))
        XCTAssertNil(index.drop(payload: payload, on: .day(day(16))), "all of it is there already")
    }

    func testTheOverdueGroupAndTheOpenStashAreDraggedToADay() throws {
        let today = try Repo.view("app__plan_today")
        let sink = try XCTUnwrap(today.plan.overdue?.rows.first).row
        XCTAssertEqual(sink.list, .overdue)
        XCTAssertEqual(
            RowIndex(today).drop(payload: DragPayload.encode(sink.key), on: .header(day(16))), drop([sink], .list(list: day(16), edge: .top)))
        // In the plan's own list: below today's header, before its first task.
        let list = AppScreen(today).plan.list
        XCTAssertEqual(
            list.drop(from: self.index(list, sink.key), to: self.index(list, "header/\(day(16).key)") + 1),
            drop([sink], .row(row: plumber, edge: .top)))

        let stash = try Repo.view("app__project_stash")
        let review = try XCTUnwrap(stash.sources.stash?.rows.first { $0.title == "Review PR #42" }).row
        XCTAssertEqual(
            RowIndex(stash).drop(payload: DragPayload.encode(review.key), on: .header(day(18))),
            drop([review], .list(list: day(18), edge: .top)))
    }

    func testTheSelectionAcrossTheWholeView() throws {
        let index = RowIndex(try Repo.view("mobile__select_mode"))
        XCTAssertEqual(index.selection, [plumber, slides])
        XCTAssertEqual(
            index.drop(payload: DragPayload.encode(slides.key), on: .header(day(18))),
            drop([plumber, slides], .list(list: day(18), edge: .top)))
    }

    func testThePinnedHeaderFollowsTheTopRow() throws {
        let plan = AppScreen(try Repo.view("mobile__plan")).plan
        let items = plan.list.items
        let vacuumAt = index(plan.list, vacuum.key)
        XCTAssertEqual(plan.pinnedHeader(visible: Set(items[vacuumAt...].prefix(8).map(\.id)))?.title, "Thursday, 17 December")
        // Thursday's own header on top: nothing pinned over it.
        XCTAssertNil(plan.pinnedHeader(visible: Set(items[(vacuumAt - 1)...].prefix(8).map(\.id))))
    }
}
