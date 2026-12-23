import Foundation
import IWillDoKit

/// A text picture of what the SwiftUI screens draw for one `AppScreen`:
/// every layer, list, row, chip, badge, dialog and button, in order. The
/// fixture tests keep one per fixture (`Tests/IWillDoKitTests/Screens/`), so
/// a view-model change shows up as a reviewed diff here too (PLAN §6,
/// fixture contract), as it does in the other shells' screenshots.
public enum ScreenDigest {
    public static func render(_ screen: AppScreen) -> String {
        var out: [String] = []
        func line(_ indent: Int, _ text: String) { out.append(String(repeating: "  ", count: indent) + text) }

        switch screen.root {
        case .loading:
            line(0, "root: loading")
            return out.joined(separator: "\n") + "\n"
        case .welcome(let welcome):
            line(0, "root: welcome “\(welcome.vm.title)” \(welcome.vm.message) [\(welcome.vm.signIn)]" + (welcome.server.map { " · server \($0)" } ?? ""))
            return out.joined(separator: "\n") + "\n"
        case .ready:
            break
        }
        let chrome = screen.chrome
        var head = "root: ready · tab: \(screen.tab) · theme: \(screen.theme.name)"
        if screen.selectMode { head += " · select mode" }
        line(0, head)
        var bar = "bar: \(chrome.title) · sync \(chrome.syncState) “\(chrome.syncLabel)”"
        if chrome.pending > 0 { bar += " · \(chrome.pending) waiting" }
        if let yours = chrome.yours { bar += yours ? " · Yours" : " · All" }
        if let clipboard = chrome.clipboard { bar += " · clipboard “\(clipboard)”" }
        line(0, bar)

        let plan = screen.plan
        line(0, "plan: \(plan.mode) “\(plan.title)” · \(screen.split.share)% wide")
        if plan.rollOverdue != nil { line(1, "\(plan.overdueBar ? "bar: " : "")\(plan.overdue) [Roll to today]") }
        for week in plan.month {
            // The compact grid: a date and how many tasks are left; today in
            // brackets, the neighbouring months' days in parentheses.
            line(1, week.map { day in
                var text = day.number + (day.count > 0 ? "·\(day.count)" : "")
                if day.isToday { text = "[\(text)]" }
                return day.inPeriod ? text : "(\(text))"
            }.joined(separator: " "))
        }
        list(plan.list, 1, &out)

        let sources = screen.sources
        line(0, "sources: \(sources.selected)" + (sources.toggleStash.map { " [\($0.label)]" } ?? ""))
        for entry in sources.entries {
            var text = String(repeating: "· ", count: entry.indent)
            text += entry.isFolder ? "▸ " : "› "
            if !entry.icon.isEmpty { text += entry.icon + " " }
            text += entry.title
            if let color = entry.color { text += " \(color)" }
            if !entry.count.isEmpty { text += " (\(entry.count))" }
            if !entry.overdue.isEmpty { text += " !\(entry.overdue)" }
            if entry.hasDisclosure { text += entry.expanded ? " [open]" : " [closed]" }
            if entry.selected { text += " ◀" }
            if !entry.movable { text += " fixed" }
            line(1, text)
        }
        list(sources.lists, 1, &out)
        if let stash = sources.stash {
            line(1, "beside:")
            list(stash, 2, &out)
        }

        if let detail = screen.detail {
            line(0, "detail: \(detail.kind) “\(detail.title)”" + (detail.nature.map { " ●\($0)" } ?? ""))
            if detail.hasDescription { line(1, "description: \(detail.description.replacingOccurrences(of: "\n", with: "⏎"))") }
            for fact in detail.facts { line(1, fact.label.isEmpty ? fact.value : "\(fact.label): \(fact.value)") }
            if !detail.natureChoices.isEmpty { 
                line(1, "nature: " + detail.natureChoices.map { ($0.current ? "✓" : "") + $0.label }.joined(separator: " | "))
            }
            list(detail.checklist, 1, &out)
            line(1, "actions: " + detail.actions.map { $0.enabled ? $0.label : "(\($0.label))" }.joined(separator: " | "))
        }

        if let overlay = screen.overlay {
            switch overlay {
            case .search(let search):
                line(0, "overlay: search “\(search.query)”" + (search.note.isEmpty ? "" : " · \(search.note)"))
                for row in search.results { line(1, rowText(row)) }
            case .trash(let trash):
                line(0, "overlay: trash · \(trash.note)")
                for row in trash.rows {
                    line(1, "\(row.done ? "[x]" : "[ ]") \(row.title) · \(row.subtitle)" + (row.selected ? " [sel]" : "") + (row.home.map { " · \($0.short) \($0.label)" } ?? ""))
                }
            case .help(let help):
                line(0, "overlay: help")
                for section in help.sections {
                    line(1, "\(section.title): " + section.rows.map { "\($0.label) (\($0.keys))" }.joined(separator: ", "))
                }
            case .settings(let settings):
                line(0, "overlay: settings")
                switch settings.account {
                case .signedOut: line(1, "account: signed out")
                case .signingIn: line(1, "account: signing in")
                case .signedIn(let name, let email):
                    line(1, "account: \(name) <\(email)>" + (settings.accountColor.map { " \($0)" } ?? ""))
                }
                line(1, "server: \(settings.serverURL)" + (settings.serverEditable ? " (editable, issuer \(settings.issuer ?? ""))" : ""))
                line(1, "space: \(settings.spaceName)" + (settings.isOwner ? " (owner)" : ""))
                for member in settings.members {
                    var text = "member: \(member.chip.short) \(member.chip.label) <\(member.vm.email)>"
                    if let color = member.chip.color { text += " \(color)" }
                    if member.vm.isOwner { text += " owner" }
                    if member.vm.isYou { text += " you" }
                    if member.remove != nil { text += " [remove]" }
                    line(2, text)
                }
                for invite in settings.invites { line(2, "invite: \(invite)") }
                for other in settings.otherSpaces { line(1, "switch to: \(other.name)") }
                for token in settings.tokens { line(1, "token: \(token.name) · \(token.created)") }
                if let token = settings.newToken { line(1, "new token: \(token)") }
                line(1, "theme: \(settings.theme)")
                for side in settings.palettes {
                    line(2, "\(side.title): " + side.choices.map { ($0.selected ? "✓" : "") + $0.label }.joined(separator: " | "))
                }
                if let error = settings.error { line(1, "error: \(error)") }
                line(1, "about: \(settings.about)")
            }
        }

        if let editor = screen.editor {
            var text = "editor: \(editor.title) “\(editor.text)” placeholder “\(editor.placeholder)”"
            if editor.multiline { text += " multiline" }
            if editor.chains { text += " [next]" }
            line(0, text)
            if let error = editor.error { line(1, "error: \(error)") }
            if let sheet = editor.sheet {
                line(1, "\(sheet.whenLabel): " + sheet.when.map { ($0.checked ? "✓" : "") + $0.label }.joined(separator: " | "))
                if let picker = sheet.picker {
                    line(2, "calendar at \(picker.initial)" + (picker.error.map { " · error: \($0)" } ?? ""))
                    line(2, picker.quick.map { "\($0.label) (\($0.detail))" }.joined(separator: " | "))
                }
                line(1, "\(sheet.whereLabel): \(sheet.place) · filter “\(sheet.filter)” placeholder “\(sheet.filterPlaceholder)”")
                for group in sheet.groups {
                    if !group.heading.isEmpty { line(2, "# \(group.heading)") }
                    for place in group.places {
                        line(2, (place.checked ? "✓ " : "  ") + (place.icon.isEmpty ? "" : place.icon + " ") + place.label
                            + (place.color.map { " \($0)" } ?? ""))
                    }
                }
                if !sheet.empty.isEmpty { line(2, sheet.empty) }
                if !sheet.notes.isEmpty { line(1, "notes: " + sheet.notes.joined(separator: " | ")) }
                line(1, "[\(editor.submitLabel)\(editor.submitDimmed ? ", dimmed" : "")]")
            } else if let preview = editor.preview {
                line(1, "preview: " + preview.joined(separator: " | "))
            }
        }

        if let dialog = screen.dialog {
            switch dialog {
            case .date(let date):
                line(0, "dialog: date “\(date.title)” selected \(date.selected ?? "none") “\(date.selectedLabel)” today \(date.today)")
                if let error = date.error { line(1, "error: \(error)") }
                line(1, date.quick.map { "\($0.label) \($0.date) (\($0.detail))" }.joined(separator: " | "))
            case .choose(let choose):
                line(0, "dialog: choose “\(choose.title)”" + (choose.filter.map { " filter “\($0)”" } ?? ""))
                for choice in choose.choices {
                    var text = choice.highlighted ? "> " : "  "
                    if !choice.icon.isEmpty { text += choice.icon + " " }
                    text += choice.label
                    if !choice.detail.isEmpty { text += " · \(choice.detail)" }
                    if let color = choice.color { text += " \(color)" }
                    if choice.checked { text += " ✓" }
                    if !choice.enabled { text += " (disabled)" }
                    line(1, text)
                }
            case .rule(let rule):
                line(0, "dialog: rule “\(rule.title)” · \(rule.text)")
                var text = "every \(rule.interval) \(rule.unit)"
                if rule.showsWeekdays {
                    text += " on " + rule.weekdays.sorted().map { RuleForm.weekdayLabels[$0] }.joined(separator: ",")
                }
                if rule.showsMonthDay { text += " day \(rule.monthDay)" }
                if rule.showsMonth { text += " of \(RuleForm.monthLabels[max(0, min(11, rule.month - 1))])" }
                text += " · ends \(rule.end)"
                line(1, text)
                if let error = rule.error { line(1, "error: \(error)") }
            case .project(let project):
                let form = project.form
                line(0, "dialog: project “\(project.title)” title “\(form.title)” icon “\(form.icon)” color “\(form.color)”")
                line(1, "swatches: " + project.swatches.map { $0.key.isEmpty ? "none" : $0.key }.joined(separator: " "))
                for member in project.assignees {
                    line(1, "assignee: \(member.label) <\(member.detail)>" + (member.id == form.defaultAssignee ? " ✓" : ""))
                }
            case .confirm(let confirm):
                line(0, "dialog: confirm “\(confirm.title)” · \(confirm.message) · [\(confirm.confirmLabel)\(confirm.destructive ? ", destructive" : "")]")
            }
            line(1, "presented from \(screen.modalHost)")
        }

        if let bar = screen.selectBar {
            line(0, "select bar: \(bar.label)" + (bar.clipboard.map { " · \($0)" } ?? ""))
            line(1, bar.actions.map { $0.enabled ? $0.label : "(\($0.label))" }.joined(separator: " | "))
        }
        if let toast = screen.toast {
            line(0, "toast: \(toast.message)" + (toast.undo != nil ? " [Undo]" : ""))
        }
        return out.joined(separator: "\n") + "\n"
    }

