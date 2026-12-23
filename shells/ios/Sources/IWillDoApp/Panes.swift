// The Plan and Sources destinations, and the flat lists they draw. A list
// is one `ForEach` over IWillDoKit's `FlatList` (headers included), so a
// long-press drag past a day's header is a reorder in one list and
// `FlatList.drop` turns it into the one `PointerEvent.Drop` the core
// decides (PLAN §5, Mobile). Parsed on Linux.
#if os(iOS)
import IWillDoCore
import IWillDoKit
import IWillDoUI
import SwiftUI
import UniformTypeIdentifiers

// MARK: Plan

struct PlanPane: View {
    let screen: AppScreen
    @ObservedObject var model: AppModel

    /// From this width 2 weeks are two columns.
    private static let twoColumns: CGFloat = 480
    /// From this width Month is a calendar with titles, unless the pane is
    /// lower than this (a phone on its side): then the grid is beside the
    /// days instead of above them.
    private static let titles: CGFloat = 520
    private static let tall: CGFloat = 340

    private var plan: PlanScreen { screen.plan }

    var body: some View {
        GeometryReader { pane in
            VStack(spacing: 0) {
                planBar(oneLine: pane.size.width >= 640)
                if plan.overdueBar, let roll = plan.rollOverdue {
                    HStack {
                        Text(plan.overdue).font(.footnote).foregroundStyle(.danger)
                        Spacer()
                        Button("Roll to today") { model.send(roll) }.font(.footnote)
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 6)
                }
                days(width: pane.size.width, height: pane.size.height)
            }
            .background(.plan)
        }
    }

    @ViewBuilder
    private func days(width: CGFloat, height: CGFloat) -> some View {
        if plan.mode == .month, width >= Self.titles, height >= Self.tall {
            MonthCalendarView(screen: screen, model: model)
        } else if plan.mode == .twoWeeks, width >= Self.twoColumns {
            HStack(spacing: 0) {
                ForEach(Array(plan.columns.enumerated()), id: \.offset) { i, column in
                    if i > 0 { PaneLine(vertical: true) }
                    PlanList(list: column, screen: screen, model: model)
                }
            }
            // A new period starts at its top.
            .id(plan.periodId)
        } else {
            let beside = height < Self.tall && width >= Self.titles
            let layout = beside ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
            ScrollViewReader { list in
                layout {
                    if plan.mode == .month {
                        MonthGridView(screen: screen, model: model) { day in
                            withAnimation { list.scrollTo(plan.headerId(day.date), anchor: .top) }
                        }
                        // At most half the pane, so the days keep room.
                        .frame(maxWidth: beside ? width / 2 : .infinity, maxHeight: beside ? .infinity : min(height / 2, 280))
                        PaneLine(vertical: beside)
                    }
                    PlanList(list: plan.list, screen: screen, model: model)
                }
                // A new period starts at its top, a month at today.
                .task(id: plan.periodId) {
                    if let start = plan.startId ?? plan.list.items.first?.id { list.scrollTo(start, anchor: .top) }
                }
            }
        }
    }

    /// The period with its arrows (none in Today mode) and the four modes:
    /// one line, or two on a narrow pane.
    private func planBar(oneLine: Bool) -> some View {
        VStack(spacing: 6) {
            HStack(spacing: 12) {
                if plan.steps {
                    Button { model.send(plan.previousWeek) } label: { Image(systemName: "chevron.left") }
                        .accessibilityLabel("Previous \(plan.period)")
                }
                Button(plan.title) { model.send(plan.thisWeek) }
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.text)
                    .accessibilityHint(plan.steps ? "This \(plan.period)" : "")
                if plan.steps {
                    Button { model.send(plan.nextWeek) } label: { Image(systemName: "chevron.right") }
                        .accessibilityLabel("Next \(plan.period)")
                }
                Spacer(minLength: 0)
                if oneLine { modes.fixedSize() }
            }
            if !oneLine { modes }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
        .background(.window)
    }

    private var modes: some View {
        Picker("Plan", selection: Binding(get: { plan.mode }, set: { if $0 != plan.mode { model.send(plan.setMode($0)) } })) {
            ForEach(PlanScreen.modes, id: \.mode) { choice in
                Text(choice.label).tag(choice.mode)
            }
        }
        .pickerStyle(.segmented)
    }
}

/// One list of days (the whole plan, or a week of it), with the header of
/// the day at the top pinned over it.
struct PlanList: View {
    let list: FlatList
    let screen: AppScreen
    @ObservedObject var model: AppModel
    @State private var visible: Set<String> = []

