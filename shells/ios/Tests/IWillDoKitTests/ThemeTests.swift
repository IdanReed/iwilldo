import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// The core's eight themes as iOS uses them (docs/layout.md §Themes).
final class ThemeTests: XCTestCase {
    func testThereAreEightThemes() throws {
        XCTAssertEqual(try Repo.themes().count, 8)
        XCTAssertEqual(Set(try Repo.themes().map(\.name)).count, 8)
    }

    /// The colours before the core's first view are the core's own.
    func testThePlaceholderWearsTheCoresFirstTheme() throws {
        XCTAssertEqual(ViewModel.placeholder.theme, try Repo.view("app__loading").theme)
    }

    /// Every pair of text and ground the views draw reads at WCAG's 4.5:1.
    func testTextReadsWhereItIsDrawn() throws {
        for t in try Repo.themes() {
            let grounds = [
                ("window", t.window), ("tree", t.tree), ("lists", t.lists), ("plan", t.plan), ("detail", t.detail),
                ("popup", t.popup), ("card", t.card), ("cardSelected", t.cardSelected),
            ]
            for (ground, color) in grounds {
                XCTAssertGreaterThanOrEqual(t.text.contrast(with: color), 4.5, "\(t.name): text on \(ground)")
                XCTAssertGreaterThanOrEqual(t.muted.contrast(with: color), 4.5, "\(t.name): muted on \(ground)")
                // Accent words are never written on a selected block.
                if ground != "cardSelected" {
                    XCTAssertGreaterThanOrEqual(t.accent.contrast(with: color), 4.5, "\(t.name): accent on \(ground)")
                }
                XCTAssertGreaterThanOrEqual(t.danger.contrast(with: color), 4.5, "\(t.name): danger on \(ground)")
            }
            XCTAssertGreaterThanOrEqual(t.onAccent.contrast(with: t.accent), 4.5, "\(t.name): on accent")
            // Markers aren't text: 3:1 on the block they are drawn on.
            for marker in [t.must, t.nice, t.accent] {
                XCTAssertGreaterThanOrEqual(marker.contrast(with: t.card), 3, "\(t.name): \(marker) on a card")
                XCTAssertGreaterThanOrEqual(marker.contrast(with: t.cardSelected), 3, "\(t.name): \(marker) on a selected card")
            }
        }
        // iOS writes on a swipe's buttons in white, whatever the theme.
        for tint in [Palette.swipeSchedule, Palette.swipeDone, Palette.swipeDelete] {
            XCTAssertGreaterThanOrEqual(RGB.white.contrast(with: tint), 4.5)
        }
    }

    func testARowsBlock() throws {
        let t = try Repo.light()
        func row(_ fixture: String, _ match: (RowModel) -> Bool) throws -> RowModel {
            let screen = AppScreen(try Repo.view(fixture))
            return try XCTUnwrap((screen.plan.list.rows + screen.sources.lists.rows).first(where: match), fixture)
        }
        let plain = try row("app__loaded") { !$0.isPlaceholder && !$0.focused && !$0.selected }
        XCTAssertEqual(t.block(plain, focusShown: true), Theme.Block(fill: t.card, ring: nil))
        let focused = try row("app__loaded", \.focused)
        XCTAssertEqual(t.block(focused, focusShown: true).ring, t.accent)
        XCTAssertNil(t.block(focused, focusShown: false).ring)
        let selected = try row("mobile__select_mode", \.selected)
        XCTAssertEqual(t.block(selected, focusShown: false).fill, t.cardSelected)
        let empty = try row("mobile__plan", \.isPlaceholder)
        XCTAssertEqual(t.block(empty, focusShown: true), Theme.Block(fill: nil, ring: nil), "the empty place itself")
    }

    /// A phone has no focus to show, but a paste goes after the focused row.
    func testTheRingShowsWhereAPasteGoes() throws {
        XCTAssertFalse(AppScreen(try Repo.view("app__loaded")).focusShown)
        XCTAssertTrue(AppScreen(try Repo.view("app__clipboard_cut")).focusShown)
    }

    func testTheNatureColoursAreTheThemes() throws {
        for t in try Repo.themes() {
            XCTAssertEqual(t.nature(.red), t.must)
            XCTAssertEqual(t.nature(.green), t.nice)
            XCTAssertNil(t.nature(.unknown), "no marker")
            XCTAssertEqual(t.color("green"), Palette.color("green", dark: t.dark))
        }
    }
}
