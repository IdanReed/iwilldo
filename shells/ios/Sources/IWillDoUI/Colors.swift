// SwiftUI shared by the app and its extensions: the row, its block and its
// chips, and the Today widget's view, in the theme around (ThemeStyle.swift).
// Thin by design (PLAN §7): what to show and what a gesture sends come from
// IWillDoKit's mappings, which are tested on Linux. Compiled only where
// SwiftUI exists (parsed on Linux).
#if canImport(SwiftUI)
import IWillDoKit
import SwiftUI

/// Dense, calm metrics (PLAN §5, Look).
public enum Metrics {
    public static let rowSpacing: CGFloat = 6
    public static let marker: CGFloat = 7
    /// The least height of what a finger hits: a task's block, a button.
    public static let rowHeight: CGFloat = 44
    /// An empty list's row.
    public static let emptyHeight: CGFloat = 40
    /// A task's block: its corners, its margin to the pane's edges and the
    /// gap to the next one.
    public static let corner: CGFloat = 8
    public static let margin: CGFloat = 8
    public static let gap: CGFloat = 4
    public static let chipFont: Font = .caption2
    public static let badgeFont: Font = .caption
}

/// A title in Markdown, inline styling only (`**bold**`, `*italic*`, code).
public struct InlineMarkdown: View {
    let text: String

    public init(_ text: String) {
        self.text = text
    }

    public var body: some View {
        if let styled = try? AttributedString(
            markdown: text, options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace))
        {
            Text(styled)
        } else {
            Text(text)
        }
    }
}

/// The nature marker: a small dot in the must or nice colour, nothing when
/// unset.
public struct NatureMarker: View {
    let color: RGB?

    public init(_ color: RGB?) {
        self.color = color
    }

    public var body: some View {
        Circle()
            .fill(color?.color ?? Color.clear)
            .frame(width: Metrics.marker, height: Metrics.marker)
            .accessibilityHidden(color == nil)
    }
}

/// A task's block behind its row (`Theme.block`), with the gap to its
/// neighbours; the pane's shade shows around it.
public struct BlockBackground: View {
    let block: Theme.Block

    public init(_ block: Theme.Block) {
        self.block = block
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: Metrics.corner)
        shape.fill(block.fill?.color ?? Color.clear)
            .overlay { if let ring = block.ring { shape.strokeBorder(ring.color, lineWidth: 1.5) } }
            .padding(.horizontal, Metrics.margin)
            .padding(.vertical, Metrics.gap / 2)
    }
}

/// An assignee (initials on the member colour) or a home (its icon, or a
/// dot in the project's colour, and its name).
public struct ChipView: View {
    let chip: Chip
    let compact: Bool
    @Environment(\.appTheme) private var theme

    public init(_ chip: Chip, compact: Bool) {
        self.chip = chip
        self.compact = compact
    }

    public var body: some View {
        if compact {
            Text(chip.short)
                .font(Metrics.chipFont.weight(.semibold))
                .foregroundStyle(chip.textColor?.color ?? theme.text.color)
                .frame(minWidth: 18, minHeight: 18)
                .background(Circle().fill(chip.color?.color ?? theme.cardSelected.color))
                .accessibilityLabel(chip.label)
        } else {
            HStack(spacing: 3) {
                if let icon = chip.icon {
                    Text(icon)
                } else if let color = chip.color {
                    Circle().fill(color.color).frame(width: Metrics.marker, height: Metrics.marker)
                }
                Text(chip.label).lineLimit(1)
            }
            .font(Metrics.chipFont)
            .foregroundStyle(.muted)
        }
    }
}

/// One row: the done box, the nature marker, the title, then its chips and
/// badges on a second line. Placeholders and upcoming occurrences are
/// secondary text. Gestures are the caller's (from `RowModel`).
public struct RowView: View {
    let row: RowModel
    let onToggle: (() -> Void)?

    public init(_ row: RowModel, onToggle: (() -> Void)?) {
        self.row = row
        self.onToggle = onToggle
    }

