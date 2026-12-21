//! The keymap: key sequences → core commands, and the sequencer shells feed
//! keys through.

use std::collections::{BTreeMap, BTreeSet};

use iwilldo_core::CommandId;

use crate::{Issue, UNBIND, canonical_sequence, display, docs, parse_command};

/// Where a binding came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// [`CommandId::default_keys`].
    Default,
    /// `[keymap]` in the config file.
    Config,
}

/// One binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub command: CommandId,
    pub origin: Origin,
}

/// Canonical key sequence (`"g t"`, `"ctrl-j"`) → command. No bound sequence
/// is a prefix of another (see [`Issue::Shadowed`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap {
    bindings: BTreeMap<String, Binding>,
}

impl Default for Keymap {
    /// The core's default keys for every command.
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        for &command in CommandId::ALL {
            for key in command.default_keys() {
                let key = canonical_sequence(key)
                    .unwrap_or_else(|e| panic!("default key {key:?} of {command:?}: {e}"));
                bindings.insert(
                    key,
                    Binding {
                        command,
                        origin: Origin::Default,
                    },
                );
            }
        }
        Keymap { bindings }
    }
}

/// What a key typed after the keys already pending means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// The sequence is complete.
    Command(CommandId),
    /// The keys so far start a sequence: wait for the next key.
    Pending,
    /// Nothing is bound to it (the pending keys, if any, are dropped).
    Unbound,
}

/// One line of help: a command, its keys in this keymap, and what it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpEntry {
    pub command: CommandId,
    /// The `[keymap]` value naming it (`"toggle_done"`).
    pub name: &'static str,
    /// Its keys for display (`["Space", "x"]`, `["g t"]`); empty if unbound.
    pub keys: Vec<String>,
    /// One sentence: what it does.
    pub doc: &'static str,
}

impl Keymap {
    /// A keymap with no bindings at all.
    pub fn empty() -> Keymap {
        Keymap {
            bindings: BTreeMap::new(),
        }
    }

    /// The command bound to exactly this key or sequence (any spelling
    /// [`canonical_sequence`] accepts).
    pub fn command_for(&self, keys: &str) -> Option<CommandId> {
        let keys = canonical_sequence(keys).ok()?;
        self.bindings.get(&keys).map(|b| b.command)
    }

    /// Every binding, as (canonical sequence, binding), sorted by sequence.
    pub fn bindings(&self) -> impl Iterator<Item = (&str, Binding)> {
        self.bindings.iter().map(|(k, b)| (k.as_str(), *b))
    }

    /// The canonical sequences bound to `command`, in the order of
    /// [`CommandId::default_keys`] for the defaults, then the config's.
    pub fn keys_for(&self, command: CommandId) -> Vec<&str> {
        let defaults: Vec<String> = command
            .default_keys()
            .iter()
            .filter_map(|k| canonical_sequence(k).ok())
            .collect();
        let mut keys: Vec<&str> = self
            .bindings
            .iter()
            .filter(|(_, b)| b.command == command)
            .map(|(k, _)| k.as_str())
            .collect();
        keys.sort_by_key(|k| defaults.iter().position(|d| d == k).unwrap_or(usize::MAX));
        keys
    }

    /// `command`'s keys for menus and help ("j / Down"), "" when unbound.
    pub fn hint(&self, command: CommandId) -> String {
        self.keys_for(command)
            .iter()
            .map(|k| display(k))
            .collect::<Vec<_>>()
            .join(" / ")
    }

    /// Every command in help order, with its keys and its doc.
    pub fn help(&self) -> Vec<HelpEntry> {
        CommandId::ALL
            .iter()
            .map(|&command| HelpEntry {
                command,
                name: crate::command_name(command),
                keys: self.keys_for(command).iter().map(|k| display(k)).collect(),
                doc: docs::doc(command),
            })
            .collect()
    }

    /// Fills in `ActionVm::hint`s (help overlay, menus, toolbars) from this
    /// keymap: the core fills them from the defaults; a shell with a
    /// remapped keymap shows the keys that actually work.
    pub fn fill_hints(&self, actions: &mut [iwilldo_core::view_model::ActionVm]) {
        for action in actions {
            action.hint = self.hint(action.command);
        }
    }

    /// What `keys` (the sequence typed so far, canonical chords) means.
    pub fn resolve(&self, keys: &[String]) -> Resolved {
        let sequence = keys.join(" ");
        if let Some(binding) = self.bindings.get(&sequence) {
            return Resolved::Command(binding.command);
        }
        let prefix = format!("{sequence} ");
        if self
            .bindings
            .range(prefix.clone()..)
            .next()
            .is_some_and(|(k, _)| k.starts_with(&prefix))
        {
            Resolved::Pending
        } else {
            Resolved::Unbound
        }
    }

    /// Applies a `[keymap]` table over this keymap.
    pub(crate) fn apply(&mut self, table: toml::Table, issues: &mut Vec<Issue>) {
        let mut seen = BTreeSet::new();
        for (raw_key, value) in table {
            let key = match canonical_sequence(&raw_key) {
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
                self.bindings.remove(&key);
                continue;
            }
            match parse_command(&name) {
                Some(command) => {
                    self.bindings.insert(
                        key,
                        Binding {
                            command,
                            origin: Origin::Config,
                        },
                    );
                }
                None => issues.push(Issue::UnknownCommand {
                    key: raw_key,
                    command: name,
                }),
            }
        }
        self.drop_shadowed(issues);
    }

    /// Removes sequences that start with another bound sequence (they could
    /// never be typed), reporting each prefix once.
    fn drop_shadowed(&mut self, issues: &mut Vec<Issue>) {
        let keys: Vec<String> = self.bindings.keys().cloned().collect();
        for key in &keys {
            if !self.bindings.contains_key(key) {
                continue;
            }
            let prefix = format!("{key} ");
            let dropped: Vec<String> = keys
                .iter()
                .filter(|k| k.starts_with(&prefix) && self.bindings.contains_key(*k))
                .cloned()
                .collect();
            if dropped.is_empty() {
                continue;
            }
            for d in &dropped {
                self.bindings.remove(d);
            }
            issues.push(Issue::Shadowed {
                key: key.clone(),
                dropped,
            });
        }
    }
}

/// The keys typed so far of a sequence. Shells keep one and feed it every
/// key press (as a canonical key string) outside text input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sequencer {
    pending: Vec<String>,
}

impl Sequencer {
    /// Feeds one key. A complete sequence returns its command; a prefix
    /// waits; anything else clears the pending keys. A key that ends a
    /// pending sequence badly is tried again on its own, so `g j` (with `g
    /// j` unbound) still moves the focus down.
    pub fn feed(&mut self, keymap: &Keymap, key: &str) -> Resolved {
        let Ok(key) = crate::canonical_key(key) else {
            self.pending.clear();
            return Resolved::Unbound;
        };
        self.pending.push(key);
        match keymap.resolve(&self.pending) {
            Resolved::Command(command) => {
                self.pending.clear();
                Resolved::Command(command)
            }
            Resolved::Pending => Resolved::Pending,
            Resolved::Unbound if self.pending.len() > 1 => {
                let last = self.pending.pop().unwrap_or_default();
                self.pending.clear();
                self.feed(keymap, &last)
            }
            Resolved::Unbound => {
                self.pending.clear();
                Resolved::Unbound
            }
        }
    }

    /// The keys typed so far, for display ("g …").
    pub fn pending(&self) -> Option<String> {
        (!self.pending.is_empty()).then(|| display(&self.pending.join(" ")))
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }
}
