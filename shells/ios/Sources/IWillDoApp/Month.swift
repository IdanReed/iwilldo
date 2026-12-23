// The plan's Month mode: a compact grid over the days' list on a phone, a
// calendar with titles on a wide pane. Every day takes a dragged task
// (`DropTarget.day`). Parsed on Linux.
#if os(iOS)
import IWillDoCore
import IWillDoUI
import SwiftUI

/// The month on a phone: the dates with how many tasks each has left. A tap
/// scrolls the list to the day.
struct MonthGridView: View {
    let screen: AppScreen
    @ObservedObject var model: AppModel
    let show: (MonthDay) -> Void

    var body: some View {
        VStack(spacing: 0) {
            WeekdaysView(week: screen.plan.month.first ?? [])
            ForEach(screen.plan.month, id: \.first?.date) { week in
                HStack(spacing: 0) {
                    ForEach(week) { day in
                        Button { show(day) } label: {
                            VStack(spacing: 0) {
                                DateNumber(day: day, text: day.number)
                                Text(day.count > 0 ? "\(day.count)" : " ").font(.caption2).foregroundStyle(.accent)
                            }
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(day.spoken)
                        .modifier(DropOnDay(day: day, screen: screen, model: model))
                    }
                }
            }
        }
        .background(.plan)
    }
}

/// The month on a wide pane, as on the desktop: each day with its tasks'
/// titles, as many as fit, then "+N more". A tap on a title opens it, a tap
/// beside them shows that day's week.
struct MonthCalendarView: View {
    let screen: AppScreen
    @ObservedObject var model: AppModel

    private static let weekdays: CGFloat = 22
    private static let date: CGFloat = 24
    private static let title: CGFloat = 22

    var body: some View {
        GeometryReader { pane in
            let weeks = screen.plan.month
            let height = (pane.size.height - Self.weekdays) / CGFloat(max(weeks.count, 1))
            let lines = max(Int((height - Self.date) / Self.title), 0)
            VStack(spacing: 0) {
                WeekdaysView(week: weeks.first ?? []).frame(height: Self.weekdays)
                ForEach(weeks, id: \.first?.date) { week in
                    PaneLine(vertical: false)
                    HStack(spacing: 0) {
                        ForEach(week) { day in
                            if day != week.first { PaneLine(vertical: true) }
                            cell(day, lines: lines)
                        }
                    }
                    .frame(maxHeight: .infinity)
                }
            }
        }
    }

    private func cell(_ day: MonthDay, lines: Int) -> some View {
        let shown = day.shown(lines: lines)
        return VStack(alignment: .leading, spacing: 0) {
            DateNumber(day: day, text: day.label).frame(height: Self.date).padding(.horizontal, 4)
            ForEach(shown.rows) { row in title(row, dimmed: !day.inPeriod) }
            if shown.more > 0, lines > 0 {
                Text("+\(shown.more) more").font(.caption2).foregroundStyle(.muted)
                    .frame(height: Self.title).padding(.horizontal, 6)
            }
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .contentShape(Rectangle())
        .onTapGesture { model.send(day.openWeek) }
        .modifier(DropOnDay(day: day, screen: screen, model: model))
    }

    private func title(_ row: RowModel, dimmed: Bool) -> some View {
        HStack(spacing: 4) {
            NatureMarker(row.nature)
            InlineMarkdown(row.title).font(.caption).lineLimit(1)
                .strikethrough(row.strikethrough)
                .foregroundStyle(row.muted || dimmed ? ThemeStyle.muted : .text)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 4)
        .frame(height: Self.title - 2)
        .background(row.selected ? ThemeStyle.selected : .card, in: RoundedRectangle(cornerRadius: 4))
        .padding(.horizontal, 2)
        .padding(.vertical, 1)
        .opacity(row.cut ? 0.5 : 1)
        .contentShape(Rectangle())
        .onTapGesture { model.send(row.tap(selectMode: screen.selectMode)) }
        .modifier(DragOut(row: row))
    }
}

/// Lets a title leave its day, for the rows the core lets the user drag.
private struct DragOut: ViewModifier {
    let row: RowModel

    @ViewBuilder
    func body(content: Content) -> some View {
        if let key = row.dragKey {
            content.draggable(DragPayload.encode(key))
        } else {
            content
        }
    }
}

/// A day that takes a dragged task, outlined while one is over it.
private struct DropOnDay: ViewModifier {
    let day: MonthDay
    let screen: AppScreen
    @ObservedObject var model: AppModel
    @State private var over = false

    func body(content: Content) -> some View {
        content
            .overlay { if over { RoundedRectangle(cornerRadius: 4).stroke(.accent, lineWidth: 2) } }
            .dropDestination(for: String.self) { payloads, _ in
                let events = payloads.compactMap { screen.rowIndex.drop(payload: $0, on: .day(day.list)) }
                events.forEach(model.send)
                return !events.isEmpty
            } isTargeted: { over = $0 }
    }
}

/// "Mon" to "Sun", from the core's labels.
private struct WeekdaysView: View {
    let week: [MonthDay]

    var body: some View {
        HStack(spacing: 0) {
            ForEach(week) { day in
                Text(day.weekday).font(.caption2).foregroundStyle(.muted).frame(maxWidth: .infinity)
            }
        }
    }
}

/// A day's date; today's is on the accent, a past one's and one of the
/// months around muted.
private struct DateNumber: View {
    let day: MonthDay
    let text: String

    var body: some View {
        Text(text).font(.caption)
            .foregroundStyle(day.isToday ? ThemeStyle.onAccent : (day.isPast || !day.inPeriod ? .muted : .text))
            .frame(minWidth: 20, minHeight: 20)
            .background { if day.isToday { Circle().fill(.accent) } }
    }
}
#endif