    var body: some View {
        List {
            FlatRows(
                list: list, screen: screen, model: model,
                appeared: { visible.insert($0) }, disappeared: { visible.remove($0) })
        }
        .listStyle(.plain)
        .ground(.plan)
        .environment(\.defaultMinListRowHeight, 30)
        .refreshable { model.send(Chrome.syncNow) }
        .overlay(alignment: .top) {
            if let pinned = screen.plan.pinnedHeader(visible: visible) {
                DayHeaderLabel(title: pinned.title, subtitle: "", isToday: pinned.isToday)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 4)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(.plan)
            }
        }
    }
}

struct DayHeaderLabel: View {
    let title: String
    let subtitle: String
    let isToday: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(title).font(.subheadline.weight(isToday ? .bold : .semibold))
                .foregroundStyle(isToday ? ThemeStyle.accent : .text)
            if !subtitle.isEmpty { Text(subtitle).font(.caption).foregroundStyle(.muted) }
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
        if twoPanes, let stash = sources.stash {
            // The open Stash, under the source it is used with.
            GeometryReader { pane in
                VStack(spacing: 0) {
                    lists.frame(height: pane.size.height * 0.6)
                    PaneLine(vertical: false)
                    List { FlatRows(list: stash, screen: screen, model: model) }
                        .listStyle(.plain)
                        .ground(.lists)
                        .environment(\.defaultMinListRowHeight, 30)
                        .overlay(alignment: .topTrailing) {
                            if let toggle = sources.toggleStash {
                                Button { model.send(toggle.event) } label: { Image(systemName: "xmark").padding(10) }
                                    .accessibilityLabel(toggle.label)
                            }
                        }
                }
            }
        } else {
            lists
        }
    }

    private var lists: some View {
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
            FlatRows(list: sources.lists, screen: screen, model: model)
        }
        .listStyle(.plain)
        .ground(.lists)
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
                        .foregroundStyle(.muted)
                        .frame(width: 40, height: Metrics.rowHeight)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .accessibilityLabel(entry.expanded ? "Collapse" : "Expand")
            } else {
                Color.clear.frame(width: 40, height: 1)
            }
            if !entry.icon.isEmpty {
                Text(entry.icon)
            } else if entry.isFolder {
                Image(systemName: "folder").foregroundStyle(entry.color?.color ?? screen.theme.muted.color)
            } else if let color = entry.color {
                Circle().fill(color.color).frame(width: 8, height: 8)
            }
            Text(entry.title).fontWeight(entry.selected ? .semibold : .regular)
            Spacer(minLength: 0)
            if !entry.overdue.isEmpty { Text(entry.overdue).font(.caption).foregroundStyle(.danger) }
            if !entry.count.isEmpty { Text(entry.count).font(.caption).foregroundStyle(.muted) }
        }
        .padding(.leading, CGFloat(entry.indent) * 14)
        .frame(minHeight: Metrics.rowHeight)
        .contentShape(Rectangle())
        .onTapGesture { model.send(entry.tap) }
        .listRowInsets(EdgeInsets(top: 0, leading: Metrics.margin, bottom: 0, trailing: 16))
        .listRowSeparator(.hidden)
        // The tree's shade, above the lists' own.
        .listRowBackground(
            Rectangle().fill(.tree).overlay {
                if entry.selected { BlockBackground(Theme.Block(fill: screen.theme.cardSelected, ring: nil)) }
            })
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
            HStack {
                DayHeaderLabel(title: header.title, subtitle: header.subtitle, isToday: header.isToday)
                if header.list == .overdue, let roll = screen.plan.rollOverdue {
                    Button("Roll to today") { model.send(roll) }.font(.footnote).buttonStyle(.borderless)
                }
            }
                .padding(.top, 6)
                .listRowSeparator(.hidden)
                .listRowBackground(Color.clear)
                .dropDestination(for: String.self) { payloads, _ in
                    // A drag from the other pane (two-pane layout): the top of this list.
                    guard header.acceptsDrops else { return false }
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
                    .font(.caption).foregroundStyle(.muted)
                    .frame(minHeight: Metrics.rowHeight)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.borderless)
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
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
            .padding(.horizontal, 6)
            .frame(maxWidth: .infinity, minHeight: row.isPlaceholder ? Metrics.emptyHeight : Metrics.rowHeight, alignment: .leading)
            .contentShape(Rectangle())
            .onTapGesture { model.send(row.tap(selectMode: screen.selectMode)) }
            .blockRow(screen.theme.block(row, focusShown: screen.focusShown))
            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                if let swipe = row.swipe {
                    Button { model.send(swipe) } label: { Label("Schedule", systemImage: "calendar") }.tint(Palette.swipeSchedule.color)
                }
            }
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                if let toggle = row.toggleDone {
                    Button { model.send(toggle) } label: {
                        Label(row.done ? "Not done" : "Done", systemImage: row.done ? "circle" : "checkmark")
                    }
                    .tint(Palette.swipeDone.color)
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
