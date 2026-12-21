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
            .navigationTitle(overlay.title)
            .navigationBarTitleDisplayMode(.inline)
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

    var body: some View {
        List {
            ForEach(search.results) { row in
                RowView(row, onToggle: { if let toggle = row.toggleDone { send(toggle) } })
                    .contentShape(Rectangle())
                    .onTapGesture { send(search.open(row)) }
            }
            if !search.note.isEmpty {
                Text(search.note).font(.footnote).foregroundStyle(.secondary)
            }
        }
        .listStyle(.plain)
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Titles and notes")
        .onChange(of: query) { _, new in send(search.typed(new)) }
        .onAppear { query = search.query }
    }
}

// MARK: trash

struct TrashView: View {
    let trash: TrashScreen
    @ObservedObject var model: AppModel

    var body: some View {
        List {
            ForEach(trash.rows) { row in
                VStack(alignment: .leading, spacing: 2) {
                    InlineMarkdown(row.title).strikethrough(row.done)
                    Text(row.subtitle).font(.caption).foregroundStyle(.secondary)
                }
                .contentShape(Rectangle())
                .onTapGesture { model.send(row.tap) }
                .listRowBackground(row.selected ? Color.accentColor.opacity(0.15) : nil)
                .swipeActions(edge: .leading) {
                    Button { model.send(row.restore) } label: { Label("Restore", systemImage: "arrow.uturn.backward") }
                        .tint(.green)
                }
                .swipeActions(edge: .trailing) {
                    Button(role: .destructive) { model.send(row.purge) } label: { Label("Delete forever", systemImage: "trash") }
                }
            }
            Text(trash.note).font(.footnote).foregroundStyle(.secondary)
        }
        .listStyle(.plain)
        .toolbar {
            if trash.hasSelection {
                ToolbarItemGroup(placement: .bottomBar) {
                    Button("Restore") { model.send(trash.restoreSelected) }
                    Spacer()
                    Button("Delete forever", role: .destructive) { model.send(trash.purgeSelected) }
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
        Form {
            accountSection
            if settings.signedIn {
                spaceSection
                spacesSection
                tokensSection
            }
            Section("Appearance") {
                Picker("Theme", selection: Binding(get: { settings.theme }, set: { model.send(settings.setTheme($0)) })) {
                    ForEach(Array(SettingsScreen.themes.enumerated()), id: \.offset) { _, item in Text(item.1).tag(item.0) }
                }
                .pickerStyle(.segmented)
            }
            Section {
                Button("Sync now") { model.send(settings.syncNow) }
                Text(settings.sync.label).font(.footnote).foregroundStyle(.secondary)
            } footer: {
                Text(settings.about)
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
        Section("Account") {
            switch settings.account {
            case .signedOut:
                Button("Sign in") { model.send(settings.signIn) }
            case .signingIn:
                HStack { ProgressView(); Text("Signing in…") }
            case .signedIn(let name, let email):
                HStack {
                    Circle().fill(settings.accountColor?.color ?? Color.secondary).frame(width: 10, height: 10)
                    VStack(alignment: .leading) {
                        Text(name)
                        Text(email).font(.caption).foregroundStyle(.secondary)
                    }
                }
                TextField("Name", text: $profileName)
                Picker("Colour", selection: $profileColor) {
                    Text("None").tag("")
                    ForEach(Palette.presets, id: \.self) { key in Text(key.capitalized).tag(key) }
                }
                Button("Save profile") { model.send(settings.setProfile(name: profileName, color: profileColor)) }
                Button("Sign out", role: .destructive) { model.send(settings.signOut) }
            }
            if settings.serverEditable {
                // Debug builds: a local server and dev-oidc.
                TextField("Server", text: $server).textInputAutocapitalization(.never).autocorrectionDisabled()
                TextField("Issuer", text: $issuer).textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("Use this server") { model.send(settings.setServer(url: server, issuer: issuer)) }
            } else {
                LabeledContent("Server", value: settings.serverURL)
            }
            if let error = settings.error { Text(error).foregroundStyle(.red) }
        }
    }

    @ViewBuilder
    private var spaceSection: some View {
        Section("Space") {
            if settings.isOwner {
                TextField("Name", text: $spaceName)
                Button("Rename") { model.send(settings.renameSpace(spaceName)) }
            } else {
                Text(settings.spaceName)
            }
            ForEach(settings.members) { member in
                HStack {
                    ChipView(member.chip, compact: true)
                    VStack(alignment: .leading) {
                        Text(member.chip.label + (member.vm.isYou ? " (you)" : "") + (member.vm.isOwner ? " · owner" : ""))
                        Text(member.vm.email).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    if let remove = member.remove {
                        Button("Remove", role: .destructive) { model.send(remove) }.buttonStyle(.borderless)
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
                    TextField("Authentik username", text: $invitee)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    Button("Invite") {
                        if let invite = settings.invite(invitee) { model.send(invite) }
                        invitee = ""
                    }
                    .disabled(invitee.isEmpty)
                }
                if let delete = settings.deleteSpace {
                    Button("Delete space", role: .destructive) { model.send(delete) }
                }
            }
        }
    }

    @ViewBuilder
    private var spacesSection: some View {
        Section("Spaces") {
            ForEach(settings.otherSpaces, id: \.id) { space in
                Button("Switch to \(space.name)") { model.send(settings.switchSpace(space.id)) }
            }
            HStack {
                TextField("New space", text: $newSpace)
                Button("Create") {
                    model.send(settings.createSpace(newSpace))
                    newSpace = ""
                }
                .disabled(newSpace.isEmpty)
            }
        }
    }

    @ViewBuilder
    private var tokensSection: some View {
        Section("Agent tokens") {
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
                        Text(token.created).font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button("Revoke", role: .destructive) { model.send(settings.revoke(token)) }.buttonStyle(.borderless)
                }
            }
            HStack {
                TextField("Token name", text: $tokenName)
                Button("Create") {
                    model.send(settings.createToken(tokenName))
                    tokenName = ""
                }
                .disabled(tokenName.isEmpty)
            }
        }
    }
}

// MARK: the command list

struct HelpView: View {
    let help: HelpScreen

    var body: some View {
        List {
            ForEach(Array(help.sections.enumerated()), id: \.offset) { _, section in
                Section(section.title) {
                    ForEach(Array(section.rows.enumerated()), id: \.offset) { _, row in
                        LabeledContent(row.label, value: row.keys)
                    }
                }
            }
        }
    }
}
#endif
