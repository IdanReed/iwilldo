import Foundation

/// The Plan destination (docs/layout.md "Mobile") in the core's four modes.
/// Today, Week and 2 weeks are one continuous list with a header per day,
/// Today with the overdue group above it. Month has the same list under a
/// grid of its days (`month`), or a calendar with titles on a wide pane.
public struct PlanScreen: Hashable {
    public let title: String
    public let mode: PlanMode
    /// The overdue group (Today mode), then every day.
    public let list: FlatList
    /// The list in the columns a wide pane shows: one per week in 2 weeks,
    /// else the one list.
    public let columns: [FlatList]
    /// The days, in order.
    public let days: [DayHeader]
    /// The month's weeks of seven days (Month mode only).
    public let month: [[MonthDay]]
    /// "3 overdue", empty when nothing is.
    public let overdue: String

    public struct DayHeader: Hashable {
        public let date: String
        public let label: String
        public let longLabel: String
        public let isToday: Bool
        public let inPeriod: Bool
    }

    public init(_ plan: PlanVm, theme: Theme) {
        title = plan.title
        mode = plan.mode
        overdue = plan.overdueLabel
        let group = plan.overdue.map { [FlatList.Part(list: $0, header: FlatList.header($0))] } ?? []
        let parts = plan.days.map { day in
            FlatList.Part(
                list: day.list,
                header: ListHeader(
                    list: day.list.list, title: day.longLabel, subtitle: day.list.subtitle,
                    isToday: day.isToday, isPast: day.isPast, acceptsDrops: day.list.acceptsDrops),
                upcoming: day.upcoming)
        }
        list = FlatList(group + parts, theme: theme)
        if plan.mode == .twoWeeks {
            columns = Self.weeks(parts).map { FlatList($0, theme: theme) }
        } else {
            columns = [list]
        }
        days = plan.days.map {
            DayHeader(date: $0.date, label: $0.label, longLabel: $0.longLabel, isToday: $0.isToday, inPeriod: $0.inPeriod)
        }
        month = plan.mode == .month ? Self.weeks(plan.days).map { week in week.map { MonthDay($0, theme: theme) } } : []
    }

    private static func weeks<T>(_ days: [T]) -> [[T]] {
        stride(from: 0, to: days.count, by: 7).map { Array(days[$0..<min($0 + 7, days.count)]) }
    }

    /// The four modes in the order the switch shows them.
    public static let modes: [(mode: PlanMode, label: String)] = [
        (.today, "Today"), (.week, "Week"), (.twoWeeks, "2 weeks"), (.month, "Month"),
    ]

    public func setMode(_ mode: PlanMode) -> Event { .nav(.setPlanMode(mode: mode)) }

    /// Today mode has no other period to go to.
    public var steps: Bool { mode != .today }
    /// What the arrows move by: "week" or "month".
    public var period: String { mode == .month ? "month" : "week" }
    public var previousWeek: Event { .command(command: .prevWeek) }
    public var nextWeek: Event { .command(command: .nextWeek) }
    public var thisWeek: Event { .command(command: .thisWeek) }

    /// Moves every overdue task to today. Nil when nothing is overdue.
    public var rollOverdue: Event? { overdue.isEmpty ? nil : .command(command: .rollOverdue) }
    /// The modes that don't list the overdue tasks say how many there are.
    public var overdueBar: Bool { mode != .today && !overdue.isEmpty }

    /// Changes when the plan shows another period, which starts at its own
    /// scroll position.
    public var periodId: String { "\(mode)/\(days.first?.date ?? "")" }

    /// The header a new period starts at: a month's today, or its first own
    /// day (its first week can begin in the month before). Nil at the top.
    public var startId: String? {
        guard mode == .month, let day = days.first(where: \.isToday) ?? days.first(where: \.inPeriod) else { return nil }
        return headerId(day.date)
    }