    public var body: some View {
        if row.isPlaceholder {
            Text(row.title).font(.callout).foregroundStyle(.muted).accessibilityLabel(row.spoken)
        } else {
            HStack(spacing: Metrics.rowSpacing) {
                if row.hasCheckbox {
                    Button {
                        onToggle?()
                    } label: {
                        Image(systemName: row.done ? "checkmark.circle.fill" : "circle")
                            .foregroundStyle(row.done ? ThemeStyle.muted : .text)
                            // The block's whole height, and as wide.
                            .frame(minWidth: 40, minHeight: Metrics.rowHeight)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel(row.done ? "Done" : "Not done")
                } else if row.kind == .template || row.isUpcoming {
                    Image(systemName: "repeat").foregroundStyle(.muted).font(.caption).frame(width: 40)
                }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 4) {
                        NatureMarker(row.nature)
                        InlineMarkdown(row.title)
                            .strikethrough(row.strikethrough)
                            .foregroundStyle(row.muted ? ThemeStyle.muted : .text)
                            // A link in a title is text: the accent isn't for a selected block.
                            .tint(.text)
                            .lineLimit(2)
                    }
                    if row.home != nil || !row.badges.isEmpty {
                        HStack(spacing: 6) {
                            if let home = row.home { ChipView(home, compact: false) }
                            ForEach(Array(row.badges.enumerated()), id: \.offset) { _, badge in
                                BadgeView(badge)
                            }
                        }
                    }
                }
                Spacer(minLength: 0)
                if let assignee = row.assignee { ChipView(assignee, compact: true) }
            }
            .opacity(row.cut ? 0.5 : 1)
        }
    }
}

public struct BadgeView: View {
    let badge: Badge

    public init(_ badge: Badge) {
        self.badge = badge
    }

    public var body: some View {
        switch badge {
        case .day(let label, let overdue):
            Text(label).font(Metrics.badgeFont).foregroundStyle(overdue ? ThemeStyle.danger : .muted)
        case .stashed:
            Image(systemName: "tray").font(Metrics.badgeFont).foregroundStyle(.muted).accessibilityLabel("Stashed")
        case .recurring:
            Image(systemName: "repeat").font(Metrics.badgeFont).foregroundStyle(.muted).accessibilityLabel("Repeats")
        case .description:
            Image(systemName: "text.alignleft").font(Metrics.badgeFont).foregroundStyle(.muted)
                .accessibilityLabel("Has notes")
        case .checklist(let count):
            Label(count, systemImage: "checklist").font(Metrics.badgeFont).foregroundStyle(.muted)
        }
    }
}

/// The Today widget's content (read-only). The widget extension wraps it in
/// WidgetKit; the app could preview it.
public struct TodayWidgetView: View {
    let model: TodayWidgetModel
    let capacity: Int

    public init(_ model: TodayWidgetModel, capacity: Int) {
        self.model = model
        self.capacity = capacity
    }

    public var body: some View {
        let shown = model.shown(capacity: capacity)
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(model.title).font(.caption.weight(.semibold)).lineLimit(1)
                Spacer(minLength: 0)
                Link(destination: TodayWidgetModel.add) {
                    Image(systemName: "plus.circle").accessibilityLabel("Quick add")
                }
            }
            if !model.overdue.isEmpty {
                Text(model.overdue).font(.caption2).foregroundStyle(.danger)
            }
            if shown.rows.isEmpty {
                Text(model.empty).font(.caption).foregroundStyle(.muted)
            }
            ForEach(shown.rows) { row in
                HStack(spacing: 4) {
                    Image(systemName: row.done ? "checkmark.circle.fill" : "circle")
                        .font(.caption2).foregroundStyle(.muted)
                    NatureMarker(row.nature)
                    InlineMarkdown(row.title)
                        .font(.caption)
                        .strikethrough(row.done)
                        .foregroundStyle(row.done ? ThemeStyle.muted : .text)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 4)
                .padding(.vertical, 2)
                .background(.card, in: RoundedRectangle(cornerRadius: 5))
            }
            if shown.more > 0 {
                Text("+\(shown.more)").font(.caption2).foregroundStyle(.muted)
            }
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .wearing(model.theme)
    }
}
#endif
