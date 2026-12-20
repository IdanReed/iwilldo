#if canImport(SwiftUI)
import IWillDoCore
import SwiftUI

/// The M0 spike screen: the core's two lists, a field to add to the Inbox,
/// tap to toggle, and a server check. Text fields are local until submitted;
/// everything else is the view model.
struct TaskScreen: View {
    @ObservedObject var core: Core
    @State private var title = ""
    @State private var serverUrl = ""

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack {
                        TextField("New task", text: $title)
                            .onSubmit(add)
                        Button("Add", action: add)
                    }
                }
                if let error = core.view.error {
                    Section {
                        Text(error).foregroundStyle(.red)
                    }
                }
                ForEach(core.view.lists, id: \.id) { list in
                    Section(list.title) {
                        if list.tasks.isEmpty {
                            Text("No tasks").foregroundStyle(.secondary)
                        }
                        ForEach(list.tasks, id: \.id) { task in
                            Button {
                                core.update(.toggle(id: task.id))
                            } label: {
                                HStack {
                                    Image(systemName: task.done ? "checkmark.circle.fill" : "circle")
                                    Text(task.title).strikethrough(task.done)
                                }
                            }
                            .listRowBackground(task.focused ? Color.accentColor.opacity(0.12) : nil)
                        }
                    }
                }
                Section("Server") {
                    TextField("Server URL", text: $serverUrl)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                    Button("Check server") {
                        core.update(.checkServer(baseUrl: serverUrl))
                    }
                    if !core.view.server.isEmpty {
                        Text(core.view.server).font(.footnote)
                    }
                }
            }
            .navigationTitle("IWillDo")
        }
    }

    private func add() {
        core.update(.add(list: .inbox, title: title))
        title = ""
    }
}
#endif
