import Foundation

/// The open editor (`EditingVm`): a text field seeded with the core's text.
/// The typed text stays here until it is submitted.
public struct EditorModel: Hashable {
    public let vm: EditingVm
    /// The quick-add preview (`DialogVm::Capture`), for the capture editor.
    public let preview: [String]?

    public init(_ vm: EditingVm, dialog: DialogVm?) {
        self.vm = vm
        if case .capture(let preview)? = dialog { self.preview = preview } else { preview = nil }
    }

    public var kind: EditKind { vm.kind }
    public var text: String { vm.text }
    public var placeholder: String { vm.placeholder }
    public var multiline: Bool { vm.multiline }
    public var error: String? { vm.error }

    /// The sheet's title (the shell's words for each kind).
    public var title: String {
        switch vm.kind {
        case .title: return "Edit title"
        case .description: return "Description"
        case .newTask: return "New task"
        case .checklistItem: return "Checklist item"
        case .newChecklistItem: return "New checklist item"
        case .treeTitle: return "Rename"
        case .newSection: return "New section"
        case .newFolder: return "New folder"
        case .newProject: return "New project"
        case .capture: return "Quick add"
        }
    }

    public func submit(_ text: String) -> Event { .edit(.submit(text: text)) }

    /// "Save and next" chains another editor of the same kind (new tasks
    /// and checklist items).
    public var chains: Bool {
        vm.kind == .newTask || vm.kind == .checklistItem || vm.kind == .newChecklistItem
    }

    public func submitAndNext(_ text: String) -> Event? {
        chains ? .edit(.submitAndNext(text: text)) : nil
    }

    public var cancel: Event { .edit(.cancel) }

    /// Every keystroke of the capture editor updates the core's preview.
    public func typed(_ text: String) -> Event? {
        vm.kind == .capture ? .dialog(.filter(text: text)) : nil
    }
}

/// A row of a list dialog.
public struct ChoiceRow: Identifiable, Hashable {
    public let index: Int
    public let vm: ChoiceVm
    public let color: RGB?
    public let highlighted: Bool

    public var id: Int { index }
    public var label: String { vm.label }
    public var detail: String { vm.detail }
    public var icon: String { vm.icon }
    public var enabled: Bool { vm.enabled }
    public var checked: Bool { vm.checked }

    /// Disabled choices send nothing (the core would ignore them anyway).
    public var event: Event? { vm.enabled ? .dialog(.choose(index: UInt32(index))) : nil }
}

/// The core's dialogs as iOS presents them.
public enum DialogModel: Hashable {
    /// The date picker: quick dates, a calendar, Clear.
    case date(DateDialog)
    /// A list (project picker, action menu, assignee list, the schedule
    /// sheet, "Move to…").
    case choose(ChooseDialog)
    case rule(RuleForm)
    case project(ProjectFormModel)
    case confirm(ConfirmDialog)

    /// Nil for no dialog, and for the capture preview (part of the editor).
    public init?(_ vm: DialogVm?, dark: Bool) {
        switch vm {
        case nil, .capture?: return nil
        case .date(let title, let selected, let today, let quick, _)?:
            self = .date(DateDialog(title: title, selected: selected, today: today, quick: quick))
        case .choose(let title, let filter, let choices, let highlighted)?:
            self = .choose(
                ChooseDialog(
                    title: title, filter: filter,
                    choices: choices.enumerated().map {
                        ChoiceRow(
                            index: $0.offset, vm: $0.element, color: Palette.color($0.element.color, dark: dark),
                            highlighted: $0.offset == Int(highlighted))
                    }))
        case .rule(let title, let rule, let text, let error)?:
            self = .rule(RuleForm(title: title, spec: rule, text: text, error: error))
        case .project(let form, let colors, let members)?:
            self = .project(ProjectFormModel(form: form, colors: colors, members: members, dark: dark))
        case .confirm(let title, let message, let confirm, let destructive)?:
            self = .confirm(ConfirmDialog(title: title, message: message, confirmLabel: confirm, destructive: destructive))
        }
    }

    /// Dismissing a dialog (swipe down, Cancel) cancels it.
    public static let cancel: Event = .dialog(.cancel)

    /// Confirmations are alerts; everything else is a sheet.
    public var isAlert: Bool {
        if case .confirm = self { return true }
        return false
    }
}

public struct DateDialog: Hashable {
    public let title: String
    public let selected: String?
    public let today: String
    public let quick: [DateChoiceVm]

    public init(title: String, selected: String?, today: String, quick: [DateChoiceVm]) {
        self.title = title
        self.selected = selected
        self.today = today
        self.quick = quick
    }

    public func pick(_ date: String) -> Event { .dialog(.date(date: date)) }
    public var clear: Event { .dialog(.date(date: nil)) }
    /// The calendar's starting day.
    public var initial: String { selected ?? today }

    /// `YYYY-MM-DD` of a calendar day (the picker's `DateComponents`).
    public static func date(year: Int, month: Int, day: Int) -> String {
        String(format: "%04d-%02d-%02d", year, month, day)
    }

    /// The (year, month, day) of `YYYY-MM-DD`, to seed the calendar.
    public static func components(_ date: String) -> (year: Int, month: Int, day: Int)? {
        let parts = date.split(separator: "-").compactMap { Int($0) }
        guard parts.count == 3 else { return nil }
        return (parts[0], parts[1], parts[2])
    }
}

