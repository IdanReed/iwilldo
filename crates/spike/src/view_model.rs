//! View models (M0 spike contract). Shell-visible types use only structs,
//! enums, `Vec`, `Option`, strings, integers and booleans (facet's Kotlin and
//! Swift generators handle those).

use facet::Facet;
use serde::{Deserialize, Serialize};

use crate::event::ListId;

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
pub struct ViewModel {
    /// False until the replica is loaded.
    pub loaded: bool,
    pub lists: Vec<ListVm>,
    /// The last `CheckServer` outcome, pre-formatted ("" before any check).
    pub server: String,
    /// The last storage error, if any.
    pub error: Option<String>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ListVm {
    pub id: ListId,
    pub title: String,
    pub tasks: Vec<TaskVm>,
}

#[derive(Facet, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct TaskVm {
    pub id: String,
    pub title: String,
    pub done: bool,
    pub focused: bool,
}
