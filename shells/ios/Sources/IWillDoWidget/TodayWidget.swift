// The WidgetKit extension: the read-only Today widget (PLAN §5; interactive
// widgets need App Intents, which xtool can't build). The app writes the
// core's `TodayWidgetVm` to the App Group (`WidgetStore`) and reloads the
// timeline; this extension only reads it and never links the core. A tap
// opens the app on the Plan; the + opens quick capture. Compiles only
// against the Darwin SDK (parsed on Linux).
#if canImport(WidgetKit) && canImport(SwiftUI) && os(iOS)
import IWillDoKit
import IWillDoUI
import SwiftUI
import WidgetKit

@main
struct IWillDoWidgets: WidgetBundle {
    var body: some Widget {
        TodayWidget()
    }
}

struct TodayWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "com.idanreed.iwilldo.widget.today", provider: TodayProvider()) { entry in
            TodayEntryView(entry: entry)
        }
        .configurationDisplayName("Today")
        .description("Today's tasks.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge])
    }
}

struct TodayEntry: TimelineEntry {
    enum Content {
        case today(TodayWidgetVm)
        /// The app hasn't written a payload yet.
        case empty
        /// No App Group (a signer dropped it).
        case noAppGroup
    }

    var date = Date()
    let content: Content
}

struct TodayProvider: TimelineProvider {
    func placeholder(in context: Context) -> TodayEntry {
        TodayEntry(content: .empty)
    }

    func getSnapshot(in context: Context, completion: @escaping (TodayEntry) -> Void) {
        completion(current())
    }

    /// The app reloads the timeline whenever the core sends a new payload, so
    /// one entry; a refresh after midnight picks up the new day's title once
    /// the app has run.
    func getTimeline(in context: Context, completion: @escaping (Timeline<TodayEntry>) -> Void) {
        let midnight = Calendar.current.startOfDay(for: Date().addingTimeInterval(24 * 3600))
        completion(Timeline(entries: [current()], policy: .after(midnight)))
    }

    private func current() -> TodayEntry {
        guard let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: AppGroup.current)
        else { return TodayEntry(content: .noAppGroup) }
        guard let today = WidgetStore(container: container).read() else { return TodayEntry(content: .empty) }
        return TodayEntry(content: .today(today))
    }
}

struct TodayEntryView: View {
    @Environment(\.widgetFamily) private var family
    @Environment(\.colorScheme) private var scheme
    let entry: TodayEntry

    private var capacity: Int {
        switch family {
        case .systemSmall: return TodayWidgetModel.capacity.small
        case .systemLarge, .systemExtraLarge: return TodayWidgetModel.capacity.large
        default: return TodayWidgetModel.capacity.medium
        }
    }

    var body: some View {
        Group {
            switch entry.content {
            case .today(let today):
                TodayWidgetView(TodayWidgetModel(today, dark: scheme == .dark), capacity: capacity)
            case .empty:
                Text("Open IWillDo to show today's tasks").font(.caption).foregroundStyle(.secondary)
            case .noAppGroup:
                Text("Open IWillDo to set up the widget").font(.caption).foregroundStyle(.secondary)
            }
        }
        .widgetURL(TodayWidgetModel.tap)
        .containerBackground(for: .widget) { Color.clear }
    }
}
#endif
