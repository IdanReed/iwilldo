import Foundation

#if canImport(Combine)
import Combine
#endif

/// What the shell's `Core` drives: iwilldo-ffi's `CoreFfi` in the app
/// (`IWillDoCore.FfiBridge`), a fake in unit tests. Bytes are bincode.
public protocol CoreBridge: AnyObject {
    /// Send an `Event`.
    func update(_ event: [UInt8])
    /// Answer the request `id` with its operation's output.
    func resolve(_ id: UInt32, _ output: [UInt8])
    /// The current `ViewModel`.
    func view() -> [UInt8]
    /// Drop the Rust core; it finishes pending writes first.
    func close()
}

/// Where the shell runs its work: the main queue in the app, a private
/// serial queue in tests. Every `Core` method must run on it.
public protocol Executor: AnyObject {
    func async(_ work: @escaping () -> Void)
    func asyncAfter(milliseconds: UInt64, _ work: @escaping () -> Void)
}

public final class QueueExecutor: Executor {
    public let queue: DispatchQueue

    public init(queue: DispatchQueue) {
        self.queue = queue
    }

    public static let main = QueueExecutor(queue: .main)

    public func async(_ work: @escaping () -> Void) {
        // Executors serialise all work on one queue; the closures never run
        // concurrently with each other, so sending them is safe.
        nonisolated(unsafe) let work = work
        queue.async { work() }
    }

    public func asyncAfter(milliseconds: UInt64, _ work: @escaping () -> Void) {
        nonisolated(unsafe) let work = work
        let delay = DispatchTimeInterval.milliseconds(Int(min(milliseconds, UInt64(Int32.max))))
        queue.asyncAfter(deadline: .now() + delay) { work() }
    }
}

/// The effect handlers the shell performs (docs/core.md, "Effects"). `Store`
/// never gets here: Rust handles it.
public struct EffectHandlers {
    public var time: TimeHandler
    public var http: HttpHandler
    public var auth: AuthHandler
    public var platform: PlatformHandler
    public var widgets: WidgetsHandler

    public init(
        time: TimeHandler, http: HttpHandler, auth: AuthHandler, platform: PlatformHandler,
        widgets: WidgetsHandler
    ) {
        self.time = time
        self.http = http
        self.auth = auth
        self.platform = platform
        self.widgets = widgets
    }
}

/// The shell's side of the Crux bridge: sends events, performs the effects
/// the core hands back (`Render`, `Http`, `Time`, `Auth`, `Platform`,
/// `Widgets`) and keeps the current `ViewModel`.
///
/// No behaviour lives here, and `Store` never shows up: Rust handles it on
/// its own worker thread. Effects arrive through `CruxShell` on Rust threads
/// (or during `update` itself) and hop to the executor; outputs are resolved
/// on the executor. `Platform` and `Widgets` are notifications, never
/// resolved.
public final class Core {
    public private(set) var view: ViewModel {
        willSet { willChange() }
        didSet { observers.values.forEach { $0(view) } }
    }

    public let executor: Executor
    private let handlers: EffectHandlers
    private var bridge: CoreBridge!
    private var closed = false
    private var observers: [UUID: (ViewModel) -> Void] = [:]

    /// `makeBridge` gets the callback for `CruxShell.process_effects`; it may
    /// be called on any thread.
    public init(
        executor: Executor,
        handlers: EffectHandlers,
        makeBridge: (_ processEffects: @escaping ([UInt8]) -> Void) -> CoreBridge
    ) {
        self.executor = executor
        self.handlers = handlers
        let inbox = EffectInbox(executor: executor)
        let bridge = makeBridge { bytes in inbox.receive(bytes) }
        self.view = (try? ViewModel.fromBincode(bridge.view())) ?? .placeholder
        self.bridge = bridge
        inbox.core = self
        handlers.platform.events.onHint = { [weak self] hint in
            executor.async { self?.update(.app(.serverHint(space: hint.space, seq: hint.seq))) }
        }
    }

    /// Send an event to the core.
    public func update(_ event: Event) {
        guard !closed else { return }
        bridge.update(event.bincode())
    }

    /// Called with every new view until the token is cancelled.
    @discardableResult
    public func observe(_ observer: @escaping (ViewModel) -> Void) -> ObserverToken {
        let id = UUID()
        observers[id] = observer
        return ObserverToken { [weak self] in self?.observers[id] = nil }
    }

    /// Frees the Rust core, which finishes pending writes before returning.
    public func close() {
        guard !closed else { return }
        closed = true
        handlers.platform.events.stop()
        bridge.close()
    }

    public var isClosed: Bool { closed }

    // MARK: effects

    fileprivate func handle(_ bytes: [UInt8]) {
        guard !closed else { return }
        let requests: [Request]
        do {
            requests = try Requests.fromBincode(bytes).value
        } catch {
            assertionFailure("undecodable effect batch: \(error)")
            return
        }
        var render = false
        for request in requests {
            let id = request.id
            switch request.effect {
            case .render:
                render = true
            case .http(let operation):
                handlers.http.perform(operation) { [weak self] in self?.resolve(id, $0) }
            case .time(let operation):
                handlers.time.handle(operation, executor: executor) { [weak self] in self?.resolve(id, $0) }
            case .auth(let operation):
                handlers.auth.handle(operation) { [weak self] in self?.resolve(id, $0) }
            case .platform(let operation):
                handlers.platform.handle(operation)
            case .widgets(let operation):
                handlers.widgets.handle(operation)
            }
        }
        if render, let fresh = try? ViewModel.fromBincode(bridge.view()) {
            view = fresh
        }
    }

    /// Resolves on the executor, whatever thread the handler finished on.
    private func resolve<Output: WireType>(_ id: UInt32, _ output: Output) {
        let bytes = output.bincode()
        executor.async { [weak self] in
            guard let self, !self.closed else { return }
            self.bridge.resolve(id, bytes)
        }
    }
}

public final class ObserverToken {
    private let cancelAction: () -> Void

    init(_ cancel: @escaping () -> Void) {
        cancelAction = cancel
    }

    public func cancel() {
        cancelAction()
    }
}

/// Receives `process_effects` on Rust threads and hops to the executor.
private final class EffectInbox {
    weak var core: Core?
    let executor: Executor

    init(executor: Executor) {
        self.executor = executor
    }

    func receive(_ bytes: [UInt8]) {
        executor.async { [weak self] in self?.core?.handle(bytes) }
    }
}

#if canImport(Combine)
extension Core: ObservableObject {
    fileprivate func willChange() {
        objectWillChange.send()
    }
}
#else
extension Core {
    fileprivate func willChange() {}
}
#endif
