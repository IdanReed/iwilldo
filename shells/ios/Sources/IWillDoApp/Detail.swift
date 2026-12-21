// The detail screen (pushed), the editor sheet and the core's dialogs.
// Parsed on Linux.
#if os(iOS)
import IWillDoCore
import IWillDoUI
import SwiftUI

// MARK: detail

struct DetailView: View {
    let detail: DetailScreen
    let screen: AppScreen
    @ObservedObject var model: AppModel

    var body: some View {
        List {
            Section {
                Button { model.send(detail.editTitle) } label: {
                    HStack(spacing: 6) {
                        NatureMarker(detail.nature)
                        InlineMarkdown(detail.title).font(.title3.weight(.semibold))
                            .strikethrough(detail.vm.done)
                            .foregroundStyle(Color.primary)
                    }
                }
                .disabled(detail.kind == .upcoming)
                Button { model.send(detail.editDescription) } label: {
                    if detail.hasDescription {
                        markdown(detail.description).foregroundStyle(Color.primary)
                    } else {
                        Text("Add notes").foregroundStyle(.secondary)
                    }
                }
                .disabled(detail.kind == .upcoming)
            }
            Section {
                ForEach(Array(detail.facts.enumerated()), id: \.offset) { _, fact in
                    if fact.label.isEmpty {
                        Text(fact.value).font(.footnote).foregroundStyle(.secondary)
                    } else {
                        LabeledContent(fact.label, value: fact.value)
                    }
                }
                if let assignee = detail.assignee {
                    HStack { Text("Assignee"); Spacer(); ChipView(assignee, compact: true); Text(assignee.label) }
                }
            }
            if !detail.natureChoices.isEmpty {
                Section("Nature") {
                    HStack {
                        ForEach(Array(detail.natureChoices.enumerated()), id: \.offset) { _, choice in
                            Button {
                                model.send(choice.gesture)
                            } label: {
                                HStack(spacing: 4) {
                                    NatureMarker(Palette.nature(choice.nature, dark: screen.dark))
                                    Text(choice.label).font(.footnote)
                                }
                            }
                            .buttonStyle(.bordered)
                            .tint(detail.vm.nature == choice.nature ? Color.accentColor : Color.secondary)
                        }
                    }
                }
            }
            Section {
                FlatRows(list: detail.checklist, screen: screen, model: model)
                if detail.kind != .upcoming {
                    Button { model.send(detail.addChecklistItem) } label: {
                        Label("Add checklist item", systemImage: "plus")
                    }
                }
            }
            Section {
                ForEach(detail.actions) { action in
                    Button(action.label, role: action.destructive ? .destructive : nil) { model.send(detail.run(action)) }
                        .disabled(!action.enabled)
                }
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle(detail.kind == .template ? "Template" : (detail.kind == .upcoming ? "Upcoming" : "Task"))
        .navigationBarTitleDisplayMode(.inline)
    }

    private func markdown(_ text: String) -> Text {
        if let styled = try? AttributedString(
            markdown: text,
            options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace))
        {
            return Text(styled)
        }
        return Text(text)
    }
}

// MARK: modals

/// The editor and the dialog, presented from one host (the root, or the
/// overlay's sheet when an overlay is up: SwiftUI presents one sheet per
/// view). Dismissing one sends its Cancel; the core closing it dismisses it.
struct Modals: ViewModifier {
    let screen: AppScreen
    let host: AppScreen.Host
    @ObservedObject var model: AppModel

    private var active: Bool { screen.modalHost == host }

    /// A sheet dialog takes precedence over an editor (the core shows its
    /// settings confirmation over anything; that one is an alert).
    private var sheetDialog: DialogModel? {
        guard active, let dialog = screen.dialog, !dialog.isAlert else { return nil }
        return dialog
    }

    private var editor: EditorModel? {
        guard active, sheetDialog == nil else { return nil }
        return screen.editor
    }

    func body(content: Content) -> some View {
        content
            .sheet(isPresented: shown(editor != nil, cancel: screen.editor?.cancel)) {
                if let editor {
                    EditorSheet(editor: editor, send: model.send)
                        .id("\(editor.kind)/\(editor.vm.row.key)")
                        .themed(screen.view.theme)
                }
            }
            .sheet(isPresented: shown(sheetDialog != nil, cancel: DialogModel.cancel)) {
                if let dialog = sheetDialog {
                    DialogSheet(dialog: dialog, dark: screen.dark, send: model.send).themed(screen.view.theme)
                }
            }
            .alert(confirm?.title ?? "", isPresented: shown(confirm != nil, cancel: DialogModel.cancel)) {
                if let confirm {
                    Button(confirm.confirmLabel, role: confirm.destructive ? .destructive : nil) { model.send(confirm.confirm) }
                    Button("Cancel", role: .cancel) { model.send(confirm.cancel) }
                }
            } message: {
                Text(confirm?.message ?? "")
            }
    }

