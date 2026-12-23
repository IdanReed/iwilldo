// The core's theme in SwiftUI (docs/layout.md §Themes). Views name a role
// (`.foregroundStyle(.muted)`, `.background(.plan)`) and never a colour of
// their own or the system's; the theme comes from the environment
// (`wearing`). Compiled only where SwiftUI exists (parsed on Linux).
#if canImport(SwiftUI)
import IWillDoKit
import SwiftUI

private struct ThemeKey: EnvironmentKey {
    static let defaultValue = Theme.fallback
}

extension EnvironmentValues {
    public var appTheme: Theme {
        get { self[ThemeKey.self] }
        set { self[ThemeKey.self] = newValue }
    }
}

extension View {
    /// Draws the views inside in `theme`: its text by default, its accent
    /// on controls.
    public func wearing(_ theme: Theme) -> some View {
        environment(\.appTheme, theme)
            .foregroundStyle(theme.text.color)
            .tint(theme.accent.color)
    }
}

extension RGB {
    public var color: Color {
        Color(red: Double(red) / 255, green: Double(green) / 255, blue: Double(blue) / 255)
    }
}

/// A role of the theme around.
public struct ThemeStyle: ShapeStyle {
    enum Role: Sendable {
        case window, tree, lists, plan, detail, popup, card, selected, border
        case text, muted, accent, onAccent, danger
    }

    let role: Role

    public func resolve(in environment: EnvironmentValues) -> Color {
        let theme = environment.appTheme
        switch role {
        case .window: return theme.window.color
        case .tree: return theme.tree.color
        case .lists: return theme.lists.color
        case .plan: return theme.plan.color
        case .detail: return theme.detail.color
        case .popup: return theme.popup.color
        case .card: return theme.card.color
        case .selected: return theme.cardSelected.color
        case .border: return theme.border.color
        case .text: return theme.text.color
        case .muted: return theme.muted.color
        case .accent: return theme.accent.color
        case .onAccent: return theme.onAccent.color
        case .danger: return theme.danger.color
        }
    }
}

extension ShapeStyle where Self == ThemeStyle {
    /// The bars around the panes.
    public static var window: ThemeStyle { ThemeStyle(role: .window) }
    public static var tree: ThemeStyle { ThemeStyle(role: .tree) }
    public static var lists: ThemeStyle { ThemeStyle(role: .lists) }
    public static var plan: ThemeStyle { ThemeStyle(role: .plan) }
    public static var detail: ThemeStyle { ThemeStyle(role: .detail) }
    /// Sheets and the toast.
    public static var popup: ThemeStyle { ThemeStyle(role: .popup) }
    /// A task's block.
    public static var card: ThemeStyle { ThemeStyle(role: .card) }
    public static var selected: ThemeStyle { ThemeStyle(role: .selected) }
    public static var border: ThemeStyle { ThemeStyle(role: .border) }
    public static var text: ThemeStyle { ThemeStyle(role: .text) }
    public static var muted: ThemeStyle { ThemeStyle(role: .muted) }
    public static var accent: ThemeStyle { ThemeStyle(role: .accent) }
    public static var onAccent: ThemeStyle { ThemeStyle(role: .onAccent) }
    public static var danger: ThemeStyle { ThemeStyle(role: .danger) }
}

// MARK: shared pieces

extension View {
    /// A list or form on `ground` instead of the system's.
    public func ground(_ ground: ThemeStyle) -> some View {
        scrollContentBackground(.hidden).background(ground)
    }

    /// A row of a plain list as a block on its pane, with its margins and
    /// the gap to its neighbours.
    public func blockRow(_ block: Theme.Block) -> some View {
        listRowInsets(
            EdgeInsets(top: Metrics.gap / 2, leading: Metrics.margin, bottom: Metrics.gap / 2, trailing: Metrics.margin))
            .listRowSeparator(.hidden)
            .listRowBackground(BlockBackground(block))
    }

    /// A sheet's bar: its title in the theme's text on the popup's shade.
    public func bar(title: String) -> some View {
        navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    InlineMarkdown(title).font(.headline).lineLimit(1).foregroundStyle(.text)
                }
            }
            .toolbarBackground(.popup, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
    }
}

/// A form on the popup's shade, its rows on cards.
public struct ThemedForm<Content: View>: View {
    let content: Content

    public init(@ViewBuilder content: () -> Content) {
        self.content = content()
    }

    public var body: some View {
        Form {
            Group { content }.listRowBackground(Rectangle().fill(.card))
        }
        .ground(.popup)
    }
}

/// The heading of a form's section.
public struct SectionTitle: View {
    let text: String

    public init(_ text: String) {
        self.text = text
    }

    public var body: some View {
        Text(text).foregroundStyle(.muted)
    }
}

/// A text field whose placeholder is in the theme's muted text.
public struct ThemedField: View {
    let label: String
    @Binding var text: String

    public init(_ label: String, text: Binding<String>) {
        self.label = label
        _text = text
    }

    public var body: some View {
        TextField(label, text: $text, prompt: Text(label).foregroundStyle(.muted))
    }
}

/// A command in a form or a list, in the accent, the danger colour or,
/// when it can't run, muted.
public struct ActionButton: View {
    let label: String
    let destructive: Bool
    let enabled: Bool
    let action: () -> Void

    public init(_ label: String, destructive: Bool = false, enabled: Bool = true, action: @escaping () -> Void) {
        self.label = label
        self.destructive = destructive
        self.enabled = enabled
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            Text(label).foregroundStyle(enabled ? (destructive ? ThemeStyle.danger : .accent) : .muted)
        }
        .disabled(!enabled)
    }
}

/// A small button as a block, tall enough for a finger; `lit` when it is
/// the current choice.
public struct BlockButton: ButtonStyle {
    let lit: Bool
    let destructive: Bool

    public init(lit: Bool = false, destructive: Bool = false) {
        self.lit = lit
        self.destructive = destructive
    }

    public func makeBody(configuration: Configuration) -> some View {
        Face(lit: lit, destructive: destructive, configuration: configuration)
    }

    private struct Face: View {
        let lit: Bool
        let destructive: Bool
        let configuration: Configuration
        @Environment(\.isEnabled) private var enabled

        private var ink: ThemeStyle {
            // The current choice stays lit when the core has nothing left to do for it.
            if lit { return .onAccent }
            if !enabled { return .muted }
            return destructive ? .danger : .text
        }

        var body: some View {
            configuration.label
                .font(.subheadline)
                .foregroundStyle(ink)
                .padding(.horizontal, 12)
                .frame(minHeight: Metrics.rowHeight)
                .background(lit ? ThemeStyle.accent : .card, in: RoundedRectangle(cornerRadius: Metrics.corner))
                .overlay(RoundedRectangle(cornerRadius: Metrics.corner).strokeBorder(.border, lineWidth: lit ? 0 : 1))
                .opacity(configuration.isPressed ? 0.7 : 1)
                .contentShape(Rectangle())
        }
    }
}

/// A rule between panes.
public struct PaneLine: View {
    let vertical: Bool

    public init(vertical: Bool) {
        self.vertical = vertical
    }

    public var body: some View {
        Rectangle().fill(.border).frame(width: vertical ? 1 : nil, height: vertical ? nil : 1)
    }
}
#endif
