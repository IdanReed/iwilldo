import Foundation
import IWillDoFFI
@_exported import IWillDoKit

/// IWillDoKit's `CoreBridge` over iwilldo-ffi (BoltFFI's generated `CoreFfi`).
public final class FfiBridge: CoreBridge {
    private var ffi: CoreFfi?

    /// Opens (or creates) the replica at `databasePath`; the store writes
    /// files the core asks for (the unsynced export on a dataset change)
    /// into `filesDir`.
    public init(databasePath: String, filesDir: String, processEffects: @escaping ([UInt8]) -> Void) {
        ffi = CoreFfi(shell: Shell(processEffects), dbPath: databasePath, filesDir: filesDir)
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
    /// A core over the real FFI on the replica at `databasePath`. Send
    /// `start(filesDir:…)` next.
    public static func open(
        databasePath: String, filesDir: String, executor: Executor = QueueExecutor.main,
        handlers: EffectHandlers
    ) -> Core {
        Core(executor: executor, handlers: handlers) { processEffects in
            FfiBridge(databasePath: databasePath, filesDir: filesDir, processEffects: processEffects)
        }
    }

    /// `AppEvent.start`, then `foreground` (a mobile app starts on the
    /// screen). `processNode` is random per process: each mints ids that
    /// can't collide with another's on the same replica.
    public func start(
        filesDir: String, systemDark: Bool = false, appVersion: String = "0.1.0", debug: Bool,
        processNode: UInt64 = UInt64.random(in: 1...UInt64.max)
    ) {
        let platform = PlatformInfo(
            kind: .ios, processNode: processNode, filesDir: filesDir, systemDark: systemDark,
            appVersion: appVersion, debug: debug, captureOnly: false)
        update(.app(.start(platform: platform)))
        update(.app(.foreground))
    }
}

/// Development and test helpers over iwilldo-ffi.
public enum DevTools {
    /// Gives a replica one local space (what a first sync would write), so
    /// tasks can be added without a server; returns its id, or "" if the
    /// file can't be written. Call it before a core opens the file.
    public static func seedLocalSpace(databasePath: String, name: String) -> String {
        IWillDoFFI.seedLocalSpace(dbPath: databasePath, name: name)
    }
}
