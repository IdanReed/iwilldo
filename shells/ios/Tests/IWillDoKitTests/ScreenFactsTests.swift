import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// Key presentation facts, one entry per fixture: what each iOS screen must
/// show (and send) for that view model. Every fixture has an entry; a new
/// fixture fails `testEveryFixtureHasFacts` until it gets one.
final class ScreenFactsTests: XCTestCase {
    private static let day16 = "2026-12-16"
    private static let plumber = RowRef(list: .day(date: day16), item: .task(id: "01900000-0000-7000-8000-000000070013"))

    private func screen(_ name: String) throws -> AppScreen { AppScreen(try Repo.view(name)) }

    private func titles(_ list: FlatList) -> [String] { list.rows.map(\.title) }

    private func headers(_ list: FlatList) -> [String] {
        list.items.compactMap { if case .header(let h) = $0 { return h.title } else { return nil } }
    }

    private func choices(_ screen: AppScreen) -> ChooseDialog? {
        if case .choose(let c)? = screen.dialog { return c }
        return nil
    }

    // A fixture's facts.
    private typealias Facts = (AppScreen) throws -> Void

    private lazy var facts: [String: Facts] = [
        "app__loading": { s in
            XCTAssertEqual(s.root, .loading)
            XCTAssertTrue(s.plan.list.items.isEmpty)
        },
        "app__welcome": { s in
            guard case .welcome(let welcome) = s.root else { return XCTFail("welcome") }
            XCTAssertEqual(welcome.signIn, .settings(.signIn))
            XCTAssertNil(welcome.server, "release builds show no server field")
        },
        "app__loaded": { s in
            XCTAssertEqual(s.tab, .plan)
            XCTAssertEqual(s.plan.title, "Today, Wed 16 Dec")
            XCTAssertEqual(self.headers(s.plan.list), ["Overdue", "Wednesday, 16 December"])
            XCTAssertEqual(s.plan.list.row(key: Self.plumber.key)?.focused, true)
            XCTAssertNil(s.toast)
        },
        "app__empty_space": { s in
            XCTAssertEqual(s.sources.entries.map(\.title), ["Inbox", "Stash"])
            XCTAssertEqual(s.sources.lists.rows.map(\.isPlaceholder), [true])
            XCTAssertNil(s.plan.rollOverdue, "nothing is overdue")
            XCTAssertTrue(s.plan.list.rows.allSatisfy(\.isPlaceholder))
        },
        "app__inbox": { s in
            XCTAssertEqual(s.sources.selected, .inbox)
            XCTAssertEqual(s.sources.title, "Inbox")
            XCTAssertEqual(self.titles(s.sources.lists), ["Buy milk", "Call the plumber", "Read *Dune*"])
            XCTAssertEqual(s.sources.lists.rows[0].nature, Palette.color("red", dark: false))
        },
        "app__stash": { s in
            XCTAssertEqual(s.sources.selected, .stash)
            XCTAssertEqual(self.headers(s.sources.lists), ["Stash"])
            XCTAssertEqual(s.sources.lists.rows[1].badges, [.day("Fri 18", overdue: false)])
        },
        "app__project": { s in
            XCTAssertEqual(s.sources.selected, .project(id: "01900000-0000-7000-8000-000000070002"))
            XCTAssertEqual(self.headers(s.sources.lists), ["Week", "Month", "Ideas"])
            XCTAssertEqual(s.sources.lists.rows.first(where: { $0.kind == .template })?.title, "Take out the trash")
            // Sections fold their done rows: Week has one, under its fold.
            XCTAssertTrue(s.sources.lists.items.contains { $0.foldEvent == .pointer(.toggleExpanded(id: "01900000-0000-7000-8000-000000070003")) })
            XCTAssertEqual(s.sources.lists.rows.last?.title, "No tasks")
        },
        "app__plan_today": { s in
            XCTAssertEqual(s.plan.mode, .today)
            XCTAssertEqual(s.plan.title, "Today, Wed 16 Dec")
            // The overdue group above the day, with "Roll to today".
            XCTAssertEqual(self.headers(s.plan.list), ["Overdue", "Wednesday, 16 December"])
            XCTAssertEqual(s.plan.list.rows.first?.title, "Fix the sink")
            XCTAssertEqual(s.plan.rollOverdue, .command(command: .rollOverdue))
            XCTAssertFalse(s.plan.overdueBar)
            XCTAssertFalse(s.plan.steps)
            XCTAssertEqual(s.split.share, 30)
        },
        "app__plan_week": { s in
            XCTAssertEqual(s.plan.title, "14 – 20 Dec 2026")
            XCTAssertEqual(s.plan.days.count, 7)
            XCTAssertEqual(s.plan.period, "week")
            XCTAssertEqual(s.plan.overdue, "1 overdue")
            XCTAssertTrue(s.plan.overdueBar)
            XCTAssertEqual(s.split.share, 40)
        },
        "app__plan_two_weeks": { s in
            XCTAssertEqual(s.plan.title, "14 – 27 Dec 2026")
            XCTAssertEqual(s.plan.columns.map { self.headers($0).first }, ["Monday, 14 December", "Monday, 21 December"])
            XCTAssertEqual(s.split.share, 55)
        },
        "app__plan_month": { s in
            XCTAssertEqual(s.plan.title, "December 2026")
            XCTAssertEqual(s.plan.period, "month")
            XCTAssertEqual(s.plan.month.map { $0.first?.label }, ["30", "7", "14", "21", "28"])
            XCTAssertEqual(s.plan.month[0].map(\.label), ["30", "1 Dec", "2", "3", "4", "5", "6"])
            XCTAssertEqual(s.plan.month[4].map(\.inPeriod), [true, true, true, true, false, false, false])
            XCTAssertEqual(s.plan.month[2].map(\.count), [1, 0, 2, 1, 1, 0, 0])
            XCTAssertEqual(s.plan.month[2][2].spoken, "Wednesday, 16 December, 2 left")
            XCTAssertEqual(s.plan.startId, "header/day:2026-12-16", "a month opens at today")
            XCTAssertEqual(s.split.share, 65)
        },
        "app__plan_next_month": { s in
            XCTAssertEqual(s.plan.title, "January 2027")
            XCTAssertEqual(s.plan.month.first?.map(\.label), ["28", "29", "30", "31", "1 Jan", "2", "3"])
            XCTAssertEqual(s.plan.startId, "header/day:2027-01-01", "its first own day, without today in it")
        },
        "app__project_many_sections": { s in
            XCTAssertEqual(
                self.headers(s.sources.lists), ["Kitchen", "Bathroom", "Bedroom", "Hallway", "Garden", "Garage", "Someday"])
            XCTAssertEqual(s.plan.overdue, "3 overdue")
        },
        "app__project_many_sections_stacked": { s in
            // The stacked split is the desktop's: the sections stay one list.
            XCTAssertEqual(self.headers(s.sources.lists).count, 7)
            XCTAssertEqual(s.sources.stash.map(self.titles), ["Read *Dune*", "Review PR #42"])
        },
        "app__project_stash": { s in
            XCTAssertEqual(self.headers(s.sources.lists), ["Week", "Month", "Ideas"])
            XCTAssertEqual(s.sources.stash.map(self.headers), ["Stash"])
            XCTAssertEqual(s.sources.toggleStash?.label, "Close the stash")
            XCTAssertEqual(s.sources.toggleStash?.event, .command(command: .toggleStash))
        },
        "app__project_stash_stacked": { s in
            XCTAssertEqual(self.headers(s.sources.lists), ["Week", "Month", "Ideas"])
            XCTAssertEqual(s.sources.stash.map(self.titles), ["Read *Dune*", "Review PR #42"])
        },
        "app__stash_column": { s in
            XCTAssertEqual(s.sources.selected, .inbox)
            XCTAssertEqual(s.sources.stash.map(self.titles), ["Read *Dune*", "Review PR #42"])
        },
        "app__plan_next_week": { s in
            XCTAssertEqual(s.plan.title, "21 Dec 2026 – 3 Jan 2027")
            XCTAssertEqual(s.plan.days.first?.date, "2026-12-21")
            XCTAssertEqual(s.plan.thisWeek, .command(command: .thisWeek))
        },
        "app__selection": { s in
            XCTAssertNil(s.selectBar, "a desktop selection isn't select mode")
            XCTAssertEqual(s.plan.list.selection.count, 2)
        },
        "app__clipboard_cut": { s in
            XCTAssertEqual(s.chrome.clipboard, "2 cut")
            XCTAssertEqual(s.plan.list.rows.filter(\.cut).count, 2)
            XCTAssertTrue(s.plan.list.rows.filter(\.cut).allSatisfy(\.muted))
        },
        "app__shared": { s in
            XCTAssertEqual(s.chrome.title, "Home")
            XCTAssertEqual(s.chrome.yours, false)
            XCTAssertTrue(s.chrome.menu.contains { $0.label == "Show yours" && $0.event == Chrome.toggleYours })
            let chips = s.plan.list.rows.compactMap(\.assignee)
            XCTAssertFalse(chips.isEmpty, "assignee chips in a shared space")
            XCTAssertTrue(chips.allSatisfy { $0.color != nil }, "member colours")
        },
        "app__shared_yours": { s in
            XCTAssertEqual(s.chrome.yours, true)
            XCTAssertTrue(s.chrome.menu.contains { $0.label == "Show all" })
            XCTAssertEqual(s.plan.list.rows.first { $0.title == "Prepare slides" }?.assignee?.short, "I")
        },
        "app__toast": { s in
            XCTAssertEqual(s.toast?.message, "Unscheduled 1 task")
            XCTAssertEqual(s.toast?.undo, .command(command: .undo))
            XCTAssertEqual(s.chrome.pending, 1)
            XCTAssertEqual(ShakeUndo.title(s.view.toast), "Undo “Unscheduled 1 task”?")
        },
        "app__tree_collapsed": { s in
            let areas = try XCTUnwrap(s.sources.entries.first { $0.title == "Areas" })
            XCTAssertFalse(areas.expanded)
            XCTAssertEqual(areas.expand, .pointer(.toggleExpanded(id: "01900000-0000-7000-8000-000000070001")))
            XCTAssertFalse(s.sources.entries.contains { $0.title == "Home" })
        },
        "app__zen": { s in
            // Zen is a desktop layout; the phone shows its destinations as ever.
            XCTAssertTrue(s.view.layout.zen)
            XCTAssertEqual(s.tab, .plan)
            XCTAssertEqual(self.headers(s.plan.list), ["Overdue", "Wednesday, 16 December"])
            XCTAssertFalse(s.sources.entries.isEmpty)
        },
        "app__detail_task": { s in
            let d = try XCTUnwrap(s.detail)
            XCTAssertEqual(d.title, "Vacuum")
            XCTAssertEqual(d.checklist.rows.map(\.title), ["Bedroom", "Hallway", "Living room"])
            XCTAssertEqual(d.checklist.rows.map(\.done), [false, false, true])
            XCTAssertTrue(d.checklist.rows.allSatisfy { $0.toggleDone != nil })
        },
        "app__detail_shared": { s in
            let d = try XCTUnwrap(s.detail)
            XCTAssertEqual(d.nature, Palette.color("green", dark: false))
            XCTAssertEqual(d.actions.first { $0.vm.command == .assign }?.enabled, true)
        },
        "app__detail_template": { s in
            let d = try XCTUnwrap(s.detail)
            XCTAssertEqual(d.kind, .template)
            XCTAssertTrue(d.facts.contains { $0.label == "Repeats" && $0.value == "every week on Monday, Thursday" })
            XCTAssertEqual(d.actions.first?.label, "Edit repeat…")
        },
        "app__detail_upcoming": { s in
            let d = try XCTUnwrap(s.detail)
            XCTAssertEqual(d.kind, .upcoming)
            XCTAssertTrue(d.actions.isEmpty, "an occurrence is read-only")
            XCTAssertTrue(d.natureChoices.isEmpty)
        },
        "app__editing_checklist": { s in
            let e = try XCTUnwrap(s.editor)
            XCTAssertEqual(e.kind, .newChecklistItem)
            XCTAssertEqual(e.submitAndNext("Attic"), .edit(.submitAndNext(text: "Attic")))
            XCTAssertNotNil(s.detail, "the editor opens over the detail")
        },
        "app__editing_description": { s in
            let e = try XCTUnwrap(s.editor)
            XCTAssertTrue(e.multiline)
            XCTAssertTrue(e.text.hasPrefix("For **Friday**"))
            XCTAssertNil(e.submitAndNext("x"), "descriptions don't chain")
        },
        "app__editing_error": { s in
            XCTAssertEqual(s.editor?.error, "Title can't be empty")
            XCTAssertEqual(s.editor?.cancel, .edit(.cancel))
        },
        "app__editing_new_project": { s in
            XCTAssertEqual(s.editor?.kind, .newProject)
            XCTAssertEqual(s.editor?.title, "New project")
            XCTAssertEqual(s.editor?.placeholder, "Project name")
        },
        "app__editing_new_task": { s in
            XCTAssertEqual(s.editor?.kind, .newTask)
            XCTAssertEqual(s.editor?.submit("Buy bread"), .edit(.submit(text: "Buy bread")))
            XCTAssertNil(s.editor?.typed("x"), "only the capture editor previews")
        },
        "app__editing_title": { s in
            XCTAssertEqual(s.editor?.text, "Call the plumber")
            XCTAssertEqual(s.editor?.title, "Edit title")
        },
        "capture__empty": { s in
            XCTAssertEqual(s.editor?.kind, .capture)
            XCTAssertEqual(s.editor?.preview, ["Type a task: title @today #project/section !r +stash"])
            XCTAssertTrue(s.sources.entries.isEmpty, "a capture-only process has no sources")
        },
        "capture__preview": { s in
            XCTAssertEqual(s.editor?.preview, ["Task: Call mum", "In: Inbox", "On: Tomorrow"])
            XCTAssertEqual(s.editor?.typed("Call mum @tomorrow"), .dialog(.filter(text: "Call mum @tomorrow")))
        },
        "dialog__capture": { s in
            XCTAssertEqual(s.editor?.kind, .capture)
            XCTAssertEqual(s.editor?.preview?.last, "No project matches “nowhere”; the task goes to the Inbox")
            XCTAssertNil(s.dialog)
        },
        "dialog__actions": { s in
            let c = try XCTUnwrap(self.choices(s))
            XCTAssertEqual(c.title, "Call the plumber")
            XCTAssertTrue(c.choices.contains { $0.label == "Add task after" && $0.enabled })
            XCTAssertNil(c.choices.first { $0.label == "Assign to…" }?.event)
        },
        "dialog__actions_bulk": { s in
            XCTAssertEqual(self.choices(s)?.title, "2 items")
            XCTAssertEqual(self.choices(s)?.choices.first?.label, "Toggle done")
        },
        "dialog__actions_project": { s in
            let c = try XCTUnwrap(self.choices(s))
            XCTAssertEqual(c.title, "Home")
            XCTAssertTrue(c.choices.contains { $0.label.hasPrefix("Edit project") })
        },
        "dialog__assignee": { s in
            let c = try XCTUnwrap(self.choices(s))
            XCTAssertEqual(c.choices.first?.label, "Anyone")
            XCTAssertTrue(c.choices.dropFirst().allSatisfy { $0.color != nil }, "member colours")
            XCTAssertEqual(c.choices.filter(\.checked).count, 1)
        },
        "dialog__confirm_delete": { s in
            guard case .confirm(let c)? = s.dialog else { return XCTFail("confirm") }
            XCTAssertEqual(c.title, "Delete project?")
            XCTAssertTrue(c.destructive)
            XCTAssertEqual(c.confirm, .dialog(.confirm))
            XCTAssertTrue(s.dialog?.isAlert == true)
        },
        "dialog__confirm_sign_out": { s in
            guard case .confirm(let c)? = s.dialog else { return XCTFail("confirm") }
            XCTAssertEqual(c.confirmLabel, "Sign out")
            XCTAssertEqual(s.modalHost, .overlay, "over Settings")
        },
        "dialog__date": { s in
            guard case .date(let d)? = s.dialog else { return XCTFail("date") }
            XCTAssertEqual(d.quick.map(\.label), ["Today", "Tomorrow", "Friday", "Saturday", "Sunday", "Next Monday"])
            XCTAssertEqual(d.pick("2026-12-24"), .dialog(.date(date: "2026-12-24")))
            XCTAssertEqual(d.clear, .dialog(.date(date: nil)))
            XCTAssertEqual(d.initial, "2026-12-16")
        },
        "dialog__project_form": { s in
            guard case .project(let p)? = s.dialog else { return XCTFail("project") }
            XCTAssertEqual(p.form, ProjectForm(title: "Home", icon: "🏠", color: "green", defaultAssignee: ""))
            XCTAssertEqual(p.swatches.count, 9)
            XCTAssertEqual(p.color(dark: false), Palette.color("green", dark: false))
            XCTAssertEqual(p.members.map(\.label), ["Idan", "Noa"])
            XCTAssertEqual(p.submit, .dialog(.project(form: p.form)))
        },
        "dialog__projects": { s in
            let c = try XCTUnwrap(self.choices(s))
            XCTAssertEqual(c.filter, "")
            XCTAssertEqual(c.typed("we"), .dialog(.filter(text: "we")))
            XCTAssertEqual(c.choices.first?.icon, "🏠")
        },
        "dialog__projects_filtered": { s in
            let c = try XCTUnwrap(self.choices(s))
            XCTAssertEqual(c.filter, "web")
            XCTAssertEqual(c.choices.map(\.label), ["Website"])
        },
        "dialog__rule": { s in
            guard case .rule(let r)? = s.dialog else { return XCTFail("rule") }
            XCTAssertEqual(r.freq, .daily)
            XCTAssertEqual(r.text, "every day")
            XCTAssertEqual(r.submit, .dialog(.rule(rule: RuleSpec(freq: .daily, interval: 1, weekdays: [], monthDay: nil, month: nil, end: .never))))
        },
        "dialog__rule_error": { s in
            guard case .rule(let r)? = s.dialog else { return XCTFail("rule") }
            XCTAssertEqual(r.error, "Day of month must be 1 to 31")
            XCTAssertEqual(r.monthDay, 40, "the form keeps what was typed")
        },
        "dialog__schedule_sheet": { s in
            let c = try XCTUnwrap(self.choices(s))
            XCTAssertEqual(c.choices.first?.label, "Today")
            XCTAssertNil(c.choices.first?.event, "already today: disabled")
            XCTAssertEqual(c.choices.last?.label, "Move to project…")
        },
        "dialog__tree_parent": { s in
            let c = try XCTUnwrap(self.choices(s))
            XCTAssertEqual(c.title, "Move to…")
            XCTAssertEqual(c.choices.first?.label, "Top level")
        },
        "mobile__plan": { s in
            XCTAssertEqual(s.tab, .plan)
            XCTAssertEqual(self.headers(s.plan.list).first, "Monday, 14 December")
            XCTAssertEqual(s.plan.list.rows.filter(\.isUpcoming).count, 3)
            XCTAssertEqual(s.plan.list.rows.filter(\.isPlaceholder).first?.title, "Nothing planned")
            let sink = try XCTUnwrap(s.plan.list.rows.first)
            XCTAssertEqual(sink.nature, Palette.color("red", dark: false))
            XCTAssertEqual(sink.home?.label, "Home › Week")
            XCTAssertEqual(sink.swipe, .pointer(.swipe(row: sink.row)))
        },
        "mobile__sources": { s in
            XCTAssertEqual(s.tab, .sources)
            XCTAssertEqual(s.sources.entries.map(\.indent), [0, 0, 0, 1, 1, 0, 1])
            XCTAssertEqual(s.sources.entries.first { $0.title == "Home" }?.overdue, "1")
            XCTAssertEqual(s.sources.selected, .inbox)
            XCTAssertEqual(self.headers(s.sources.lists), ["Inbox"])
            XCTAssertEqual(s.sources.toggleStash?.label, "Open the stash")
            XCTAssertEqual(s.plan.rollOverdue, .command(command: .rollOverdue))
            XCTAssertEqual(s.setTab(.plan), .nav(.setMobileTab(tab: .plan)))
        },
        "mobile__select_mode": { s in
            let bar = try XCTUnwrap(s.selectBar)
            XCTAssertEqual(bar.label, "2 selected")
            XCTAssertTrue(bar.actions.contains { $0.vm.command == .cut && $0.enabled })
            XCTAssertEqual(SelectBar.done, .nav(.selectMode(on: false)))
            // In select mode a tap toggles (the core reads a plain click so).
            let row = try XCTUnwrap(s.plan.list.row(key: Self.plumber.key))
            XCTAssertEqual(row.tap(selectMode: true), .pointer(.click(row: Self.plumber, modifiers: Modifiers(range: false, toggle: false))))
        },
        "mobile__schedule_sheet": { s in
            let c = try XCTUnwrap(self.choices(s))
            XCTAssertEqual(c.title, "Read *Dune*")
            XCTAssertEqual(c.choices.count, 10)
            XCTAssertEqual(c.choices.filter { !$0.enabled }.map(\.label), ["Stash", "Inbox"])
            XCTAssertEqual(c.choices[1].event, .dialog(.choose(index: 1)))
        },
        "mobile__detail": { s in
            let d = try XCTUnwrap(s.detail)
            XCTAssertTrue(s.detailPushed)
            XCTAssertEqual(d.facts.map(\.label), ["Home", "Day", ""])
            XCTAssertEqual(d.checklist.items.first.map { if case .header(let h) = $0 { return h.subtitle } else { return "" } }, "1/3")
            XCTAssertEqual(d.editTitle, [d.vm.row.focusEvent, .command(command: .editTitle)], "refocus the detail's row, then edit")
            XCTAssertEqual(d.actions.last?.destructive, true)
        },
        "overlay__help": { s in
            guard case .help(let h)? = s.overlay else { return XCTFail("help") }
            XCTAssertEqual(h.sections.count, 8)
            XCTAssertTrue(h.sections.contains { $0.rows.contains { $0.label == "Undo" && $0.keys == "u" } })
        },
        "overlay__search": { s in
            guard case .search(let search)? = s.overlay else { return XCTFail("search") }
            XCTAssertEqual(search.query, "p")
            XCTAssertEqual(search.results.first?.title, "Review PR #42")
            XCTAssertEqual(search.open(search.results[0]), .pointer(.activate(row: search.results[0].row)))
            XCTAssertEqual(search.typed("pa"), .nav(.searchQuery(query: "pa")))
            XCTAssertEqual(s.modalHost, .overlay)
        },
        "overlay__search_empty": { s in
            guard case .search(let search)? = s.overlay else { return XCTFail("search") }
            XCTAssertTrue(search.results.isEmpty)
            XCTAssertEqual(search.note, "")
        },
        "overlay__search_no_matches": { s in
            guard case .search(let search)? = s.overlay else { return XCTFail("search") }
            XCTAssertEqual(search.note, "No matches.")
        },
        "overlay__settings": { s in
            guard case .settings(let set)? = s.overlay else { return XCTFail("settings") }
            XCTAssertEqual(set.account, .signedIn(name: "Idan", email: "idan@example.com"))
            XCTAssertEqual(set.accountColor, Palette.color("blue", dark: false))
            XCTAssertEqual(set.members.map(\.chip.label), ["Idan", "Noa"])
            XCTAssertNil(set.members[0].remove, "never the owner")
            XCTAssertEqual(set.members[1].remove, .settings(.removeMember(user: "01900000-0000-7000-8000-0000000000b2")))
            XCTAssertFalse(set.serverEditable, "release builds")
            XCTAssertEqual(set.invite("noa"), .settings(.invite(username: "noa")))
            XCTAssertEqual(set.setTheme(.dark), .settings(.setTheme(theme: .dark)))
        },
        "overlay__trash": { s in
            guard case .trash(let t)? = s.overlay else { return XCTFail("trash") }
            XCTAssertEqual(t.rows.map(\.title), ["Old idea"])
            XCTAssertEqual(t.rows[0].subtitle, "Deleted yesterday · 29 days left")
            let ref = t.rows[0].vm.row
            XCTAssertEqual(t.rows[0].restore, [ref.focusEvent, .command(command: .restoreFromTrash)])
            XCTAssertEqual(t.rows[0].purge, [ref.focusEvent, .command(command: .removeFromList)])
        },
        "overlay__trash_confirm_purge": { s in
            XCTAssertEqual(s.modalHost, .overlay)
            guard case .confirm(let c)? = s.dialog else { return XCTFail("confirm") }
            XCTAssertEqual(c.confirmLabel, "Delete forever")
        },
        "overlay__trash_empty": { s in
            guard case .trash(let t)? = s.overlay else { return XCTFail("trash") }
            XCTAssertTrue(t.isEmpty)
            XCTAssertEqual(t.note, "The trash is empty.")
            XCTAssertEqual(s.toast?.message, "Restored 1 task")
        },
    ]

    func testEveryFixtureHasFacts() throws {
        let names = try Repo.fixtureNames()
        XCTAssertEqual(Set(names).subtracting(facts.keys).sorted(), [], "fixtures without facts")
        XCTAssertEqual(Set(facts.keys).subtracting(names).sorted(), [], "facts without a fixture")
    }

    func testEveryFixturesFacts() throws {
        for (name, check) in facts.sorted(by: { $0.key < $1.key }) {
            guard let view = try? Repo.view(name) else { continue }
            do {
                try check(AppScreen(view))
            } catch {
                XCTFail("\(name): \(error)")
            }
        }
    }
}
