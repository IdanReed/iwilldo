// The overlays: search, trash, settings, the command list. Each is a sheet
// over the destinations; Done (or a swipe down) is Back. Parsed on Linux.
#if os(iOS)
import IWillDoCore
import IWillDoUI
import SwiftUI
import UIKit

struct OverlayView: View {
    let overlay: OverlayModel
    @ObservedObject var model: AppModel

    var body: some View {
        NavigationStack {
            Group {
                switch overlay {
                case .search(let search): SearchView(search: search, send: model.send)
                case .trash(let trash): TrashView(trash: trash, model: model)
                case .settings(let settings): SettingsView(settings: settings, model: model)
                case .help(let help): HelpView(help: help)
                }
            }
            .bar(title: overlay.title)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { model.send(OverlayModel.close) } }
            }
        }
    }
}

// MARK: search

struct SearchView: View {
    let search: SearchScreen
    let send: (Event) -> Void
    @State private var query = ""
    @Environment(\.appTheme) private var theme

    var body: some View {
        List {
            ForEach(search.results) { row in
                RowView(row, onToggle: { if let toggle = row.toggleDone { send(toggle) } })
                    .padding(.horizontal, 6)
                    .frame(maxWidth: .infinity, minHeight: Metrics.rowHeight, alignment: .leading)
                    .contentShape(Rectangle())
                    .onTapGesture { send(search.open(row)) }
                    .blockRow(theme.block(row, focusShown: false))
            }
            if !search.note.isEmpty {
                Text(search.note).font(.footnote).foregroundStyle(.muted).listRowBackground(Color.clear)
            }
        }
        .listStyle(.plain)
        .ground(.lists)
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Titles and notes")
        .onChange(of: query) { _, new in send(search.typed(new)) }
        .onAppear { query = search.query }
    }
}

// MARK: trash

struct TrashView: View {
    let trash: TrashScreen
    @ObservedObject var model: AppModel
    @Environment(\.appTheme) private var theme

    var body: some View {
        List {
            ForEach(trash.rows) { row in
                VStack(alignment: .leading, spacing: 2) {
                    InlineMarkdown(row.title).strikethrough(row.done)
                    if let home = row.home { ChipView(home, compact: false) }
                    Text(row.subtitle).font(.caption).foregroundStyle(.muted)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity, minHeight: Metrics.rowHeight, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { model.send(row.tap) }
                .blockRow(Theme.Block(fill: row.selected ? theme.cardSelected : theme.card, ring: nil))
                .swipeActions(edge: .leading) {
                    Button { model.send(row.restore) } label: { Label("Restore", systemImage: "arrow.uturn.backward") }
                        .tint(Palette.swipeDone.color)
                }
                .swipeActions(edge: .trailing) {
                    Button(role: .destructive) { model.send(row.purge) } label: { Label("Delete forever", systemImage: "trash") }
                        .tint(Palette.swipeDelete.color)
                }
            }
            Text(trash.note).font(.footnote).foregroundStyle(.muted).listRowBackground(Color.clear)
        }
        .listStyle(.plain)
        .ground(.lists)
        .toolbar {
            if trash.hasSelection {
                ToolbarItemGroup(placement: .bottomBar) {
                    Button("Restore") { model.send(trash.restoreSelected) }
                    Spacer()
                    ActionButton("Delete forever", destructive: true) { model.send(trash.purgeSelected) }
                }
            }
        }
    }
}

// MARK: settings

struct SettingsView: View {
    let settings: SettingsScreen
    @ObservedObject var model: AppModel
    @State private var server = ""
    @State private var issuer = ""
    @State private var profileName = ""
    @State private var profileColor = ""
    @State private var spaceName = ""
    @State private var newSpace = ""
    @State private var invitee = ""
    @State private var tokenName = ""

