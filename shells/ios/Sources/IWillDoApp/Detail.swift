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
            Group { sections }.listRowBackground(Rectangle().fill(.card))
        }
        .listStyle(.insetGrouped)
        .ground(.detail)
        .navigationTitle(detail.kind == .template ? "Template" : (detail.kind == .upcoming ? "Upcoming" : "Task"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbarBackground(.window, for: .navigationBar)
        .toolbarBackground(.visible, for: .navigationBar)
    }

    @ViewBuilder
    private var sections: some View {
        Section {
            Button { model.send(detail.editTitle) } label: {
                HStack(spacing: 6) {
                    NatureMarker(detail.nature)
                    InlineMarkdown(detail.title).font(.title3.weight(.semibold))
                        .strikethrough(detail.vm.done)
                        .foregroundStyle(.text)
                }
            }
            .disabled(detail.kind == .upcoming)
            Button { model.send(detail.editDescription) } label: {
                if detail.hasDescription {
                    markdown(detail.description).foregroundStyle(.text)
                } else {
                    Text("Add notes").foregroundStyle(.muted)
                }
            }
            .disabled(detail.kind == .upcoming)
        }
        Section {
            ForEach(Array(detail.facts.enumerated()), id: \.offset) { _, fact in
                if fact.label.isEmpty {
                    Text(fact.value).font(.footnote).foregroundStyle(.muted)
                } else {
                    LabeledContent { Text(fact.value).foregroundStyle(.muted) } label: { Text(fact.label) }
                }
            }
            if let assignee = detail.assignee {
                HStack { Text("Assignee"); Spacer(); ChipView(assignee, compact: true); Text(assignee.label) }
            }
        }
        if !detail.natureChoices.isEmpty {
            // The core's nature actions, in its words.
            HStack(spacing: 8) {
                ForEach(detail.natureChoices) { choice in
                    Button {
                        if let gesture = detail.set(choice) { model.send(gesture) }
                    } label: {
                        HStack(spacing: 4) {
                            if let color = choice.color, !choice.current { NatureMarker(color) }
                            Text(choice.label).lineLimit(1).minimumScaleFactor(0.8)
                        }
                        .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(BlockButton(lit: choice.current))
                    .disabled(!choice.enabled)
                    .accessibilityAddTraits(choice.current ? .isSelected : [])
                }
            }
            .listRowInsets(EdgeInsets())
            .listRowBackground(Color.clear)
        }
        Section {
            FlatRows(list: detail.checklist, screen: screen, model: model)
            if detail.kind != .upcoming {
                Button { model.send(detail.addChecklistItem) } label: {
                    Label("Add checklist item", systemImage: "plus").foregroundStyle(.accent)
                }
            }
        }
        Section {
            ForEach(detail.actions) { action in
                ActionButton(action.label, destructive: action.destructive, enabled: action.enabled) {
                    model.send(detail.run(action))
                }
            }
        }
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
                        .themed(screen.theme).presentationBackground(.popup)
                }
            }
            .sheet(isPresented: shown(sheetDialog != nil, cancel: DialogModel.cancel)) {
                if let dialog = sheetDialog {
                    DialogSheet(dialog: dialog, send: model.send).themed(screen.theme).presentationBackground(.popup)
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
            Group {
                if capture {
                    CaptureForm(
                        editor: editor, name: $text, focused: $focused, submit: { send(editor.submit(text)) }, send: send)
                } else {
                    form
                }
            }
            .bar(title: editor.title)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { send(editor.cancel) } }
                ToolbarItem(placement: .confirmationAction) {
                    // Without a name it is dimmed, but a tap still goes to the core, which says what is missing.
                    Button { send(editor.submit(text)) } label: {
                        Text(editor.submitLabel).fontWeight(.semibold)
                            .foregroundStyle(editor.submitDimmed ? ThemeStyle.muted : .accent)
                    }
                }
            }
            .onChange(of: text) { _, new in
                if let typed = editor.typed(new) { send(typed) }
            }
            .onAppear {
                focused = true
                if let typed = editor.typed(text) { send(typed) }
            }
        }
        // Quick add is as tall as it gets from the start: the keyboard moves nothing.
        .presentationDetents(editor.multiline || capture ? [.large] : [.medium, .large])
    }

    private var capture: Bool { editor.kind == .capture }

    private var form: some View {
        ThemedForm {
            Section {
                if editor.multiline {
                    TextEditor(text: $text).scrollContentBackground(.hidden).frame(minHeight: 180).focused($focused)
                } else {
                    ThemedField(editor.placeholder, text: $text)
                        .focused($focused)
                        .submitLabel(editor.chains ? .next : .done)
                        .onSubmit { send(editor.submitAndNext(text) ?? editor.submit(text)) }
                }
            } footer: {
                if let error = editor.error { Text(error).foregroundStyle(.danger) }
            }
        }
    }
}

