import Foundation

/// The core's theme (`ThemeVm`) as colours (docs/layout.md §Themes): the
/// panes' shades, a task's block, and the only colours text is drawn in.
/// The shell mixes none of its own, so the core's contrast tests hold here.
public struct Theme: Hashable {
    public let choice: ThemeChoice
    public let name: PaletteName
    public let dark: Bool

    /// The bars around the panes.
    public let window: RGB
    public let tree: RGB
    public let lists: RGB
    public let plan: RGB
    public let detail: RGB
    /// Sheets, dialogs and the toast.
    public let popup: RGB
    /// A task's block.
    public let card: RGB
    public let cardSelected: RGB
    public let border: RGB
    public let text: RGB
    public let muted: RGB
    public let accent: RGB
    public let onAccent: RGB
    public let danger: RGB
    public let must: RGB
    public let nice: RGB

    public init(_ vm: ThemeVm) {
        self.init(choice: vm.choice, name: vm.name, dark: vm.dark, palette: vm.palette)
    }

    /// The colours of a theme on offer in Settings.
    public init(_ choice: PaletteChoiceVm) {
        self.init(choice: choice.dark ? .dark : .light, name: choice.name, dark: choice.dark, palette: choice.palette)
    }

    private init(choice: ThemeChoice, name: PaletteName, dark: Bool, palette: PaletteVm) {
        self.choice = choice
        self.name = name
        self.dark = dark
        // The core only sends `#rrggbb` (its tests); anything else falls
        // back to the theme's black or white, which still reads.
        let ground: RGB = dark ? .black : .white
        let ink: RGB = dark ? .white : .black
        window = RGB(hex: palette.window) ?? ground
        tree = RGB(hex: palette.tree) ?? ground
        lists = RGB(hex: palette.lists) ?? ground
        plan = RGB(hex: palette.plan) ?? ground
        detail = RGB(hex: palette.detail) ?? ground
        popup = RGB(hex: palette.popup) ?? ground
        card = RGB(hex: palette.card) ?? ground
        cardSelected = RGB(hex: palette.cardSelected) ?? ground
        border = RGB(hex: palette.border) ?? ink
        text = RGB(hex: palette.text) ?? ink
        muted = RGB(hex: palette.muted) ?? ink
        accent = RGB(hex: palette.accent) ?? ink
        onAccent = RGB(hex: palette.onAccent) ?? ground
        danger = RGB(hex: palette.danger) ?? ink
        must = RGB(hex: palette.must) ?? ink
        nice = RGB(hex: palette.nice) ?? ink
    }

    /// What a widget wears before the app has stored its theme.
    public static let fallback = Theme(ThemeVm.placeholder)

    /// A project's or a member's colour. For markers and fills, never for text.
    public func color(_ key: String?) -> RGB? { Palette.color(key, dark: dark) }

    /// The nature marker: must, nice, none for unknown.
    public func nature(_ nature: NatureVm) -> RGB? {
        switch nature {
        case .red: return must
        case .green: return nice
        case .unknown: return nil
        }
    }

    /// How a row's block is drawn. `focusShown`: see `AppScreen.focusShown`.
    public func block(_ row: RowModel, focusShown: Bool) -> Block {
        if row.isPlaceholder { return Block(fill: nil, ring: nil) }
        return Block(fill: row.selected ? cardSelected : card, ring: row.focused && focusShown ? accent : nil)
    }

    /// A task's block on its pane. A placeholder has none: it is the empty
    /// place itself.
    public struct Block: Hashable {
        public let fill: RGB?
        public let ring: RGB?

        public init(fill: RGB?, ring: RGB?) {
            self.fill = fill
            self.ring = ring
        }
    }
}
