import Foundation

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The app's UI services `Platform` drives (UIKit in `IWillDoApp`, a
/// recorder in tests).
public protocol PlatformUI: AnyObject {
    func openURL(_ url: URL)
    func copyText(_ text: String)
    func haptic()
    /// A capture-only surface (the share extension, later) may close.
    func closeWindow()
}

/// `Platform`: fire-and-forget, never resolved.
public struct PlatformHandler {
    public let ui: PlatformUI
    public let events: ServerEvents

    public init(ui: PlatformUI, events: ServerEvents) {
        self.ui = ui
        self.events = events
    }

    public func handle(_ operation: PlatformOperation) {
        switch operation {
        case .openUrl(let url):
            if let url = URL(string: url) { ui.openURL(url) }
        case .copyText(let text):
            ui.copyText(text)
        case .haptic:
            ui.haptic()
        case .listenEvents(let url, let bearer):
            events.listen(url: url, bearer: bearer)
        case .stopEvents:
            events.stop()
        case .closeWindow:
            ui.closeWindow()
        }
    }
}

/// An open server-sent-events stream; `cancel` closes it.
public protocol EventStreamHandle: AnyObject {
    func cancel()
}

/// Opens `GET` streams and hands back their lines (URLSession in the app, a
/// fake in tests).
public protocol EventStreamTransport: AnyObject {
    func open(_ request: URLRequest, onLine: @escaping (String) -> Void) -> EventStreamHandle
}

/// `Platform::ListenEvents` / `StopEvents`: the server's live-update stream
/// (`GET /api/v1/events`). Each `data: {"space","seq"}` line becomes a
/// [Hint] for the core (`AppEvent.serverHint`); the core decides whether to
/// sync. One stream at a time: a new `listen` (sent after every token
/// refresh) replaces the old one. Nothing is retried here; the core
/// re-issues `ListenEvents` on foreground and after the next refresh.
/// Plain `http://` only when `allowInsecure` (debug builds).
public final class ServerEvents {
    public struct Hint: Equatable {
        public let space: String
        public let seq: UInt64

        public init(space: String, seq: UInt64) {
            self.space = space
            self.seq = seq
        }
    }

    private let transport: EventStreamTransport
    private let allowInsecure: Bool
    private let lock = NSLock()
    private var stream: EventStreamHandle?
    /// Set by `Core`; called on the transport's thread.
    public var onHint: ((Hint) -> Void)?

    public init(transport: EventStreamTransport, allowInsecure: Bool = false) {
        self.transport = transport
        self.allowInsecure = allowInsecure
    }

    public func listen(url: String, bearer: String) {
        stop()
        guard let parsed = URL(string: url), parsed.scheme == "https" || (allowInsecure && parsed.scheme == "http")
        else { return }
        var request = URLRequest(url: parsed)
        request.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization")
        request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
        let handle = transport.open(request) { [weak self] line in
            if let hint = ServerEvents.parseHint(line) { self?.onHint?(hint) }
        }
        lock.lock()
        stream = handle
        lock.unlock()
    }

    public func stop() {
        lock.lock()
        let old = stream
        stream = nil
        lock.unlock()
        old?.cancel()
    }

    /// A hint from one line of the stream, or nil for any other line.
    public static func parseHint(_ line: String) -> Hint? {
        guard line.hasPrefix("data:") else { return nil }
        let json = Data(line.dropFirst("data:".count).utf8)
        guard let object = try? JSONSerialization.jsonObject(with: json) as? [String: Any],
            let space = object["space"] as? String,
            let seq = (object["seq"] as? NSNumber)?.uint64Value
        else { return nil }
        return Hint(space: space, seq: seq)
    }
}

/// `EventStreamTransport` over `URLSession`: a data task whose bytes are
/// split into lines as they arrive.
public final class URLSessionEventStreams: NSObject, EventStreamTransport, URLSessionDataDelegate {
    private final class Stream: EventStreamHandle {
        let task: URLSessionDataTask
        let onLine: (String) -> Void
        var buffer = Data()

        init(task: URLSessionDataTask, onLine: @escaping (String) -> Void) {
            self.task = task
            self.onLine = onLine
        }

        func cancel() {
            task.cancel()
        }
    }

    private let lock = NSLock()
    private var streams: [Int: Stream] = [:]
    private lazy var session: URLSession = {
        let configuration = URLSessionConfiguration.default
        // The stream stays open while the app is in front.
        configuration.timeoutIntervalForRequest = .infinity
        configuration.timeoutIntervalForResource = .infinity
        return URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
    }()

    public override init() {}

    public func open(_ request: URLRequest, onLine: @escaping (String) -> Void) -> EventStreamHandle {
        let task = session.dataTask(with: request)
        let stream = Stream(task: task, onLine: onLine)
        lock.lock()
        streams[task.taskIdentifier] = stream
        lock.unlock()
        task.resume()
        return stream
    }

    public func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        lock.lock()
        let stream = streams[dataTask.taskIdentifier]
        lock.unlock()
        guard let stream else { return }
        stream.buffer.append(data)
        while let newline = stream.buffer.firstIndex(of: UInt8(ascii: "\n")) {
            let line = stream.buffer[stream.buffer.startIndex..<newline]
            stream.buffer.removeSubrange(stream.buffer.startIndex...newline)
            var text = String(decoding: line, as: UTF8.self)
            if text.hasSuffix("\r") { text.removeLast() }
            stream.onLine(text)
        }
    }

    public func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        lock.lock()
        streams[task.taskIdentifier] = nil
        lock.unlock()
    }
}

/// `Widgets`: the Today widget's latest view model. The WidgetKit extension
/// that shows it (read-only) is M3's; for now it is kept for whoever asks.
public final class WidgetsHandler {
    private let lock = NSLock()
    private var _latest: TodayWidgetVm?

    public init() {}

    public var latest: TodayWidgetVm? {
        lock.lock()
        defer { lock.unlock() }
        return _latest
    }

    public func handle(_ operation: WidgetsOperation) {
        switch operation {
        case .update(let today):
            lock.lock()
            _latest = today
            lock.unlock()
        }
    }
}
