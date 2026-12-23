import Foundation

/// One day of the month: its date, how many tasks it has left and its rows,
/// for the phone's compact grid and the iPad's calendar with titles.
public struct MonthDay: Identifiable, Hashable {
    public let date: String
    public let list: ListRef
    /// "Mon".
    public let weekday: String
    /// "17"; the first of a month names it ("1 Jan"), so it shows where a
    /// month begins.
    public let label: String
    /// "17", for the compact grid.
    public let number: String
    public let longLabel: String
    /// "2 left": the core's count of the day, empty when it has none.
    public let subtitle: String
    public let isToday: Bool
    public let isPast: Bool
    /// False for the days of the months before and after, drawn dimmed.
    public let inPeriod: Bool
    /// The tasks still to do.
    public let count: Int
    /// To do, upcoming, then done: the order of the day's list.
    public let rows: [RowModel]

    public init(_ day: DayVm, theme: Theme) {
        date = day.date
        list = day.list.list
        let parts = day.label.split(separator: " ")
        weekday = parts.first.map(String.init) ?? ""
        number = parts.last.map(String.init) ?? ""
        // "Tuesday, 1 December" gives "1 Dec".
        let month = day.longLabel.split(separator: " ").last.map { String($0.prefix(3)) } ?? ""
        label = number == "1" && !day.isToday ? "\(number) \(month)" : number
        longLabel = day.longLabel
        subtitle = day.list.subtitle
        isToday = day.isToday
        isPast = day.isPast
        inPeriod = day.inPeriod
        let todo = day.list.rows.filter { $0.kind == .task }
        count = todo.count
        rows = (todo + day.upcoming + (day.list.doneFolded ? [] : day.list.done)).map { RowModel($0, theme: theme) }
    }

    public var id: String { date }

    /// What VoiceOver reads for the day: "Thursday, 17 December, 1 left".
    public var spoken: String { subtitle.isEmpty ? longLabel : "\(longLabel), \(subtitle)" }

    /// The rows a day with room for `lines` lines shows, and how many it
    /// leaves out ("+N more" takes the last line).
    public func shown(lines: Int) -> (rows: [RowModel], more: Int) {
        if rows.count <= lines { return (rows, 0) }
        let shown = Array(rows.prefix(max(lines - 1, 0)))
        return (shown, rows.count - shown.count)
    }

    /// A tap beside the titles: this day's week, in Week mode.
    public var openWeek: Gesture { [.nav(.setPlanMode(mode: .week)), .nav(.showWeek(date: date))] }
}
