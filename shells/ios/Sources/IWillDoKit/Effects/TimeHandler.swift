import Foundation

/// The wall clock and the device's time zone.
public protocol Clock {
    func now() -> Date
    /// The local UTC offset at `date`, in seconds.
    func utcOffset(at date: Date) -> Int
}

public struct SystemClock: Clock {
    public init() {}

    public func now() -> Date { Date() }

    public func utcOffset(at date: Date) -> Int {
        TimeZone.current.secondsFromGMT(for: date)
    }
}

/// `Time` (ADR 0003): the instant plus the zone's UTC offset at that instant
/// (the core derives "today" from it), and single timers that are never
/// cancelled (the core ignores stale ones by generation).
public struct TimeHandler {
    public let clock: Clock

    public init(clock: Clock = SystemClock()) {
        self.clock = clock
    }

    public func now() -> TimeResult {
        let date = clock.now()
        let epochMs = Int64((date.timeIntervalSince1970 * 1000).rounded(.down))
        return .now(epochMs: epochMs, utcOffsetMs: Int64(clock.utcOffset(at: date)) * 1000)
    }

    public func handle(
        _ operation: TimeOperation, executor: Executor, completion: @escaping (TimeResult) -> Void
    ) {
        switch operation {
        case .now:
            completion(now())
        case .after(let millis):
            executor.asyncAfter(milliseconds: millis) { completion(.elapsed) }
        }
    }
}