    var body: some View {
        ThemedForm {
            accountSection
            if settings.signedIn {
                spaceSection
                spacesSection
                tokensSection
            }
            Section {
                Picker("Theme", selection: Binding(get: { settings.theme }, set: { model.send(settings.setTheme($0)) })) {
                    ForEach(Array(SettingsScreen.themes.enumerated()), id: \.offset) { _, item in Text(item.1).tag(item.0) }
                }
                .pickerStyle(.segmented)
                ForEach(settings.palettes, id: \.title) { side in
                    VStack(alignment: .leading, spacing: 8) {
                        Text(side.title).font(.footnote).foregroundStyle(.muted)
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 2), spacing: 8) {
                            ForEach(side.choices) { option in
                                PaletteTile(option: option) { model.send(option.event) }
                            }
                        }
                    }
                }
            } header: {
                SectionTitle("Theme")
            }
            Section {
                Button("Sync now") { model.send(settings.syncNow) }
                Text(settings.sync.label).font(.footnote).foregroundStyle(.muted)
            } footer: {
                Text(settings.about).foregroundStyle(.muted)
            }
        }
        .onAppear {
            server = settings.serverURL
            issuer = settings.issuer ?? ""
            spaceName = settings.spaceName
            if case .signedIn(let name, _, let color) = settings.vm.account {
                profileName = name
                profileColor = color ?? ""
            }
        }
    }

    @ViewBuilder
    private var accountSection: some View {
        Section {
            switch settings.account {
            case .signedOut:
                Button("Sign in") { model.send(settings.signIn) }
            case .signingIn:
                HStack { ProgressView(); Text("Signing in…") }
            case .signedIn(let name, let email):
                HStack {
                    Circle().fill(settings.accountColor?.color ?? Color.clear).frame(width: 10, height: 10)
                    VStack(alignment: .leading) {
                        Text(name)
                        Text(email).font(.caption).foregroundStyle(.muted)
                    }
                }
                ThemedField("Name", text: $profileName)
                Picker("Colour", selection: $profileColor) {
                    Text("None").tag("")
                    ForEach(Palette.presets, id: \.self) { key in Text(key.capitalized).tag(key) }
                }
                Button("Save profile") { model.send(settings.setProfile(name: profileName, color: profileColor)) }
                ActionButton("Sign out", destructive: true) { model.send(settings.signOut) }
            }
            if settings.serverEditable {
                // Debug builds: a local server and dev-oidc.
                ThemedField("Server", text: $server).textInputAutocapitalization(.never).autocorrectionDisabled()
                ThemedField("Issuer", text: $issuer).textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("Use this server") { model.send(settings.setServer(url: server, issuer: issuer)) }
            } else {
                LabeledContent { Text(settings.serverURL).foregroundStyle(.muted) } label: { Text("Server") }
            }
            if let error = settings.error { Text(error).foregroundStyle(.danger) }
        } header: {
            SectionTitle("Account")
        }
    }

    @ViewBuilder
    private var spaceSection: some View {
        Section {
            if settings.isOwner {
                ThemedField("Name", text: $spaceName)
                Button("Rename") { model.send(settings.renameSpace(spaceName)) }
            } else {
                Text(settings.spaceName)
            }
            ForEach(settings.members) { member in
                HStack {
                    ChipView(member.chip, compact: true)
                    VStack(alignment: .leading) {
                        Text(member.chip.label + (member.vm.isYou ? " (you)" : "") + (member.vm.isOwner ? " · owner" : ""))
                        Text(member.vm.email).font(.caption).foregroundStyle(.muted)
                    }
                    Spacer()
                    if let remove = member.remove {
                        ActionButton("Remove", destructive: true) { model.send(remove) }.buttonStyle(.borderless)
                    }
                }
            }
            ForEach(settings.invites, id: \.self) { invite in
                HStack {
                    Text("Invited: \(invite)")
                    Spacer()
                    Button("Cancel") { model.send(settings.cancelInvite(invite)) }.buttonStyle(.borderless)
                }
            }
            if settings.isOwner {
                HStack {
                    ThemedField("Authentik username", text: $invitee)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    Button("Invite") {
                        if let invite = settings.invite(invitee) { model.send(invite) }
                        invitee = ""
                    }
                    .disabled(invitee.isEmpty)
                }
                if let delete = settings.deleteSpace {
                    ActionButton("Delete space", destructive: true) { model.send(delete) }
                }
            }
        } header: {
            SectionTitle("Space")
        }
    }

    @ViewBuilder
    private var spacesSection: some View {
        Section {
            ForEach(settings.otherSpaces, id: \.id) { space in
                Button("Switch to \(space.name)") { model.send(settings.switchSpace(space.id)) }
            }
            HStack {
                ThemedField("New space", text: $newSpace)
                Button("Create") {
                    model.send(settings.createSpace(newSpace))
                    newSpace = ""
                }
                .disabled(newSpace.isEmpty)
            }
        } header: {
            SectionTitle("Spaces")
        }
    }

    @ViewBuilder
    private var tokensSection: some View {
        Section {
            if let token = settings.newToken {
                VStack(alignment: .leading, spacing: 4) {
                    Text("Copy this token now; it isn't shown again.").font(.caption)
                    Text(token).font(.caption.monospaced()).textSelection(.enabled)
                    HStack {
                        Button("Copy") { UIPasteboard.general.string = token }
                        Spacer()
                        Button("Done") { model.send(settings.dismissToken) }
                    }
                    .buttonStyle(.borderless)
                }
            }
            ForEach(settings.tokens, id: \.agent) { token in
                HStack {
                    VStack(alignment: .leading) {
                        Text(token.name)
                        Text(token.created).font(.caption).foregroundStyle(.muted)
                    }
                    Spacer()
                    ActionButton("Revoke", destructive: true) { model.send(settings.revoke(token)) }.buttonStyle(.borderless)
                }
            }
            HStack {
                ThemedField("Token name", text: $tokenName)
                Button("Create") {
                    model.send(settings.createToken(tokenName))
                    tokenName = ""
                }
                .disabled(tokenName.isEmpty)
            }
        } header: {
            SectionTitle("Agent tokens")
        }
    }
}

/// A theme on offer, in its own colours: its name on a task's block on the
/// plan's shade.
struct PaletteTile: View {
    let option: PaletteOption
    let pick: () -> Void

    var body: some View {
        Button(action: pick) {
            HStack(spacing: 6) {
                Circle().fill(option.theme.accent.color).frame(width: 10, height: 10)
                Text(option.label).font(.footnote).lineLimit(1).minimumScaleFactor(0.8)
                    .foregroundStyle(option.theme.text.color)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .frame(minHeight: 36)
            .background(option.theme.card.color, in: RoundedRectangle(cornerRadius: 6))
            .padding(8)
            .background(option.theme.plan.color, in: RoundedRectangle(cornerRadius: Metrics.corner))
            .overlay(
                RoundedRectangle(cornerRadius: Metrics.corner)
                    .strokeBorder(option.selected ? ThemeStyle.accent : .border, lineWidth: option.selected ? 2 : 1))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(option.selected ? .isSelected : [])
    }
}

// MARK: the command list

struct HelpView: View {
    let help: HelpScreen

    var body: some View {
        List {
            ForEach(Array(help.sections.enumerated()), id: \.offset) { _, section in
                Section {
                    ForEach(Array(section.rows.enumerated()), id: \.offset) { _, row in
                        LabeledContent { Text(row.keys).foregroundStyle(.muted) } label: { Text(row.label) }
                    }
                } header: {
                    SectionTitle(section.title)
                }
                .listRowBackground(Rectangle().fill(.card))
            }
        }
        .ground(.popup)
    }
}
#endif
