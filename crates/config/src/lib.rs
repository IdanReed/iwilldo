//! `iwilldo-config`: the desktop config file, read by the TUI and the GUI
//! (PLAN §1 "Shared desktop config", §5 "Keyboard").
//!
//! ```toml
//! # ~/.config/iwilldo/config.toml
//! [keymap]
//! x = "toggle_done"      # bind x as well as space
//! space = "none"         # unbind a default
//! "g i" = "open_trash"   # a key sequence
//!
//! [layout]
//! sources_width = 28     # percent of the window
//! detail_width = 32
//!
//! [theme]
//! accent = "blue"        # a terminal colour name, "#rrggbb" or "default"
//! must = "#d14d41"
//! ```
//!
//! - `[keymap]` maps keys and key sequences to the core's command set
//!   ([`iwilldo_core::CommandId`], by its serde name) on top of the defaults
//!   ([`CommandId::default_keys`]: the fork's shortcuts plus PLAN §5's new
//!   ones). Keys are `modifier-…-key` (gpui's syntax), sequences are keys
//!   separated by spaces (`"g t"`). `"none"` removes a binding.
//! - `[layout]` and `[theme]` are the shells' appearance; behaviour stays in
//!   the core, so a config can't change what a command does.
//! - Anything the file gets wrong is an [`Issue`], and the rest of the file
//!   still applies; both shells show the issues.

mod docs;
mod key;
mod keymap;

use std::{
    fmt,
    path::{Path, PathBuf},
};

use iwilldo_core::CommandId;
use serde::Deserialize;

pub use docs::doc;
pub use key::{KeyError, MAX_SEQUENCE, canonical_key, canonical_sequence, display};
pub use keymap::{Binding, HelpEntry, Keymap, Origin, Resolved, Sequencer};

/// The value that removes a binding.
pub const UNBIND: &str = "none";

/// Everything `config.toml` sets.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Config {
    pub keymap: Keymap,
    pub layout: Layout,
    pub theme: Theme,
}

/// `[layout]`: pane sizes, as percentages of the window's width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The sources pane (Today, Inbox, Stash, projects).
    pub sources_width: u16,
    /// The detail pane (`v`).
    pub detail_width: u16,
}

impl Layout {
    /// The range a width may take.
    pub const WIDTHS: std::ops::RangeInclusive<i64> = 10..=60;
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            sources_width: 25,
            detail_width: 30,
        }
    }
}

/// A colour: the terminal's (or the GUI theme's) default, one of the 16
/// terminal colours by name, or `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Named(NamedColor),
    Rgb(u8, u8, u8),
}

/// The 16 terminal colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamedColor {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
}

impl NamedColor {
    pub const ALL: [(&'static str, NamedColor); 16] = [
        ("black", NamedColor::Black),
        ("red", NamedColor::Red),
        ("green", NamedColor::Green),
        ("yellow", NamedColor::Yellow),
        ("blue", NamedColor::Blue),
        ("magenta", NamedColor::Magenta),
        ("cyan", NamedColor::Cyan),
        ("white", NamedColor::White),
        ("bright_black", NamedColor::BrightBlack),
        ("bright_red", NamedColor::BrightRed),
        ("bright_green", NamedColor::BrightGreen),
        ("bright_yellow", NamedColor::BrightYellow),
        ("bright_blue", NamedColor::BrightBlue),
        ("bright_magenta", NamedColor::BrightMagenta),
        ("bright_cyan", NamedColor::BrightCyan),
        ("bright_white", NamedColor::BrightWhite),
    ];
}

impl Color {
    /// `"default"`, a colour name (`"bright_blue"`, also `"bright-blue"` and
    /// `"grey"`/`"gray"` for bright black) or `#rrggbb`.
    pub fn parse(raw: &str) -> Option<Color> {
        let lower = raw.trim().to_ascii_lowercase().replace('-', "_");
        if lower == "default" {
            return Some(Color::Default);
        }
        if let Some(hex) = lower.strip_prefix('#') {
            if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            return Some(Color::Rgb(byte(0)?, byte(2)?, byte(4)?));
        }
        let lower = match lower.as_str() {
            "grey" | "gray" => "bright_black",
            other => other,
        };
        NamedColor::ALL
            .iter()
            .find(|(name, _)| *name == lower)
            .map(|(_, c)| Color::Named(*c))
    }
}

/// `[theme]`: colours for the shells' chrome. Every role defaults to the
/// terminal palette (the TUI) or the GUI's theme; the light/dark choice is
/// an in-app setting (the core's), not a config value.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Theme {
    /// Focus, selection and links.
    pub accent: Color,
    /// Secondary text: subtitles, counts, done rows.
    pub muted: Color,
    /// Errors and config problems.
    pub danger: Color,
    /// The "must" nature marker (the fork's red).
    pub must: Color,
    /// The "nice" nature marker (the fork's green).
    pub nice: Color,
}

