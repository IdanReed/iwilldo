import Foundation

/// The widget's colours: the app's theme. The extension draws by day and by
/// night while the app may not run, and the core's view model has only the
/// theme on screen. So the last `light` and the last `dark` one are kept:
/// with `ThemeChoice.system` the phone switches between them (one that was
/// never on screen is the other's), else `current` is both.
public struct WidgetTheme: Equatable {
    public let current: ThemeVm
    public let light: ThemeVm?
    public let dark: ThemeVm?

    public init(current: ThemeVm, light: ThemeVm?, dark: ThemeVm?) {
        self.current = current
        self.light = light
        self.dark = dark
    }

    /// `old` with `theme` now on screen.
    public static func next(_ old: WidgetTheme?, _ theme: ThemeVm) -> WidgetTheme {
        WidgetTheme(current: theme, light: theme.dark ? old?.light : theme, dark: theme.dark ? theme : old?.dark)
    }

    public func theme(systemDark: Bool) -> Theme {
        guard current.choice == .system else { return Theme(current) }
        return Theme((systemDark ? dark : light) ?? current)
    }
}

/// Asks WidgetKit to redraw (`WidgetCenter.shared.reloadAllTimelines()`).
public protocol WidgetReloader {
    func reloadAll()
}

/// The Today widget's payload in the App Group container, in
/// `<container>/Widgets`: `today.bin`, the bincode of the core's
/// `TodayWidgetVm`, and the app's theme (`theme.bin`, `theme-light.bin`,
/// `theme-dark.bin`: `ThemeVm`s). The app writes them, the widget extension
/// reads them; the extension never links the core.
public final class WidgetStore {
    public let directory: URL

    public init(directory: URL) {
        self.directory = directory
    }

    /// `<App Group container>/Widgets`.
    public convenience init(container: URL) {
        self.init(directory: container.appendingPathComponent("Widgets", isDirectory: true))
    }

    private func file(_ name: String) -> URL { directory.appendingPathComponent("\(name).bin") }

    private func write(_ bytes: [UInt8], _ name: String) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try Data(bytes).write(to: file(name), options: .atomic)
    }

    public func write(_ today: TodayWidgetVm) throws { try write(today.bincode(), "today") }

    /// The theme now on screen (the side's own file first: the extension
    /// may read between the two).
    public func write(theme: ThemeVm) throws {
        try write(theme.bincode(), theme.dark ? "theme-dark" : "theme-light")
        try write(theme.bincode(), "theme")
    }

    /// The app's theme, or nil before the app has loaded once.
    public func readTheme() -> WidgetTheme? {
        func read(_ name: String) -> ThemeVm? {
            guard let data = try? Data(contentsOf: file(name)) else { return nil }
            return try? ThemeVm.fromBincode([UInt8](data))
        }
        guard let current = read("theme") else { return nil }
        return WidgetTheme(current: current, light: read("theme-light"), dark: read("theme-dark"))
    }

    /// The last payload, or nil before the app has run (or an unreadable one).
    public func read() -> TodayWidgetVm? {
        guard let data = try? Data(contentsOf: file("today")) else { return nil }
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
    private var _theme: ThemeVm?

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

    /// The app's theme, from each new view. Before the replica is loaded the
    /// core shows its default, not the user's choice.
    public func theme(_ view: ViewModel) {
        guard view.phase != .loading else { return }
        lock.lock()
        let changed = _theme != view.theme
        _theme = view.theme
        lock.unlock()
        // A launch with the theme the widget already has redraws nothing.
        guard changed, let store, store.readTheme()?.current != view.theme else { return }
        do {
            try store.write(theme: view.theme)
        } catch {
            return
        }
        reloader?.reloadAll()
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

    public let theme: Theme
    public let title: String
    public let rows: [Row]
    /// "3 overdue", or "".
    public let overdue: String
    public let empty: String

    public init(_ vm: TodayWidgetVm, theme: Theme) {
        self.theme = theme
        title = vm.title
        rows = vm.rows.map {
            Row(id: $0.task, title: $0.title, done: $0.done, nature: theme.nature($0.nature))
        }
        overdue = vm.overdue
        empty = vm.empty
    }

    /// The rows a widget of `capacity` rows shows, and how many more there are.
    public func shown(capacity: Int) -> (rows: [Row], more: Int) {
        let shown = Array(rows.prefix(max(capacity, 0)))
        return (shown, rows.count - shown.count)
    }

    /// Rows per family: small, medium, large. The blocks that fit under the
    /// title and the overdue line, with the "+N" line after them.
    public static let capacity = (small: 3, medium: 3, large: 10)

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
