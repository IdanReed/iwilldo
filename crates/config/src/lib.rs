//! `iwilldo-config`: the desktop config file, read by the TUI and the GUI.
//!
//! ```toml
//! # ~/.config/iwilldo/config.toml
//! [keymap]
//! x = "toggle_done"      # bind x as well as space
//! space = "none"         # unbind a default
//! "ctrl-n" = "focus_next"
//! ```
//!
//! `[keymap]` maps key strings to the core's command set
//! ([`iwilldo_spike_core::CommandId`], by its serde name), on top of the defaults
//! (the fork's shortcuts for the spike's commands). Key strings are
//! `modifier-…-key`, with modifiers `ctrl`, `alt`, `shift`, `super` and a key
//! that is one character or a named key (`space`, `enter`, `up`, `f1`, …),
//! the syntax gpui's keymap uses too. Anything the file gets wrong is
//! reported as an [`Issue`]; the rest of the file still applies.

mod key;

use std::{
    collections::BTreeMap,
    fmt,
    path::{Path, PathBuf},
};

use iwilldo_spike_core::CommandId;
use serde::Deserialize;

pub use key::{KeyError, canonical_key};

/// The value that removes a binding.
pub const UNBIND: &str = "none";

/// The default keymap: the fork's shortcuts for the spike's commands.
pub const DEFAULT_KEYMAP: [(&str, CommandId); 9] = [
    ("j", CommandId::FocusNext),
    ("k", CommandId::FocusPrev),
    ("h", CommandId::FocusOtherList),
    ("l", CommandId::FocusOtherList),
    ("ctrl-j", CommandId::MoveDown),
    ("ctrl-k", CommandId::MoveUp),
    ("ctrl-h", CommandId::MoveToOtherList),
    ("ctrl-l", CommandId::MoveToOtherList),
    ("space", CommandId::ToggleDone),
];

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Config {
    pub keymap: Keymap,
}

/// Canonical key string → command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    bindings: BTreeMap<String, CommandId>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap {
            bindings: DEFAULT_KEYMAP
                .iter()
                .map(|(key, command)| ((*key).to_owned(), *command))
                .collect(),
        }
    }
}

impl Keymap {
    /// The command bound to `key` (any spelling [`canonical_key`] accepts).
    pub fn command_for(&self, key: &str) -> Option<CommandId> {
        let key = canonical_key(key).ok()?;
        self.bindings.get(&key).copied()
    }

    /// Every binding, as (canonical key, command), sorted by key.
    pub fn bindings(&self) -> impl Iterator<Item = (&str, CommandId)> {
        self.bindings.iter().map(|(k, c)| (k.as_str(), *c))
    }
}

/// Something in the config file that was not applied, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// The file isn't valid TOML (nothing in it was applied).
    Syntax(String),
    /// The file exists but couldn't be read.
    Unreadable(String),
    /// A top-level key or table this version doesn't know.
    UnknownSetting(String),
    /// `[keymap]` isn't a table.
    NotATable(String),
    /// A key string that isn't `modifier-…-key`.
    BadKey { key: String, reason: KeyError },
    /// A binding whose value isn't a command name (or `"none"`).
    UnknownCommand { key: String, command: String },
    /// A binding whose value isn't a string.
    NotAString { key: String },
    /// Two spellings of one key (`"ctrl-j"` and `"Ctrl-J"`); the later one won.
    Duplicate { key: String },
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Issue::Syntax(e) => write!(f, "config is not valid TOML, using defaults: {e}"),
            Issue::Unreadable(e) => write!(f, "config can't be read, using defaults: {e}"),
            Issue::UnknownSetting(k) => write!(f, "unknown setting {k:?} (ignored)"),
            Issue::NotATable(k) => write!(f, "[{k}] must be a table (ignored)"),
            Issue::BadKey { key, reason } => write!(f, "keymap: bad key {key:?}: {reason}"),
            Issue::UnknownCommand { key, command } => write!(
                f,
                "keymap: {key:?} = {command:?} is not a command (known: {}, or {UNBIND:?})",
                command_names().join(", ")
            ),
            Issue::NotAString { key } => {
                write!(f, "keymap: {key:?} must be a command name in quotes")
            }
            Issue::Duplicate { key } => write!(f, "keymap: {key:?} is bound twice; the last wins"),
        }
    }
}

