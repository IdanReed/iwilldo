import Foundation

/// The two sides of a wide window (docs/layout.md "The split"): the sources
/// on the left and the plan on the right, with the core's share of the
/// width (each plan mode has its own).
public struct Split: Hashable {
    /// The least widths of the two sides, and the divider between them.
    public static let minSources = 300.0
    public static let minPlan = 300.0
    public static let divider = 16.0

    /// The plan's share of the width, in percent.
    public let share: Int

    public init(_ layout: LayoutVm) {
        share = Int(layout.planShare)
    }

    /// The plan's width in a window `total` wide: the core's share, or
    /// `wanted` while the divider is dragged. Never narrower than
    /// `minPlan`, and never so wide that the sources don't fit.
    public func planWidth(total: Double, wanted: Double? = nil) -> Double {
        let wanted = wanted ?? total * Double(share) / 100
        return min(max(wanted, Self.minPlan), max(total - Self.divider - Self.minSources, Self.minPlan))
    }

    /// Letting go of the divider with the plan `width` wide: its new share.
    /// Nil when that is the share it has.
    public func release(width: Double, total: Double) -> Event? {
        guard total > 0 else { return nil }
        let percent = min(max(Int((width / total * 100).rounded()), 15), 85)
        return percent == share ? nil : .nav(.setPlanShare(percent: UInt32(percent)))
    }

    /// A double tap on the divider: the mode's own share again.
    public static let reset: Event = .command(command: .resetSplit)
}
