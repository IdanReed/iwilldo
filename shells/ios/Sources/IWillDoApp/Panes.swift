// The Plan and Sources destinations, and the flat lists they draw. A list
// is one `ForEach` over IWillDoKit's `FlatList` (headers included), so a
// long-press drag past a day's header is a reorder in one list and
// `FlatList.drop` turns it into the one `PointerEvent.Drop` the core
// decides (PLAN §5, Mobile). Parsed on Linux.
#if os(iOS)
import IWillDoCore
import IWillDoUI
import SwiftUI
import UniformTypeIdentifiers

// MARK: Plan

struct PlanPane: View {
    let screen: AppScreen
    @ObservedObject var model: AppModel
    @State private var visible: Set<String> = []

    private var plan: PlanScreen { screen.plan }

    var body: some View {
        List {
            FlatRows(
                list: plan.list, screen: screen, model: model,
                appeared: { visible.insert($0) }, disappeared: { visible.remove($0) })
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, 30)
        .refreshable { model.send(Chrome.syncNow) }
        .overlay(alignment: .top) {
            // The sticky day header: the day at the top of the list.
            if let pinned = plan.pinnedHeader(visible: visible) {
                DayHeaderLabel(title: pinned.longLabel, subtitle: "", isToday: pinned.isToday)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 4)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(.bar)
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) { planBar }
    }

    /// Two weeks ⇄ Today, and the week.
    private var planBar: some View {
        HStack(spacing: 12) {
            Button { model.send(plan.previousWeek) } label: { Image(systemName: "chevron.left") }
                .accessibilityLabel("Previous week")
            Button(plan.title) { model.send(plan.thisWeek) }
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.primary)
                .accessibilityHint("This week")
            Button { model.send(plan.nextWeek) } label: { Image(systemName: "chevron.right") }
                .accessibilityLabel("Next week")
            Spacer()
            Picker("Plan", selection: Binding(get: { plan.mode }, set: { if $0 != plan.mode { model.send(plan.toggleMode) } })) {
                Text("2 weeks").tag(PlanMode.twoWeeks)
                Text("Today").tag(PlanMode.today)
            }
            .pickerStyle(.segmented)
            .fixedSize()
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
        .background(.bar)
    }
}

struct DayHeaderLabel: View {
    let title: String
    let subtitle: String
    let isToday: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title).font(.subheadline.weight(isToday ? .bold : .semibold))
                .foregroundStyle(isToday ? Color.accentColor : Color.primary)
            if !subtitle.isEmpty { Text(subtitle).font(.caption).foregroundStyle(.secondary) }
            Spacer(minLength: 0)
        }
    }
}

// MARK: Sources

struct SourcesPane: View {
    let screen: AppScreen
    @ObservedObject var model: AppModel
    let twoPanes: Bool

    private var sources: SourcesScreen { screen.sources }

    var body: some View {
        List {
            Section {
                ForEach(sources.entries) { entry in
                    EntryCell(entry: entry, screen: screen, model: model)
                        .moveDisabled(!entry.movable)
                }
                .onMove { from, to in
                    guard let source = from.first, let event = sources.moveEntry(from: source, to: to) else { return }
                    model.send(event)
                }
            }
            if let roll = sources.rollOverdue {
                Button("Roll overdue to today") { model.send(roll) }.font(.footnote)
            }
            FlatRows(list: sources.lists, screen: screen, model: model)
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, 30)
        .refreshable { model.send(Chrome.syncNow) }
    }
}

/// A source entry: indent, disclosure, icon, title, counts. A tap selects
/// it (or opens a folder); dropping a task on it moves the task there.
struct EntryCell: View {
    let entry: EntryModel
    let screen: AppScreen
    @ObservedObject var model: AppModel