    private var confirm: ConfirmDialog? {
        guard active, case .confirm(let confirm)? = screen.dialog else { return nil }
        return confirm
    }

    private func shown(_ shown: Bool, cancel: Event?) -> Binding<Bool> {
        Binding(
            get: { shown },
            set: { now in if !now && shown, let cancel { model.send(cancel) } })
    }
}

// MARK: editor

struct EditorSheet: View {
    let editor: EditorModel
    let send: (Event) -> Void
    @State private var text: String
    @FocusState private var focused: Bool

    init(editor: EditorModel, send: @escaping (Event) -> Void) {
        self.editor = editor
        self.send = send
        _text = State(initialValue: editor.text)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    if editor.multiline {
                        TextEditor(text: $text).frame(minHeight: 180).focused($focused)
                    } else {
                        TextField(editor.placeholder, text: $text)
                            .focused($focused)
                            .submitLabel(editor.chains ? .next : .done)
                            .onSubmit { send(editor.submitAndNext(text) ?? editor.submit(text)) }
                    }
                } footer: {
                    if let error = editor.error { Text(error).foregroundStyle(.red) }
                }
                if let preview = editor.preview {
                    Section {
                        ForEach(Array(preview.enumerated()), id: \.offset) { _, line in
                            Text(line).font(.footnote)
                        }
                    }
                }
            }
            .navigationTitle(editor.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { send(editor.cancel) } }
                ToolbarItem(placement: .confirmationAction) { Button("Save") { send(editor.submit(text)) } }
            }
            .onChange(of: text) { _, new in
                if let typed = editor.typed(new) { send(typed) }
            }
            .onAppear {
                focused = true
                if let typed = editor.typed(text) { send(typed) }
            }
        }
        .presentationDetents(editor.multiline ? [.large] : [.medium, .large])
    }
}

// MARK: dialogs

struct DialogSheet: View {
    let dialog: DialogModel
    let dark: Bool
    let send: (Event) -> Void

    var body: some View {
        switch dialog {
        case .choose(let choose): ChooseSheet(choose: choose, send: send)
        case .date(let date): DateSheet(dialog: date, send: send)
        case .rule(let rule): RuleSheet(initial: rule, send: send).id(rule)
        case .project(let project): ProjectSheet(initial: project, dark: dark, send: send)
        case .confirm: EmptyView()
        }
    }
}

/// Every list dialog: the schedule sheet, the project picker (filtering as
/// you type), the action menu, the assignee list, "Move to…".
struct ChooseSheet: View {
    let choose: ChooseDialog
    let send: (Event) -> Void
    @State private var filter = ""

    var body: some View {
        NavigationStack {
            List(choose.choices) { choice in
                Button {
                    if let event = choice.event { send(event) }
                } label: {
                    HStack(spacing: 8) {
                        if !choice.icon.isEmpty {
                            Text(choice.icon)
                        } else if let color = choice.color {
                            Circle().fill(color.color).frame(width: 10, height: 10)
                        }
                        VStack(alignment: .leading, spacing: 1) {
                            InlineMarkdown(choice.label).foregroundStyle(choice.enabled ? Color.primary : Color.secondary)
                            if !choice.detail.isEmpty {
                                Text(choice.detail).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        Spacer(minLength: 0)
                        if choice.checked { Image(systemName: "checkmark").foregroundStyle(Color.accentColor) }
                    }
                }
                .disabled(!choice.enabled)
            }
            .listStyle(.plain)
            .navigationTitle(Text((try? AttributedString(markdown: choose.title)) ?? AttributedString(choose.title)))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { send(DialogModel.cancel) } }
            }
            .modifier(FilterField(enabled: choose.filters, text: $filter))
            .onChange(of: filter) { _, new in
                if let typed = choose.typed(new) { send(typed) }
            }
            .onAppear { filter = choose.filter ?? "" }
        }
        .presentationDetents([.medium, .large])
    }
}

/// `.searchable` only where the dialog filters.
struct FilterField: ViewModifier {
    let enabled: Bool
    @Binding var text: String

    func body(content: Content) -> some View {
        if enabled {
            content.searchable(text: $text, placement: .navigationBarDrawer(displayMode: .always))
        } else {
            content
        }
    }
}

