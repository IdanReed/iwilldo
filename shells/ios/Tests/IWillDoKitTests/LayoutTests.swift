import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// The wide window's split and the month's days: the numbers the SwiftUI
/// views draw with (docs/layout.md "Mobile").
final class LayoutTests: XCTestCase {
    private func screen(_ fixture: String) throws -> AppScreen { AppScreen(try Repo.view(fixture)) }

    func testThePlanHasTheCoresShareOnTheRight() throws {
        let split = try screen("app__plan_two_weeks").split
        XCTAssertEqual(split.planWidth(total: 1000), 550)
        XCTAssertEqual(split.planWidth(total: 1000, wanted: 480), 480, "while the divider is dragged")
        // Both sides keep their least width; the plan wins when neither fits.
        XCTAssertEqual(split.planWidth(total: 1000, wanted: 900), 1000 - Split.divider - Split.minSources)
        XCTAssertEqual(split.planWidth(total: 1000, wanted: 100), Split.minPlan)
        XCTAssertEqual(split.planWidth(total: 500), Split.minPlan)
    }

    func testLettingGoOfTheDividerSetsTheShare() throws {
        let split = try screen("app__plan_two_weeks").split
        XCTAssertEqual(split.release(width: 400, total: 1000), .nav(.setPlanShare(percent: 40)))
        XCTAssertEqual(split.release(width: 950, total: 1000), .nav(.setPlanShare(percent: 85)))
        XCTAssertNil(split.release(width: 550, total: 1000), "where it was")
        XCTAssertNil(split.release(width: 550, total: 0), "no window yet")
        XCTAssertEqual(Split.reset, .command(command: .resetSplit))
    }

    func testAMonthsDayShowsWhatFits() throws {
        let plan = try screen("app__plan_month").plan
        let wednesday = try XCTUnwrap(plan.month.flatMap { $0 }.first(where: \.isToday))
        XCTAssertEqual(wednesday.rows.prefix(2).map(\.title), ["Call the plumber", "Prepare slides"])
        let all = wednesday.rows.count
        XCTAssertGreaterThan(all, 2, "the done ones come last")
        XCTAssertTrue(wednesday.rows.last?.done == true)
        XCTAssertEqual(wednesday.shown(lines: all).rows.count, all)
        XCTAssertEqual(wednesday.shown(lines: all).more, 0)
        XCTAssertEqual(wednesday.shown(lines: 2).rows.map(\.title), ["Call the plumber"])
        XCTAssertEqual(wednesday.shown(lines: 2).more, all - 1)
        XCTAssertTrue(wednesday.shown(lines: 0).rows.isEmpty)
        // An empty day has no placeholder in its cell.
        let tuesday = plan.month[2][1]
        XCTAssertEqual(tuesday.count, 0)
        XCTAssertTrue(tuesday.rows.isEmpty)
        XCTAssertEqual(tuesday.spoken, "Tuesday, 15 December")
        XCTAssertEqual(tuesday.openWeek, [.nav(.setPlanMode(mode: .week)), .nav(.showWeek(date: "2026-12-15"))])
    }

    func testOnlyAMonthStartsInTheMiddle() throws {
        XCTAssertNil(try screen("app__plan_two_weeks").plan.startId)
        XCTAssertNil(try screen("app__plan_today").plan.startId)
        XCTAssertNotEqual(try screen("app__plan_month").plan.periodId, try screen("app__plan_next_month").plan.periodId)
    }

    func testTheModesInOrder() {
        XCTAssertEqual(PlanScreen.modes.map(\.label), ["Today", "Week", "2 weeks", "Month"])
        XCTAssertEqual(PlanScreen.modes.map(\.mode), [.today, .week, .twoWeeks, .month])
    }
}