    var body: some View {
        HStack(spacing: 6) {
            if let expand = entry.expand {
                Button { model.send(expand) } label: {
                    Image(systemName: entry.expanded ? "chevron.down" : "chevron.right").font(.caption)
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(entry.expanded ? "Collapse" : "Expand")
            } else {
                Color.clear.frame(width: 12)
            }
            if !entry.icon.isEmpty {
                Text(entry.icon)
            } else if entry.isFolder {
                Image(systemName: "folder").foregroundStyle(entry.color?.color ?? Color.secondary)
            } else if let color = entry.color {
                Circle().fill(color.color).frame(width: 8, height: 8)
            }
            Text(entry.title).fontWeight(entry.selected ? .semibold : .regular)
            Spacer(minLength: 0)
            if !entry.overdue.isEmpty { Text(entry.overdue).font(.caption).foregroundStyle(.red) }
            if !entry.count.isEmpty { Text(entry.count).font(.caption).foregroundStyle(.secondary) }
        }
        .padding(.leading, CGFloat(entry.indent) * 14)
        .contentShape(Rectangle())
        .onTapGesture { model.send(entry.tap) }
        .listRowBackground(entry.selected ? Color.accentColor.opacity(0.12) : nil)
        .contextMenu {
            Button("Actions…") { model.send(entry.vm.row.run(.actionMenu)) }
        }
        .dropDestination(for: String.self) { payloads, _ in
            let events = payloads.compactMap { screen.rowIndex.drop(payload: $0, on: .row(entry.vm.row, edge: .bottom)) }
            events.forEach(model.send)
            return !events.isEmpty
        }
    }
}

// MARK: flat lists

/// The rows of a `FlatList` inside a `List`: headers, rows, folds. Only rows
/// the core lets the user drag can be picked up; a reorder is
/// `FlatList.drop`.
struct FlatRows: View {
    let list: FlatList
    let screen: AppScreen
    @ObservedObject var model: AppModel
    var appeared: ((String) -> Void)? = nil
    var disappeared: ((String) -> Void)? = nil

    var body: some View {
        ForEach(list.items) { item in
            cell(item)
                .moveDisabled(!item.movable)
                .onAppear { appeared?(item.id) }
                .onDisappear { disappeared?(item.id) }
        }
        .onMove { from, to in
            guard let source = from.first,
                let event = list.drop(from: source, to: to, selection: screen.rowIndex.selection)
            else { return }
            model.send(event)
        }
    }

    @ViewBuilder
    private func cell(_ item: FlatItem) -> some View {
        switch item {
        case .header(let header):
            DayHeaderLabel(title: header.title, subtitle: header.subtitle, isToday: header.isToday)
                .padding(.top, 6)
                .listRowSeparator(.hidden)
                .dropDestination(for: String.self) { payloads, _ in
                    // A drag from the other pane (two-pane layout): the top of this list.
                    let events = payloads.compactMap { screen.rowIndex.drop(payload: $0, on: .header(header.list)) }
                    events.forEach(model.send)
                    return !events.isEmpty
                }
        case .row(let row, _, _):
            RowCell(row: row, screen: screen, model: model)
        case .doneFold(_, let count, let folded):
            Button {
                if let event = item.foldEvent { model.send(event) }
            } label: {
                Label("\(count) done", systemImage: folded ? "chevron.right" : "chevron.down")
                    .font(.caption).foregroundStyle(.secondary)
            }
            .buttonStyle(.borderless)
        }
    }
}

/// One task, template, occurrence, checklist item or placeholder row, with
/// its gestures: tap, the done box, swipes, the context menu, drag.
struct RowCell: View {
    let row: RowModel
    let screen: AppScreen
    @ObservedObject var model: AppModel

    var body: some View {
        RowView(row, onToggle: { if let toggle = row.toggleDone { model.send(toggle) } })
            .contentShape(Rectangle())
            .onTapGesture { model.send(row.tap(selectMode: screen.selectMode)) }
            .listRowBackground(row.selected ? Color.accentColor.opacity(0.15) : nil)
            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                if let swipe = row.swipe {
                    Button { model.send(swipe) } label: { Label("Schedule", systemImage: "calendar") }.tint(.blue)
                }
            }
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                if let toggle = row.toggleDone {
                    Button { model.send(toggle) } label: {
                        Label(row.done ? "Not done" : "Done", systemImage: row.done ? "circle" : "checkmark")
                    }
                    .tint(.green)
                }
            }
            .contextMenu {
                if !row.isPlaceholder {
                    // The core's action menu for this row (add after/before,
                    // schedule, move, convert, delete, …).
                    Button("Actions…") { model.send(row.row.run(.actionMenu)) }
                    if !screen.selectMode, row.kind == .task || row.kind == .template {
                        Button("Select") { model.send([Chrome.select, row.tap(selectMode: true)]) }
                    }
                    if screen.chrome.clipboard != nil {
                        Button("Paste here") { model.send(row.row.run(.paste)) }
                    }
                }
            }
            .itemProvider {
                // Lets the row leave its list (the two-pane layout's drop
                // targets read the payload; text from elsewhere is ignored).
                row.dragKey.map { NSItemProvider(object: DragPayload.encode($0) as NSString) }
            }
    }
}
#endif