    static func list(_ flat: FlatList, _ indent: Int, _ out: inout [String]) {
        for item in flat.items {
            let pad = String(repeating: "  ", count: indent)
            switch item {
            case .header(let header):
                var text = "# \(header.title)"
                if !header.subtitle.isEmpty { text += " · \(header.subtitle)" }
                if header.isToday { text += " · today" }
                if header.isPast { text += " · past" }
                if !header.acceptsDrops { text += " · no drops" }
                out.append(pad + text)
            case .row(let row, _, let part):
                out.append(pad + "  " + (part == .upcoming ? "~ " : "") + rowText(row))
            case .doneFold(_, let count, let folded):
                out.append(pad + "  \(folded ? "▸" : "▾") \(count) done")
            }
        }
    }

    static func rowText(_ row: RowModel) -> String {
        if row.isPlaceholder { return "(\(row.title))" }
        var text = row.hasCheckbox ? (row.done ? "[x] " : "[ ] ") : (row.kind == .template ? "↻ " : "")
        text += row.title
        if let nature = row.nature { text += " ●\(nature)" }
        if let home = row.home { text += " · \(home.short) \(home.label)" + (home.color.map { " \($0)" } ?? "") }
        if let assignee = row.assignee {
            text += " · @\(assignee.short)" + (assignee.color.map { " \($0)" } ?? "")
        }
        for badge in row.badges {
            switch badge {
            case .day(let day, let overdue): text += overdue ? " · !\(day)" : " · \(day)"
            case .stashed: text += " · stashed"
            case .recurring: text += " · repeats"
            case .description: text += " · notes"
            case .checklist(let count): text += " · ☑\(count)"
            }
        }
        var marks: [String] = []
        if row.focused { marks.append("focus") }
        if row.selected { marks.append("sel") }
        if row.cut { marks.append("cut") }
        if row.dragKey == nil && !row.isUpcoming { marks.append("fixed") }
        if !marks.isEmpty { text += " [\(marks.joined(separator: ","))]" }
        return text
    }
}
