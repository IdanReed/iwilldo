extension ViewModel {
    /// Shown only if the core's first view can't be decoded (a codegen
    /// mismatch); the first Render replaces it.
    public static let placeholder = ViewModel(
        phase: .loading,
        theme: ThemeVm(choice: .system, dark: false),
        space: nil,
        sources: SourcesVm(entries: [], selected: .inbox, lists: [], stash: nil),
        plan: PlanVm(mode: .twoWeeks, title: "", overdue: nil, overdueLabel: "", days: []),
        detail: nil,
        editing: nil,
        dialog: nil,
        overlay: nil,
        layout: LayoutVm(
            sourcesVisible: true, split: .sideBySide, planShare: 55, detailVisible: false, zen: false, mobileTab: .plan,
            selectMode: false),
        selection: SelectionVm(focus: nil, label: "", count: 0, actions: [], clipboard: nil),
        sync: SyncVm(state: .signedOut, label: "", pending: 0),
        toast: nil,
        widget: TodayWidgetVm(title: "", rows: [], overdue: "", empty: "")
    )
}
