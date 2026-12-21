// SwiftUI shared by the app and its extensions: IWillDoKit's colours as
// SwiftUI colours, the row and chip views, and the Today widget's view.
// Thin by design (PLAN §7): what to show and what a gesture sends come from
// IWillDoKit's mappings, which are tested on Linux. Compiled only where
// SwiftUI exists (parsed on Linux).
#if canImport(SwiftUI)
import IWillDoKit
import SwiftUI

extension RGB {
    public var color: Color {
        Color(red: Double(red) / 255, green: Double(green) / 255, blue: Double(blue) / 255)
    }
}

/// Dense, calm metrics (PLAN §5, Look).
public enum Metrics {
    public static let rowSpacing: CGFloat = 6
    public static let marker: CGFloat = 7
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

/// An assignee (initials on the member colour) or a home (icon and label,
/// tinted with the project colour).
public struct ChipView: View {
    let chip: Chip
    let compact: Bool

    public init(_ chip: Chip, compact: Bool) {
        self.chip = chip
        self.compact = compact
    }

    public var body: some View {
        if compact {
            Text(chip.short)
                .font(Metrics.chipFont.weight(.semibold))
                .foregroundStyle(chip.textColor?.color ?? Color.primary)
                .frame(minWidth: 18, minHeight: 18)
                .background(Circle().fill(chip.color?.color ?? Color.secondary.opacity(0.2)))
                .accessibilityLabel(chip.label)
        } else {
            HStack(spacing: 2) {
                if !chip.short.isEmpty { Text(chip.short) }
                Text(chip.label).lineLimit(1)
            }
            .font(Metrics.chipFont)
            .foregroundStyle(chip.color?.color ?? Color.secondary)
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
            Text(row.title).font(.callout).foregroundStyle(.tertiary)
        } else {
            HStack(alignment: .firstTextBaseline, spacing: Metrics.rowSpacing) {
                if row.hasCheckbox {
                    Button {
                        onToggle?()
                    } label: {
                        Image(systemName: row.done ? "checkmark.circle.fill" : "circle")
                            .foregroundStyle(row.done ? Color.secondary : Color.primary)
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel(row.done ? "Done" : "Not done")
                } else if row.kind == .template || row.isUpcoming {
                    Image(systemName: "repeat").foregroundStyle(.secondary).font(.caption)
                }
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 4) {
                        NatureMarker(row.nature)
                        InlineMarkdown(row.title)
                            .strikethrough(row.strikethrough)
                            .foregroundStyle(row.muted ? Color.secondary : Color.primary)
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
            Text(label).font(Metrics.badgeFont).foregroundStyle(overdue ? Color.red : Color.secondary)
        case .stashed:
            Image(systemName: "tray").font(Metrics.badgeFont).foregroundStyle(.secondary).accessibilityLabel("Stashed")
        case .recurring:
            Image(systemName: "repeat").font(Metrics.badgeFont).foregroundStyle(.secondary).accessibilityLabel("Repeats")
        case .description:
            Image(systemName: "text.alignleft").font(Metrics.badgeFont).foregroundStyle(.secondary)
                .accessibilityLabel("Has notes")
        case .checklist(let count):
            Label(count, systemImage: "checklist").font(Metrics.badgeFont).foregroundStyle(.secondary)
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
                Text(model.overdue).font(.caption2).foregroundStyle(.red)
            }
            if shown.rows.isEmpty {
                Text(model.empty).font(.caption).foregroundStyle(.secondary)
            }
            ForEach(shown.rows) { row in
                HStack(spacing: 4) {
                    Image(systemName: row.done ? "checkmark.circle.fill" : "circle")
                        .font(.caption2).foregroundStyle(.secondary)
                    NatureMarker(row.nature)
                    InlineMarkdown(row.title)
                        .font(.caption)
                        .strikethrough(row.done)
                        .foregroundStyle(row.done ? Color.secondary : Color.primary)
                        .lineLimit(1)
                }
            }
            if shown.more > 0 {
                Text("+\(shown.more)").font(.caption2).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}
#endif
