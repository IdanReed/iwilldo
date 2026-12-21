import Foundation

// Stable string keys for rows and lists: SwiftUI identities, drag payloads,
// and the lookups that turn a gesture back into the core's `RowRef`. A key
// is derived from the ref alone, never built by hand elsewhere.

extension ListRef {
    public var key: String {
        switch self {
        case .section(let id): return "section:\(id)"
        case .day(let date): return "day:\(date)"
        case .stash: return "stash"
        case .overdue: return "overdue"
        case .search: return "search"
        case .trash: return "trash"
        case .tree: return "tree"
        case .checklist(let parent): return "checklist:\(parent)"
        }
    }

    /// The section's id, when this is a section (whose done rows fold).
    public var sectionId: String? {
        if case .section(let id) = self { return id }
        return nil
    }
}

extension ItemRef {
    public var key: String {
        switch self {
        case .task(let id): return "task:\(id)"
        case .template(let id): return "template:\(id)"
        case .upcoming(let template, let date): return "upcoming:\(template):\(date)"
        case .checklistItem(let id): return "checklist_item:\(id)"
        case .folder(let id): return "folder:\(id)"
        case .project(let id): return "project:\(id)"
        case .placeholder: return "placeholder"
        }
    }

    /// The id of a folder or project (`PointerEvent.toggleExpanded`).
    public var treeNodeId: String? {
        switch self {
        case .folder(let id), .project(let id): return id
        default: return nil
        }
    }
}

extension RowRef {
    /// Unique among the rows of one view: a task shown in its day and in the
    /// Today source differs by list.
    public var key: String { "\(list.key)/\(item.key)" }
}

/// What a drag carries: the dragged row's key, prefixed so text dragged in
/// from another app is never mistaken for a row.
public enum DragPayload {
    public static let prefix = "iwilldo-row:"

    public static func encode(_ key: String) -> String { prefix + key }

    public static func decode(_ payload: String) -> String? {
        payload.hasPrefix(prefix) ? String(payload.dropFirst(prefix.count)) : nil
    }
}
