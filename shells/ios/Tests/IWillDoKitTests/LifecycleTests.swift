import Foundation
import IWillDoKit
import IWillDoTestSupport
import XCTest

/// The app's lifecycle as events, and the background refresh's wait.
final class LifecycleTests: XCTestCase {
    private var dir: TempDir!

    override func setUp() { dir = TempDir() }
    override func tearDown() { dir.remove() }

    func testStartForegroundBackgroundAndTheme() throws {
        var sent: [Event] = []
        let queue = CaptureQueue(container: dir.url)
        try queue.enqueue("Shared while away")
        let lifecycle = Lifecycle(systemDark: false, captures: queue) { sent.append($0) }
        let env = AppEnvironment(databasePath: "/db", filesDir: "/files", appVersion: "0.1.0", debugBuild: true)
        let platform = env.platformInfo(systemDark: false, processNode: 7)
        XCTAssertEqual(
            platform,
            PlatformInfo(kind: .ios, processNode: 7, filesDir: "/files", systemDark: false, appVersion: "0.1.0", debug: true, captureOnly: false))
        lifecycle.start(platform)
        lifecycle.start(platform)
        lifecycle.foreground(systemDark: false)
        lifecycle.background()
        lifecycle.foreground(systemDark: true)
        lifecycle.systemThemeChanged(dark: true)
        lifecycle.systemThemeChanged(dark: false)
        XCTAssertEqual(sent, [
            .app(.start(platform: platform)),
            .app(.foreground),
            .capture(text: "Shared while away"),
            .app(.background),
            .app(.systemTheme(dark: true)),
            .app(.foreground),
            .app(.systemTheme(dark: false)),
        ])
    }

    private func view(_ phase: Phase, _ state: SyncState) -> ViewModel {
        var view = ViewModel.placeholder
        view.phase = phase
        view.sync.state = state
        return view
    }

    /// The core renders `view`; returns once the shell has it (a Render
    /// re-reads the bridge's latest view, so renders are taken one at a time).
    private func render(_ bridge: FakeBridge, _ view: ViewModel, _ shell: TestShell) {
        bridge.setView(view)
        bridge.emit([Request(id: 0, effect: .render(RenderOperation()))])
        XCTAssertTrue(shell.wait { $0 == view })
    }

    private func background(_ bridge: FakeBridge, _ shell: TestShell, captures: CaptureQueue? = nil) -> (() -> Bool?) {
        var result: Bool?
        let lock = NSLock()
        shell.executor.sync {
            BackgroundSync(core: shell.core, captures: captures).run(timeout: 5) { ok in
                lock.lock()
                result = ok
                lock.unlock()
            }
        }
        return {
            lock.lock()
            defer { lock.unlock() }
            return result
        }
    }

    func testABackgroundSyncWaitsForTheRound() throws {
        let bridge = FakeBridge()
        let shell = TestShell(makeBridge: bridge.make)
        let queue = CaptureQueue(container: dir.url)
        try queue.enqueue("From the share sheet")
        let result = background(bridge, shell, captures: queue)
        XCTAssertEqual(bridge.events, [.capture(text: "From the share sheet"), .app(.backgroundSync)])
        render(bridge, view(.loading, .signedOut), shell)
        render(bridge, view(.ready, .idle), shell)
        _ = shell.executor.sync { true }
        XCTAssertNil(result(), "idle before the round started is the old view")
        render(bridge, view(.ready, .syncing), shell)
        render(bridge, view(.ready, .idle), shell)
        XCTAssertTrue(shell.executor.wait { result() == true })
    }

    func testSignedOutHasNothingToDoAndOfflineFails() {
        let bridge = FakeBridge()
        let shell = TestShell(makeBridge: bridge.make)
        let signedOut = background(bridge, shell)
        render(bridge, view(.ready, .signedOut), shell)
        XCTAssertTrue(shell.executor.wait { signedOut() == true })

        // Signed in again, then a round that can't reach the server.
        render(bridge, view(.ready, .idle), shell)
        let offline = background(bridge, shell)
        render(bridge, view(.ready, .syncing), shell)
        render(bridge, view(.ready, .offline), shell)
        XCTAssertTrue(shell.executor.wait { offline() == false })
    }

    func testTheSystemsExpiryEndsTheWait() {
        let bridge = FakeBridge()
        let shell = TestShell(makeBridge: bridge.make)
        var result: Bool?
        shell.executor.sync {
            let sync = BackgroundSync(core: shell.core)
            sync.run { result = $0 }
            sync.cancel()
            sync.cancel()
        }
        XCTAssertEqual(shell.executor.sync { result }, false)
        // The timeout fires later: already finished, nothing happens twice.
        shell.executor.fireTimers()
        XCTAssertEqual(shell.executor.sync { result }, false)
    }
}
