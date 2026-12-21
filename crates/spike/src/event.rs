//! Events (M0 spike contract). Shells report gestures and commands; the core
//! decides what they mean.

use facet::Facet;
use serde::{Deserialize, Serialize};

use crate::effects::StoreResult;

/// The two lists of the spike (stand-ins for a source list and a day).
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(C)]
pub enum ListId {
    Inbox,
    Today,
}

impl ListId {
    pub const ALL: [ListId; 2] = [ListId::Inbox, ListId::Today];

    pub fn other(self) -> ListId {
        match self {
            ListId::Inbox => ListId::Today,
            ListId::Today => ListId::Inbox,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ListId::Inbox => "inbox",
            ListId::Today => "today",
        }
    }

    pub fn parse(s: &str) -> Option<ListId> {
        match s {
            "inbox" => Some(ListId::Inbox),
            "today" => Some(ListId::Today),
            _ => None,
        }
    }
}

/// The command set: what a key binding (TUI, GUI) or a menu item triggers.
/// `iwilldo-config` maps keys to these by their serde name.
#[derive(Facet, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
#[repr(C)]
pub enum CommandId {
    FocusNext,
    FocusPrev,
    /// Focus the other list (`h`/`l`).
    FocusOtherList,
    ToggleDone,
    /// Move the focused task up / down within its list (`Ctrl-k`/`Ctrl-j`).
    MoveUp,
    MoveDown,
    /// Move the focused task to the end of the other list (`Ctrl-h`/`Ctrl-l`).
    MoveToOtherList,
}

#[derive(Facet, Serialize, Deserialize, Debug)]
#[repr(C)]
pub enum Event {
    /// Sent once by the shell. `node` is a random per-process id, used to mint
    /// task ids that can't collide across processes sharing one replica.
    Start {
        node: u64,
    },
    Add {
        list: ListId,
        title: String,
    },
    Toggle {
        id: String,
    },
    /// A key binding or menu item.
    Command {
        command: CommandId,
    },
    /// Focus a task (mouse click, tap).
    Focus {
        id: String,
    },
    /// A drag gesture: the task at `from_index` of `from` was dropped at
    /// `to_index` of `to` (an index into the list as displayed before the
    /// drag, 0 = top, `len` = end).
    Drag {
        from: ListId,
        from_index: u32,
        to: ListId,
        to_index: u32,
    },
    /// Another process wrote the shared replica: reload it.
    ReplicaChanged,
    /// The one HTTP call of the spike: `GET {base_url}/api/health`.
    CheckServer {
        base_url: String,
    },

    // ── internal: last, so shell-visible variant indices never shift ──
    #[serde(skip)]
    #[facet(skip)]
    Internal(#[facet(opaque)] Box<Internal>),
}

impl Event {
    pub(crate) fn internal(internal: Internal) -> Self {
        Event::Internal(Box::new(internal))
    }
}

/// Replies of multi-step flows.
#[derive(Clone, Debug, PartialEq)]
pub enum Internal {
    Loaded(StoreResult),
    Written(StoreResult),
    Health(Result<String, String>),
}
