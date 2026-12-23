import Foundation

/// The whole screen for one `ViewModel`: which destination, what is pushed
/// and presented over it, and the chrome. The SwiftUI views only draw this;
/// every decision about what is shown is the core's, read here.
///
/// Layers, bottom to top, as the core unwinds them with Back (docs/core.md,
/// Mobile): the destination (Plan or Sources), the detail (pushed), an
/// overlay (a sheet), then the dialog and the editor. SwiftUI presents one
/// sheet per view, so the modals attach to the topmost layer
/// (`modalHost`).
public struct AppScreen {
    public enum Root: Hashable {
        case loading
        /// Sign in; debug builds can also set the server and issuer.
        case welcome(WelcomeModel)
        case ready
    }

    public enum Host: Hashable {
        case root
        case overlay
    }

    public let view: ViewModel
    public let theme: Theme
    public let root: Root
    public let tab: MobileTab
    public let plan: PlanScreen
    public let sources: SourcesScreen
    public let split: Split
    public let detail: DetailScreen?
    public let overlay: OverlayModel?
    public let editor: EditorModel?
    public let dialog: DialogModel?
    public let toast: ToastModel?
    public let selectBar: SelectBar?
    public let chrome: Chrome

    public init(_ view: ViewModel) {
        self.view = view
        let theme = Theme(view.theme)
        self.theme = theme
        switch view.phase {
        case .loading: root = .loading
        case .welcome: root = .welcome(WelcomeModel(view))
        case .ready: root = .ready
        }
        tab = view.layout.mobileTab
        plan = PlanScreen(view.plan, theme: theme)
        sources = SourcesScreen(view.sources, theme: theme)
        split = Split(view.layout)
        detail = view.detail.map { DetailScreen($0, theme: theme) }
        overlay = OverlayModel(view.overlay, space: view.space, sync: view.sync, theme: theme)
        editor = view.editing.map { EditorModel($0, dialog: view.dialog, theme: theme) }
        dialog = DialogModel(view.dialog, theme: theme)
        toast = view.toast.map(ToastModel.init)
        selectBar = view.layout.selectMode ? SelectBar(view.selection) : nil
        chrome = Chrome(view)
    }

    public var ready: Bool { root == .ready }
    public var dark: Bool { theme.dark }
    /// Whether the focused row shows its ring: only while the clipboard
    /// holds rows, for where Paste goes. A finger has no focus otherwise.
    public var focusShown: Bool { view.selection.clipboard != nil }
    public var selectMode: Bool { view.layout.selectMode }
    /// The detail is pushed over the destination.
    public var detailPushed: Bool { detail != nil }
    /// Where the editor and the dialog are presented from.
    public var modalHost: Host { overlay != nil ? .overlay : .root }

    /// Popping the detail, closing an overlay: Back (the core unwinds).
    public static let back: Event = .nav(.back)

    public func setTab(_ tab: MobileTab) -> Event { .nav(.setMobileTab(tab: tab)) }

    /// Every row the view shows, for drags that carry a key.
    public var rowIndex: RowIndex { RowIndex(view) }
}

/// The welcome screen (no session, no data).
public struct WelcomeModel: Hashable {
    /// The core's words.
    public let vm: WelcomeVm
    /// Debug builds: the server and issuer, editable before signing in.
    public let server: String?
    public let issuer: String?

    public init(_ view: ViewModel) {
        vm = view.welcome ?? WelcomeVm(title: "IWillDo", message: "", signIn: "Sign in")
        if case .settings(let settings)? = view.overlay, settings.issuer != nil {
            server = settings.serverUrl
            issuer = settings.issuer
        } else {
            server = nil
            issuer = nil
        }
    }

    public var signIn: Event { .settings(.signIn) }
    /// Debug builds open Settings to change the server first.
    public var openSettings: Event { .nav(.openSettings) }
}

/// The undo snackbar (`ToastVm`).
public struct ToastModel: Hashable, Identifiable {
    public let vm: ToastVm

    public init(_ vm: ToastVm) {
        self.vm = vm
    }

    /// New per toast, so a re-render of the same one doesn't restart it.
    public var id: UInt32 { vm.id }
    public var message: String { vm.message }
    public var undo: Event? { vm.undo ? .command(command: .undo) : nil }
}

/// Select mode's bottom toolbar: the count and the bulk commands.
public struct SelectBar: Hashable {
    public let label: String
    public let count: Int
    public let actions: [ActionModel]
    /// "2 cut" while the clipboard holds rows.
    public let clipboard: String?

    public init(_ selection: SelectionVm) {
        label = selection.label
        count = Int(selection.count)
        actions = selection.actions.map(ActionModel.init)
        clipboard = selection.clipboard
    }

    public static let done: Event = .nav(.selectMode(on: false))
}

/// The navigation bar and the menus around the destinations.
public struct Chrome: Hashable {
    public let title: String
    public let syncLabel: String
    public let syncState: SyncState
    public let pending: Int
    /// Shown only in shared spaces.
    public let yours: Bool?
    public let clipboard: String?
    public let spaces: [SpaceChoiceVm]

    public init(_ view: ViewModel) {
        title = view.space?.name ?? "IWillDo"
        syncLabel = view.sync.label
        syncState = view.sync.state
        pending = Int(view.sync.pending)
        yours = (view.space?.shared ?? false) ? view.space?.yoursOnly : nil
        clipboard = view.selection.clipboard
        spaces = view.space?.others ?? []
    }

    public static let select: Event = .nav(.selectMode(on: true))
    public static let toggleYours: Event = .command(command: .toggleYours)
    public static let quickAdd: Event = .command(command: .quickAdd)
    public static let search: Event = .nav(.openSearch)
    public static let trash: Event = .nav(.openTrash)
    public static let settings: Event = .nav(.openSettings)
    public static let help: Event = .command(command: .help)
    public static let undo: Event = .command(command: .undo)
    public static let redo: Event = .command(command: .redo)
    /// Pull to refresh.
    public static let syncNow: Event = .settings(.syncNow)

    /// The overflow menu: (label, event). The labels are the core's help
    /// labels for the same commands.
    public var menu: [(label: String, event: Event)] {
        var items: [(String, Event)] = [
            ("Undo", Chrome.undo),
            ("Redo", Chrome.redo),
            ("Search", Chrome.search),
            ("Trash", Chrome.trash),
            ("Sync now", Chrome.syncNow),
            ("Settings", Chrome.settings),
            ("Keyboard shortcuts", Chrome.help),
        ]
        if let yours {
            items.insert((yours ? "Show all" : "Show yours", Chrome.toggleYours), at: 2)
        }
        return items
    }
}

/// Shaking the phone (iOS's undo gesture): an alert offering Undo and Redo,
/// titled with the last undoable action when its snackbar is up.
public enum ShakeUndo {
    public static func title(_ toast: ToastVm?) -> String {
        if let toast, toast.undo { return "Undo “\(toast.message)”?" }
        return "Undo or redo"
    }

    public static let undo: Event = .command(command: .undo)
    public static let redo: Event = .command(command: .redo)
}
