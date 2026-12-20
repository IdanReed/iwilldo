import Foundation
import IWillDoKit

#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// The executor of a test: a private serial queue. Test code reads and
/// drives the `Core` only through `sync`, as the app does on the main queue.
public final class TestExecutor: Executor {
    public let queue = DispatchQueue(label: "iwilldo.test.executor")

    public init() {}

    public func async(_ work: @escaping () -> Void) {
        // Executors serialise all work on one queue; the closures never run
        // concurrently with each other, so sending them is safe.
        nonisolated(unsafe) let work = work
        queue.async { work() }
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

    private let lock = NSLock()
    private var log: [URLRequest] = []
    private var pending: [(URLRequest, Completion)] = []

    public init() {}

    public func send(_ request: URLRequest, completion: @escaping Completion) {
        lock.lock()
        log.append(request)
        pending.append((request, completion))
        lock.unlock()
    }

    /// Every request sent so far.
    public var requests: [URLRequest] {
        lock.lock()
        defer { lock.unlock() }
        return log
    }

    private func next() -> (URLRequest, Completion)? {
        lock.lock()
        defer { lock.unlock() }
        return pending.isEmpty ? nil : pending.removeFirst()
    }

    /// Answers the oldest pending request; false if there is none.
    @discardableResult
    public func respond(status: Int, body: String, headers: [String: String] = [:]) -> Bool {
        guard let (request, completion) = next() else { return false }
        let response = HTTPURLResponse(
            url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)!
        completion(.success((response, Data(body.utf8))))
        return true
    }

    /// Fails the oldest pending request; false if there is none.
    @discardableResult
    public func fail(_ error: Error) -> Bool {
        guard let (_, completion) = next() else { return false }
        completion(.failure(error))
        return true
    }
}

/// A `Core` on a test executor with a fake Http transport, over any bridge.
public final class TestShell {
    public let executor = TestExecutor()
    public let transport = FakeTransport()
    public private(set) var core: Core!

    public init(
        allowInsecure: Bool = true,
        makeBridge: @escaping (_ processEffects: @escaping ([UInt8]) -> Void) -> CoreBridge
    ) {
        let http = HttpHandler(transport: transport, allowInsecure: allowInsecure)
        executor.sync {
            core = Core(executor: executor, http: http, makeBridge: makeBridge)
        }
    }

    public var view: ViewModel { executor.sync { core.view } }

    public func send(_ event: Event) {
        executor.sync { core.update(event) }
    }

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
    /// (title, done) of `list`, in display order.
    public func tasks(_ list: ListId) -> [(String, Bool)] {
        lists.first { $0.id == list }?.tasks.map { ($0.title, $0.done) } ?? []
    }

    public func task(titled title: String) -> TaskVm? {
        lists.flatMap(\.tasks).first { $0.title == title }
    }
}
