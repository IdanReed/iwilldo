import Foundation

/// The full-screen views over the destinations (`OverlayVm`).
public enum OverlayModel: Hashable {
    case search(SearchScreen)
    case trash(TrashScreen)
    case settings(SettingsScreen)
    case help(HelpScreen)

    public init?(_ vm: OverlayVm?, space: SpaceVm?, sync: SyncVm, theme: Theme) {
        switch vm {
        case nil: return nil
        case .search(let query, let results, let note)?:
            self = .search(SearchScreen(query: query, results: results.map { RowModel($0, theme: theme) }, note: note))
        case .trash(let rows, let note)?:
            self = .trash(TrashScreen(rows: rows.map { TrashRow($0, theme: theme) }, note: note))
        case .settings(let settings)?:
            self = .settings(SettingsScreen(settings, space: space, sync: sync, theme: theme))
        case .help(let groups)?:
            self = .help(HelpScreen(groups: groups))
        }
    }

    /// Closing an overlay (Done, swipe down) is Back.
    public static let close: Event = .nav(.back)

    public var title: String {
        switch self {
        case .search: return "Search"
        case .trash: return "Trash"
        case .settings: return "Settings"
        case .help: return "Commands"
        }
    }
}

public struct SearchScreen: Hashable {
    public let query: String
    public let results: [RowModel]
    /// "No matches." / "There may be more matches…" / "".
    public let note: String

    /// Every keystroke.
    public func typed(_ text: String) -> Event { .nav(.searchQuery(query: text)) }

    /// A tap on a hit goes to the task (`Activate`).
    public func open(_ row: RowModel) -> Event { .pointer(.activate(row: row.row)) }
}

public struct TrashRow: Identifiable, Hashable {
    public let vm: TrashRowVm
    /// Where it was, and where restoring puts it.
    public let home: Chip?

    public init(_ vm: TrashRowVm, theme: Theme) {
        self.vm = vm
        home = vm.home.map { Chip($0, theme: theme) }
    }

    public var id: String { vm.row.key }
    public var title: String { vm.title }
    /// "Deleted 3 days ago · 27 days left".
    public var subtitle: String { vm.subtitle }
    public var done: Bool { vm.done }
    public var selected: Bool { vm.selected }

    /// Swipe actions: focus the row, then restore it or purge it (the core
    /// asks before purging).
    public var restore: Gesture { vm.row.run(.restoreFromTrash) }
    public var purge: Gesture { vm.row.run(.removeFromList) }
    /// A tap selects it (for the toolbar's Restore / Delete forever).
    public var tap: Event { .pointer(.click(row: vm.row, modifiers: Modifiers(range: false, toggle: true))) }
}

public struct TrashScreen: Hashable {
    public let rows: [TrashRow]
    public let note: String

    public var isEmpty: Bool { rows.isEmpty }
    public var hasSelection: Bool { rows.contains { $0.selected } }
    /// The toolbar's actions on the selected rows.
    public var restoreSelected: Event { .command(command: .restoreFromTrash) }
    public var purgeSelected: Event { .command(command: .removeFromList) }
}

public struct HelpScreen: Hashable {
    public let groups: [HelpGroupVm]

    /// Every command but focus moves (a phone has no focus), with its key
    /// for an iPad keyboard.
    public var sections: [(title: String, rows: [(label: String, keys: String)])] {
        groups.map { group in
            (group.title, group.commands.map { ($0.label, $0.hint) })
        }
    }
}

/// Settings (`SettingsVm`, plus the space switcher from `SpaceVm`).
public struct SettingsScreen: Hashable {
    public let vm: SettingsVm
    public let space: SpaceVm?
    public let sync: SyncVm
    public let accountColor: RGB?
    public let members: [MemberRow]

    public init(_ vm: SettingsVm, space: SpaceVm?, sync: SyncVm, theme: Theme) {
        self.vm = vm
        self.space = space
        self.sync = sync
        if case .signedIn(_, _, let color) = vm.account {
            accountColor = theme.color(color)
        } else {
            accountColor = nil
        }
        let isOwner = vm.space?.isOwner ?? false
        members = (vm.space?.members ?? []).map { MemberRow($0, canRemove: isOwner && !$0.isOwner, theme: theme) }
    }

