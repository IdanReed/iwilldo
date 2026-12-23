// Quick add on one sheet (docs/layout.md "The capture sheet"): Cancel, the
// title and Add in the bar, the name under them, and the choices scrolling
// below. The bar and the name are at a fixed top, so the keyboard moves
// nothing under a finger. Every choice, word and order is the core's
// (`CaptureSheetModel`, tested on Linux). Parsed on Linux.
#if os(iOS)
import IWillDoKit
import IWillDoUI
import SwiftUI

/// The name, then when and where. Until the replica is loaded there is no
/// sheet to choose from, and the name can already be typed over the core's
/// preview. The name's text is `EditorSheet`'s, which submits it.
struct CaptureForm: View {
    let editor: EditorModel
    @Binding var name: String
    @FocusState.Binding var focused: Bool
    let submit: () -> Void
    let send: (Event) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 4) {
                ThemedField(editor.placeholder, text: $name)
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit(submit)
                    .padding(.horizontal, 12)
                    .frame(minHeight: Metrics.rowHeight)
                    .background(.card, in: RoundedRectangle(cornerRadius: Metrics.corner))
                    .overlay(
                        RoundedRectangle(cornerRadius: Metrics.corner).strokeBorder(editor.error == nil ? ThemeStyle.border : .danger))
                if let error = editor.error { Text(error).font(.footnote).foregroundStyle(.danger) }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    if let sheet = editor.sheet {
                        notes(sheet.notes)
                        CaptureWhenView(sheet: sheet, send: send)
                        CaptureWhereView(sheet: sheet, submit: submit, send: send)
                    } else {
                        notes(editor.preview ?? [])
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 16)
                .padding(.bottom, 16)
            }
        }
        .background(.popup)
    }

    /// What else the typed name says ("Must do"), or didn't get across.
    private func notes(_ lines: [String]) -> some View {
        ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
            Text(line).font(.footnote).foregroundStyle(.muted)
        }
    }
}

private struct CaptureWhenView: View {
    let sheet: CaptureSheetModel
    let send: (Event) -> Void

    var body: some View {
        Text(sheet.whenLabel).font(.footnote).foregroundStyle(.muted)
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 104), spacing: 8)], alignment: .leading, spacing: 8) {
            ForEach(sheet.when) { choice in
                Button { send(choice.event) } label: { Text(choice.label).lineLimit(1).frame(maxWidth: .infinity) }
                    .buttonStyle(BlockButton(lit: choice.checked))
                    .accessibilityAddTraits(choice.checked ? .isSelected : [])
            }
        }
        if let picker = sheet.picker {
            DateChoices(dialog: picker, send: send)
        }
    }
}

private struct CaptureWhereView: View {
    let sheet: CaptureSheetModel
    let submit: () -> Void
    let send: (Event) -> Void
    @State private var filter: String

    init(sheet: CaptureSheetModel, submit: @escaping () -> Void, send: @escaping (Event) -> Void) {
        self.sheet = sheet
        self.submit = submit
        self.send = send
        _filter = State(initialValue: sheet.filter)
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(sheet.whereLabel).font(.footnote).foregroundStyle(.muted)
            Text(sheet.place).font(.callout).lineLimit(1)
        }
        .accessibilityElement(children: .combine)
        ThemedField(sheet.filterPlaceholder, text: $filter)
            .autocorrectionDisabled()
            .submitLabel(.done)
            .onSubmit(submit)
            .padding(.horizontal, 12)
            .frame(minHeight: Metrics.rowHeight)
            .background(.card, in: RoundedRectangle(cornerRadius: Metrics.corner))
            .overlay(RoundedRectangle(cornerRadius: Metrics.corner).strokeBorder(.border))
            .onChange(of: filter) { _, new in
                if new != sheet.filter { send(sheet.typed(filter: new)) }
            }
            // The core changed it (what is typed here comes back as it is).
            .onChange(of: sheet.filter) { _, new in
                if new != filter { filter = new }
            }
        ForEach(sheet.groups) { group in
            if !group.heading.isEmpty { Text(group.heading).font(.footnote).foregroundStyle(.muted) }
            ForEach(group.places) { place in row(place) }
        }
        if !sheet.empty.isEmpty { Text(sheet.empty).font(.callout).foregroundStyle(.muted) }
    }

    /// One place, chosen or not, with its project's icon or colour.
    private func row(_ place: CaptureSheetModel.Place) -> some View {
        Button { send(place.event) } label: {
            HStack(spacing: 8) {
                Group {
                    if !place.icon.isEmpty {
                        Text(place.icon)
                    } else if let color = place.color {
                        Circle().fill(color.color).frame(width: 10, height: 10)
                    } else {
                        Color.clear
                    }
                }
                .frame(width: 24, height: 24)
                Text(place.label).lineLimit(1).foregroundStyle(.text)
                Spacer(minLength: 0)
                if place.checked { Image(systemName: "checkmark").foregroundStyle(.accent) }
            }
            .padding(.horizontal, 8)
            .frame(minHeight: Metrics.rowHeight)
            .background { if place.checked { RoundedRectangle(cornerRadius: Metrics.corner).fill(.selected) } }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(place.checked ? .isSelected : [])
    }
}
#endif