public struct ChooseDialog: Hashable {
    public let title: String
    /// Non-nil when the list filters as the user types.
    public let filter: String?
    public let choices: [ChoiceRow]

    public var filters: Bool { filter != nil }

    public func typed(_ text: String) -> Event? { filters ? .dialog(.filter(text: text)) : nil }
}

public struct ConfirmDialog: Hashable {
    public let title: String
    public let message: String
    public let confirmLabel: String
    public let destructive: Bool

    public var confirm: Event { .dialog(.confirm) }
    public var cancel: Event { .dialog(.cancel) }
}

/// The repeat-rule editor's form. The core builds and checks the RRULE; this
/// only holds the fields between keystrokes and turns them back into a
/// `RuleSpec`.
public struct RuleForm: Hashable {
    public enum End: Hashable, CaseIterable {
        case never, count, until
    }

    public let title: String
    /// The rule in words, or the last error (the core's).
    public let text: String
    public let error: String?

    public var freq: RuleFreq
    public var interval: Int
    /// 0 = Monday … 6 = Sunday.
    public var weekdays: Set<Int>
    public var monthDay: Int
    public var month: Int
    public var end: End
    public var count: Int
    /// `YYYY-MM-DD`.
    public var until: String

    public init(title: String, spec: RuleSpec, text: String, error: String?) {
        self.title = title
        self.text = text
        self.error = error
        freq = spec.freq
        interval = Int(spec.interval)
        weekdays = Set(spec.weekdays.map(Int.init))
        monthDay = Int(spec.monthDay ?? 1)
        month = Int(spec.month ?? 1)
        switch spec.end {
        case .never:
            end = .never
            count = 10
            until = ""
        case .count(let n):
            end = .count
            count = Int(n)
            until = ""
        case .until(let date):
            end = .until
            count = 10
            until = date
        }
    }

    public static let frequencies: [(RuleFreq, String)] = [
        (.daily, "Daily"), (.weekly, "Weekly"), (.monthly, "Monthly"), (.yearly, "Yearly"),
    ]
    public static let weekdayLabels = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
    public static let monthLabels = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
        "November", "December",
    ]
    public static let endLabels: [(End, String)] = [(.never, "Never"), (.count, "After"), (.until, "On date")]

    /// "every 2 weeks": the unit after the interval.
    public var unit: String {
        let one = interval == 1
        switch freq {
        case .daily: return one ? "day" : "days"
        case .weekly: return one ? "week" : "weeks"
        case .monthly: return one ? "month" : "months"
        case .yearly: return one ? "year" : "years"
        }
    }

    public var showsWeekdays: Bool { freq == .weekly }
    public var showsMonthDay: Bool { freq == .monthly || freq == .yearly }
    public var showsMonth: Bool { freq == .yearly }

    public mutating func toggle(weekday: Int) {
        if weekdays.contains(weekday) { weekdays.remove(weekday) } else { weekdays.insert(weekday) }
    }

    /// The fields as the core's `RuleSpec` (only what the frequency uses).
    public var spec: RuleSpec {
        let ruleEnd: RuleEnd
        switch end {
        case .never: ruleEnd = .never
        case .count: ruleEnd = .count(count: UInt32(clamping: max(count, 0)))
        case .until: ruleEnd = .until(date: until)
        }
        return RuleSpec(
            freq: freq,
            interval: UInt32(clamping: max(interval, 0)),
            weekdays: freq == .weekly ? weekdays.sorted().map { UInt32($0) } : [],
            monthDay: showsMonthDay ? UInt32(clamping: max(monthDay, 0)) : nil,
            month: showsMonth ? UInt32(clamping: max(month, 0)) : nil,
            end: ruleEnd)
    }

    public var submit: Event { .dialog(.rule(rule: spec)) }
}

/// The project form: title, icon (an emoji), colour, default assignee.
public struct ProjectFormModel: Hashable {
    public struct Swatch: Hashable, Identifiable {
        public let key: String
        public let color: RGB?
        public var id: String { key }
    }

    public struct Member: Hashable, Identifiable {
        public let index: Int
        public let label: String
        public let detail: String
        public let color: RGB?
        public let checked: Bool
        public var id: Int { index }
    }

    public var form: ProjectForm
    /// The presets, then "none".
    public let swatches: [Swatch]
    public let members: [Member]

    public init(form: ProjectForm, colors: [String], members: [ChoiceVm], dark: Bool) {
        self.form = form
        swatches = colors.map { Swatch(key: $0, color: Palette.color($0, dark: dark)) } + [Swatch(key: "", color: nil)]
        self.members = members.enumerated().map {
            Member(
                index: $0.offset, label: $0.element.label, detail: $0.element.detail,
                color: Palette.color($0.element.color, dark: dark), checked: $0.element.checked)
        }
    }

    /// The colour being edited, resolved (a preset or `#rrggbb`).
    public func color(dark: Bool) -> RGB? { Palette.color(form.color, dark: dark) }

    /// Whether the form has a default assignee (the member list can't be
    /// answered with another member yet: `ChoiceVm` carries no user id;
    /// docs/ios.md, Core gaps).
    public var hasDefaultAssignee: Bool { !form.defaultAssignee.isEmpty }

    public mutating func clearDefaultAssignee() { form.defaultAssignee = "" }

    public var submit: Event { .dialog(.project(form: form)) }
}
