import Foundation

/// Asks WidgetKit to redraw (`WidgetCenter.shared.reloadAllTimelines()`).
public protocol WidgetReloader {
    func reloadAll()
}

/// The Today widget's payload in the App Group container:
/// `<container>/Widgets/today.bin`, the bincode of the core's
/// `TodayWidgetVm`. The app writes it, the widget extension reads it; the
/// extension never links the core.
public final class WidgetStore {
    public let directory: URL

    public init(directory: URL) {
        self.directory = directory
    }

    /// `<App Group container>/Widgets`.
    public convenience init(container: URL) {
        self.init(directory: container.appendingPathComponent("Widgets", isDirectory: true))
    }

    private var file: URL { directory.appendingPathComponent("today.bin") }

    public func write(_ today: TodayWidgetVm) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try Data(today.bincode()).write(to: file, options: .atomic)
    }

    /// The last payload, or nil before the app has run (or an unreadable one).
    public func read() -> TodayWidgetVm? {
        guard let data = try? Data(contentsOf: file) else { return nil }
        return try? TodayWidgetVm.fromBincode([UInt8](data))
    }
}

/// `Widgets`: keep the latest payload, write it for the widget extension,
/// then reload its timeline. Unchanged payloads aren't rewritten.
public final class WidgetsHandler {
    private let store: WidgetStore?
    private let reloader: WidgetReloader?
    private let lock = NSLock()
    private var _latest: TodayWidgetVm?

    /// `store` is nil when the App Group is unavailable (free signing that
    /// dropped it): the widget then shows its "open the app" placeholder.
    public init(store: WidgetStore? = nil, reloader: WidgetReloader? = nil) {
        self.store = store
        self.reloader = reloader
    }

    public var latest: TodayWidgetVm? {
        lock.lock()
        defer { lock.unlock() }
        return _latest
    }

    public func handle(_ operation: WidgetsOperation) {
        switch operation {
        case .update(let today):
            lock.lock()
            let changed = _latest != today
            _latest = today
            lock.unlock()
            guard changed, let store else { return }
            do {
                try store.write(today)
            } catch {
                return
            }
            reloader?.reloadAll()
        }
    }
}

/// The Today widget as WidgetKit draws it (read-only: interactive widgets
/// need App Intents, which xtool can't build). Tapping it opens the app; its
/// add button opens quick capture.
public struct TodayWidgetModel: Hashable {
    public struct Row: Hashable, Identifiable {
        public let id: String
        public let title: String
        public let done: Bool
        public let nature: RGB?
    }

    public let title: String
    public let rows: [Row]
    /// "3 overdue", or "".
    public let overdue: String
    public let empty: String

    public init(_ vm: TodayWidgetVm, dark: Bool) {
        title = vm.title
        rows = vm.rows.map {
            Row(id: $0.task, title: $0.title, done: $0.done, nature: Palette.nature($0.nature, dark: dark))
        }
        overdue = vm.overdue
        empty = vm.empty
    }

    /// The rows a widget of `capacity` rows shows, and how many more there are.
    public func shown(capacity: Int) -> (rows: [Row], more: Int) {
        let shown = Array(rows.prefix(max(capacity, 0)))
        return (shown, rows.count - shown.count)
    }

    /// Rows per family: small, medium, large.
    public static let capacity = (small: 4, medium: 4, large: 10)

    public static let tap = DeepLink.plan.url
    public static let add = DeepLink.capture.url
}

/// The app's URL scheme (the OIDC redirect's too, which never reaches these:
/// `ASWebAuthenticationSession` takes it).
public enum DeepLink: Hashable {
    /// The Plan destination (a widget tap).
    case plan
    /// Quick capture (the widget's add button).
    case capture

    public static let scheme = "com.idanreed.iwilldo"

    public var url: URL {
        switch self {
        case .plan: return URL(string: "\(Self.scheme)://plan")!
        case .capture: return URL(string: "\(Self.scheme)://capture")!
        }
    }

    public init?(url: URL) {
        guard url.scheme == Self.scheme else { return nil }
        switch url.host {
        case "plan": self = .plan
        case "capture": self = .capture
        default: return nil
        }
    }

    public var events: [Event] {
        switch self {
        case .plan: return [.nav(.setMobileTab(tab: .plan))]
        case .capture: return [.command(command: .quickAdd)]
        }
    }
}

/// Text shared to IWillDo (the share extension), waiting in the App Group
/// for the app: one file per share, `<container>/Capture/<time>-<uuid>.txt`.
/// The extension doesn't run the core; the app sends each as
/// `Event::Capture` when it next comes to the screen (or in a background
/// refresh), so the core parses the quick-capture syntax as everywhere else.
public final class CaptureQueue {
    public let directory: URL

    public init(directory: URL) {
        self.directory = directory
    }

    public convenience init(container: URL) {
        self.init(directory: container.appendingPathComponent("Capture", isDirectory: true))
    }

    /// The text a share carries, as one capture line: trimmed, inner line
    /// breaks folded to spaces (a capture is one line); nil when empty.
    public static func line(text: String?, url: String?) -> String? {
        let parts = [text, url].compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        var seen: [String] = []
        for part in parts where !seen.contains(part) { seen.append(part) }
        let joined = seen.joined(separator: " ")
            .components(separatedBy: .newlines).map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }.joined(separator: " ")
        return joined.isEmpty ? nil : joined
    }

    public func enqueue(_ line: String, now: Date = Date()) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let name = String(format: "%013lld", Int64(now.timeIntervalSince1970 * 1000)) + "-\(UUID().uuidString).txt"
        try Data(line.utf8).write(to: directory.appendingPathComponent(name), options: .atomic)
    }

    /// The queued captures, oldest first, removed from the queue.
    public func drain() -> [String] {
        let names = ((try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? [])
            .filter { $0.hasSuffix(".txt") }.sorted()
        var lines: [String] = []
        for name in names {
            let file = directory.appendingPathComponent(name)
            if let data = try? Data(contentsOf: file), let line = String(data: data, encoding: .utf8), !line.isEmpty {
                lines.append(line)
            }
            try? FileManager.default.removeItem(at: file)
        }
        return lines
    }

    /// `drain()` as the events the app sends.
    public func drainEvents() -> [Event] { drain().map { .capture(text: $0) } }
}