    /// The id of a day's header in `list`, to scroll to it.
    public func headerId(_ date: String) -> String { "header/\(ListRef.day(date: date).key)" }

    /// The header to pin over the list: that of the topmost visible item
    /// (`visible` holds the ids of the items on screen, from `onAppear`
    /// / `onDisappear`; a column passes its own). Nil while the header
    /// itself is visible at the top, so the pinned one never doubles it.
    public func pinnedHeader(visible: Set<String>) -> ListHeader? {
        guard let top = list.items.firstIndex(where: { visible.contains($0.id) }) else { return nil }
        if case .header = list.items[top] { return nil }
        for item in list.items[..<top].reversed() {
            if case .header(let header) = item { return header }
        }
        return nil
    }
}

/// One source entry (Inbox, Stash, then the project tree).
public struct EntryModel: Identifiable, Hashable {
    public let vm: SourceEntryVm
    public let color: RGB?

    public init(_ vm: SourceEntryVm, theme: Theme) {
        self.vm = vm
        color = theme.color(vm.color)
    }

    public var id: String { vm.row.key }
    public var title: String { vm.title }
    public var icon: String { vm.icon }
    public var indent: Int { Int(vm.depth) }
    public var isFolder: Bool { vm.isFolder }
    public var selected: Bool { vm.selected }
    public var count: String { vm.count }
    public var overdue: String { vm.overdue }

    /// A tap: a source entry selects its source (`Click`); a folder opens or
    /// closes (`Activate`).
    public var tap: Event {
        vm.source != nil ? vm.row.focusEvent : .pointer(.activate(row: vm.row))
    }

    /// The disclosure control of a folder or a project with sub-projects.
    public var expand: Event? {
        guard vm.hasChildren || vm.isFolder, let id = vm.row.item.treeNodeId else { return nil }
        return .pointer(.toggleExpanded(id: id))
    }

    public var expanded: Bool { vm.expanded }
    public var hasDisclosure: Bool { expand != nil }

    /// Projects and folders can be dragged in the tree; Inbox and Stash
    /// stay put.
    public var movable: Bool {
        switch vm.source {
        case .inbox?, .stash?: return false
        default: return vm.row.item.treeNodeId != nil
        }
    }
}

/// The Sources destination: the entries, then the selected source's lists.
/// A wide window can keep the Stash open under them.
public struct SourcesScreen: Hashable {
    public let entries: [EntryModel]
    public let selected: Source
    public let lists: FlatList
    /// The open Stash beside another source (`CommandId.toggleStash`).
    public let stash: FlatList?

    public init(_ sources: SourcesVm, theme: Theme) {
        entries = sources.entries.map { EntryModel($0, theme: theme) }
        selected = sources.selected
        lists = FlatList(sources.lists.map { FlatList.Part(list: $0, header: FlatList.header($0)) }, theme: theme)
        stash = sources.stash.map { FlatList([FlatList.Part(list: $0, header: FlatList.header($0))], theme: theme) }
    }

    public var title: String {
        entries.first { $0.selected }?.title ?? ""
    }

    /// Opens or closes the Stash beside the source. Nil while the Stash is
    /// the source itself.
    public var toggleStash: (label: String, event: Event)? {
        if selected == .stash { return nil }
        return (stash == nil ? "Open the stash" : "Close the stash", .command(command: .toggleStash))
    }

    /// Moving entry `source` to the gap `destination` (SwiftUI `onMove`):
    /// before the entry that follows the gap, else after the last one. The
    /// core decides what that means for the tree (docs/core.md, Pointer
    /// gestures: tree nodes).
    public func moveEntry(from source: Int, to destination: Int) -> Event? {
        guard entries.indices.contains(source), (0...entries.count).contains(destination),
            entries[source].movable
        else { return nil }
        if destination == source || destination == source + 1 { return nil }
        var others = entries
        let dragged = others.remove(at: source)
        let at = destination > source ? destination - 1 : destination
        let drop: DropAt
        if at < others.count {
            drop = .row(row: others[at].vm.row, edge: .top)
        } else if let last = others.last {
            drop = .row(row: last.vm.row, edge: .bottom)
        } else {
            return nil
        }
        return .pointer(.drop(rows: [dragged.vm.row], at: drop))
    }
}

