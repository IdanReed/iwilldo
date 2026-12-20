import Foundation
import IWillDoFFI
@_exported import IWillDoKit

/// IWillDoKit's `CoreBridge` over iwilldo-ffi (BoltFFI's generated `CoreFfi`).
public final class FfiBridge: CoreBridge {
    private var ffi: CoreFfi?

    /// Opens (or creates) the SQLite database at `databasePath`.
    public init(databasePath: String, processEffects: @escaping ([UInt8]) -> Void) {
        ffi = CoreFfi(shell: Shell(processEffects), dbPath: databasePath)
    }

    public func update(_ event: [UInt8]) {
        ffi?.update(event: Data(event))
    }

    public func resolve(_ id: UInt32, _ output: [UInt8]) {
        ffi?.resolve(effectId: id, output: Data(output))
    }

    public func view() -> [UInt8] {
        guard let ffi else { return [] }
        return [UInt8](ffi.view())
    }

    /// Releasing `CoreFfi` drops the Rust core, which flushes the store
    /// worker's queue and joins it before returning.
    public func close() {
        ffi = nil
    }

    /// `CruxShell`, called on Rust worker threads (and during `update`).
    private final class Shell: CruxShell {
        let sink: ([UInt8]) -> Void

        init(_ sink: @escaping ([UInt8]) -> Void) {
            self.sink = sink
        }

        func processEffects(bytes: Data) {
            sink([UInt8](bytes))
        }
    }
}

extension Core {
    /// A core over the real FFI, persisting to the SQLite file at
    /// `databasePath`. Send `start(node:)` next.
    public static func open(
        databasePath: String, executor: Executor = QueueExecutor.main, http: HttpHandler
    ) -> Core {
        Core(executor: executor, http: http) { processEffects in
            FfiBridge(databasePath: databasePath, processEffects: processEffects)
        }
    }

    /// `Event.start` with a random node: each core mints task ids that can't
    /// collide with another core's (or process's) on the same replica.
    public func start(node: UInt64 = UInt64.random(in: 1...UInt64.max)) {
        update(.start(node: node))
    }
}