impl Theme {
    const ROLES: [&'static str; 5] = ["accent", "muted", "danger", "must", "nice"];

    fn role_mut(&mut self, role: &str) -> Option<&mut Color> {
        match role {
            "accent" => Some(&mut self.accent),
            "muted" => Some(&mut self.muted),
            "danger" => Some(&mut self.danger),
            "must" => Some(&mut self.must),
            "nice" => Some(&mut self.nice),
            _ => None,
        }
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
    /// A table (`[keymap]`, `[layout]`, `[theme]`) that isn't a table.
    NotATable(String),
    /// A key string that isn't `modifier-…-key` (or a sequence of them).
    BadKey { key: String, reason: KeyError },
    /// A binding whose value isn't a command name (or `"none"`).
    UnknownCommand { key: String, command: String },
    /// A binding whose value isn't a string.
    NotAString { key: String },
    /// Two spellings of one key (`"ctrl-j"` and `"Ctrl-J"`); the later one won.
    Duplicate { key: String },
    /// `key` is bound and starts the longer sequences in `dropped`, which
    /// could never be typed: they were removed (the shorter binding wins).
    Shadowed { key: String, dropped: Vec<String> },
    /// A `[layout]` or `[theme]` value out of range or of the wrong type.
    BadValue {
        setting: String,
        value: String,
        expected: String,
    },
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
                "keymap: {key:?} = {command:?} is not a command (see `iwilldo keys`; or {UNBIND:?} to unbind)",
            ),
            Issue::NotAString { key } => {
                write!(f, "keymap: {key:?} must be a command name in quotes")
            }
            Issue::Duplicate { key } => write!(f, "keymap: {key:?} is bound twice; the last wins"),
            Issue::Shadowed { key, dropped } => write!(
                f,
                "keymap: {key:?} is bound, so {} can't be typed (removed; unbind {key:?} to use them)",
                dropped
                    .iter()
                    .map(|d| format!("{d:?}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Issue::BadValue {
                setting,
                value,
                expected,
            } => write!(f, "{setting} = {value}: expected {expected} (ignored)"),
        }
    }
}

/// A config plus whatever in the file couldn't be applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub config: Config,
    pub issues: Vec<Issue>,
}

impl Loaded {
    /// The issues as lines to show, prefixed with the file's path.
    pub fn notices(&self, path: &Path) -> Vec<String> {
        self.issues
            .iter()
            .map(|i| format!("{}: {i}", path.display()))
            .collect()
    }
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

/// Loads `path` (or the default path), returning the config and the notices
/// to show. What both shells do at start.
pub fn load_or_default(path: Option<&Path>) -> (Config, Vec<String>) {
    match path.map(Path::to_path_buf).or_else(default_path) {
        Some(path) => {
            let loaded = load(&path);
            let notices = loaded.notices(&path);
            (loaded.config, notices)
        }
        None => (Config::default(), Vec::new()),
    }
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
        let toml::Value::Table(section) = value else {
            if matches!(name.as_str(), "keymap" | "layout" | "theme") {
                issues.push(Issue::NotATable(name));
            } else {
                issues.push(Issue::UnknownSetting(name));
            }
            continue;
        };
        match name.as_str() {
            "keymap" => config.keymap.apply(section, &mut issues),
            "layout" => apply_layout(&mut config.layout, section, &mut issues),
            "theme" => apply_theme(&mut config.theme, section, &mut issues),
            _ => issues.push(Issue::UnknownSetting(name)),
        }
    }
    Loaded { config, issues }
}

fn apply_layout(layout: &mut Layout, table: toml::Table, issues: &mut Vec<Issue>) {
    for (name, value) in table {
        let slot = match name.as_str() {
            "sources_width" => &mut layout.sources_width,
            "detail_width" => &mut layout.detail_width,
            _ => {
                issues.push(Issue::UnknownSetting(format!("layout.{name}")));
                continue;
            }
        };
        match value {
            toml::Value::Integer(n) if Layout::WIDTHS.contains(&n) => {
                *slot = u16::try_from(n).unwrap_or(*slot);
            }
            other => issues.push(Issue::BadValue {
                setting: format!("layout.{name}"),
                value: other.to_string(),
                expected: format!(
                    "a percentage from {} to {}",
                    Layout::WIDTHS.start(),
                    Layout::WIDTHS.end()
                ),
            }),
        }
    }
}

fn apply_theme(theme: &mut Theme, table: toml::Table, issues: &mut Vec<Issue>) {
    for (name, value) in table {
        let Some(slot) = theme.role_mut(&name) else {
            issues.push(Issue::UnknownSetting(format!("theme.{name}")));
            continue;
        };
        match value.as_str().and_then(Color::parse) {
            Some(color) => *slot = color,
            None => issues.push(Issue::BadValue {
                setting: format!("theme.{name}"),
                value: value.to_string(),
                expected: format!(
                    "\"default\", \"#rrggbb\" or a colour name ({})",
                    NamedColor::ALL
                        .iter()
                        .map(|(n, _)| *n)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            }),
        }
    }
}

/// A command by its serde name (`"toggle_done"`).
pub fn parse_command(name: &str) -> Option<CommandId> {
    CommandId::deserialize(toml::Value::String(name.to_owned())).ok()
}

/// A command's serde name (what `[keymap]` values use).
pub fn command_name(command: CommandId) -> &'static str {
    // Every variant serializes as a string, so this always matches.
    COMMAND_NAMES
        .iter()
        .find(|(c, _)| *c == command)
        .map_or("", |(_, n)| n)
}

/// Every command's serde name, in help order.
pub fn command_names() -> Vec<&'static str> {
    COMMAND_NAMES.iter().map(|(_, n)| *n).collect()
}

/// The theme roles `[theme]` accepts.
pub fn theme_roles() -> &'static [&'static str] {
    &Theme::ROLES
}

static COMMAND_NAMES: std::sync::LazyLock<Vec<(CommandId, &'static str)>> =
    std::sync::LazyLock::new(|| {
        CommandId::ALL
            .iter()
            .map(|c| {
                let name = toml::Value::try_from(c)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_default();
                (*c, &*Box::leak(name.into_boxed_str()))
            })
            .collect()
    });

#[cfg(test)]
mod tests;
