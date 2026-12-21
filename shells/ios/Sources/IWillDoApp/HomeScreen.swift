#if canImport(SwiftUI)
import IWillDoCore
import SwiftUI

/// The M2 bridge screen: a minimal view of the core's `ViewModel` (M3 C4
/// builds the real Plan and Sources destinations, drag and the schedule
/// sheet on the same bridge). It shows the phase, the space and sync
/// status, a quick-capture line, the Today/Inbox/Stash sources with their
/// lists, the plan's days, and the core's toast and dialogs. Text fields are
/// local until submitted; everything else is the view model.
struct HomeScreen: View {
    @ObservedObject var core: Core
    @State private var text = ""

    private var view: ViewModel { core.view }

    var body: some View {
        NavigationStack {
            content
                .navigationTitle(view.space?.name ?? "IWillDo")
                .toolbar {
                    ToolbarItem(placement: .status) {
                        Text(view.sync.label).font(.footnote).foregroundStyle(.secondary)
                    }
                    if view.phase == .ready {
                        ToolbarItem(placement: .primaryAction) {
                            Button("Sync") { core.update(.settings(.syncNow)) }
                        }
                    }
                }
        }
        .overlay(alignment: .bottom) { toast }
        .confirmationDialog(chooseTitle, isPresented: choosing, titleVisibility: .visible) { chooseActions }
        .alert(confirmTitle, isPresented: confirming) { confirmActions } message: { Text(confirmMessage) }
        .preferredColorScheme(view.theme.dark ? .dark : .light)
    }

    @ViewBuilder
    private var content: some View {
        switch view.phase {
        case .loading:
            ProgressView()
        case .welcome:
            VStack(spacing: 16) {
                Text("Welcome to IWillDo. Sign in to sync your spaces.")
                Button("Sign in") { core.update(.settings(.signIn)) }.buttonStyle(.borderedProminent)
            }
            .padding()
        case .ready:
            List {
                Section {
                    HStack {
                        TextField("Add a task (@today #project !r +stash)", text: $text).onSubmit(add)
                        Button("Add", action: add)
                    }
                    Picker("Source", selection: sourceBinding) {
                        Text("Today").tag(Source.today)
                        Text("Inbox").tag(Source.inbox)
                        Text("Stash").tag(Source.stash)
                    }
                    .pickerStyle(.segmented)
                }
                ForEach(Array(view.sources.lists.enumerated()), id: \.offset) { _, list in
                    Section(list.title) { rows(list) }
                }
                ForEach(view.plan.days, id: \.date) { day in
                    Section(day.longLabel) { rows(day.list) }
                }
            }
        }
    }

    @ViewBuilder
    private func rows(_ list: ListVm) -> some View {
        ForEach(Array((list.rows + list.done).enumerated()), id: \.offset) { _, row in
            if row.kind == .placeholder {
                Text("No tasks").foregroundStyle(.secondary)
            } else {
                Button {
                    core.update(.pointer(.toggleDone(row: row.row)))
                } label: {
                    HStack {
                        Image(systemName: row.done ? "checkmark.circle.fill" : "circle")
                        Text(row.title).strikethrough(row.done)
                        Spacer()
                        if let day = row.day { Text(day).font(.caption).foregroundStyle(.secondary) }
                    }
                }
            }
        }
    }

    private var sourceBinding: Binding<Source> {
        Binding(
            get: { view.sources.selected },
            set: { core.update(.nav(.selectSource(source: $0))) })
    }

    private func add() {
        guard !text.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        core.update(.capture(text: text))
        text = ""
    }

    // MARK: the core's toast and dialogs

    @ViewBuilder
    private var toast: some View {
        if let toast = view.toast {
            HStack {
                Text(toast.message)
                Spacer()
                if toast.undo {
                    Button("Undo") { core.update(.command(command: .undo)) }
                }
            }
            .padding()
            .background(.thinMaterial, in: RoundedRectangle(cornerRadius: 12))
            .padding()
        }
    }

    private var chooseTitle: String {
        if case .choose(let title, _, _, _) = view.dialog { return title }
        return ""
    }

    private var choosing: Binding<Bool> {
        Binding(
            get: {
                if case .choose = view.dialog { return true }
                return false
            },
            set: { shown in if !shown { core.update(.dialog(.cancel)) } })
    }

    @ViewBuilder
    private var chooseActions: some View {
        if case .choose(_, _, let choices, _) = view.dialog {
            ForEach(Array(choices.enumerated()), id: \.offset) { index, choice in
                Button(choice.label) { core.update(.dialog(.choose(index: UInt32(index)))) }
                    .disabled(!choice.enabled)
            }
        }
    }

    private var confirmTitle: String {
        if case .confirm(let title, _, _, _) = view.dialog { return title }
        return ""
    }

    private var confirmMessage: String {
        if case .confirm(_, let message, _, _) = view.dialog { return message }
        return ""
    }

    private var confirming: Binding<Bool> {
        Binding(
            get: {
                if case .confirm = view.dialog { return true }
                return false
            },
            set: { shown in if !shown { core.update(.dialog(.cancel)) } })
    }

    @ViewBuilder
    private var confirmActions: some View {
        if case .confirm(_, _, let confirm, let destructive) = view.dialog {
            Button(confirm, role: destructive ? .destructive : nil) { core.update(.dialog(.confirm)) }
            Button("Cancel", role: .cancel) { core.update(.dialog(.cancel)) }
        }
    }
}
#endif
