extension ThemeVm {
    /// Claude Light: what the core starts with, before it has the platform's
    /// setting (a test holds it to the core's own).
    static let placeholder = ThemeVm(
        choice: .system, dark: false, name: .claudeLight,
        palette: PaletteVm(
            window: "#e8e6dc", tree: "#f0eee6", lists: "#f7f5ee", plan: "#ebe8dd", detail: "#f0eee6", popup: "#ffffff",
            card: "#ffffff", cardHover: "#fbf3ee", cardSelected: "#f8e0d5", border: "#cfcbbd", text: "#1a1a18",
            muted: "#55534c", accent: "#a84a28", onAccent: "#ffffff", danger: "#b3261e", must: "#b3261e", nice: "#2f6f2d"))
}

extension ViewModel {
    /// Shown only if the core's first view can't be decoded (a codegen
    /// mismatch); the first Render replaces it.
    public static let placeholder = ViewModel(
        phase: .loading,
        theme: .placeholder,
        account: AccountSummaryVm(account: .signedOut, serverUrl: ""),
        welcome: nil,
        space: nil,
        sources: SourcesVm(entries: [], selected: .inbox, lists: [], stash: nil),
        plan: PlanVm(mode: .twoWeeks, title: "", overdue: nil, overdueLabel: "", days: []),
        detail: nil,
        editing: nil,
        dialog: nil,
        placing: nil,
        overlay: nil,
        layout: LayoutVm(
            sourcesVisible: true, split: .sideBySide, planShare: 55, sourcesFlow: .down, planFlow: .down,
            sizes: PaneSizesVm(tree: nil, section: nil, stash: nil, detail: nil), detailVisible: false, zen: false, mobileTab: .plan,
            selectMode: false),
        selection: SelectionVm(focus: nil, label: "", count: 0, actions: [], clipboard: nil),
        sync: SyncVm(state: .signedOut, label: "", pending: 0),
        toast: nil,
        widget: TodayWidgetVm(title: "", rows: [], overdue: "", empty: "")
    )
}
