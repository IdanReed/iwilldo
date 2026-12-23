import Foundation

/// A list's header row: a day's long label ("Monday, 21 December"), a
/// section's title, "Overdue", "Stash", "Checklist".
public struct ListHeader: Hashable {
    public let list: ListRef
    public let title: String
    public let subtitle: String
    public let isToday: Bool
    public let isPast: Bool
    public let acceptsDrops: Bool

    public var id: String { "header/\(list.key)" }
}

public enum ListPart: Hashable {
    case todo
    case upcoming
    case done
}

/// One row of a flattened list: what one SwiftUI `ForEach` draws, headers
/// included, so that a drag past a header is a reorder in one list (PLAN §5,
/// Mobile).
public enum FlatItem: Identifiable, Hashable {
    case header(ListHeader)
    case row(RowModel, list: ListRef, part: ListPart)
    /// The fold over a section's done rows ("2 done"); tapping it sends
    /// `ToggleExpanded` with the section's id. Days don't fold.
    case doneFold(list: ListRef, count: Int, folded: Bool)

    public var id: String {
        switch self {
        case .header(let header): return header.id
        case .row(let row, _, _): return row.id
        case .doneFold(let list, _, _): return "fold/\(list.key)"
        }
    }

    public var row: RowModel? {
        if case .row(let row, _, _) = self { return row }
        return nil
    }

    /// Only rows the core lets the user drag can be picked up.
    public var movable: Bool { row?.dragKey != nil }

    public var foldEvent: Event? {
        if case .doneFold(let list, _, _) = self, let id = list.sectionId {
            return .pointer(.toggleExpanded(id: id))
        }
        return nil
    }
}

/// Several `ListVm`s as one flat list, and what a reorder in it means.
public struct FlatList: Hashable {
    public let items: [FlatItem]

    public struct Part: Hashable {
        public let list: ListVm
        public let header: ListHeader
        public let upcoming: [RowVm]

        public init(list: ListVm, header: ListHeader, upcoming: [RowVm] = []) {
            self.list = list
            self.header = header
            self.upcoming = upcoming
        }
    }

    public init(items: [FlatItem]) {
        self.items = items
    }

    /// Each list: its header, its todo rows (or its placeholder), its upcoming
    /// occurrences, then its done rows (under a fold, for sections). The order
    /// focus and the core's lists use.
    public init(_ parts: [Part], theme: Theme) {
        var items: [FlatItem] = []
        for part in parts {
            let ref = part.list.list
            items.append(.header(part.header))
            for row in part.list.rows {
                items.append(.row(RowModel(row, theme: theme), list: ref, part: .todo))
            }
            for row in part.upcoming {
                items.append(.row(RowModel(row, theme: theme), list: ref, part: .upcoming))
            }
            if !part.list.done.isEmpty {
                if ref.sectionId != nil {
                    items.append(.doneFold(list: ref, count: part.list.done.count, folded: part.list.doneFolded))
                }
                if !(ref.sectionId != nil && part.list.doneFolded) {
                    for row in part.list.done {
                        items.append(.row(RowModel(row, theme: theme), list: ref, part: .done))
                    }
                }
            }
        }
        self.items = items
    }

    /// A list with its own title as the header.
    public static func header(_ list: ListVm) -> ListHeader {
        ListHeader(
            list: list.list, title: list.title, subtitle: list.subtitle, isToday: false, isPast: false,
            acceptsDrops: list.acceptsDrops)
    }

    public func row(key: String) -> RowModel? {
        items.lazy.compactMap(\.row).first { $0.id == key }
    }

    public var rows: [RowModel] { items.compactMap(\.row) }

    /// The selected rows, in display order.
    public var selection: [RowRef] { rows.filter(\.selected).map(\.row) }