// MARK: dialogs

struct DialogSheet: View {
    let dialog: DialogModel
    let send: (Event) -> Void

    var body: some View {
        switch dialog {
        case .choose(let choose): ChooseSheet(choose: choose, send: send)
        case .date(let date): DateSheet(dialog: date, send: send)
        case .rule(let rule): RuleSheet(initial: rule, send: send).id(rule)
        case .project(let project): ProjectSheet(initial: project, send: send)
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
    @Environment(\.appTheme) private var theme

    private var border: Color { theme.border.color }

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
                            InlineMarkdown(choice.label).foregroundStyle(choice.enabled ? ThemeStyle.text : .muted)
                            if !choice.detail.isEmpty {
                                Text(choice.detail).font(.caption).foregroundStyle(.muted)
                            }
                        }
                        Spacer(minLength: 0)
                        if choice.checked { Image(systemName: "checkmark").foregroundStyle(.accent) }
                    }
                }
                .disabled(!choice.enabled)
                .listRowBackground(Color.clear)
                .listRowSeparatorTint(border)
            }
            .listStyle(.plain)
            .ground(.popup)
            .bar(title: choose.title)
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

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if !dialog.selectedLabel.isEmpty {
                        Text(dialog.selectedLabel).font(.callout).foregroundStyle(.muted)
                    }
                    DateChoices(dialog: dialog, send: send)
                    Button("Clear date") { send(dialog.clear) }.buttonStyle(BlockButton(destructive: true))
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(16)
            }
            .background(.popup)
            .bar(title: dialog.title)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { send(DialogModel.cancel) } }
            }
        }
    }

    static func string(_ date: Date) -> String {
        let c = Calendar.current.dateComponents([.year, .month, .day], from: date)
        return DateDialog.date(year: c.year ?? 1970, month: c.month ?? 1, day: c.day ?? 1)
    }
}

/// The core's quick dates and a calendar: the date dialog's, and the
/// capture sheet's "Another day…". A quick date is one tap; the calendar
/// has a button, since spinning its month and year wheels already changes
/// its day.
struct DateChoices: View {
    let dialog: DateDialog
    let send: (Event) -> Void
    @State private var day: Date

    init(dialog: DateDialog, send: @escaping (Event) -> Void) {
        self.dialog = dialog
        self.send = send
        let start = DateDialog.components(dialog.initial).flatMap {
            Calendar.current.date(from: DateComponents(year: $0.year, month: $0.month, day: $0.day))
        }
        _day = State(initialValue: start ?? Date())
    }

