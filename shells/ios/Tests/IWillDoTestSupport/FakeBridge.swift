import Foundation
import IWillDoKit

/// A `CoreBridge` without Rust: records what the shell sends and lets a test
/// play the core's side (emit effect batches, set the view).
public final class FakeBridge: CoreBridge {
    private let lock = NSLock()
    private var _events: [Event] = []
    private var _resolved: [(UInt32, [UInt8])] = []
    private var _view: ViewModel
    private var _closed = false
    private var processEffects: (([UInt8]) -> Void)?

    public init(view: ViewModel = ViewModel(loaded: false, lists: [], server: "", error: nil)) {
        _view = view
    }

    /// The factory `Core.init` takes.
    public func make(_ processEffects: @escaping ([UInt8]) -> Void) -> CoreBridge {
        self.processEffects = processEffects
        return self
    }

    public func update(_ event: [UInt8]) {
        let decoded = try! Event.fromBincode(event)
        lock.lock()
        _events.append(decoded)
        lock.unlock()
    }

    public func resolve(_ id: UInt32, _ output: [UInt8]) {
        lock.lock()
        _resolved.append((id, output))
        lock.unlock()
    }

    public func view() -> [UInt8] {
        lock.lock()
        defer { lock.unlock() }
        return _view.bincode()
    }

    public func close() {
        lock.lock()
        _closed = true
        lock.unlock()
    }

    // MARK: the test's side

    public var events: [Event] {
        lock.lock()
        defer { lock.unlock() }
        return _events
    }

    public var resolved: [(UInt32, [UInt8])] {
        lock.lock()
        defer { lock.unlock() }
        return _resolved
    }

    public var closed: Bool {
        lock.lock()
        defer { lock.unlock() }
        return _closed
    }

    public func setView(_ view: ViewModel) {
        lock.lock()
        _view = view
        lock.unlock()
    }

    /// Hands `requests` to the shell, as `CruxShell.process_effects` would,
    /// from a background thread.
    public func emit(_ requests: [Request]) {
        let bytes = Requests(value: requests).bincode()
        let sink = processEffects!
        DispatchQueue.global().async { sink(bytes) }
    }
}
