import Foundation

/// Where the app keeps its files, and what `AppEvent.start` tells the core.
public struct AppEnvironment {
    /// The SQLite replica (`DeviceStore`).
    public var databasePath: String
    /// Files the core asks for (the unsynced export on a dataset change).
    public var filesDir: String
    public var appVersion: String
    /// A debug build: plain HTTP to local servers, the server and issuer
    /// settings (PLAN §4).
    public var debugBuild: Bool

    public init(databasePath: String, filesDir: String, appVersion: String, debugBuild: Bool = false) {
        self.databasePath = databasePath
        self.filesDir = filesDir
        self.appVersion = appVersion
        self.debugBuild = debugBuild
    }

    /// Application Support (backed up, not user-visible): the replica, and
    /// `files/` for exports.
    public static func standard(appVersion: String, debugBuild: Bool) -> AppEnvironment {
        let fm = FileManager.default
        let support = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("IWillDo", isDirectory: true)
        let files = support.appendingPathComponent("files", isDirectory: true)
        try? fm.createDirectory(at: files, withIntermediateDirectories: true)
        return AppEnvironment(
            databasePath: support.appendingPathComponent("iwilldo.db").path,
            filesDir: files.path,
            appVersion: appVersion,
            debugBuild: debugBuild)
    }

    /// `PlatformInfo` for `AppEvent.start`; `processNode` is random per
    /// process.
    public func platformInfo(
        systemDark: Bool, processNode: UInt64 = UInt64.random(in: 1...UInt64.max), captureOnly: Bool = false
    ) -> PlatformInfo {
        PlatformInfo(
            kind: .ios, processNode: processNode, filesDir: filesDir, systemDark: systemDark,
            appVersion: appVersion, debug: debugBuild, captureOnly: captureOnly)
    }
}

/// The app's lifecycle as events (docs/core.md, Lifecycle): `Start` once,
/// then `Foreground` whenever the scene becomes active, `Background` when it
/// leaves, `SystemTheme` when the system flips between light and dark.
/// Captures shared while the app was away are sent on foreground.
public final class Lifecycle {
    private let send: (Event) -> Void
    private let captures: CaptureQueue?
    private var systemDark: Bool
    private var started = false

    public init(systemDark: Bool, captures: CaptureQueue?, send: @escaping (Event) -> Void) {
        self.systemDark = systemDark
        self.captures = captures
        self.send = send
    }

    public func start(_ platform: PlatformInfo) {
        guard !started else { return }
        started = true
        systemDark = platform.systemDark
        send(.app(.start(platform: platform)))
    }

    /// The scene became active (on launch too).
    public func foreground(systemDark dark: Bool) {
        if dark != systemDark {
            systemDark = dark
            send(.app(.systemTheme(dark: dark)))
        }
        send(.app(.foreground))
        captures?.drainEvents().forEach(send)
    }

    public func background() {
        send(.app(.background))
    }

    public func systemThemeChanged(dark: Bool) {
        guard dark != systemDark else { return }
        systemDark = dark
        send(.app(.systemTheme(dark: dark)))
    }
}

/// A background sync (`BGAppRefreshTask`): drain shared captures, ask the
/// core to sync, then wait until the round ends. Finishes `true` when the
/// core reports idle after syncing (or is signed out: nothing to do),
/// `false` on an error, offline, or the timeout.
///
/// On a cold background launch the core keeps `BackgroundSync` until its
/// replica is loaded (`Phase::Loading`), then reads the stored session and
/// either is signed out or runs the round.
public final class BackgroundSync {
    private let core: Core
    private let captures: CaptureQueue?
    private var token: ObserverToken?
    private var completion: ((Bool) -> Void)?
    private var sawSyncing = false

    public init(core: Core, captures: CaptureQueue? = nil) {
        self.core = core
        self.captures = captures
    }

    /// On the core's executor. The wait keeps itself alive until it ends.
    public func run(timeout: TimeInterval = 25, completion: @escaping (Bool) -> Void) {
        self.completion = completion
        token = core.observe { view in self.check(view) }
        captures?.drainEvents().forEach(core.update)
        core.update(.app(.backgroundSync))
        check(core.view)
        core.executor.asyncAfter(milliseconds: UInt64(timeout * 1000)) { self.finish(false) }
    }

    /// Ends the wait (the system's expiration handler).
    public func cancel() {
        finish(false)
    }

    private func check(_ view: ViewModel) {
        guard completion != nil, view.phase != .loading else { return }
        switch view.sync.state {
        case .signedOut:
            finish(true)
        case .syncing:
            sawSyncing = true
        case .idle:
            if sawSyncing { finish(true) }
        case .offline, .error:
            if sawSyncing { finish(false) }
        }
    }

    private func finish(_ success: Bool) {
        guard let completion else { return }
        self.completion = nil
        token?.cancel()
        token = nil
        completion(success)
    }
}