/// A config plus whatever in the file couldn't be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub config: Config,
    pub issues: Vec<Issue>,
}

/// `$XDG_CONFIG_HOME/iwilldo/config.toml`, else
/// `~/.config/iwilldo/config.toml`.
pub fn default_path() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute());
    let base = xdg.or_else(|| {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|h| h.join(".config"))
    })?;
    Some(base.join("iwilldo").join("config.toml"))
}

/// Loads the config at `path`. A missing file is the defaults, with no
/// issues.
pub fn load(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded {
            config: Config::default(),
            issues: Vec::new(),
        },
        Err(e) => Loaded {
            config: Config::default(),
            issues: vec![Issue::Unreadable(format!("{}: {e}", path.display()))],
        },
    }
}

/// Parses config text over the defaults.
pub fn parse(text: &str) -> Loaded {
    let mut config = Config::default();
    let mut issues = Vec::new();
    let table: toml::Table = match text.parse() {
        Ok(table) => table,
        Err(e) => {
            issues.push(Issue::Syntax(e.to_string()));
            return Loaded { config, issues };
        }
    };
    for (name, value) in table {
        match name.as_str() {
            "keymap" => match value {
                toml::Value::Table(keymap) => {
                    apply_keymap(&mut config.keymap, keymap, &mut issues);
                }
                _ => issues.push(Issue::NotATable(name)),
            },
            _ => issues.push(Issue::UnknownSetting(name)),
        }
    }
    Loaded { config, issues }
}

fn apply_keymap(keymap: &mut Keymap, table: toml::Table, issues: &mut Vec<Issue>) {
    let mut seen = std::collections::BTreeSet::new();
    for (raw_key, value) in table {
        let key = match canonical_key(&raw_key) {
            Ok(key) => key,
            Err(reason) => {
                issues.push(Issue::BadKey {
                    key: raw_key,
                    reason,
                });
                continue;
            }
        };
        let toml::Value::String(name) = value else {
            issues.push(Issue::NotAString { key: raw_key });
            continue;
        };
        if !seen.insert(key.clone()) {
            issues.push(Issue::Duplicate {
                key: raw_key.clone(),
            });
        }
        if name == UNBIND {
            keymap.bindings.remove(&key);
            continue;
        }
        match parse_command(&name) {
            Some(command) => {
                keymap.bindings.insert(key, command);
            }
            None => issues.push(Issue::UnknownCommand {
                key: raw_key,
                command: name,
            }),
        }
    }
}

/// A command by its serde name (`"toggle_done"`).
pub fn parse_command(name: &str) -> Option<CommandId> {
    CommandId::deserialize(toml::Value::String(name.to_owned())).ok()
}

/// Every command's serde name, for messages and help.
pub fn command_names() -> Vec<&'static str> {
    const ALL: [CommandId; 7] = [
        CommandId::FocusNext,
        CommandId::FocusPrev,
        CommandId::FocusOtherList,
        CommandId::ToggleDone,
        CommandId::MoveUp,
        CommandId::MoveDown,
        CommandId::MoveToOtherList,
    ];
    ALL.iter().map(|c| command_name(*c)).collect()
}

/// A command's serde name.
pub fn command_name(command: CommandId) -> &'static str {
    match command {
        CommandId::FocusNext => "focus_next",
        CommandId::FocusPrev => "focus_prev",
        CommandId::FocusOtherList => "focus_other_list",
        CommandId::ToggleDone => "toggle_done",
        CommandId::MoveUp => "move_up",
        CommandId::MoveDown => "move_down",
        CommandId::MoveToOtherList => "move_to_other_list",
    }
}

#[cfg(test)]
mod tests;