/// The detail screen of a task, template or upcoming occurrence.
public struct DetailScreen: Hashable {
    public let vm: DetailVm
    public let nature: RGB?
    public let assignee: Chip?
    public let checklist: FlatList
    /// The core's actions the detail's own controls don't already run.
    public let actions: [ActionModel]
    /// The core's nature actions, in its words; an occurrence has none.
    public let natureChoices: [NatureChoice]

    public struct NatureChoice: Hashable, Identifiable {
        public let action: ActionModel
        /// The marker's colour; none for "Clear nature".
        public let color: RGB?
        /// The task's nature now. The core disables its action: the choice
        /// is lit, not dimmed. Clearing is something to do, never a state.
        public let current: Bool

        public var id: String { action.id }
        public var label: String { action.label }
        public var enabled: Bool { action.enabled }
    }

    public init(_ vm: DetailVm, theme: Theme) {
        self.vm = vm
        nature = theme.nature(vm.nature)
        assignee = vm.assignee.map { Chip($0, theme: theme) }
        checklist = FlatList([FlatList.Part(list: vm.checklist, header: FlatList.header(vm.checklist))], theme: theme)
        let all = vm.actions.map(ActionModel.init)
        natureChoices = all.compactMap { action in
            guard let nature = Self.nature(action.vm.command) else { return nil }
            return NatureChoice(
                action: action, color: theme.nature(nature), current: nature != .unknown && vm.nature == nature)
        }
        // The title, the notes and "Add checklist item" are controls of a
        // task's detail; an occurrence's are read-only.
        let inline: [CommandId] = vm.kind == .upcoming ? [] : [.editTitle, .editDescription, .addChecklistItem]
        actions = all.filter { Self.nature($0.vm.command) == nil && !inline.contains($0.vm.command) }
    }

    /// The nature a command sets, or nil for any other.
    private static func nature(_ command: CommandId) -> NatureVm? {
        switch command {
        case .natureRed: return .red
        case .natureGreen: return .green
        case .natureUnknown: return .unknown
        default: return nil
        }
    }

    public var title: String { vm.title }
    /// Markdown.
    public var description: String { vm.description }
    public var hasDescription: Bool { !vm.description.isEmpty }
    public var kind: RowKind { vm.kind }

    /// What the detail shows under the title, in order: (label, value).
    /// Labels are the shell's; values are the core's.
    public var facts: [(label: String, value: String)] {
        var facts: [(String, String)] = [("Home", vm.home)]
        if let day = vm.day { facts.append(("Day", day)) }
        if vm.stashed { facts.append(("Stash", "Stashed")) }
        if let recurrence = vm.recurrence { facts.append(("Repeats", recurrence)) }
        if let chip = vm.assignee { facts.append(("Assignee", chip.label)) }
        if !vm.created.isEmpty { facts.append(("", vm.created)) }
        return facts
    }

    /// The detail's buttons run commands, which act on the focused row. A tap
    /// in the checklist moves the focus to an item, so every button first
    /// focuses the detail's own row again (as opening the detail did), then
    /// runs its command.
    public func run(_ command: CommandId) -> Gesture { vm.row.run(command) }
    public func run(_ action: ActionModel) -> Gesture { run(action.vm.command) }
    /// Nil for a nature the core refuses (the one it has).
    public func set(_ nature: NatureChoice) -> Gesture? { nature.enabled ? run(nature.action) : nil }

    /// Tapping the title edits it; the description, likewise.
    public var editTitle: Gesture { run(.editTitle) }
    public var editDescription: Gesture { run(.editDescription) }
    public var addChecklistItem: Gesture { run(.addChecklistItem) }
}