    public enum Account: Hashable {
        case signedOut
        case signingIn
        case signedIn(name: String, email: String)
    }

    public var account: Account {
        switch vm.account {
        case .signedOut: return .signedOut
        case .signingIn: return .signingIn
        case .signedIn(let name, let email, _): return .signedIn(name: name, email: email)
        }
    }

    public var signedIn: Bool {
        if case .signedIn = vm.account { return true }
        return false
    }

    public var signIn: Event { .settings(.signIn) }
    /// The core asks for confirmation first.
    public var signOut: Event { .settings(.signOut) }
    public var syncNow: Event { .settings(.syncNow) }

    /// Debug builds: the server and the OIDC issuer can be changed.
    public var serverEditable: Bool { vm.issuer != nil }
    public func setServer(url: String, issuer: String) -> Event { .settings(.setServer(url: url, issuer: issuer)) }

    public func setProfile(name: String, color: String) -> Event { .settings(.setProfile(name: name, color: color)) }

    // Spaces.
    public var spaceName: String { vm.space?.name ?? space?.name ?? "" }
    public var isOwner: Bool { vm.space?.isOwner ?? false }
    public var invites: [String] { vm.space?.invites ?? [] }
    public var otherSpaces: [SpaceChoiceVm] { space?.others ?? [] }
    public func switchSpace(_ id: String) -> Event { .settings(.switchSpace(space: id)) }
    public func createSpace(_ name: String) -> Event { .settings(.createSpace(name: name)) }
    public func renameSpace(_ name: String) -> Event { .settings(.renameSpace(name: name)) }
    /// Owner only; the core asks for confirmation.
    public var deleteSpace: Event? { isOwner ? .settings(.deleteSpace) : nil }
    public func invite(_ username: String) -> Event? { isOwner ? .settings(.invite(username: username)) : nil }
    public func cancelInvite(_ username: String) -> Event { .settings(.cancelInvite(username: username)) }

    // Agent tokens.
    public var tokens: [TokenVm] { vm.tokens }
    /// Shown once, with a copy button, until dismissed.
    public var newToken: String? { vm.newToken }
    public func createToken(_ name: String) -> Event { .settings(.createToken(name: name)) }
    public func revoke(_ token: TokenVm) -> Event { .settings(.revokeToken(agent: token.agent)) }
    public var dismissToken: Event { .settings(.dismissToken) }

    // Theme.
    public static let themes: [(ThemeChoice, String)] = [(.system, "System"), (.light, "Light"), (.dark, "Dark")]
    public var theme: ThemeChoice { vm.theme }
    public func setTheme(_ theme: ThemeChoice) -> Event { .settings(.setTheme(theme: theme)) }

    /// The eight themes, the dark ones first (the core's order), each in its
    /// own colours. Picking one makes it its side's theme.
    public var palettes: [(title: String, choices: [PaletteOption])] {
        let options = vm.palettes.map(PaletteOption.init)
        return [("Dark themes", options.filter(\.theme.dark)), ("Light themes", options.filter { !$0.theme.dark })]
            .filter { !$0.1.isEmpty }
    }

    public var error: String? { vm.error }
    public var about: String { vm.about }
    public var serverURL: String { vm.serverUrl }
    public var issuer: String? { vm.issuer }
}

/// A theme on offer.
public struct PaletteOption: Identifiable, Hashable {
    public let theme: Theme
    public let label: String
    /// The one on screen.
    public let selected: Bool

    public init(_ vm: PaletteChoiceVm) {
        theme = Theme(vm)
        label = vm.label
        selected = vm.selected
    }

    public var id: PaletteName { theme.name }
    public var event: Event { .settings(.setPalette(name: theme.name)) }
}

public struct MemberRow: Identifiable, Hashable {
    public let vm: MemberVm
    public let chip: Chip
    public let canRemove: Bool

    public init(_ vm: MemberVm, canRemove: Bool, theme: Theme) {
        self.vm = vm
        chip = Chip(vm.chip, theme: theme)
        self.canRemove = canRemove
    }

    public var id: String { vm.user }
    /// Owner only, never the owner; the core asks for confirmation.
    public var remove: Event? { canRemove ? .settings(.removeMember(user: vm.user)) : nil }
}
