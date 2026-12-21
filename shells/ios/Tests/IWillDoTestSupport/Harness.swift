import Foundation
import IWillDoKit

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The executor of a test: a private serial queue. Test code reads and
/// drives the `Core` only through `sync`, as the app does on the main queue.
/// Timers (`asyncAfter`) are parked until the test fires them.
public final class TestExecutor: Executor {
    public let queue = DispatchQueue(label: "iwilldo.test.executor")
    private let lock = NSLock()
    private var timers: [(UInt64, () -> Void)] = []

    public init() {}

    public func async(_ work: @escaping () -> Void) {
        // Executors serialise all work on one queue; the closures never run
        // concurrently with each other, so sending them is safe.
        nonisolated(unsafe) let work = work
        queue.async { work() }
    }

    public func asyncAfter(milliseconds: UInt64, _ work: @escaping () -> Void) {
        lock.lock()
        timers.append((milliseconds, work))
        lock.unlock()
    }

    /// The delays of the timers armed and not fired yet.
    public var armed: [UInt64] {
        lock.lock()
        defer { lock.unlock() }
        return timers.map(\.0)
    }

    /// Fires every timer armed so far, on the queue.
    public func fireTimers() {
        lock.lock()
        let due = timers
        timers = []
        lock.unlock()
        for (_, work) in due { async(work) }
    }

    public func sync<T>(_ work: () -> T) -> T {
        queue.sync(execute: work)
    }

    /// Polls `condition` on the queue until it holds or `timeout` passes.
    public func wait(timeout: TimeInterval = 10, _ condition: @escaping () -> Bool) -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if sync(condition) { return true }
            Thread.sleep(forTimeInterval: 0.01)
        }
        return sync(condition)
    }
}

/// An `HttpTransport` whose requests the test answers by hand.
public final class FakeTransport: HttpTransport {
    public typealias Completion = (Result<(HTTPURLResponse, Data), Error>) -> Void

    public typealias Responder = (URLRequest) -> Result<(HTTPURLResponse, Data), Error>

    private let lock = NSLock()
    private var log: [URLRequest] = []
    private var pending: [(URLRequest, Completion)] = []
    private let responder: Responder?

    /// Requests wait for `respond`/`fail`.
    public init() {
        responder = nil
    }

    /// Every request is answered at once by `responder`.
    public init(responder: @escaping Responder) {
        self.responder = responder
    }

    public func send(_ request: URLRequest, completion: @escaping Completion) {
        lock.lock()
        log.append(request)
        if responder == nil { pending.append((request, completion)) }
        lock.unlock()
        if let responder { completion(responder(request)) }
    }

    /// A JSON answer for a responder.
    public static func response(_ url: URL, status: Int, json: String) -> Result<(HTTPURLResponse, Data), Error> {
        let response = HTTPURLResponse(
            url: url, statusCode: status, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": "application/json"])!
        return .success((response, Data(json.utf8)))
    }

    /// Every request sent so far.
    public var requests: [URLRequest] {
        lock.lock()
        defer { lock.unlock() }
        return log
    }

    /// The requests not answered yet.
    public var waiting: [URLRequest] {
        lock.lock()
        defer { lock.unlock() }
        return pending.map(\.0)
    }

    private func next(_ matching: (URLRequest) -> Bool) -> (URLRequest, Completion)? {
        lock.lock()
        defer { lock.unlock() }
        guard let i = pending.firstIndex(where: { matching($0.0) }) else { return nil }
        return pending.remove(at: i)
    }

    /// Answers the oldest pending request (with `path`, if given); false if
    /// there is none.
    @discardableResult
    public func respond(
        path: String? = nil, status: Int, body: String, headers: [String: String] = [:]
    ) -> Bool {
        guard let (request, completion) = next({ path == nil || $0.url?.path == path }) else { return false }
        let response = HTTPURLResponse(
            url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)!
        completion(.success((response, Data(body.utf8))))
        return true
    }

    /// Fails the oldest pending request; false if there is none.
    @discardableResult
    public func fail(_ error: Error) -> Bool {
        guard let (_, completion) = next({ _ in true }) else { return false }
        completion(.failure(error))
        return true
    }
}

/// An `EventStreamTransport` the test feeds by hand.
public final class FakeEventStreams: EventStreamTransport {
    public final class Stream: EventStreamHandle {
        public let request: URLRequest
        let onLine: (String) -> Void
        public private(set) var cancelled = false

        init(request: URLRequest, onLine: @escaping (String) -> Void) {
            self.request = request
            self.onLine = onLine
        }

        public func cancel() {
            cancelled = true
        }

        /// A line arrives from the server (on a background thread, as from URLSession).
        public func send(_ line: String) {
            let onLine = self.onLine
            DispatchQueue.global().async { onLine(line) }
        }
    }

    private let lock = NSLock()
    private var _opened: [Stream] = []

    public init() {}

    public var opened: [Stream] {
        lock.lock()
        defer { lock.unlock() }
        return _opened
    }

