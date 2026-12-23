import Foundation

/// A small coloured label: an assignee (member colour, initials) or a home
/// (project colour, icon). The colour is resolved for the theme.
public struct Chip: Hashable {
    public let label: String
    public let short: String
    public let color: RGB?

    public init(_ vm: ChipVm, theme: Theme) {
        label = vm.label
        short = vm.short
        color = theme.color(vm.color)
    }

    /// An icon (an emoji) is shown; a home without one has a dot in its colour.
    public var icon: String? {
        guard let first = short.first, !first.isLetter, !first.isNumber else { return nil }
        return short
    }

    /// The text colour on a filled chip.
    public var textColor: RGB? { color.map(Palette.text(on:)) }
}

/// The small facts a row shows after its title, in this order.
public enum Badge: Hashable {
    /// "Today", "Mon 21", "overdue 3d" (overdue ones are stressed).
    case day(String, overdue: Bool)
    case stashed
    case recurring
    case description
    /// "1/3".
    case checklist(String)
}

/// One row as iOS draws it (`RowVm`), and what its gestures send.
///
/// - A tap on the body is `Activate` (open the detail, add on a placeholder,
///   edit a checklist item, go to a search hit), or, in select mode, a
///   plain `Click`, which the core turns into a toggle.
/// - The round box is `ToggleDone` for that one row.
/// - A swipe on a task opens the core's schedule sheet (`Swipe`).
/// - Rows the core marks `draggable` can be long-pressed and dragged.
public struct RowModel: Identifiable, Hashable {
    public let vm: RowVm
    public let id: String
    public let nature: RGB?
    public let assignee: Chip?
    public let home: Chip?
    public let badges: [Badge]

    public init(_ vm: RowVm, theme: Theme) {
        self.vm = vm
        id = vm.row.key
        nature = theme.nature(vm.nature)
        assignee = vm.assignee.map { Chip($0, theme: theme) }
        home = vm.home.map { Chip($0, theme: theme) }
        var badges: [Badge] = []
        if let day = vm.day { badges.append(.day(day, overdue: day.hasPrefix("overdue"))) }
        if vm.stashed { badges.append(.stashed) }
        if vm.recurring { badges.append(.recurring) }
        if vm.hasDescription { badges.append(.description) }
        if let checklist = vm.checklist { badges.append(.checklist(checklist)) }
        self.badges = badges
    }

    public var row: RowRef { vm.row }
    /// Markdown inline (the view renders light styling).
    public var title: String { vm.title }
    /// What VoiceOver reads for a placeholder without words: a tap adds there.
    public var spoken: String { isPlaceholder && title.isEmpty ? "Add a task" : title }
    public var kind: RowKind { vm.kind }
    public var done: Bool { vm.done }
    public var selected: Bool { vm.selected }
    public var focused: Bool { vm.focused }
    public var cut: Bool { vm.cut }
    public var isPlaceholder: Bool { vm.kind == .placeholder }
    public var isUpcoming: Bool { vm.kind == .upcoming }

    /// Tasks and checklist items have a done box; templates, upcoming
    /// occurrences and placeholders don't.
    public var hasCheckbox: Bool { vm.kind == .task || vm.kind == .checklistItem }
    /// Drawn in the secondary colour: done, upcoming, placeholders, a pending cut.
    public var muted: Bool { vm.done || vm.cut || isUpcoming || isPlaceholder }
    public var strikethrough: Bool { vm.done }
    /// The drag payload, for rows the core lets the user drag.
    public var dragKey: String? { vm.draggable ? id : nil }

    public func tap(selectMode: Bool) -> Event {
        if selectMode && (vm.kind == .task || vm.kind == .template) {
            return .pointer(.click(row: vm.row, modifiers: Modifiers(range: false, toggle: false)))
        }
        return .pointer(.activate(row: vm.row))
    }

    public var toggleDone: Event? {
        hasCheckbox ? .pointer(.toggleDone(row: vm.row)) : nil
    }

    /// Opens the schedule sheet (tasks only).
    public var swipe: Event? {
        vm.kind == .task ? .pointer(.swipe(row: vm.row)) : nil
    }
}

/// A command offered as a button (`ActionVm`).
public struct ActionModel: Identifiable, Hashable {
    public let vm: ActionVm
    public var id: String { "\(vm.command)" }
    public var label: String { vm.label }
    public var enabled: Bool { vm.enabled }
    public var event: Event { .command(command: vm.command) }
    /// Removals are drawn as destructive.
    public var destructive: Bool { vm.command == .trash || vm.command == .removeFromList }

    public init(_ vm: ActionVm) {
        self.vm = vm
    }
}

/// Several events for one gesture, sent in order (a row's context-menu item
/// focuses the row, then runs a command on it, as a click and a key would).
public typealias Gesture = [Event]

extension RowRef {
    /// Focus this row (a plain click: clears the selection).
    public var focusEvent: Event {
        .pointer(.click(row: self, modifiers: Modifiers(range: false, toggle: false)))
    }

    /// Focus the row, then run `command` on it.
    public func run(_ command: CommandId) -> Gesture {
        [focusEvent, .command(command: command)]
    }
}