    var body: some View {
        if let error = dialog.error { Text(error).font(.footnote).foregroundStyle(.danger) }
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 104), spacing: 8)], spacing: 8) {
            ForEach(Array(dialog.quick.enumerated()), id: \.offset) { _, quick in
                let current = quick.date == dialog.selected
                Button { send(dialog.pick(quick.date)) } label: {
                    VStack(spacing: 0) {
                        Text(quick.label).lineLimit(1)
                        Text(quick.detail).font(.caption2).foregroundStyle(current ? ThemeStyle.onAccent : .muted)
                    }
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(BlockButton(lit: current))
                .accessibilityAddTraits(current ? .isSelected : [])
            }
        }
        DatePicker("Day", selection: $day, displayedComponents: .date).datePickerStyle(.graphical).labelsHidden()
        Button(dialog.pickLabel) { send(dialog.pick(DateSheet.string(day))) }.buttonStyle(BlockButton(lit: true))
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
            ThemedForm {
                Section {
                    Picker("Repeats", selection: $form.freq) {
                        ForEach(Array(RuleForm.frequencies.enumerated()), id: \.offset) { _, item in Text(item.1).tag(item.0) }
                    }
                    Stepper("Every \(form.interval) \(form.unit)", value: $form.interval, in: 1...99)
                    if form.showsWeekdays {
                        HStack(spacing: 4) {
                            ForEach(0..<7, id: \.self) { day in
                                let on = form.weekdays.contains(day)
                                Button { form.toggle(weekday: day) } label: {
                                    Text(RuleForm.weekdayLabels[day]).font(.caption)
                                        .foregroundStyle(on ? ThemeStyle.onAccent : .text)
                                        .frame(maxWidth: .infinity, minHeight: Metrics.rowHeight)
                                        .background(on ? ThemeStyle.accent : .selected, in: RoundedRectangle(cornerRadius: 6))
                                }
                                .buttonStyle(.borderless)
                                .accessibilityAddTraits(on ? .isSelected : [])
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
                    Text(form.error ?? form.text).foregroundStyle(form.error == nil ? ThemeStyle.muted : .danger)
                }
                Section {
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
                } header: {
                    SectionTitle("Ends")
                }
            }
            .bar(title: form.title)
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
    let send: (Event) -> Void
    @State private var model: ProjectFormModel

    init(initial: ProjectFormModel, send: @escaping (Event) -> Void) {
        self.send = send
        _model = State(initialValue: initial)
    }

    var body: some View {
        NavigationStack {
            ThemedForm {
                Section {
                    ThemedField("Title", text: $model.form.title)
                    ThemedField("Icon (an emoji)", text: $model.form.icon)
                }
                Section {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: Metrics.rowHeight), spacing: 0)]) {
                        ForEach(model.swatches) { swatch in
                            Button { model.form.color = swatch.key } label: {
                                Circle()
                                    .fill(swatch.color?.color ?? Color.clear)
                                    .overlay(Circle().stroke(.muted, lineWidth: swatch.color == nil ? 1 : 0))
                                    .overlay(Circle().stroke(.text, lineWidth: model.form.color == swatch.key ? 2 : 0))
                                    .frame(width: 26, height: 26)
                                    .frame(width: Metrics.rowHeight, height: Metrics.rowHeight)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.borderless)
                            .accessibilityLabel(swatch.key.isEmpty ? "No colour" : swatch.key)
                        }
                    }
                    ThemedField("#rrggbb", text: $model.form.color)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                } header: {
                    SectionTitle("Colour")
                }
                if !model.members.isEmpty {
                    Section {
                        ForEach(model.assignees) { member in
                            let chosen = model.form.defaultAssignee == member.id
                            Button { model.form.defaultAssignee = member.id } label: {
                                HStack(spacing: 8) {
                                    Circle().fill(member.color?.color ?? Color.clear).frame(width: 10, height: 10)
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(member.label).foregroundStyle(.text)
                                        if !member.detail.isEmpty {
                                            Text(member.detail).font(.caption).foregroundStyle(.muted)
                                        }
                                    }
                                    Spacer(minLength: 0)
                                    if chosen { Image(systemName: "checkmark").foregroundStyle(.accent) }
                                }
                                .contentShape(Rectangle())
                            }
                            .accessibilityAddTraits(chosen ? .isSelected : [])
                        }
                    } header: {
                        SectionTitle("Default assignee")
                    }
                }
            }
            .bar(title: model.title)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { send(DialogModel.cancel) } }
                ToolbarItem(placement: .confirmationAction) { Button("Save") { send(model.submit) } }
            }
        }
    }
}
#endif
