import Foundation

/// The Plan destination (PLAN §5, Mobile): two weeks as one continuous list
/// with a header per day, or Today alone; the week and mode switches.
public struct PlanScreen: Hashable {
    public let title: String
    public let mode: PlanMode
    public let list: FlatList
    /// Day dates in order, for the pinned header.
    public let days: [DayHeader]

    public struct DayHeader: Hashable {
        public let date: String
        public let label: String
        public let longLabel: String
        public let isToday: Bool
    }

    public init(_ plan: PlanVm, dark: Bool) {
        title = plan.title
        mode = plan.mode
        list = FlatList(
            plan.days.map { day in
                FlatList.Part(
                    list: day.list,
                    header: ListHeader(
                        list: day.list.list, title: day.longLabel, subtitle: day.list.subtitle,
                        isToday: day.isToday, isPast: day.isPast, acceptsDrops: day.list.acceptsDrops),
                    upcoming: day.upcoming)
            }, dark: dark)
        days = plan.days.map { DayHeader(date: $0.date, label: $0.label, longLabel: $0.longLabel, isToday: $0.isToday) }
    }

    public var twoWeeks: Bool { mode == .twoWeeks }

    /// The mode switch: two weeks ⇄ today.
    public var toggleMode: Event { .nav(.setPlanMode(mode: mode == .twoWeeks ? .today : .twoWeeks)) }
    public var previousWeek: Event { .command(command: .prevWeek) }
    public var nextWeek: Event { .command(command: .nextWeek) }
    public var thisWeek: Event { .command(command: .thisWeek) }

    /// The header to pin over the list: the day of the topmost visible item
    /// (`visible` holds the ids of the items on screen, from `onAppear`
    /// / `onDisappear`). Nil while the day's own header is visible at the
    /// top, so the pinned one never doubles it.
    public func pinnedHeader(visible: Set<String>) -> DayHeader? {
        guard let top = list.items.firstIndex(where: { visible.contains($0.id) }) else { return nil }
        if case .header = list.items[top] { return nil }
        var i = top
        while i >= 0 {
            if case .header(let header) = list.items[i], case .day(let date) = header.list {
                return days.first { $0.date == date }
            }
            i -= 1
        }
        return nil
    }
}

/// One source entry (Today, Inbox, Stash, then the project tree).
public struct EntryModel: Identifiable, Hashable {
    public let vm: SourceEntryVm
    public let color: RGB?

    public init(_ vm: SourceEntryVm, dark: Bool) {
        self.vm = vm
        color = Palette.color(vm.color, dark: dark)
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

    /// Projects and folders can be dragged in the tree; Today, Inbox and
    /// Stash stay put.
    public var movable: Bool {
        switch vm.source {
        case .today?, .inbox?, .stash?: return false
        default: return vm.row.item.treeNodeId != nil
        }
    }
}

/// The Sources destination: the entries, then the selected source's lists.
public struct SourcesScreen: Hashable {
    public let entries: [EntryModel]
    public let selected: Source
    public let lists: FlatList
    /// The Today source's overdue group, if it has one ("Roll overdue to
    /// today" moves it all).
    public let hasOverdue: Bool

    public init(_ sources: SourcesVm, dark: Bool) {
        entries = sources.entries.map { EntryModel($0, dark: dark) }
        selected = sources.selected
        lists = FlatList(sources.lists.map { FlatList.Part(list: $0, header: FlatList.header($0)) }, dark: dark)
        hasOverdue = sources.lists.contains { $0.list == .overdue && !$0.rows.allSatisfy { $0.kind == .placeholder } }
    }

    public var title: String {
        entries.first { $0.selected }?.title ?? ""
    }

    public var rollOverdue: Event? { hasOverdue ? .command(command: .rollOverdue) : nil }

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
    public let actions: [ActionModel]

    public init(_ vm: DetailVm, dark: Bool) {
        self.vm = vm
        nature = Palette.nature(vm.nature, dark: dark)
        assignee = vm.assignee.map { Chip($0, dark: dark) }
        checklist = FlatList([FlatList.Part(list: vm.checklist, header: FlatList.header(vm.checklist))], dark: dark)
        actions = vm.actions.map(ActionModel.init)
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

    /// Tapping the title edits it; the description, likewise.
    public var editTitle: Gesture { run(.editTitle) }
    public var editDescription: Gesture { run(.editDescription) }
    public var addChecklistItem: Gesture { run(.addChecklistItem) }

    /// The nature picker (tasks and templates): must, nice, none. The
    /// labels are the core's help labels for the same commands.
    public var natureChoices: [(label: String, nature: NatureVm, gesture: Gesture)] {
        guard vm.kind == .task || vm.kind == .template else { return [] }
        return [
            ("Must do", .red, run(.natureRed)),
            ("Nice to do", .green, run(.natureGreen)),
            ("Clear nature", .unknown, run(.natureUnknown)),
        ]
    }
}