    public func open(_ request: URLRequest, onLine: @escaping (String) -> Void) -> EventStreamHandle {
        let stream = Stream(request: request, onLine: onLine)
        lock.lock()
        _opened.append(stream)
        lock.unlock()
        return stream
    }
}

/// A `PlatformUI` that records what it was asked to do.
public final class RecordingPlatformUI: PlatformUI {
    private let lock = NSLock()
    private var _log: [String] = []

    public init() {}

    public var log: [String] {
        lock.lock()
        defer { lock.unlock() }
        return _log
    }

    private func record(_ entry: String) {
        lock.lock()
        _log.append(entry)
        lock.unlock()
    }

    public func openURL(_ url: URL) { record("open \(url.absoluteString)") }
    public func copyText(_ text: String) { record("copy \(text)") }
    public func haptic() { record("haptic") }
    public func closeWindow() { record("close") }
}

/// A fixed instant in a fixed zone.
public struct FixedClock: Clock {
    public let date: Date
    public let offsetSeconds: Int

    public init(date: Date, offsetSeconds: Int = 0) {
        self.date = date
        self.offsetSeconds = offsetSeconds
    }

    /// Noon UTC on Sunday 2026-12-20 (the core's test day): the plan shows
    /// Monday 14 to Sunday 27 December.
    public static let testDay = FixedClock(date: Date(timeIntervalSince1970: 1_797_768_000))

    public func now() -> Date { date }

    public func utcOffset(at date: Date) -> Int { offsetSeconds }
}

/// A `Core` on a test executor, with the real effect handlers over fakes: a
/// fixed clock, a hand-answered Http transport, in-memory secure storage, a
/// recording platform UI and hand-fed event streams.
public final class TestShell {
    public let executor = TestExecutor()
    public let transport = FakeTransport()
    public let streams = FakeEventStreams()
    public let ui = RecordingPlatformUI()
    public let secure: InMemorySecureStore
    public let widgets: WidgetsHandler
    public private(set) var core: Core!

    /// `browser` enables the sign-in (over the same hand-answered transport);
    /// `widgets` may write an App Group payload.
    public init(
        allowInsecure: Bool = true,
        clock: Clock = FixedClock.testDay,
        session: AuthSession? = nil,
        browser: WebAuthenticator? = nil,
        widgets: WidgetsHandler = WidgetsHandler(),
        makeBridge: @escaping (_ processEffects: @escaping ([UInt8]) -> Void) -> CoreBridge
    ) {
        secure = InMemorySecureStore(session.map { Data($0.bincode()) })
        self.widgets = widgets
        let auth = browser.map {
            AuthHandler(
                store: secure, browser: $0, transport: transport, clock: clock,
                config: AuthConfig(allowInsecureIssuer: allowInsecure))
        } ?? AuthHandler(store: secure)
        let handlers = EffectHandlers(
            time: TimeHandler(clock: clock),
            http: HttpHandler(transport: transport, allowInsecure: allowInsecure),
            auth: auth,
            platform: PlatformHandler(
                ui: ui, events: ServerEvents(transport: streams, allowInsecure: allowInsecure)),
            widgets: widgets)
        executor.sync {
            core = Core(executor: executor, handlers: handlers, makeBridge: makeBridge)
        }
    }

    public var view: ViewModel { executor.sync { core.view } }

    public func send(_ event: Event) {
        executor.sync { core.update(event) }
    }

    /// Several events for one gesture, in order.
    public func send(_ gesture: [Event]) {
        executor.sync { gesture.forEach(core.update) }
    }

    /// The screen the SwiftUI views would draw now.
    public var screen: AppScreen { AppScreen(view) }

    /// Waits until `condition` holds for the shell's view.
    public func wait(timeout: TimeInterval = 10, until condition: @escaping (ViewModel) -> Bool) -> Bool {
        executor.wait(timeout: timeout) { condition(self.core.view) }
    }

    public func close() {
        executor.sync { core.close() }
    }
}

/// A temporary directory, removed by `remove()`.
public struct TempDir {
    public let url: URL
    public var path: String { url.path }

    public init() {
        url = FileManager.default.temporaryDirectory
            .appendingPathComponent("iwilldo-test-\(UUID().uuidString)", isDirectory: true)
        try! FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
    }

    public func remove() {
        try? FileManager.default.removeItem(at: url)
    }
}

extension ViewModel {
    /// (title, done) of the plan's day `date`: todo, then done.
    public func tasks(on date: String) -> [(String, Bool)] {
        guard let day = plan.days.first(where: { $0.date == date }) else { return [] }
        return (day.list.rows + day.list.done).filter { $0.kind == .task }.map { ($0.title, $0.done) }
    }

    /// The row titled `title` on the plan's day `date`.
    public func row(on date: String, titled title: String) -> RowVm? {
        guard let day = plan.days.first(where: { $0.date == date }) else { return nil }
        return (day.list.rows + day.list.done).first { $0.title == title }
    }

    /// (title, done) of the selected source's lists.
    public var listed: [(String, Bool)] {
        sources.lists.flatMap { ($0.rows + $0.done).filter { $0.kind == .task }.map { ($0.title, $0.done) } }
    }
}