struct DateSheet: View {
    let dialog: DateDialog
    let send: (Event) -> Void
    @State private var date = Date()

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    ForEach(Array(dialog.quick.enumerated()), id: \.offset) { _, quick in
                        Button(quick.label) { send(dialog.pick(quick.date)) }
                    }
                }
                Section {
                    DatePicker("Day", selection: $date, displayedComponents: .date).datePickerStyle(.graphical)
                    Button("Schedule") { send(dialog.pick(Self.string(date))) }
                }
                Section {
                    Button("Clear date", role: .destructive) { send(dialog.clear) }
                }
            }
            .navigationTitle(dialog.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { send(DialogModel.cancel) } }
            }
            .onAppear {
                if let c = DateDialog.components(dialog.initial),
                    let day = Calendar.current.date(from: DateComponents(year: c.year, month: c.month, day: c.day))
                {
                    date = day
                }
            }
        }
    }

    static func string(_ date: Date) -> String {
        let c = Calendar.current.dateComponents([.year, .month, .day], from: date)
        return DateDialog.date(year: c.year ?? 1970, month: c.month ?? 1, day: c.day ?? 1)
    }
}

/// The repeat-rule editor (the core checks the rule and shows its words or
/// its error).
struct RuleSheet: View {
    let send: (Event) -> Void
    @State private var form: RuleForm
    @State private var until = Date()

    init(initial: RuleForm, send: @escaping (Event) -> Void) {
        self.send = send
        _form = State(initialValue: initial)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Repeats", selection: $form.freq) {
                        ForEach(Array(RuleForm.frequencies.enumerated()), id: \.offset) { _, item in Text(item.1).tag(item.0) }
                    }
                    Stepper("Every \(form.interval) \(form.unit)", value: $form.interval, in: 1...99)
                    if form.showsWeekdays {
                        HStack {
                            ForEach(0..<7, id: \.self) { day in
                                Button(RuleForm.weekdayLabels[day]) { form.toggle(weekday: day) }
                                    .buttonStyle(.bordered)
                                    .tint(form.weekdays.contains(day) ? Color.accentColor : Color.secondary)
                                    .font(.caption)
                            }
                        }
                    }
                    if form.showsMonth {
                        Picker("Month", selection: $form.month) {
                            ForEach(1...12, id: \.self) { m in Text(RuleForm.monthLabels[m - 1]).tag(m) }
                        }
                    }
                    if form.showsMonthDay {
                        Stepper("On day \(form.monthDay)", value: $form.monthDay, in: 1...31)
                    }
                } footer: {
                    Text(form.error ?? form.text).foregroundStyle(form.error == nil ? Color.secondary : Color.red)
                }
                Section("Ends") {
                    Picker("Ends", selection: $form.end) {
                        ForEach(Array(RuleForm.endLabels.enumerated()), id: \.offset) { _, item in Text(item.1).tag(item.0) }
                    }
                    .pickerStyle(.segmented)
                    if form.end == .count {
                        Stepper("After \(form.count) times", value: $form.count, in: 1...999)
                    }
                    if form.end == .until {
                        DatePicker("On", selection: $until, displayedComponents: .date)
                            .onChange(of: until) { _, new in form.until = DateSheet.string(new) }
                    }
                }
            }
            .navigationTitle(form.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { send(DialogModel.cancel) } }
                ToolbarItem(placement: .confirmationAction) { Button("Save") { send(form.submit) } }
            }
            .onAppear {
                if form.until.isEmpty { form.until = DateSheet.string(until) }
            }
        }
    }
}

/// The project form: title, icon, colour, default assignee.
struct ProjectSheet: View {
    let dark: Bool
    let send: (Event) -> Void
    @State private var model: ProjectFormModel

    init(initial: ProjectFormModel, dark: Bool, send: @escaping (Event) -> Void) {
        self.dark = dark
        self.send = send
        _model = State(initialValue: initial)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Title", text: $model.form.title)
                    TextField("Icon (an emoji)", text: $model.form.icon)
                }
                Section("Colour") {
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 9)) {
                        ForEach(model.swatches) { swatch in
                            Button { model.form.color = swatch.key } label: {
                                Circle()
                                    .fill(swatch.color?.color ?? Color.clear)
                                    .overlay(Circle().stroke(Color.secondary, lineWidth: swatch.color == nil ? 1 : 0))
                                    .overlay(Circle().stroke(Color.primary, lineWidth: model.form.color == swatch.key ? 2 : 0))
                                    .frame(width: 26, height: 26)
                            }
                            .buttonStyle(.borderless)
                            .accessibilityLabel(swatch.key.isEmpty ? "No colour" : swatch.key)
                        }
                    }
                    TextField("#rrggbb", text: $model.form.color)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                }
                if !model.members.isEmpty {
                    Section("Default assignee") {
                        ForEach(model.members) { member in
                            HStack {
                                Text(member.label)
                                Spacer()
                                if member.checked && model.hasDefaultAssignee { Image(systemName: "checkmark") }
                            }
                        }
                        if model.hasDefaultAssignee {
                            Button("No default assignee") { model.clearDefaultAssignee() }
                        }
                    }
                }
            }
            .navigationTitle("Project")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { send(DialogModel.cancel) } }
                ToolbarItem(placement: .confirmationAction) { Button("Save") { send(model.submit) } }
            }
        }
    }
}
#endif