    /// What moving the item at `source` to `destination` means, in SwiftUI's
    /// `onMove` terms (`destination` is the gap before which it goes, counted
    /// in the list before the move; `items.count` is the end).
    ///
    /// The target list is that of the nearest header above the gap, and the
    /// place is counted among its todo rows: before the todo row that would
    /// follow it, else after the last one, else into the empty list. The
    /// rows dragged are the dragged one, or the whole selection when the
    /// dragged row is selected (docs/core.md, Pointer gestures). A drop
    /// where it started (or above the first header) sends nothing; the core
    /// decides everything else, including refusing.
    ///
    /// `selection` overrides the selection seen here (a two-pane layout
    /// passes the whole view's).
    public func drop(from source: Int, to destination: Int, selection: [RowRef]? = nil) -> Event? {
        guard items.indices.contains(source), (0...items.count).contains(destination),
            case .row(let dragged, let fromList, let fromPart) = items[source], dragged.dragKey != nil
        else { return nil }
        if destination == source || destination == source + 1 { return nil }

        let selected = selection ?? self.selection
        let moving: [RowRef] = dragged.selected && selected.contains(dragged.row) ? selected : [dragged.row]
        let movingKeys = Set(moving.map(\.key))
        let isMoving: (Int) -> Bool = { i in
            if case .row(let row, _, _) = items[i] { return movingKeys.contains(row.id) }
            return false
        }

        // The nearest header above the gap.
        var target: ListRef?
        var i = destination - 1
        while i >= 0 {
            if !isMoving(i), case .header(let header) = items[i] {
                target = header.list
                break
            }
            i -= 1
        }
        guard let target else { return nil }

        var todos: [(index: Int, row: RowModel)] = []
        for (index, item) in items.enumerated() where !isMoving(index) {
            if case .row(let row, let list, .todo) = item, list == target, !row.isPlaceholder {
                todos.append((index, row))
            }
        }
        let k = todos.filter { $0.index < destination }.count

        if moving.count == 1, fromList == target, fromPart == .todo {
            // Where it is now, among the same todo rows.
            let now = todos.filter { $0.index < source }.count
            if now == k { return nil }
        }

        let at: DropAt
        if k < todos.count {
            at = .row(row: todos[k].row.row, edge: .top)
        } else if let last = todos.last {
            at = .row(row: last.row.row, edge: .bottom)
        } else {
            at = .list(list: target, edge: .top)
        }
        return .pointer(.drop(rows: moving, at: at))
    }
}

/// Where a cross-list drag (a task onto a source entry, onto a day of the
/// month or into iPad's other pane) ended, and the event that means. Rows are
/// found by key in the view the drag started in.
public enum DropTarget: Hashable {
    /// On a row: `edge` from where in the row it landed (`DropTarget.edge`).
    case row(RowRef, edge: Edge)
    /// On a list's header: the top of that list.
    case header(ListRef)
    /// On a day of the month: the end of that day.
    case day(ListRef)

    /// The top half of a row is `top` (before it), the bottom half `bottom`.
    public static func edge(y: Double, height: Double) -> Edge {
        y < height / 2 ? .top : .bottom
    }
}

/// Every row of a view model by key, for resolving drags and gestures that
/// carry a key.
public struct RowIndex {
    public let rows: [String: RowVm]
    /// The selected rows in display order (plan, then the sources' lists).
    public let selection: [RowRef]

    public init(_ view: ViewModel) {
        var rows: [String: RowVm] = [:]
        var selection: [RowRef] = []
        func add(_ row: RowVm) {
            if rows[row.row.key] == nil, row.selected { selection.append(row.row) }
            rows[row.row.key] = row
        }
        (view.plan.overdue?.rows ?? []).forEach(add)
        for day in view.plan.days {
            (day.list.rows + day.upcoming + day.list.done).forEach(add)
        }
        for list in view.sources.lists {
            (list.rows + list.done).forEach(add)
        }
        (view.sources.stash?.rows ?? []).forEach(add)
        if let detail = view.detail {
            (detail.checklist.rows + detail.checklist.done).forEach(add)
        }
        self.rows = rows
        self.selection = selection
    }

    /// The drop of the row a drag payload names. Nil for foreign payloads,
    /// rows the core doesn't let the user drag, or a drop on itself.
    public func drop(payload: String, on target: DropTarget) -> Event? {
        guard let key = DragPayload.decode(payload), let dragged = rows[key], dragged.draggable else { return nil }
        let moving = dragged.selected && selection.contains(dragged.row) ? selection : [dragged.row]
        let at: DropAt
        switch target {
        case .row(let row, let edge):
            if moving.contains(row) { return nil }
            at = .row(row: row, edge: edge)
        case .header(let list):
            at = .list(list: list, edge: .top)
        case .day(let list):
            // Back on their own day: nothing moved.
            if moving.allSatisfy({ $0.list == list }) { return nil }
            at = .list(list: list, edge: .bottom)
        }
        return .pointer(.drop(rows: moving, at: at))
    }
}
